//! Animación de jugadores: de la pose de simulación a la pose de render.
//!
//! `rb-sim` decide *qué* está haciendo un jugador (correr, frenar, girar,
//! rematar, cabecear, barrerse, estirarse) y `rb-render` dibuja una pose
//! continua (zancada, remate, salto, estirada, inclinación, brazos). Acá se
//! traduce una en la otra y se suaviza en el tiempo para que el movimiento no
//! salte entre poses.

use std::collections::HashMap;
use std::f32::consts::TAU;

use rb_core::math::Vec2;
use rb_render::{PlayerPose as RenderPose, PlayerSprite};
use rb_sim::{MatchPlayer, PlayerPose as SimPose};

use crate::player_rig::{PlayerRig, RigAnimator};
use crate::player_layers::{FeintKind, FeintMotion};

/// Radianes de ciclo de zancada por metro recorrido: la zancada se sincroniza
/// con la distancia real y no con el reloj, así que no patina al acelerar.
const STRIDE_RADIANS_PER_METER: f32 = 1.6;
/// Velocidad de suavizado de la pose (1/s).
const POSE_SMOOTHING: f32 = 16.0;
/// Velocidad de suavizado del envoltorio de zancada (1/s).
const SPEED_SMOOTHING: f32 = 7.0;
/// Paso máximo aceptado como `dt`: una pausa larga no debe dar un salto.
const MAX_DT: f32 = 0.05;
/// Clave del árbitro en los animadores: no colisiona con ningún id de jugador.
const REFEREE_KEY: u32 = u32::MAX;
/// Velocidad máxima del árbitro (m/s): corre menos que un jugador de campo.
const REFEREE_MAX_SPEED: f32 = 7.2;
/// Suavizado de la velocidad medida del árbitro (1/s).
const REFEREE_SPEED_SMOOTHING: f32 = 9.0;

/// Estado continuo del jugador que modula la pose: velocidad, inercia lateral,
/// lado de la estirada y progreso de la acción en curso.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoseContext {
    /// Velocidad actual en m/s.
    pub speed: f32,
    /// Velocidad máxima del jugador en m/s (normaliza la zancada).
    pub max_speed: f32,
    /// Inclinación lateral por giro o inercia (-1 izquierda, 1 derecha).
    pub lateral: f32,
    /// Dirección de movimiento en el espacio del modelo (`x` adelante, `y`
    /// lateral): al girar o correr de espaldas los pasos van hacia ahí.
    pub move_dir: Vec2,
    /// Lado de la barrida/estirada (-1 izquierda, 1 derecha).
    pub dive_side: f32,
    /// Progreso 0..1 de la acción en curso (remate, salto, barrida, estirada).
    pub action: f32,
    /// El jugador es arquero: su pose base es distinta a la de un jugador de
    /// campo (agachado y con las manos abiertas).
    pub keeper: bool,
    /// Balón en el espacio del modelo (`x` adelante, `y` lateral), para la
    /// conducción, el primer toque y la recepción.
    pub ball: Vec2,
    /// Ventana de primer toque / control cerrado (0..1).
    pub close_control: f32,
    /// Fase del ciclo de toques al conducir, en radianes.
    pub dribble_phase: f32,
    /// Finta en curso (gambeta): la capa de finta del rig la mezcla por partes.
    pub feint: Option<FeintMotion>,
}

impl Default for PoseContext {
    fn default() -> Self {
        Self {
            speed: 0.0,
            max_speed: 0.0,
            lateral: 0.0,
            move_dir: Vec2::ZERO,
            dive_side: 0.0,
            action: 0.0,
            keeper: false,
            // Sin balón cerca: el jugador camina sin toques.
            ball: Vec2::new(20.0, 0.0),
            close_control: 0.0,
            dribble_phase: 0.0,
            feint: None,
        }
    }
}

impl PoseContext {
    /// Arma el contexto de un jugador de partido o entrenamiento; `ball` es la
    /// posición del balón en la cancha (decide hacia dónde se estira el arquero
    /// y dónde busca el pie al conducir).
    pub fn from_player(player: &MatchPlayer, ball: Vec2) -> Self {
        let pose = player.pose();
        let facing = player.facing.normalized_or(Vec2::X);
        let speed = player.vel.length();
        let velocity_dir = player.vel.normalized_or(facing);
        let desired_dir = (player.target - player.pos).normalized_or(facing);
        // Al girar manda la intención (hacia dónde quiere ir); al correr recto
        // inclina la inercia. La mezcla evita que una recta marque lean.
        let lateral =
            (facing.cross(desired_dir) * 0.7 + facing.cross(velocity_dir) * 0.3).clamp(-1.0, 1.0);
        let action = match pose {
            SimPose::Kick => (player.kick_timer / 0.3).clamp(0.0, 1.0),
            SimPose::Header => (player.jump_timer / 0.35).clamp(0.0, 1.0),
            SimPose::Slide => (player.slide_timer / 0.6).clamp(0.0, 1.0),
            SimPose::Dive => (player.dive_timer / 0.4).clamp(0.0, 1.0),
            _ => 0.0,
        };
        // La estirada del arquero tiene su propia dirección (la elige en el
        // penal o la elige el motor al tirarse); si no la tiene, se estira
        // hacia el balón. Antes usaba siempre al balón y, con el arquero
        // mirando al campo, el lado de la estirada no se notaba.
        let dive_world = match pose {
            SimPose::Slide => player.slide_dir.normalized_or(facing),
            SimPose::Dive => {
                if player.dive_dir.length_sq() > 1e-4 {
                    player.dive_dir.normalized_or(facing)
                } else {
                    (ball - player.pos).normalized_or(facing)
                }
            }
            _ => Vec2::ZERO,
        };
        // El modelo local mira hacia +x: su eje lateral es `perp(facing)`.
        let dive_side = facing.perp().dot(dive_world).clamp(-1.0, 1.0);
        // Movimiento visto desde el jugador: al girar los pasos se ubican en la
        // dirección real de avance y no en la de la mirada.
        let move_dir = Vec2::new(facing.dot(velocity_dir), facing.perp().dot(velocity_dir));
        // Balón en el espacio del modelo, para los toques y la recepción.
        let to_ball = ball - player.pos;
        let ball_local = Vec2::new(facing.dot(to_ball), facing.perp().dot(to_ball));
        // Gambeta en curso: se muestra como finta del catálogo. El tipo sale
        // del jugador (determinista) y el lado de la inercia del giro.
        let feint = if player.burst_timer > 0.0 {
            let index = (player.number as usize + player.player_id.0 as usize)
                % FeintKind::ALL.len();
            Some(FeintMotion::at(
                FeintKind::ALL[index],
                if lateral >= 0.0 { 1.0 } else { -1.0 },
                1.0 - (player.burst_timer / 0.5).clamp(0.0, 1.0),
            ))
        } else {
            None
        };
        Self {
            speed,
            max_speed: player.max_speed().max(0.1),
            lateral,
            move_dir,
            dive_side,
            action,
            keeper: player.is_goalkeeper(),
            ball: ball_local,
            close_control: (player.close_control_timer / 0.7).clamp(0.0, 1.0),
            dribble_phase: player.dribble_phase,
            feint,
        }
    }

    /// Velocidad normalizada 0..1.
    pub fn speed_fraction(&self) -> f32 {
        (self.speed / self.max_speed.max(0.1)).clamp(0.0, 1.0)
    }
}

/// Traduce la pose de simulación a la pose que entiende el render.
///
/// `stride_phase` es la fase acumulada de la zancada en radianes (avanza con la
/// distancia recorrida): el mismo estado da una zancada distinta según la fase.
pub fn sim_pose_to_render(pose: SimPose, context: PoseContext, stride_phase: f32) -> RenderPose {
    let speed = context.speed_fraction();
    let swing = stride_phase.sin().abs();
    // Amplitud del ciclo: se apaga al detenerse y respira con la fase.
    let cycle = speed * (0.4 + 0.6 * swing);
    let lateral = context.lateral.clamp(-1.0, 1.0);
    let dive_side = context.dive_side.clamp(-1.0, 1.0);
    let action = context.action.clamp(0.0, 1.0);
    let mut out = RenderPose::IDLE;

    match pose {
        SimPose::Idle => {
            // Respiración mínima: el torso sube y baja muy despacio.
            out.stride = 0.02 * (0.5 + 0.5 * (stride_phase * 0.35).sin()) * (1.0 - speed);
        }
        SimPose::Jog => {
            out.stride = 0.55 * cycle;
            out.lean = lateral * 0.2 + 0.05 * stride_phase.sin();
        }
        SimPose::Run => {
            out.stride = 0.8 * cycle;
            out.lean = lateral * 0.25 + 0.06 * stride_phase.sin();
        }
        SimPose::Sprint => {
            out.stride = cycle;
            out.lean = lateral * 0.3 + 0.08 * stride_phase.sin();
            out.arm_raise = 0.05 * speed;
        }
        SimPose::Brake => {
            // Piernas plantadas y torso retrasado: la zancada sigue viva pero
            // el cuerpo se inclina hacia el lado de la inercia.
            out.stride = 0.7 * cycle;
            out.lean = lateral * 0.7;
            out.kick = 0.15 * speed;
        }
        SimPose::Turn => {
            out.stride = 0.45 * cycle;
            out.lean = lateral * 0.9;
        }
        SimPose::Kick => {
            // Pierna de remate extendida, torso atrás y brazo de equilibrio.
            out.kick = action.max(0.15);
            out.stride = 0.12;
            out.lean = -0.15 * action;
            out.arm_raise = 0.05;
        }
        SimPose::Header => {
            // Salto con rodillas recogidas y brazos arriba para impulsarse.
            out.lift = action.max(0.1);
            out.arm_raise = 0.3 + 0.45 * action;
            out.stride = 0.08;
            out.kick = 0.05 * action;
        }
        SimPose::Slide => {
            // Barrida: pierna extendida al frente, cuerpo inclinado al costado
            // de la dirección de la barrida.
            out.kick = 0.6 + 0.4 * action;
            out.dive = dive_side * 0.45;
            out.stride = 0.1;
            out.lean = dive_side * 0.6;
            out.lift = 0.05 * action;
        }
        SimPose::Dive => {
            // Estirada del arquero: cuerpo y manos bien abiertos hacia el palo.
            out.dive = dive_side * (0.6 + 0.4 * action);
            out.arm_raise = 0.6 + 0.4 * action;
            out.lift = 0.2 * action;
            out.stride = 0.05;
            out.lean = dive_side * 0.3;
        }
    }
    out.normalized()
}

/// Copia una pose de render sobre un sprite (dibujo 2D y sombras).
pub fn apply_pose(sprite: PlayerSprite, pose: RenderPose) -> PlayerSprite {
    sprite
        .with_stride(pose.stride)
        .with_kick(pose.kick)
        .with_lift(pose.lift)
        .with_dive(pose.dive)
        .with_lean(pose.lean)
        .with_arm_raise(pose.arm_raise)
}

#[derive(Debug, Clone, Copy)]
struct PoseState {
    pose: RenderPose,
    speed_fraction: f32,
    phase: f32,
    initialized: bool,
}

/// Suavizador temporal de poses por jugador. Se conserva entre fotogramas para
/// que las transiciones (correr → remate → barrida) sean continuas.
#[derive(Debug, Default)]
pub struct PoseAnimator {
    states: HashMap<u32, PoseState>,
    rigs: RigAnimator,
    /// Último movimiento conocido del árbitro: la velocidad sale del
    /// desplazamiento real que manda la simulación.
    referee: Option<RefereeMotion>,
}

/// Posición y velocidad suavizada del árbitro entre cuadros.
#[derive(Debug, Clone, Copy)]
struct RefereeMotion {
    position: Vec2,
    speed: f32,
}

impl PoseAnimator {
    pub fn new() -> Self {
        Self {
            states: HashMap::new(),
            rigs: RigAnimator::new(),
            referee: None,
        }
    }

    /// Avanza `dt` segundos la animación del jugador `key` y devuelve la pose
    /// lista para dibujar.
    ///
    /// La fase de zancada avanza con la velocidad real y la pose se interpola
    /// hacia la de destino: no hay saltos aunque la simulación cambie de pose
    /// de un fotograma al otro.
    pub fn sample(&mut self, key: u32, pose: SimPose, context: PoseContext, dt: f32) -> RenderPose {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, MAX_DT)
        } else {
            0.0
        };
        let state = self.states.entry(key).or_insert_with(|| PoseState {
            pose: RenderPose::IDLE,
            speed_fraction: 0.0,
            // Desfase determinista por jugador para que no todos muevan la
            // misma pierna al mismo tiempo.
            phase: (key % 97) as f32 / 97.0 * TAU,
            initialized: false,
        });

        let speed_target = context.speed_fraction();
        if state.initialized {
            state.speed_fraction +=
                (speed_target - state.speed_fraction) * smoothing(SPEED_SMOOTHING, dt);
        } else {
            state.speed_fraction = speed_target;
        }
        // Fase por distancia recorrida: cadencia proporcional a la velocidad.
        state.phase = (state.phase + context.speed.max(0.0) * STRIDE_RADIANS_PER_METER * dt) % TAU;

        let smoothed = PoseContext {
            speed: state.speed_fraction * context.max_speed,
            ..context
        };
        let target = sim_pose_to_render(pose, smoothed, state.phase);
        if state.initialized {
            state.pose = lerp_pose(state.pose, target, smoothing(POSE_SMOOTHING, dt));
        } else {
            state.pose = target;
            state.initialized = true;
        }
        state.pose.normalized()
    }

    /// Avanza `dt` segundos el rig esquelético del jugador `key` y devuelve las
    /// articulaciones listas para armar la malla 3D.
    ///
    /// Comparte el contexto con [`PoseAnimator::sample`], pero lleva su propio
    /// estado de marcha: fase por pierna, contacto y balanceo del cuerpo.
    pub fn sample_rig(
        &mut self,
        key: u32,
        pose: SimPose,
        context: PoseContext,
        dt: f32,
    ) -> PlayerRig {
        self.rigs.sample(key, pose, context, dt)
    }

    /// Avanza `dt` segundos la animación del árbitro y devuelve su rig.
    ///
    /// La posición y la orientación las manda la simulación; la velocidad se
    /// mide con el desplazamiento real entre llamadas y se lleva a tiempo de
    /// juego con `time_scale` (el motor simula más rápido que tiempo real), así
    /// el trote, el freno y el giro acompañan la jugada sin inventar
    /// movimiento. `ball` solo decide hacia dónde busca la cabeza.
    pub fn sample_referee(
        &mut self,
        position: Vec2,
        facing: Vec2,
        ball: Vec2,
        dt: f32,
        time_scale: f32,
    ) -> PlayerRig {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, MAX_DT)
        } else {
            0.0
        };
        let time_scale = if time_scale.is_finite() {
            time_scale.clamp(1.0, 500.0)
        } else {
            1.0
        };
        let facing = facing.normalized_or(Vec2::X);
        let previous = self.referee;
        let delta = previous
            .map(|motion| position - motion.position)
            .unwrap_or(Vec2::ZERO);
        let measured = if dt > 1e-4 {
            delta.length() / (dt * time_scale)
        } else {
            previous.map(|motion| motion.speed).unwrap_or(0.0)
        };
        let measured = if measured.is_finite() {
            measured.clamp(0.0, REFEREE_MAX_SPEED + 2.0)
        } else {
            0.0
        };
        let speed = match previous {
            Some(motion) => {
                motion.speed + (measured - motion.speed) * smoothing(REFEREE_SPEED_SMOOTHING, dt)
            }
            None => measured,
        };
        self.referee = Some(RefereeMotion { position, speed });

        // Dirección real de avance vista desde el árbitro: si retrocede para no
        // perder la jugada, los pasos van hacia atrás aunque mire al frente.
        let move_world = delta.normalized_or(facing);
        let move_dir = Vec2::new(facing.dot(move_world), facing.perp().dot(move_world));
        let lateral = facing.cross(move_world).clamp(-1.0, 1.0);
        let to_ball = ball - position;
        let ball_local = Vec2::new(facing.dot(to_ball), facing.perp().dot(to_ball));
        let pose = if speed < 0.6 {
            SimPose::Idle
        } else if facing.dot(move_world) < 0.45 {
            // Corre de espaldas o de costado: gira sin dejar de mirar la jugada.
            SimPose::Turn
        } else if speed < 3.2 {
            SimPose::Jog
        } else if speed < 6.2 {
            SimPose::Run
        } else {
            SimPose::Sprint
        };
        let context = PoseContext {
            speed,
            max_speed: REFEREE_MAX_SPEED,
            lateral,
            move_dir,
            dive_side: 0.0,
            action: 0.0,
            keeper: false,
            ball: ball_local,
            close_control: 0.0,
            dribble_phase: 0.0,
            // El árbitro no gambetea: sin capa de finta.
            feint: None,
        };
        self.rigs.sample(REFEREE_KEY, pose, context, dt)
    }
}

fn smoothing(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}

fn lerp_pose(from: RenderPose, to: RenderPose, t: f32) -> RenderPose {
    let mix = |a: f32, b: f32| a + (b - a) * t;
    RenderPose {
        stride: mix(from.stride, to.stride),
        kick: mix(from.kick, to.kick),
        lift: mix(from.lift, to.lift),
        dive: mix(from.dive, to.dive),
        lean: mix(from.lean, to.lean),
        arm_raise: mix(from.arm_raise, to.arm_raise),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_render::Color;

    const ALL_POSES: [SimPose; 10] = [
        SimPose::Idle,
        SimPose::Jog,
        SimPose::Run,
        SimPose::Sprint,
        SimPose::Brake,
        SimPose::Turn,
        SimPose::Kick,
        SimPose::Header,
        SimPose::Slide,
        SimPose::Dive,
    ];

    fn moving_context() -> PoseContext {
        PoseContext {
            speed: 5.0,
            max_speed: 8.0,
            lateral: 0.6,
            move_dir: Vec2::new(1.0, 0.0),
            dive_side: 0.8,
            action: 0.8,
            keeper: false,
            ..PoseContext::default()
        }
    }

    #[test]
    fn every_sim_pose_maps_to_a_distinct_render_pose() {
        let mapped: Vec<RenderPose> = ALL_POSES
            .iter()
            .map(|pose| sim_pose_to_render(*pose, moving_context(), 1.1))
            .collect();
        for i in 0..mapped.len() {
            for j in (i + 1)..mapped.len() {
                assert_ne!(
                    mapped[i], mapped[j],
                    "{:?} y {:?} se ven iguales",
                    ALL_POSES[i], ALL_POSES[j]
                );
            }
        }
    }

    #[test]
    fn pose_features_match_their_intent() {
        let context = moving_context();
        let map = |pose| sim_pose_to_render(pose, context, 1.1);
        // Remate: pierna extendida y sin salto.
        assert!(map(SimPose::Kick).kick > 0.5);
        assert_eq!(map(SimPose::Kick).lift, 0.0);
        // Cabezazo: salto y brazos arriba.
        assert!(map(SimPose::Header).lift > 0.5);
        assert!(map(SimPose::Header).arm_raise > 0.4);
        // Barrida: inclinada al costado y con la pierna estirada.
        assert!(map(SimPose::Slide).dive.abs() > 0.3);
        assert!(map(SimPose::Slide).kick > 0.4);
        // Estirada: brazos bien abiertos hacia el palo.
        assert!(map(SimPose::Dive).dive.abs() > 0.5);
        assert!(map(SimPose::Dive).arm_raise > 0.7);
        // Barrida y estirada no se confunden: la barrida extiende la pierna y
        // la estirada abre el cuerpo al costado.
        assert!(map(SimPose::Slide).kick > map(SimPose::Dive).kick + 0.3);
        assert!(map(SimPose::Dive).dive.abs() > map(SimPose::Slide).dive.abs());
        // Cabezazo y estirada tampoco: uno salta, el otro se tira al costado.
        assert!(map(SimPose::Header).lift > map(SimPose::Dive).lift);
        assert!(map(SimPose::Dive).dive.abs() > map(SimPose::Header).dive.abs());
        // Giros y frenadas inclinan el torso; quieto no tiene zancada.
        assert!(map(SimPose::Turn).lean.abs() > map(SimPose::Run).lean.abs());
        assert!(map(SimPose::Brake).lean.abs() > map(SimPose::Run).lean.abs());
        assert!(map(SimPose::Idle).stride < 0.02);
        // Todo queda dentro de los rangos que acepta el render.
        for pose in ALL_POSES {
            let mapped = map(pose);
            assert_eq!(mapped, mapped.normalized(), "{pose:?} fuera de rango");
        }
    }

    #[test]
    fn stride_grows_with_speed_and_follows_the_phase() {
        let context = |speed| PoseContext {
            speed,
            max_speed: 8.0,
            ..PoseContext::default()
        };
        // Misma fase, más velocidad: más zancada.
        let jog = sim_pose_to_render(SimPose::Run, context(2.0), 1.1).stride;
        let run = sim_pose_to_render(SimPose::Run, context(5.0), 1.1).stride;
        let sprint = sim_pose_to_render(SimPose::Run, context(8.0), 1.1).stride;
        assert!(jog < run && run < sprint, "{jog} {run} {sprint}");
        // La fase mueve el ciclo: en el pico hay más zancada que en el cruce.
        let peak = sim_pose_to_render(SimPose::Run, context(8.0), std::f32::consts::FRAC_PI_2);
        let cross = sim_pose_to_render(SimPose::Run, context(8.0), 0.0);
        assert!(peak.stride > cross.stride, "{peak:?} vs {cross:?}");
    }

    #[test]
    fn animator_snaps_on_first_sample_and_then_eases() {
        let kick = PoseContext {
            speed: 4.0,
            max_speed: 8.0,
            action: 1.0,
            ..PoseContext::default()
        };
        let idle = PoseContext {
            speed: 0.0,
            max_speed: 8.0,
            ..PoseContext::default()
        };
        let mut animator = PoseAnimator::new();
        let first = animator.sample(7, SimPose::Kick, kick, 0.0);
        assert_eq!(
            first,
            sim_pose_to_render(SimPose::Kick, kick, animator.states[&7].phase)
        );
        // Al cambiar a quieto la pose baja de a poco, no de golpe.
        let next = animator.sample(7, SimPose::Idle, idle, 1.0 / 60.0);
        assert!(next.kick < first.kick);
        assert!(
            next.kick > 0.5,
            "un frame no debe borrar el remate: {}",
            next.kick
        );
        // Varios frames después converge.
        let mut last = next;
        for _ in 0..60 {
            last = animator.sample(7, SimPose::Idle, idle, 1.0 / 60.0);
        }
        assert!(last.kick < 0.05, "no convergió: {}", last.kick);
    }

    #[test]
    fn animator_never_jumps_between_frames() {
        let poses = [
            SimPose::Idle,
            SimPose::Sprint,
            SimPose::Kick,
            SimPose::Slide,
            SimPose::Dive,
        ];
        let mut animator = PoseAnimator::new();
        let mut previous = animator.sample(3, SimPose::Idle, moving_context(), 1.0 / 60.0);
        for frame in 0..240u32 {
            let pose = poses[(frame / 12) as usize % poses.len()];
            let context = PoseContext {
                action: (frame % 30) as f32 / 30.0,
                ..moving_context()
            };
            let current = animator.sample(3, pose, context, 1.0 / 60.0);
            for (a, b) in [
                (previous.stride, current.stride),
                (previous.kick, current.kick),
                (previous.lift, current.lift),
                (previous.dive, current.dive),
                (previous.lean, current.lean),
                (previous.arm_raise, current.arm_raise),
            ] {
                assert!(
                    (b - a).abs() < 0.35,
                    "salto de {a} a {b} en el frame {frame}"
                );
            }
            previous = current;
        }
    }

    #[test]
    fn stride_phase_advances_with_real_speed() {
        let sample_phase = |speed: f32| {
            let mut animator = PoseAnimator::new();
            let context = PoseContext {
                speed,
                max_speed: 8.0,
                ..PoseContext::default()
            };
            for _ in 0..10 {
                animator.sample(1, SimPose::Run, context, 1.0 / 60.0);
            }
            animator.states[&1].phase
        };
        assert!(sample_phase(8.0) > sample_phase(2.0));
        assert!(sample_phase(2.0) > 0.0);
    }

    #[test]
    fn context_reads_timers_and_ball_side() {
        let world = rb_data::World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let mut team = rb_sim::build_match_team(&world, team_id, 1.0, 7);
        let player = &mut team.players[0];
        player.vel = Vec2::new(4.0, 0.0);
        player.facing = Vec2::X;
        player.target = player.pos + Vec2::new(10.0, 0.0);
        player.kick_timer = 0.15;
        assert_eq!(player.pose(), SimPose::Kick);
        let ball = Vec2::new(player.pos.x, player.pos.y + 5.0);
        let context = PoseContext::from_player(player, ball);
        assert!(
            (context.action - 0.5).abs() < 0.01,
            "acción {}",
            context.action
        );
        assert!((context.speed_fraction() - 4.0 / player.max_speed()).abs() < 0.01);
        // Estirada: el balón al costado del jugador que mira a +x marca el lado.
        player.kick_timer = 0.0;
        player.dive_timer = 0.2;
        assert_eq!(player.pose(), SimPose::Dive);
        let context = PoseContext::from_player(player, ball);
        assert!(context.dive_side > 0.9, "lado {}", context.dive_side);
        assert!(
            (context.action - 0.5).abs() < 0.01,
            "acción {}",
            context.action
        );
        // La estirada con dirección propia (un penal al palo) marca el lado
        // aunque el balón quede al frente: la dirección del buceo manda.
        player.dive_dir = Vec2::new(0.0, 1.0);
        let ball_in_front = player.pos + Vec2::new(5.0, 0.0);
        let context = PoseContext::from_player(player, ball_in_front);
        assert!(
            context.dive_side > 0.9,
            "lado de la estirada dirigida: {}",
            context.dive_side
        );
    }

    #[test]
    fn every_sim_pose_produces_a_non_empty_player_mesh() {
        let context = moving_context();
        for pose in ALL_POSES {
            for phase in [0.0f32, 1.3, 2.7, 4.1] {
                let render_pose = sim_pose_to_render(pose, context, phase);
                let mesh = rb_render::model3d::player_mesh(
                    &render_pose,
                    Color::RED,
                    rb_render::DEFAULT_SKIN_TONE,
                );
                assert!(!mesh.is_empty(), "{pose:?} fase {phase} sin malla");
                assert!(mesh.is_valid(), "{pose:?} fase {phase} malla inválida");
            }
        }
    }

    #[test]
    fn apply_pose_copies_every_field() {
        let pose = RenderPose {
            stride: 0.25,
            kick: 0.5,
            lift: 0.75,
            dive: -0.4,
            lean: 0.3,
            arm_raise: 0.9,
        };
        let sprite = apply_pose(PlayerSprite::new(Vec2::new(1.0, 2.0), 9, Color::BLUE), pose);
        assert_eq!(sprite.stride, pose.stride);
        assert_eq!(sprite.kick, pose.kick);
        assert_eq!(sprite.lift, pose.lift);
        assert_eq!(sprite.dive, pose.dive);
        assert_eq!(sprite.lean, pose.lean);
        assert_eq!(sprite.arm_raise, pose.arm_raise);
    }

    #[test]
    fn referee_speed_comes_from_real_displacement() {
        // Parado: el rig queda en la pose neutra y estable.
        let mut still = PoseAnimator::new();
        let position = Vec2::new(40.0, 20.0);
        for _ in 0..30 {
            still.sample_referee(position, Vec2::X, position, 1.0 / 60.0, 1.0);
        }
        let idle = still.sample_referee(position, Vec2::X, position, 1.0 / 60.0, 1.0);

        // Trotando 4 m/s: la zancada tiene que abrirse respecto del parado.
        let mut running = PoseAnimator::new();
        let mut current = position;
        for _ in 0..30 {
            current += Vec2::X * (4.0 / 60.0);
            running.sample_referee(current, Vec2::X, current, 1.0 / 60.0, 1.0);
        }
        current += Vec2::X * (4.0 / 60.0);
        let jog = running.sample_referee(current, Vec2::X, current, 1.0 / 60.0, 1.0);
        assert_ne!(idle.feet, jog.feet, "el árbitro parado y trotando son iguales");

        // Determinista: mismos cuadros => mismo rig.
        let mut again = PoseAnimator::new();
        let mut current = position;
        for _ in 0..30 {
            current += Vec2::X * (4.0 / 60.0);
            again.sample_referee(current, Vec2::X, current, 1.0 / 60.0, 1.0);
        }
        current += Vec2::X * (4.0 / 60.0);
        assert_eq!(jog, again.sample_referee(current, Vec2::X, current, 1.0 / 60.0, 1.0));
    }

    #[test]
    fn referee_running_backwards_steps_backwards() {
        // Mirando a +x pero retrocediendo: la dirección de paso es opuesta a la
        // mirada, así que el rig debe ser distinto al de avanzar.
        let advance = |direction: f32| {
            let mut animator = PoseAnimator::new();
            let mut current = Vec2::new(40.0, 20.0);
            for _ in 0..30 {
                current += Vec2::new(direction, 0.0) * (3.5 / 60.0);
                animator.sample_referee(current, Vec2::X, current, 1.0 / 60.0, 1.0);
            }
            current += Vec2::new(direction, 0.0) * (3.5 / 60.0);
            animator.sample_referee(current, Vec2::X, current, 1.0 / 60.0, 1.0)
        };
        assert_ne!(
            advance(1.0).knees,
            advance(-1.0).knees,
            "avanzar y retroceder deben dar pasos distintos"
        );
    }

    #[test]
    fn referee_speed_is_normalized_to_game_time() {
        // El motor simula `time_scale` veces más rápido que tiempo real: el
        // mismo avance de juego debe dar la misma zancada en ambos casos.
        let sample = |step: f32, time_scale: f32| {
            let mut animator = PoseAnimator::new();
            let mut current = Vec2::new(40.0, 20.0);
            for _ in 0..30 {
                current += Vec2::X * step;
                animator.sample_referee(current, Vec2::X, current, 1.0 / 60.0, time_scale);
            }
            current += Vec2::X * step;
            animator.sample_referee(current, Vec2::X, current, 1.0 / 60.0, time_scale)
        };
        let real_time = sample(4.0 / 60.0, 1.0);
        let fast_forward = sample(4.0 * 12.0 / 60.0, 12.0);
        assert!(
            (real_time.pelvis.z - fast_forward.pelvis.z).abs() < 1e-3,
            "altura de cadera distinta: {} vs {}",
            real_time.pelvis.z,
            fast_forward.pelvis.z
        );
        assert!(
            (real_time.feet[0] - fast_forward.feet[0]).length() < 1e-3,
            "paso distinto: {:?} vs {:?}",
            real_time.feet[0],
            fast_forward.feet[0]
        );
    }
}
