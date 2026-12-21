//! Rig esquelético continuo del jugador.
//!
//! [`crate::player_anim`] traduce la pose de simulación a una pose de sprite
//! agregada (zancada, remate, salto). Este módulo arma un esqueleto con
//! posición por articulación: cada pierna tiene su propia fase, su contacto con
//! el suelo y su altura. El pie apoyado se mueve hacia atrás respecto del
//! cuerpo a la velocidad real del jugador, o sea que en el mundo queda quieto:
//! eso es lo que elimina el efecto "patines". Todo lo de acá es matemática pura
//! y determinista (sin estado global), así que se puede testear sin ventana.

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

use rb_render::Vec3;
use rb_sim::PlayerPose as SimPose;

use crate::player_anim::PoseContext;
use crate::player_layers::layered_rig;

/// Altura de cadera con el jugador de pie, en metros.
pub const HIP_HEIGHT: f32 = 0.95;
/// Largo de la pierna extendida (cadera a planta), en metros.
pub const LEG_LENGTH: f32 = 0.93;

/// Mitad del ancho entre caderas y hombros (metros). La cadera del futbolista
/// es angosta y los hombros anchos: la silueta en V se apoya en estos valores
/// además de en la malla.
const HIP_HALF_WIDTH: f32 = 0.098;
const SHOULDER_HALF_WIDTH: f32 = 0.19;
/// Altura del centro del pecho sobre la cadera.
const TORSO_HEIGHT: f32 = 0.33;
/// Elevación de los hombros sobre el centro del pecho.
const SHOULDER_RISE: f32 = 0.165;
/// Altura del centro de la cabeza sobre el pecho.
const HEAD_HEIGHT: f32 = 0.325;

const SPEED_RATE: f32 = 12.0;
const ACCEL_RATE: f32 = 9.0;
const LATERAL_RATE: f32 = 10.0;
const ACTION_ATTACK: f32 = 30.0;
const ACTION_RELEASE: f32 = 11.0;
const UPPER_RATE: f32 = 26.0;
const MAX_DT: f32 = 0.05;

fn clamp01(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = clamp01((value - edge0) / (edge1 - edge0).max(1e-6));
    t * t * (3.0 - 2.0 * t)
}

fn smoothing(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}

/// Signo lateral de la pierna/brazo `index` (0 = un lado, 1 = el otro).
fn side_sign(index: usize) -> f32 {
    if index == 0 {
        -1.0
    } else {
        1.0
    }
}

// ---------------------------------------------------------------------------
// Parámetros del ciclo
// ---------------------------------------------------------------------------

/// Fracción del ciclo que un pie pasa apoyado. Baja con la velocidad: caminar
/// tiene doble apoyo, correr tiene fase de vuelo.
pub fn stance_fraction(speed: f32) -> f32 {
    (0.62 - 0.045 * speed.max(0.0)).clamp(0.28, 0.62)
}

/// Excursión horizontal del pie durante el apoyo (de adelante a atrás respecto
/// del cuerpo), en metros. Crece con la velocidad hasta el alcance de la pierna.
pub fn foot_excursion(speed: f32) -> f32 {
    (0.34 + 0.22 * speed.max(0.0)).clamp(0.34, 1.02)
}

/// Reparto de la excursión: al caminar el pie aterriza bastante adelante; al
/// esprintar cae casi bajo el cuerpo y empuja mucho más atrás.
fn front_share(speed_fraction: f32) -> f32 {
    0.42 - 0.22 * speed_fraction.clamp(0.0, 1.0)
}

/// Cadencia del ciclo completo (ciclos por segundo) para que la zancada avance
/// exactamente con la distancia recorrida: `cadencia = apoyo * velocidad / paso`.
pub fn gait_cadence(speed: f32) -> f32 {
    let speed = speed.max(0.0);
    if speed < 0.02 {
        0.0
    } else {
        stance_fraction(speed) * speed / foot_excursion(speed)
    }
}

/// Largo del paso (metros entre apoyos de pies alternos) implicado por el ciclo.
#[cfg(test)]
pub fn step_length(speed: f32) -> f32 {
    let cadence = gait_cadence(speed);
    if cadence < 1e-4 {
        0.0
    } else {
        speed.max(0.0) / (2.0 * cadence)
    }
}

/// Entradas continuas de un cuadro de animación de marcha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GaitInput {
    /// Velocidad real en m/s.
    pub speed: f32,
    /// Velocidad máxima del jugador (normaliza las amplitudes).
    pub max_speed: f32,
    /// Aceleración longitudinal en m/s² (positiva al arrancar).
    pub accel: f32,
    /// Giro/inercia lateral (-1 izquierda, 1 derecha).
    pub lateral: f32,
    /// Dirección de movimiento en el espacio del modelo: `x` adelante, `y`
    /// lateral. Al girar o correr de espaldas los pasos van hacia ahí, no hacia
    /// donde mira el jugador.
    pub move_dir: rb_core::math::Vec2,
    /// Lado de la estirada/barrida (-1 izquierda, 1 derecha).
    pub dive_side: f32,
    /// Intensidad 0..1 de la acción en curso.
    pub action: f32,
    /// Mezcla 0..1 de la acción sobre la marcha (transiciones suaves).
    pub action_weight: f32,
    /// El jugador es arquero: base agachada y manos abiertas.
    pub keeper: bool,
    /// Balón en el espacio del modelo (`x` adelante, `y` lateral) para los
    /// toques, la conducción y la recepción.
    pub ball: rb_core::math::Vec2,
    /// Ventana de primer toque / control cerrado (0..1): postura de recepción.
    pub close_control: f32,
    /// Fase del ciclo de toques al conducir la pelota, en radianes.
    pub dribble_phase: f32,
    /// Fase del ciclo de marcha en radianes.
    pub phase: f32,
    /// Desfase de una pierna respecto de la otra, en radianes: ninguna persona
    /// camina perfectamente simétrica.
    pub leg_bias: f32,
    /// Reloj de la animación en segundos (respiración y micro-balanceo).
    pub time: f32,
}

impl Default for GaitInput {
    fn default() -> Self {
        Self {
            speed: 0.0,
            max_speed: 8.0,
            accel: 0.0,
            lateral: 0.0,
            move_dir: rb_core::math::Vec2::new(1.0, 0.0),
            dive_side: 0.0,
            action: 0.0,
            action_weight: 0.0,
            keeper: false,
            ball: rb_core::math::Vec2::new(20.0, 0.0),
            close_control: 0.0,
            dribble_phase: 0.0,
            phase: 0.0,
            leg_bias: 0.0,
            time: 0.0,
        }
    }
}

impl GaitInput {
    /// Velocidad normalizada 0..1.
    pub fn speed_fraction(&self) -> f32 {
        clamp01(self.speed / self.max_speed.max(0.1))
    }

    /// Cuánto pesa la marcha sobre la pose neutra: a velocidad casi nula los
    /// pies vuelven a su lugar en vez de quedar congelados a mitad de paso.
    pub fn gait_weight(&self) -> f32 {
        smoothstep(0.05, 0.70, self.speed)
    }
}

/// Peso del paso de arranque: acelerando fuerte y todavía lento.
pub fn start_weight(gait: &GaitInput) -> f32 {
    smoothstep(1.2, 6.0, gait.accel) * (1.0 - smoothstep(1.5, 5.0, gait.speed))
}

/// Peso del paso de detención: frenando con velocidad todavía apreciable.
pub fn stop_weight(gait: &GaitInput) -> f32 {
    smoothstep(1.2, 6.0, -gait.accel) * smoothstep(0.5, 2.0, gait.speed)
}

// ---------------------------------------------------------------------------
// Esqueleto
// ---------------------------------------------------------------------------

/// Posición de cada articulación del jugador en el espacio local del modelo
/// (mira hacia `+x`, `y` lateral, `z` arriba, origen entre los pies).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerRig {
    pub pelvis: Vec3,
    pub chest: Vec3,
    /// Base del cuello (arranque de la cabeza sobre el pecho).
    pub neck: Vec3,
    pub head: Vec3,
    /// Hombro, codo y mano de cada lado (índice 0/1).
    pub shoulders: [Vec3; 2],
    pub elbows: [Vec3; 2],
    pub hands: [Vec3; 2],
    /// Cadera, rodilla y pie de cada lado.
    pub hips: [Vec3; 2],
    pub knees: [Vec3; 2],
    pub feet: [Vec3; 2],
    /// Contacto con el suelo de cada pie: 1 = apoyado, 0 = en el aire.
    pub contact: [f32; 2],
    /// Altura ganada por el cuerpo (salto de cabeza, estirada) para la sombra.
    pub lift: f32,
}

impl PlayerRig {
    /// Jugador de pie, neutro.
    pub fn standing() -> Self {
        let shoulder_z = HIP_HEIGHT + TORSO_HEIGHT + SHOULDER_RISE;
        let mut rig = Self {
            pelvis: Vec3::new(0.0, 0.0, HIP_HEIGHT),
            chest: Vec3::new(0.02, 0.0, HIP_HEIGHT + TORSO_HEIGHT),
            neck: Vec3::new(0.03, 0.0, HIP_HEIGHT + TORSO_HEIGHT + SHOULDER_RISE * 0.8),
            head: Vec3::new(0.03, 0.0, HIP_HEIGHT + TORSO_HEIGHT + HEAD_HEIGHT),
            shoulders: [
                Vec3::new(0.0, -SHOULDER_HALF_WIDTH, shoulder_z),
                Vec3::new(0.0, SHOULDER_HALF_WIDTH, shoulder_z),
            ],
            elbows: [
                Vec3::new(0.0, -SHOULDER_HALF_WIDTH - 0.02, shoulder_z - 0.22),
                Vec3::new(0.0, SHOULDER_HALF_WIDTH + 0.02, shoulder_z - 0.22),
            ],
            hands: [
                Vec3::new(0.02, -SHOULDER_HALF_WIDTH - 0.04, shoulder_z - 0.44),
                Vec3::new(0.02, SHOULDER_HALF_WIDTH + 0.04, shoulder_z - 0.44),
            ],
            hips: [
                Vec3::new(0.0, -HIP_HALF_WIDTH, HIP_HEIGHT - 0.04),
                Vec3::new(0.0, HIP_HALF_WIDTH, HIP_HEIGHT - 0.04),
            ],
            knees: [Vec3::new(0.0, 0.0, 0.0); 2],
            feet: [
                Vec3::new(0.0, -HIP_HALF_WIDTH, 0.0),
                Vec3::new(0.0, HIP_HALF_WIDTH, 0.0),
            ],
            contact: [1.0, 1.0],
            lift: 0.0,
        };
        for index in 0..2 {
            rig.knees[index] = leg_chain(rig.hips[index], rig.feet[index]);
        }
        rig
    }

    /// El pie `index` está apoyado en este cuadro.
    #[cfg(test)]
    pub fn is_planted(&self, index: usize) -> bool {
        self.contact.get(index).copied().unwrap_or(0.0) > 0.5
    }

    /// Todos los valores son finitos y los pies no están bajo el suelo.
    #[cfg(test)]
    pub fn is_sane(&self) -> bool {
        let points = [
            self.pelvis,
            self.chest,
            self.neck,
            self.head,
            self.shoulders[0],
            self.shoulders[1],
            self.elbows[0],
            self.elbows[1],
            self.hands[0],
            self.hands[1],
            self.hips[0],
            self.hips[1],
            self.knees[0],
            self.knees[1],
            self.feet[0],
            self.feet[1],
        ];
        points
            .iter()
            .all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite())
            && self.feet.iter().all(|foot| foot.z >= -0.001)
            && self.pelvis.z > 0.2
            && self.pelvis.z < 2.0
    }
}

/// Mezcla dos rigs: `t = 0` deja `from`, `t = 1` deja `to`. Se usa para fundir
/// poses entre cuadros (repeticiones) y en las transiciones de las capas.
pub fn lerp_rig(from: PlayerRig, to: PlayerRig, t: f32) -> PlayerRig {
    let t = clamp01(t);
    let pair = |a: [Vec3; 2], b: [Vec3; 2]| [mix3(a[0], b[0], t), mix3(a[1], b[1], t)];
    PlayerRig {
        pelvis: mix3(from.pelvis, to.pelvis, t),
        chest: mix3(from.chest, to.chest, t),
        neck: mix3(from.neck, to.neck, t),
        head: mix3(from.head, to.head, t),
        shoulders: pair(from.shoulders, to.shoulders),
        elbows: pair(from.elbows, to.elbows),
        hands: pair(from.hands, to.hands),
        hips: pair(from.hips, to.hips),
        knees: pair(from.knees, to.knees),
        feet: pair(from.feet, to.feet),
        contact: [
            lerp(from.contact[0], to.contact[0], t),
            lerp(from.contact[1], to.contact[1], t),
        ],
        lift: lerp(from.lift, to.lift, t),
    }
}

/// Dirección preferida de flexión de la rodilla en la marcha: adelante y algo
/// arriba, así la rodilla nunca se dobla para atrás.
const DEFAULT_KNEE_BEND: Vec3 = Vec3::new(1.0, 0.0, 0.45);

/// Rodilla de una pierna de dos tramos: se ubica en el punto medio del eje
/// cadera-pie, corrida según cuánto se dobla la pierna.
fn leg_chain(hip: Vec3, foot: Vec3) -> Vec3 {
    leg_chain_pref(hip, foot, DEFAULT_KNEE_BEND)
}

/// Igual que [`leg_chain`] pero con una dirección preferida de flexión: una
/// pierna recogida al costado (barrida, estirada) dobla la rodilla hacia
/// afuera y arriba en vez de clavarla contra el piso.
fn leg_chain_pref(hip: Vec3, foot: Vec3, prefer: Vec3) -> Vec3 {
    let delta = foot - hip;
    let distance = delta.length().min(LEG_LENGTH * 0.999);
    let half = LEG_LENGTH * 0.5;
    let bend = (half * half - (distance * 0.5) * (distance * 0.5))
        .max(0.0)
        .sqrt();
    let axis = delta.normalized_or(Vec3::new(0.0, 0.0, -1.0));
    // La rodilla se corre en el plano perpendicular al eje cadera-pie, hacia
    // la dirección preferida (proyectada): siempre hacia adelante, nunca para
    // atrás, y hacia el costado cuando la pierna va recogida.
    let prefer = if prefer.length() > 1e-5 {
        prefer
    } else {
        DEFAULT_KNEE_BEND
    };
    let mut direction = prefer - axis * prefer.dot(axis);
    if direction.length() < 1e-4 {
        direction = Vec3::new(1.0, 0.0, 0.0) - axis * axis.x;
    }
    let direction = direction.normalized_or(Vec3::new(1.0, 0.0, 0.0));
    hip + delta * 0.5 + direction * bend
}

// ---------------------------------------------------------------------------
// Piernas: apoyo plantado y vuelo
// ---------------------------------------------------------------------------

/// Posición objetivo de un pie en un cuadro.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegTarget {
    /// Planta del pie en el espacio local del modelo (z = altura sobre el suelo).
    pub foot: Vec3,
    /// Contacto con el suelo 0..1.
    pub contact: f32,
    /// Peso de apoyo continuo 0..1 (1 = plantado): suaviza la altura de la
    /// cadera sin cambiar el contacto binario que leen las poses.
    pub support: f32,
    /// Fase de zancada -1..1 (adelante positivo), para el balanceo de brazos.
    pub stride: f32,
}

/// Pies del ciclo de marcha. Durante el apoyo el pie retrocede respecto del
/// cuerpo lo que el cuerpo avanza: en coordenadas de mundo queda quieto.
pub fn leg_targets(gait: &GaitInput) -> [LegTarget; 2] {
    let weight = gait.gait_weight();
    let stance = stance_fraction(gait.speed);
    let excursion = foot_excursion(gait.speed) * (0.30 + 0.70 * weight);
    let front = front_share(gait.speed_fraction());
    // En carrera el pie en vuelo sube mucho más que caminando: la rodilla se
    // recoge y el talón busca el glúteo antes de adelantar el pie. La altura
    // crece cuadrática con la velocidad (caminar levanta poco, esprintar mucho).
    let speed_fraction = gait.speed_fraction();
    let swing_lift = 0.05 + 0.30 * speed_fraction * speed_fraction;
    // Los pasos van en la dirección real de movimiento dentro del modelo: al
    // girar o correr de espaldas el pie apoya hacia donde el cuerpo avanza.
    let direction = gait
        .move_dir
        .normalized_or(rb_core::math::Vec2::new(1.0, 0.0));
    // Ancho de pisada: al correr los pies van cerca de la línea media, no a la
    // altura de la cadera como un maniquí.
    let track = HIP_HALF_WIDTH * (1.0 - 0.42 * speed_fraction);
    let mut out = [LegTarget {
        foot: Vec3::new(0.0, -HIP_HALF_WIDTH, 0.0),
        contact: 1.0,
        support: 1.0,
        stride: 0.0,
    }; 2];
    for (index, leg) in out.iter_mut().enumerate() {
        let side = side_sign(index);
        // Cada pierna con su propio desfase: un paso no es exactamente igual
        // al otro, como en una persona real.
        let u = ((gait.phase + index as f32 * (PI + gait.leg_bias)) / TAU).rem_euclid(1.0);
        let (along, height, contact) = if u < stance {
            // Apoyo: de adelante a atrás en línea recta. El pie avanza hacia
            // atrás lo mismo que el cuerpo hacia adelante: queda quieto.
            let k = u / stance.max(1e-4);
            (excursion * (front - k), 0.0, 1.0)
        } else {
            // Vuelo: el pie recupera rápido (frena la salida y acelera el
            // retorno) con el talón alto al principio y la rodilla adelante.
            let k = (u - stance) / (1.0 - stance).max(1e-4);
            let recover = 1.0 - (1.0 - k) * (1.0 - k);
            (
                excursion * (front - 1.0 + recover),
                swing_lift * (PI * k.powf(0.8)).sin(),
                0.0,
            )
        };
        leg.foot = Vec3::new(
            along * direction.x,
            side * track + along * direction.y,
            height,
        );
        leg.contact = contact;
        // Peso de apoyo con rampas en los bordes del apoyo: el paso entra y
        // sale con continuidad y la cadera no salta al cambiar de pierna.
        leg.support = if u < stance {
            smoothstep(0.0, 0.06, u) * (1.0 - smoothstep(stance - 0.06, stance, u))
        } else {
            0.0
        };
        leg.stride = (along / (excursion * 0.5).max(0.05)).clamp(-1.0, 1.0);
        // A velocidad casi nula los pies vuelven al apoyo neutro en vez de
        // quedar congelados a mitad de zancada.
        leg.foot = mix3(Vec3::new(0.0, side * HIP_HALF_WIDTH, 0.0), leg.foot, weight);
        // Postura de espera: la base no es perfectamente simétrica. Un pie
        // queda algo adelantado y la base un poco más abierta que la cadera,
        // como un jugador esperando el balón, no un maniquí.
        let rest = 1.0 - weight;
        if rest > 0.0 {
            leg.foot.x += (if index == 0 { -0.006 } else { 0.014 }) * rest;
            leg.foot.y += side * 0.022 * rest;
        }
        leg.contact = lerp(1.0, leg.contact, weight);
        leg.support = lerp(1.0, leg.support, weight);
    }
    out
}

// ---------------------------------------------------------------------------
// Cuerpo y marcha
// ---------------------------------------------------------------------------

fn locomotion_rig(pose: SimPose, gait: &GaitInput) -> PlayerRig {
    let legs = leg_targets(gait);
    let weight = gait.gait_weight();
    let speed_fraction = gait.speed_fraction();
    let start = start_weight(gait);
    let brake_pose = if pose == SimPose::Brake {
        0.55 * smoothstep(0.4, 1.8, gait.speed)
    } else {
        0.0
    };
    let stop = stop_weight(gait).max(brake_pose);
    let turn = if pose == SimPose::Turn { 1.0 } else { 0.0 };

    let mut feet = [legs[0].foot, legs[1].foot];
    let mut contact = [legs[0].contact, legs[1].contact];
    let mut support = [legs[0].support, legs[1].support];

    // --- Conducción: el pie en vuelo acompaña al balón en cada toque ---
    let ball_distance = gait.ball.length();
    let carrying = ball_distance < 1.5 && gait.speed > 0.8 && weight > 0.15;
    if carrying {
        // La pelota se adelanta y se frena con el ciclo de toques de la
        // simulación: el pie que va a tocar se estira hacia ella y vuelve.
        let touch = gait.dribble_phase.sin().max(0.0);
        for index in 0..2 {
            if contact[index] <= 0.5 {
                let reach_x = gait.ball.x.clamp(-0.30, 0.80);
                let reach_y = gait.ball.y.clamp(-0.50, 0.50);
                let pull = touch * 0.55;
                feet[index].x = lerp(feet[index].x, reach_x, pull);
                feet[index].y = lerp(feet[index].y, reach_y, pull * 0.8);
            }
        }
    }
    // --- Recepción / control cerrado: amortiguar y proteger la pelota ---
    let receive = (gait.close_control.clamp(0.0, 1.0)
        * (1.0 - smoothstep(3.0, 7.0, gait.speed))
        * (1.0 - smoothstep(1.2, 2.6, ball_distance)))
    .clamp(0.0, 1.0);
    if receive > 0.0 {
        let ball_ground = Vec3::new(gait.ball.x, gait.ball.y, 0.0);
        let nearest = if (feet[0] - ball_ground).length() <= (feet[1] - ball_ground).length() {
            0
        } else {
            1
        };
        let cushion = Vec3::new(
            gait.ball.x.clamp(-0.35, 0.55),
            gait.ball.y.clamp(-0.50, 0.50),
            feet[nearest].z,
        );
        feet[nearest] = mix3(feet[nearest], cushion, 0.5 * receive);
    }

    // Arranque: paso largo, pie delantero apoyado y trasero empujando.
    if start > 0.0 {
        let front = Vec3::new(0.32 - 0.04 * gait.speed, -HIP_HALF_WIDTH, 0.0);
        let back = Vec3::new(-0.26, HIP_HALF_WIDTH, 0.05 + 0.05 * gait.speed);
        feet[0] = mix3(feet[0], back, start);
        feet[1] = mix3(feet[1], front, start);
        contact = [lerp(contact[0], 1.0, start), lerp(contact[1], 1.0, start)];
        support = [lerp(support[0], 1.0, start), lerp(support[1], 1.0, start)];
    }
    // Detención: pie delantero plantado frenando y peso atrás.
    if stop > 0.0 {
        let front = Vec3::new(0.36, -HIP_HALF_WIDTH, 0.0);
        let back = Vec3::new(-0.28, HIP_HALF_WIDTH, 0.07 + 0.05 * gait.speed);
        feet[0] = mix3(feet[0], back, stop);
        feet[1] = mix3(feet[1], front, stop);
        contact = [lerp(contact[0], 1.0, stop), lerp(contact[1], 1.0, stop)];
        support = [lerp(support[0], 1.0, stop), lerp(support[1], 1.0, stop)];
    }

    // Cadera: la altura la fija la pierna apoyada (más baja cuanto más lejos
    // está el pie), con la mitad de la corrección para no exagerar el rebote.
    let mut hip_z = HIP_HEIGHT + 0.01 * speed_fraction;
    for index in 0..2 {
        if support[index] > 0.02 {
            let dx = feet[index].x;
            let dy = feet[index].y - side_sign(index) * HIP_HALF_WIDTH;
            let distance = (dx * dx + dy * dy).sqrt();
            // Largo efectivo algo mayor que la pierna: la punta del pie suma.
            let allowed = feet[index].z + (1.02f32 * 1.02 - distance * distance).max(0.04).sqrt();
            let allowed = HIP_HEIGHT - 0.35 * (HIP_HEIGHT - allowed).max(0.0);
            hip_z = lerp(hip_z, hip_z.min(allowed), support[index]);
        }
    }
    // Fase de vuelo: el cuerpo sube un poco entre apoyos (rebote del trote).
    let flight = (1.0 - (support[0] + support[1]).min(1.0)).clamp(0.0, 1.0);
    hip_z += 0.06 * flight * speed_fraction;
    // Golpe del apoyo: la cadera cede apenas la planta toca el suelo y se
    // recupera en la primera parte del apoyo. Le da peso al paso.
    let stance = stance_fraction(gait.speed);
    for index in 0..2 {
        let u = ((gait.phase + index as f32 * (PI + gait.leg_bias)) / TAU).rem_euclid(1.0);
        if u < stance {
            let k = u / stance.max(1e-4);
            hip_z -= 0.012 * weight * (1.0 - smoothstep(0.0, 0.22, k));
        }
    }
    // Corriendo la cadera va más baja que parada: la rodilla de apoyo se flexiona
    // bajo el peso en vez de quedar trabada.
    hip_z -= 0.05 * speed_fraction;
    hip_z -= 0.05 * start + 0.10 * stop + 0.07 * receive;
    if gait.keeper {
        hip_z -= 0.10;
    }
    // Balanceo lateral hacia la pierna de apoyo y micro-balanceo al estar quieto.
    // Quieto el peso pasa de un pie al otro despacio (no un temblor): la cadera
    // se corre sobre la pierna cargada y la otra queda más relajada.
    let idle_shift =
        (1.0 - weight) * ((gait.time * 0.55).sin() * 0.022 + (gait.time * 1.7).sin() * 0.004);
    let sway = (support[1] - support[0]) * 0.03 * weight + idle_shift;
    // Adelante al acelerar/correr, atrás al frenar: el centro de masa se corre
    // sobre el pie de apoyo y el cuerpo entero (no solo el pecho) acompaña.
    let lean_forward = (0.025 + 0.130 * speed_fraction + 0.014 * gait.accel + 0.09 * start
        - 0.12 * stop
        - 0.03 * receive)
        .clamp(-0.18, 0.26);
    let pelvis = Vec3::new(lean_forward * 0.45 + 0.01, sway, hip_z);
    let tilt = (-gait.lateral * (0.05 + 0.06 * speed_fraction) - turn * gait.lateral * 0.07
        + sway * 0.6)
        .clamp(-0.17, 0.17);
    let breathing = (1.0 - weight) * (gait.time * 2.0).sin() * 0.006;
    let bob = (gait.phase * 2.0).sin() * 0.008 * speed_fraction;
    // Micro-balanceo del torso quieto: respira y se hamaca despacio.
    let idle_sway = (1.0 - weight) * (gait.time * 0.7).sin() * 0.008;
    let chest = pelvis
        + Vec3::new(
            lean_forward,
            tilt + idle_sway,
            TORSO_HEIGHT + breathing + bob,
        );
    // Contrarrotación de hombros con la zancada: el brazo adelantado abre el
    // hombro de su lado, como en la carrera real.
    let twist = -(gait.phase.sin()) * (0.25 + 0.35 * weight);
    let shoulder_roll = (gait.phase.sin()) * 0.012 * weight;
    // Mirada: la cabeza busca el balón y se estabiliza contra el rebote del
    // torso. Cerca de la pelota el giro es real; lejos apenas se insinúa.
    let to_ball = rb_core::math::Vec2::new(gait.ball.x, gait.ball.y);
    let ball_distance_look = to_ball.length();
    let interest = (1.0 - smoothstep(1.0, 16.0, ball_distance_look)).clamp(0.0, 1.0);
    let look_dir = to_ball.normalized_or(rb_core::math::Vec2::new(1.0, 0.0));
    let look = interest * (0.55 + 0.45 * (1.0 - weight));
    let look_down = look * (1.0 - smoothstep(1.0, 5.0, ball_distance_look));
    // Quieto la cabeza también recorre la cancha en vez de quedar fija.
    let idle_scan = (1.0 - weight) * (gait.time * 0.33).sin();
    let gaze = Vec3::new(
        -0.010 * look_down + 0.006 * idle_scan,
        look_dir.y.clamp(-1.0, 1.0) * 0.075 * look + 0.030 * idle_scan,
        -0.015 * look_down,
    );
    let neck =
        chest + Vec3::new(lean_forward * 0.35 + 0.01, tilt * 0.4, SHOULDER_RISE * 0.8) + gaze * 0.4;
    let head = chest
        + Vec3::new(
            lean_forward * 0.45 + 0.02 + twist * 0.01,
            tilt * 0.3,
            // La cabeza se estabiliza: el rebote del torso casi no la mueve.
            HEAD_HEIGHT + bob * 0.15,
        )
        + gaze;

    let mut rig = PlayerRig {
        pelvis,
        chest,
        neck,
        head,
        shoulders: [
            chest
                + Vec3::new(
                    twist * 0.06,
                    -SHOULDER_HALF_WIDTH,
                    SHOULDER_RISE + shoulder_roll,
                ),
            chest
                + Vec3::new(
                    -twist * 0.06,
                    SHOULDER_HALF_WIDTH,
                    SHOULDER_RISE - shoulder_roll,
                ),
        ],
        elbows: [Vec3::new(0.0, 0.0, 0.0); 2],
        hands: [Vec3::new(0.0, 0.0, 0.0); 2],
        hips: [
            // La cadera de la pierna adelantada va adelante: la pelvis gira al
            // revés que los hombros y el cuerpo deja de ser un bloque rígido.
            pelvis + Vec3::new(legs[0].stride * 0.035 * weight, -HIP_HALF_WIDTH, -0.05),
            pelvis + Vec3::new(legs[1].stride * 0.035 * weight, HIP_HALF_WIDTH, -0.05),
        ],
        knees: [Vec3::new(0.0, 0.0, 0.0); 2],
        feet,
        contact,
        lift: 0.0,
    };

    // Brazos en contrafase con la pierna del mismo lado: el codo se flexiona al
    // correr y la mano va del pecho (brazo adelante) a detrás de la cadera. En
    // reposo el brazo cuelga con el codo apenas flexionado y la mano cerca del
    // muslo, no como una vara rígida.
    for (index, leg) in legs.iter().enumerate() {
        let side = side_sign(index);
        let stride = leg.stride * (0.30 + 0.70 * weight);
        let swing = (-stride).clamp(-1.2, 1.2);
        let run = speed_fraction;
        let rest = 1.0 - weight;
        // Quieto el brazo no es una vara: cuelga y se hamaca con el peso.
        let idle = rest * (gait.time * 1.1 + index as f32 * 2.1).sin();
        // Al girar o frenar los brazos se abren para equilibrar; el lado hacia
        // el que va el cuerpo abre un poco más.
        let balance = gait.lateral.abs().min(1.0) * (0.35 + 0.65 * weight);
        let turn_side = if gait.lateral.is_finite() {
            gait.lateral.signum()
        } else {
            0.0
        };
        let open = balance * (0.55 + 0.45 * side * turn_side);
        let elbow = rig.shoulders[index]
            + Vec3::new(
                -0.012 + swing * 0.09 * run + side * 0.006 * rest + 0.004 * idle,
                side * (0.016 + 0.020 * open),
                -0.285 + 0.015 * run + 0.004 * idle + 0.020 * open,
            );
        // La flexión del codo crece con la velocidad: quieto el antebrazo cae
        // casi vertical; corriendo va de adelante (mano al pecho) a atrás.
        let bend = 0.18 + 0.72 * run;
        let hand = elbow
            + Vec3::new(
                0.035 + bend * (0.10 + 0.10 * swing) + swing * 0.08 * run + side * 0.010 * rest,
                side * (0.008 + 0.050 * open),
                -0.265 + bend * (0.13 + 0.06 * swing) + 0.040 * open,
            )
            + Vec3::new(0.002 * idle, 0.0, 0.006 * idle);
        rig.hands[index] = hand;
        rig.elbows[index] = elbow;
    }

    // Arquero: agachado, guantes abiertos y pies más anchos.
    if gait.keeper {
        for index in 0..2 {
            let side = side_sign(index);
            rig.feet[index].y = side * (HIP_HALF_WIDTH + 0.06);
            // Manos adelante y a la altura de la cintura, codos abajo y afuera:
            // la postura de espera del arquero, no una T con los brazos caídos.
            rig.hands[index] = rig.chest + Vec3::new(0.26, side * 0.34, -0.04);
            rig.elbows[index] = rig.shoulders[index] + Vec3::new(0.06, side * 0.16, -0.16);
        }
        rig.chest = rig.chest + Vec3::new(0.04, 0.0, -0.02);
        rig.neck = rig.neck + Vec3::new(0.04, 0.0, -0.02);
        rig.head = rig.head + Vec3::new(0.05, 0.0, -0.03);
    }

    for index in 0..2 {
        rig.knees[index] = leg_chain(rig.hips[index], rig.feet[index]);
        rig.feet[index].z = rig.feet[index].z.max(0.0);
    }
    rig
}

// ---------------------------------------------------------------------------
// Acciones
// ---------------------------------------------------------------------------

/// Avance 0..1 de un gesto en curso.
///
/// La simulación entrega `action` como tiempo restante normalizado: 1 al
/// empezar la acción y 0 al terminar. El rig, en cambio, piensa en fases (0 =
/// arranque, 1 = final), que es lo que permite armar anticipación, golpe y
/// follow-through en vez de un solo gesto que se desarma.
fn action_phase(gait: &GaitInput) -> f32 {
    1.0 - clamp01(gait.action)
}

fn action_rig(base: PlayerRig, pose: SimPose, gait: &GaitInput) -> PlayerRig {
    let mut rig = base;
    let phase = action_phase(gait);
    let side = gait.dive_side.clamp(-1.0, 1.0);
    // Dirección preferida de flexión de cada rodilla: el remate y la carrera
    // doblan hacia adelante; una pierna recogida en el piso dobla hacia afuera.
    let mut knee_bend = [DEFAULT_KNEE_BEND; 2];
    match pose {
        SimPose::Kick => {
            // Remate en tres tiempos: anticipación (la pierna va atrás y el
            // torso carga), golpe (la pierna pasa adelante y se extiende) y
            // follow-through (cruza el cuerpo mientras se recupera).
            let wind = smoothstep(0.0, 0.10, phase) * (1.0 - smoothstep(0.12, 0.30, phase));
            // El golpe tarda unos cuadros más que un salto seco: la pierna
            // recorre el arco sin teletransportarse entre fotogramas.
            let strike = smoothstep(0.08, 0.38, phase) * (1.0 - smoothstep(0.55, 0.85, phase));
            let follow = smoothstep(0.45, 0.65, phase) * (1.0 - smoothstep(0.68, 1.0, phase));
            // El pie de apoyo se planta si estaba en el aire.
            if base.contact[0] < 0.5 {
                rig.feet[0] = Vec3::new(-0.08, -HIP_HALF_WIDTH, 0.0);
                rig.contact[0] = 1.0;
            }
            rig.feet[1] = Vec3::new(
                -0.22 * wind + 0.98 * strike - 0.30 * follow,
                HIP_HALF_WIDTH + 0.06 * wind - 0.28 * follow,
                0.04 + 0.30 * strike - 0.10 * follow,
            );
            rig.contact[1] = 0.0;
            // La cadera gira sobre el pie de apoyo y el torso acompaña el golpe:
            // atrás en la anticipación, adelante en el impacto.
            rig.pelvis = rig.pelvis
                + Vec3::new(
                    -0.05 * wind - 0.04 * strike + 0.03 * follow,
                    0.05 * strike,
                    -0.02 * strike,
                );
            rig.chest = rig.chest
                + Vec3::new(
                    0.10 * wind - 0.14 * strike + 0.06 * follow,
                    0.06 * strike - 0.04 * follow,
                    -0.02 * strike,
                );
            rig.neck = rig.neck + Vec3::new(-0.05 * strike + 0.03 * follow, 0.04 * strike, 0.0);
            rig.head = rig.head + Vec3::new(-0.06 * strike + 0.03, 0.02 * strike, 0.0);
            // Los hombros acompañan al pecho movido: si no, los brazos quedan
            // anclados a la posición vieja y el torso se estira.
            rig.shoulders = [
                rig.chest + Vec3::new(0.0, -SHOULDER_HALF_WIDTH, SHOULDER_RISE),
                rig.chest + Vec3::new(0.0, SHOULDER_HALF_WIDTH, SHOULDER_RISE),
            ];
            // Brazos de equilibrio: el opuesto al remate va adelante y arriba y
            // el del remate abre atrás.
            rig.hands[0] =
                rig.chest + Vec3::new(0.16 * wind + 0.22 * strike, -0.26, 0.02 + 0.10 * strike);
            rig.hands[1] = rig.chest
                + Vec3::new(
                    -0.14 * wind - 0.24 * strike + 0.10 * follow,
                    0.24,
                    -0.08 * strike,
                );
            for index in 0..2 {
                rig.elbows[index] = rig.shoulders[index]
                    + (rig.hands[index] - rig.shoulders[index]) * 0.5
                    + Vec3::new(-0.03, 0.0, -0.02);
            }
        }
        SimPose::Header => {
            // Salto con arco: despega, llega al pico y cae. Las rodillas se
            // recogen en el aire (una más que la otra) y los brazos se abren
            // para el impulso y el equilibrio.
            let hop = (PI * phase).sin();
            let tuck = smoothstep(0.05, 0.30, phase) * (1.0 - smoothstep(0.55, 0.95, phase));
            let jump = 0.34 * hop;
            rig.pelvis = rig.pelvis + Vec3::new(0.03 * tuck, 0.0, jump);
            rig.chest = rig.chest + Vec3::new(0.08 * tuck, 0.0, jump);
            rig.neck = rig.neck + Vec3::new(0.06 * tuck, 0.0, jump);
            rig.head = rig.head + Vec3::new(0.12 * tuck, 0.0, jump);
            rig.shoulders = [
                rig.chest + Vec3::new(0.0, -SHOULDER_HALF_WIDTH, SHOULDER_RISE),
                rig.chest + Vec3::new(0.0, SHOULDER_HALF_WIDTH, SHOULDER_RISE),
            ];
            for index in 0..2 {
                let side = side_sign(index);
                // Piernas asimétricas: la de impulso sube con la rodilla
                // adelante y la otra queda atrás, más extendida.
                let drive = if index == 0 { 1.0 } else { 0.55 };
                rig.hips[index] = rig.hips[index] + Vec3::new(0.0, 0.0, jump);
                rig.feet[index] = Vec3::new(
                    0.04 + 0.16 * tuck * drive + 0.05 * side,
                    side * HIP_HALF_WIDTH * (1.0 - 0.25 * tuck),
                    0.55 * jump + 0.38 * tuck * drive,
                );
                rig.contact[index] = if hop > 0.05 { 0.0 } else { base.contact[index] };
                // Brazos abiertos al costado: el codo se flexiona al saltar.
                rig.hands[index] = rig.shoulders[index]
                    + Vec3::new(
                        0.03 + 0.05 * tuck,
                        side * (0.24 + 0.08 * tuck),
                        0.10 + 0.18 * tuck,
                    );
                rig.elbows[index] = rig.shoulders[index]
                    + Vec3::new(0.01, side * (0.16 + 0.06 * tuck), 0.0 + 0.08 * tuck);
            }
            rig.lift = jump;
        }
        SimPose::Slide => {
            // Barrida de fútbol en tres tiempos, con el cuerpo bajo y de
            // costado:
            //  - entrada: se desploma desde la carrera mientras la pierna de
            //    barrida sale adelante;
            //  - sostén: cadera en el césped, pierna extendida apoyada, la otra
            //    recogida debajo, torso reclinado atrás y brazo amortiguando;
            //  - recuperación: recoge la pierna, apoya el pie y se levanta.
            let drop = smoothstep(0.0, 0.22, phase);
            let recover = smoothstep(0.58, 0.96, phase);
            let lateral = side;
            // La pierna del lado de la barrida sale extendida; la otra queda
            // recogida debajo y su brazo amortigua en el césped.
            let lead = if lateral >= 0.0 { 0 } else { 1 };
            let folded = 1 - lead;
            let brace = folded;
            let free = lead;
            // Pose de sostén: cadera casi en el piso, torso reclinado atrás
            // (~40° de la vertical) y cabeza levantada mirando la jugada.
            let pelvis = Vec3::new(-0.04, lateral * 0.10, 0.21);
            let chest = pelvis + Vec3::new(-0.26, lateral * 0.06, 0.16);
            let shoulders = [
                chest + Vec3::new(-0.08, -SHOULDER_HALF_WIDTH, 0.12),
                chest + Vec3::new(-0.07, SHOULDER_HALF_WIDTH, 0.13),
            ];
            let mut ground = PlayerRig {
                pelvis,
                chest,
                neck: chest + Vec3::new(-0.02, lateral * 0.03, 0.10),
                head: chest + Vec3::new(0.10, lateral * 0.03, 0.26),
                shoulders,
                elbows: [Vec3::new(0.0, 0.0, 0.0); 2],
                hands: [Vec3::new(0.0, 0.0, 0.0); 2],
                hips: [
                    pelvis + Vec3::new(0.02, -HIP_HALF_WIDTH, -0.04),
                    pelvis + Vec3::new(-0.02, HIP_HALF_WIDTH, -0.04),
                ],
                knees: [Vec3::new(0.0, 0.0, 0.0); 2],
                feet: [Vec3::new(0.0, 0.0, 0.0); 2],
                contact: [1.0, 1.0],
                lift: 0.0,
            };
            // Pierna extendida: pie adelante, casi estirada y rozando el pasto.
            ground.feet[lead] = Vec3::new(0.94, lateral * 0.10, 0.02);
            // Pierna recogida: el pie queda detrás de la cadera y la rodilla se
            // abre hacia afuera.
            ground.feet[folded] = Vec3::new(-0.34, side_sign(folded) * 0.11 + lateral * 0.02, 0.03);
            // Brazo de apoyo: la mano va al césped detrás de la cadera; el otro
            // brazo acompaña adelante para no cruzarse con la pierna extendida.
            ground.hands[brace] = Vec3::new(-0.48, side_sign(brace) * 0.27 + lateral * 0.04, 0.02);
            ground.hands[free] = Vec3::new(0.10, side_sign(free) * 0.28 + lateral * 0.06, 0.33);
            for index in 0..2 {
                let sign = side_sign(index);
                let bend = if index == brace { 0.07 } else { -0.02 };
                ground.elbows[index] = ground.shoulders[index]
                    + (ground.hands[index] - ground.shoulders[index]) * 0.5
                    + Vec3::new(0.05, sign * 0.06, bend);
            }
            // Entrada: de la carrera a la pose en el piso; recuperación: de
            // vuelta a la carrera (se recoge la pierna y se apoya el pie).
            rig = lerp_rig(base, ground, drop);
            rig = lerp_rig(rig, base, recover);
            // La rodilla de la pierna recogida se abre hacia afuera y arriba
            // mientras dura la barrida, en vez de clavarse contra el piso.
            let fold = drop * (1.0 - recover);
            knee_bend[lead] = Vec3::new(1.0, lateral * 0.2, 0.35);
            knee_bend[folded] =
                Vec3::new(1.0, 0.0, 0.45) + Vec3::new(-0.4, side_sign(folded) * 0.85, 0.35) * fold;
        }
        SimPose::Dive => {
            // Estirada del arquero en tres tiempos: empuje, vuelo extendido
            // hacia el palo y caída. El cuerpo se acuesta de costado: la
            // cabeza, el pecho y las manos van hacia el balón y las piernas
            // quedan atrás.
            let launch = smoothstep(0.0, 0.16, phase);
            let reach = smoothstep(0.08, 0.32, phase) * (1.0 - 0.55 * smoothstep(0.72, 1.0, phase));
            let land = smoothstep(0.72, 1.0, phase);
            let lateral = side;
            // Cadera: sube al empujar, vuela estirada y baja al aterrizar.
            let air = launch * 0.16 * (1.0 - 0.75 * land);
            rig.pelvis = Vec3::new(-0.02, lateral * 0.20 * reach, 0.60 + air);
            rig.chest =
                rig.pelvis + Vec3::new(-0.05, lateral * 0.30 * reach, 0.15 + 0.06 * (1.0 - reach));
            rig.neck = rig.chest + Vec3::new(-0.03, lateral * 0.13 * reach, 0.06);
            rig.head = rig.chest + Vec3::new(-0.01, lateral * 0.26 * reach, 0.13);
            rig.shoulders = [
                rig.chest + Vec3::new(0.0, -SHOULDER_HALF_WIDTH, 0.13),
                rig.chest + Vec3::new(0.0, SHOULDER_HALF_WIDTH, 0.13),
            ];
            rig.hips = [
                rig.pelvis + Vec3::new(0.0, -HIP_HALF_WIDTH, -0.03),
                rig.pelvis + Vec3::new(0.0, HIP_HALF_WIDTH, -0.03),
            ];
            // Brazo del lado del palo: la mano de arriba busca el balón; la de
            // abajo acompaña más corta y más baja.
            let high = if lateral >= 0.0 { 1 } else { 0 };
            for index in 0..2 {
                let sign = side_sign(index);
                // Piernas atrás y separadas: una se extiende y la otra se
                // flexiona, como en una estirada real.
                let bend = if index == high { 0.10 } else { 0.26 };
                rig.feet[index] = Vec3::new(
                    -0.08 + sign * 0.08,
                    -lateral * (0.24 + bend * reach) + sign * 0.05,
                    0.22 + (0.30 - bend) * reach + 0.10 * air,
                );
                rig.hands[index] = rig.chest
                    + if index == high {
                        Vec3::new(0.06, lateral * (0.34 + 0.26 * reach), 0.14 + 0.10 * reach)
                    } else {
                        Vec3::new(0.12, lateral * (0.20 + 0.18 * reach), -0.04 - 0.06 * reach)
                    };
                rig.elbows[index] = rig.shoulders[index]
                    + (rig.hands[index] - rig.shoulders[index]) * 0.5
                    + Vec3::new(0.04, lateral * 0.03, 0.05);
            }
            rig.contact = [0.0, 0.0];
            rig.lift = (0.30 * reach + air).max(0.0);
        }
        _ => {}
    }
    // En las acciones los pies y las manos se ubican a mano: se acotan al
    // alcance real de la pierna y del brazo para que ningún miembro se estire
    // como goma (el muslo y la canilla conservan su largo).
    if matches!(
        pose,
        SimPose::Kick | SimPose::Header | SimPose::Slide | SimPose::Dive
    ) {
        for index in 0..2 {
            // Primero el piso: el pie nunca queda bajo el césped en las
            // acciones (la estirada y la barrida lo rozan).
            rig.feet[index].z = rig.feet[index].z.max(0.0);
            let delta = rig.feet[index] - rig.hips[index];
            let distance = delta.length();
            if distance > LEG_LENGTH * 0.98 {
                rig.feet[index] = rig.hips[index] + delta * (LEG_LENGTH * 0.98 / distance);
            }
            let delta = rig.hands[index] - rig.shoulders[index];
            let distance = delta.length();
            if distance > 0.55 {
                rig.hands[index] = rig.shoulders[index] + delta * (0.55 / distance);
            }
        }
    }
    for (index, bend) in knee_bend.iter().enumerate() {
        rig.knees[index] = leg_chain_pref(rig.hips[index], rig.feet[index], *bend);
        rig.feet[index].z = rig.feet[index].z.max(0.0);
    }
    rig
}

/// Rig completo para una pose de simulación y un estado de marcha: marcha base
/// más la acción en curso, mezcladas por `action_weight`.
pub fn rig_for(pose: SimPose, gait: &GaitInput) -> PlayerRig {
    let base = locomotion_rig(pose, gait);
    let weight = clamp01(gait.action_weight);
    if weight <= 0.001 {
        return base;
    }
    let action = action_rig(base, pose, gait);
    let mut rig = lerp_rig(base, action, weight);
    rig.lift = action.lift * weight;
    rig
}

/// Rig armado desde los datos guardados de un jugador (repeticiones y
/// escenas de presentación).
///
/// A diferencia del animador en vivo no guarda estado: la fase del ciclo la
/// elige la escena a partir del cuadro reproducido y del dorsal, así el mismo
/// cuadro de una repetición siempre da exactamente la misma pose.
pub fn rig_from_context(
    pose: SimPose,
    context: &PoseContext,
    phase: f32,
    action_weight: f32,
) -> PlayerRig {
    let gait = GaitInput {
        speed: if context.speed.is_finite() {
            context.speed.max(0.0)
        } else {
            0.0
        },
        max_speed: context.max_speed.max(0.1),
        lateral: context.lateral,
        move_dir: context.move_dir,
        dive_side: context.dive_side,
        action: context.action,
        action_weight: clamp01(action_weight),
        keeper: context.keeper,
        ball: context.ball,
        close_control: context.close_control,
        dribble_phase: context.dribble_phase,
        phase: if phase.is_finite() { phase } else { 0.0 },
        time: if phase.is_finite() { phase * 0.4 } else { 0.0 },
        ..GaitInput::default()
    };
    layered_rig(pose, &gait, context.feint.as_ref())
}

/// Parámetros de un festejo en un instante: los calcula la presentación a
/// partir del estilo y del tiempo, y el rig los traduce a articulaciones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CelebrationGait {
    /// Brazos levantados 0..1.
    pub arm_raise: f32,
    /// Brazos abiertos a los costados 0..1 (festejo con los brazos extendidos).
    pub arms_wide: f32,
    /// Brazos hacia adelante 0..1 (abrazo con los compañeros).
    pub arms_forward: f32,
    /// Salto 0..1 (los pies despegan).
    pub hop: f32,
    /// Inclinación lateral -1..1: al correr en círculo el torso entra al giro.
    pub lean: f32,
    /// Zancada de carrera 0..1.
    pub stride: f32,
    /// Agachado 0..1 (deslizamiento de rodillas): baja el cuerpo y adelanta
    /// los pies.
    pub crouch: f32,
    /// Fase del ciclo de marcha en radianes.
    pub phase: f32,
    /// Reloj del festejo en segundos (ondulación de brazos y torso).
    pub time: f32,
}

impl Default for CelebrationGait {
    fn default() -> Self {
        Self {
            arm_raise: 0.0,
            arms_wide: 0.0,
            arms_forward: 0.0,
            hop: 0.0,
            lean: 0.0,
            stride: 0.0,
            crouch: 0.0,
            phase: 0.0,
            time: 0.0,
        }
    }
}

/// Rig de un festejo: las piernas siguen la marcha (o quedan plantadas) y los
/// brazos suben por encima de la cabeza, con salto e inclinación.
///
/// Es una pose completa y determinista como [`rig_for`]: sirve igual para el
/// festejo en vivo, una repetición o una captura de QA.
pub fn celebration_rig(motion: &CelebrationGait, keeper: bool) -> PlayerRig {
    let hop = clamp01(motion.hop) * 0.26;
    let crouch = clamp01(motion.crouch);
    let stride = clamp01(motion.stride);
    let gait = GaitInput {
        speed: 0.25 + 3.4 * stride,
        max_speed: 8.0,
        keeper,
        phase: if motion.phase.is_finite() {
            motion.phase.rem_euclid(TAU)
        } else {
            0.0
        },
        time: if motion.time.is_finite() {
            motion.time
        } else {
            0.0
        },
        ..GaitInput::default()
    };
    let mut rig = locomotion_rig(SimPose::Run, &gait);
    // El salto sube el cuerpo; los pies despegan la mitad para que las
    // rodillas se doblen en vez de estirarse como una tabla.
    let lift = Vec3::new(0.0, 0.0, hop);
    // Agacharse baja el tren superior; los pies se adelantan como en una
    // rodillada, y las rodillas se recalculan al final.
    let drop = Vec3::new(0.0, 0.0, -crouch * 0.40);
    let body = lift + drop;
    rig.pelvis = rig.pelvis + body;
    rig.chest = rig.chest + body;
    rig.neck = rig.neck + body;
    rig.head = rig.head + body;
    for index in 0..2 {
        rig.hips[index] = rig.hips[index] + body;
        rig.shoulders[index] = rig.shoulders[index] + body;
        rig.feet[index] = rig.feet[index] + Vec3::new(0.0, 0.0, hop * 0.55);
        rig.feet[index] = rig.feet[index] + Vec3::new(crouch * 0.70, 0.0, 0.0);
    }
    // Inclinación: el torso se corre hacia el lado y la cabeza acompaña.
    let lean = if motion.lean.is_finite() {
        motion.lean.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    rig.chest = rig.chest + Vec3::new(0.0, lean * 0.06, 0.0);
    rig.neck = rig.neck + Vec3::new(0.0, lean * 0.09, 0.0);
    rig.head = rig.head + Vec3::new(0.0, lean * 0.13, 0.0);
    for index in 0..2 {
        rig.shoulders[index] = rig.shoulders[index] + Vec3::new(0.0, lean * 0.06, 0.0);
    }
    // Brazos: de colgados a arriba según `arm_raise`, con el codo afuera, la
    // mano sobre la cabeza y una ondulación lenta por lado para que el festejo
    // respire en vez de quedar congelado.
    let raise = clamp01(motion.arm_raise);
    let wide = clamp01(motion.arms_wide);
    let forward = clamp01(motion.arms_forward);
    let clock = if motion.time.is_finite() {
        motion.time
    } else {
        0.0
    };
    for index in 0..2 {
        let side = side_sign(index);
        let wave = (clock * 5.0 + index as f32 * 1.9).sin();
        let shoulder = rig.shoulders[index];
        let rest_elbow = shoulder + Vec3::new(-0.01, side * 0.02, -0.26);
        let rest_hand = rest_elbow + Vec3::new(0.03, side * 0.01, -0.24);
        let up_elbow = shoulder + Vec3::new(0.02, side * 0.13, 0.10);
        let up_hand = shoulder + Vec3::new(0.06, side * 0.24, 0.50);
        // Brazos abiertos: el codo y la mano se van al costado, a la altura del
        // hombro. Abrazo: los brazos van hacia adelante.
        let wide_elbow = shoulder + Vec3::new(0.02, side * 0.34, 0.10);
        let wide_hand = shoulder + Vec3::new(0.04, side * 0.54, 0.26);
        let forward_elbow = shoulder + Vec3::new(0.22, side * 0.12, 0.02);
        let forward_hand = shoulder + Vec3::new(0.42, side * 0.08, 0.04);
        let elbow = mix3(rest_elbow, up_elbow, raise);
        let hand = mix3(rest_hand, up_hand, raise);
        let elbow = mix3(elbow, wide_elbow, wide);
        let hand = mix3(hand, wide_hand, wide);
        rig.elbows[index] = mix3(elbow, forward_elbow, forward);
        rig.hands[index] = mix3(hand, forward_hand, forward)
            + Vec3::new(
                0.02 * wave * raise,
                0.03 * wave * raise,
                0.03 * wave * raise,
            );
    }
    for index in 0..2 {
        rig.knees[index] = leg_chain(rig.hips[index], rig.feet[index]);
        rig.feet[index].z = rig.feet[index].z.max(0.0);
    }
    rig.lift = hop;
    rig
}

// ---------------------------------------------------------------------------
// Animador con estado por jugador
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct RigState {
    phase: f32,
    time: f32,
    speed: f32,
    accel: f32,
    lateral: f32,
    action_weight: f32,
    last_action: SimPose,
    rig: PlayerRig,
    initialized: bool,
}

/// Animador del rig: suaviza las entradas (velocidad, aceleración, giro y peso
/// de la acción) para que la marcha no salte entre fotogramas, e integra la
/// fase del ciclo con la distancia recorrida.
#[derive(Debug, Default)]
pub struct RigAnimator {
    states: HashMap<u32, RigState>,
}

impl RigAnimator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Avanza `dt` segundos y devuelve el rig del jugador `key`.
    pub fn sample(&mut self, key: u32, pose: SimPose, context: PoseContext, dt: f32) -> PlayerRig {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, MAX_DT)
        } else {
            0.0
        };
        let state = self.states.entry(key).or_insert_with(|| RigState {
            // Desfase determinista por jugador: no todos mueven la misma pierna.
            phase: (key % 89) as f32 / 89.0 * TAU,
            time: (key % 31) as f32 * 0.21,
            speed: 0.0,
            accel: 0.0,
            lateral: 0.0,
            action_weight: 0.0,
            last_action: SimPose::Idle,
            rig: PlayerRig::standing(),
            initialized: false,
        });
        state.time += dt;
        let speed_target = context.speed.max(0.0);
        if state.initialized && dt > 0.0 {
            let previous = state.speed;
            state.speed += (speed_target - state.speed) * smoothing(SPEED_RATE, dt);
            let raw_accel = (state.speed - previous) / dt;
            state.accel += (raw_accel.clamp(-25.0, 25.0) - state.accel) * smoothing(ACCEL_RATE, dt);
            state.lateral +=
                (context.lateral.clamp(-1.0, 1.0) - state.lateral) * smoothing(LATERAL_RATE, dt);
        } else if !state.initialized {
            state.speed = speed_target;
            state.lateral = context.lateral.clamp(-1.0, 1.0);
            state.accel = 0.0;
        }
        // La fase avanza con la distancia real recorrida: el pie apoyado queda
        // quieto en el mundo aunque el jugador acelere o frene.
        state.phase = (state.phase + TAU * gait_cadence(speed_target) * dt) % TAU;

        let action_pose = matches!(
            pose,
            SimPose::Kick | SimPose::Header | SimPose::Slide | SimPose::Dive
        );
        if action_pose {
            state.last_action = pose;
        }
        let action_target = if action_pose { 1.0 } else { 0.0 };
        let rate = if action_target > state.action_weight {
            ACTION_ATTACK
        } else {
            ACTION_RELEASE
        };
        state.action_weight += (action_target - state.action_weight) * smoothing(rate, dt);
        // Al terminar la acción se sigue dibujando la última unos cuadros más.
        let rig_pose = if state.action_weight > 0.02 && !action_pose {
            state.last_action
        } else {
            pose
        };
        let gait = GaitInput {
            // La geometría de la marcha usa la velocidad real (es la que mueve
            // al jugador en la cancha); la suavizada solo alimenta la postura.
            speed: speed_target,
            max_speed: context.max_speed.max(0.1),
            accel: state.accel,
            lateral: state.lateral,
            move_dir: context.move_dir,
            dive_side: context.dive_side.clamp(-1.0, 1.0),
            action: clamp01(context.action),
            action_weight: clamp01(state.action_weight),
            keeper: context.keeper,
            ball: context.ball,
            close_control: context.close_control,
            dribble_phase: context.dribble_phase,
            phase: state.phase,
            // Cada jugador tiene su propia asimetría de paso, siempre la misma.
            leg_bias: ((key % 13) as f32 / 13.0 - 0.5) * 0.12,
            time: state.time,
        };
        let target = layered_rig(rig_pose, &gait, context.feint.as_ref());
        if state.initialized {
            // Solo se suaviza el tren superior: los pies siguen el apoyo exacto
            // para no volver a patinar en las transiciones.
            let smooth = smoothing(UPPER_RATE, dt);
            state.rig = PlayerRig {
                // Piernas y apoyo exactos: el pie plantado no puede arrastrarse.
                pelvis: target.pelvis,
                hips: target.hips,
                knees: target.knees,
                feet: target.feet,
                contact: target.contact,
                chest: mix3(state.rig.chest, target.chest, smooth),
                neck: mix3(state.rig.neck, target.neck, smooth),
                head: mix3(state.rig.head, target.head, smooth),
                shoulders: [
                    mix3(state.rig.shoulders[0], target.shoulders[0], smooth),
                    mix3(state.rig.shoulders[1], target.shoulders[1], smooth),
                ],
                elbows: [
                    mix3(state.rig.elbows[0], target.elbows[0], smooth),
                    mix3(state.rig.elbows[1], target.elbows[1], smooth),
                ],
                hands: [
                    mix3(state.rig.hands[0], target.hands[0], smooth),
                    mix3(state.rig.hands[1], target.hands[1], smooth),
                ],
                lift: target.lift,
            };
        } else {
            state.rig = target;
            state.initialized = true;
        }
        state.rig
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walking(speed: f32) -> GaitInput {
        GaitInput {
            speed,
            ..GaitInput::default()
        }
    }

    fn action(pose: SimPose, intensity: f32) -> PlayerRig {
        rig_for(
            pose,
            &GaitInput {
                speed: 5.0,
                action: intensity,
                action_weight: 1.0,
                dive_side: 0.8,
                phase: 1.1,
                ..GaitInput::default()
            },
        )
    }

    /// Rig de una acción en su fase `phase` (0 = arranque, 1 = final).
    fn action_at(pose: SimPose, phase: f32) -> PlayerRig {
        action(pose, 1.0 - phase)
    }

    #[test]
    fn stance_shortens_and_excursion_grows_with_speed() {
        assert!(stance_fraction(0.5) > stance_fraction(5.0));
        assert!(stance_fraction(5.0) > stance_fraction(8.0));
        assert!(foot_excursion(0.5) < foot_excursion(3.0));
        assert!(foot_excursion(3.0) <= foot_excursion(8.0));
        // La cadencia crece con la velocidad y se queda en rangos humanos.
        let mut previous = 0.0;
        for speed in [0.5f32, 1.5, 3.0, 5.0, 8.0] {
            let cadence = gait_cadence(speed);
            assert!(cadence > previous, "{speed} {cadence} {previous}");
            previous = cadence;
            let steps_per_second = cadence * 2.0;
            assert!(
                (0.5..=4.8).contains(&steps_per_second),
                "{speed} m/s: {steps_per_second} pasos/s"
            );
        }
    }

    #[test]
    fn step_length_grows_with_speed() {
        assert!(step_length(1.0) < step_length(4.0));
        assert!(step_length(4.0) < step_length(8.0));
        // Coherencia: velocidad = paso * 2 * cadencia.
        for speed in [1.0f32, 3.0, 6.0] {
            let round_trip = step_length(speed) * 2.0 * gait_cadence(speed);
            assert!((round_trip - speed).abs() < 0.01, "{speed} {round_trip}");
        }
    }

    #[test]
    fn stance_foot_stays_planted_in_the_world() {
        // El cuerpo avanza con la velocidad real y la fase avanza con la
        // cadencia: el pie apoyado no se mueve ni un centímetro.
        let speed = 4.5f32;
        let dt = 1.0 / 60.0;
        let mut gait = walking(speed);
        let mut body_x = 0.0f32;
        let mut anchors = [f32::NAN; 2];
        let mut worst = 0.0f32;
        for _ in 0..240 {
            let legs = leg_targets(&gait);
            for (index, leg) in legs.iter().enumerate() {
                let world_x = body_x + leg.foot.x;
                if leg.contact > 0.5 {
                    if anchors[index].is_nan() {
                        anchors[index] = world_x;
                    } else {
                        worst = worst.max((world_x - anchors[index]).abs());
                    }
                } else {
                    anchors[index] = f32::NAN;
                }
            }
            body_x += speed * dt;
            gait.phase = (gait.phase + TAU * gait_cadence(speed) * dt) % TAU;
        }
        assert!(worst < 0.01, "el pie patinó {worst} m durante el apoyo");
    }

    #[test]
    fn legs_alternate_contact_without_skating_at_low_speed() {
        // A velocidad de caminata siempre hay al menos un pie apoyado y, a lo
        // largo de un ciclo, cada pierna pasa por apoyo y por vuelo.
        let gait = walking(1.2);
        let mut stance = [false; 2];
        let mut swing = [false; 2];
        let mut swing_peak = [0.0f32; 2];
        for step in 0..200 {
            let mut frame = gait;
            frame.phase = step as f32 / 200.0 * TAU;
            let legs = leg_targets(&frame);
            assert!(
                legs[0].contact + legs[1].contact >= 1.0,
                "caminando ningún pie apoyado en la fase {}",
                frame.phase
            );
            for index in 0..2 {
                if legs[index].contact > 0.5 {
                    stance[index] = true;
                    assert_eq!(legs[index].foot.z, 0.0, "pie apoyado flotando");
                } else {
                    swing[index] = true;
                    assert!(legs[index].foot.z >= 0.0, "pie bajo el suelo");
                    swing_peak[index] = swing_peak[index].max(legs[index].foot.z);
                }
            }
        }
        assert_eq!(stance, [true, true]);
        assert_eq!(swing, [true, true]);
        assert!(
            swing_peak[0] > 0.03 && swing_peak[1] > 0.03,
            "el pie en vuelo no se levanta: {swing_peak:?}"
        );
    }

    #[test]
    fn steps_follow_the_movement_direction_when_turning() {
        // Corriendo de costado: el paso apoya en el eje del movimiento (y), no
        // en el eje de la mirada (x).
        let gait = GaitInput {
            speed: 3.0,
            move_dir: rb_core::math::Vec2::new(0.0, 1.0),
            phase: 0.0,
            ..GaitInput::default()
        };
        let legs = leg_targets(&gait);
        assert!(
            legs[0].foot.y > HIP_HALF_WIDTH + 0.1,
            "el paso no siguió el movimiento: {:?}",
            legs[0].foot
        );
        assert!(legs[0].foot.x.abs() < 0.05);
    }

    #[test]
    fn running_has_a_flight_phase() {
        // Corriendo el apoyo es menor a la mitad del ciclo: hay vuelo.
        let gait = walking(7.0);
        let mut flight = false;
        for step in 0..200 {
            let mut frame = gait;
            frame.phase = step as f32 / 200.0 * TAU;
            let legs = leg_targets(&frame);
            if legs[0].contact + legs[1].contact < 0.5 {
                flight = true;
            }
        }
        assert!(flight, "corriendo debería haber fase de vuelo");
    }

    #[test]
    fn hips_bob_and_never_leave_a_reasonable_range() {
        let gait = walking(5.0);
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for step in 0..400 {
            let mut frame = gait;
            frame.phase = step as f32 / 400.0 * TAU;
            let rig = rig_for(SimPose::Run, &frame);
            assert!(rig.is_sane(), "rig raro en la fase {}", frame.phase);
            min = min.min(rig.pelvis.z);
            max = max.max(rig.pelvis.z);
        }
        assert!(max - min > 0.01, "la cadera no se mueve: {min}..{max}");
        assert!(max - min < 0.16, "rebote exagerado: {min}..{max}");
        assert!(min > 0.6 && max < 1.05, "{min}..{max}");
    }

    #[test]
    fn start_and_stop_steps_are_visible() {
        let standing = rig_for(SimPose::Idle, &walking(0.0));
        let starting = rig_for(
            SimPose::Jog,
            &GaitInput {
                speed: 1.2,
                accel: 7.0,
                ..GaitInput::default()
            },
        );
        let stopping = rig_for(
            SimPose::Brake,
            &GaitInput {
                speed: 3.0,
                accel: -7.0,
                ..GaitInput::default()
            },
        );
        // Los dos pasos abren la base, con un pie adelante y otro atrás.
        for rig in [starting, stopping] {
            assert!(rig.contact[0] > 0.5 && rig.contact[1] > 0.5);
            assert!(
                rig.feet[1].x > 0.2 && rig.feet[0].x < -0.15,
                "paso poco visible: {:?} {:?}",
                rig.feet[0],
                rig.feet[1]
            );
            assert!(rig.pelvis.z < standing.pelvis.z, "sin agacharse");
        }
        // Arranque: el torso va adelante.
        assert!(
            starting.chest.x > standing.chest.x + 0.05,
            "{} vs {}",
            starting.chest.x,
            standing.chest.x
        );
        // Frenada: el torso va atrás.
        assert!(
            stopping.chest.x < standing.chest.x - 0.05,
            "{} vs {}",
            stopping.chest.x,
            standing.chest.x
        );
        // Arranque y frenada no se confunden entre sí.
        assert!(starting.chest.x > stopping.chest.x + 0.1);
    }

    #[test]
    fn keeper_is_clearly_different_from_a_field_player() {
        let field = rig_for(SimPose::Idle, &walking(0.3));
        let keeper = rig_for(
            SimPose::Idle,
            &GaitInput {
                speed: 0.3,
                keeper: true,
                ..GaitInput::default()
            },
        );
        // Agachado y con las manos más abiertas.
        assert!(keeper.pelvis.z < field.pelvis.z - 0.05);
        let hand_span = |rig: &PlayerRig| (rig.hands[0].y - rig.hands[1].y).abs();
        assert!(
            hand_span(&keeper) > hand_span(&field) + 0.2,
            "{} vs {}",
            hand_span(&keeper),
            hand_span(&field)
        );
    }

    #[test]
    fn arms_open_with_lateral_inertia() {
        let gait = |lateral: f32| GaitInput {
            speed: 6.0,
            max_speed: 8.0,
            phase: 1.1,
            lateral,
            ..GaitInput::default()
        };
        let spread = |lateral: f32| {
            let rig = rig_for(SimPose::Turn, &gait(lateral));
            (rig.hands[1].y - rig.hands[0].y).abs()
        };
        // Girando (para cualquier lado) los brazos se abren más que en recta.
        assert!(spread(0.9) > spread(0.0));
        assert!(spread(-0.9) > spread(0.0));
        // El brazo del lado hacia el que va el cuerpo sube más que el otro.
        let hand_z =
            |lateral: f32, index: usize| rig_for(SimPose::Turn, &gait(lateral)).hands[index].z;
        assert!(hand_z(0.9, 1) > hand_z(0.0, 1));
        assert!(hand_z(-0.9, 0) > hand_z(0.0, 0));
    }

    #[test]
    fn rig_blend_hits_both_ends_and_the_middle() {
        let running = rig_for(SimPose::Run, &walking(5.0));
        let kicking = action(SimPose::Kick, 1.0);
        assert_eq!(lerp_rig(running, kicking, 0.0), running);
        let end = lerp_rig(running, kicking, 1.0);
        assert!((end.chest - kicking.chest).length() < 1e-5);
        assert!((end.feet[1] - kicking.feet[1]).length() < 1e-5);
        let half = lerp_rig(running, kicking, 0.5);
        assert!((half.chest - (running.chest + kicking.chest) * 0.5).length() < 1e-5);
        assert!((half.feet[1] - (running.feet[1] + kicking.feet[1]) * 0.5).length() < 1e-5);
        // Fuera de rango se acota a los extremos.
        assert_eq!(lerp_rig(running, kicking, -2.0), running);
        assert!((lerp_rig(running, kicking, 3.0).chest - kicking.chest).length() < 1e-5);
    }

    #[test]
    fn actions_are_visibly_distinct() {
        // Cada gesto en su fase más expresiva: remate en el golpe, cabezazo en
        // el pico del salto, barrida y estirada ya desplegadas.
        let kick = action_at(SimPose::Kick, 0.25);
        let header = action_at(SimPose::Header, 0.5);
        let slide = action_at(SimPose::Slide, 0.5);
        let dive = action_at(SimPose::Dive, 0.4);
        let run = action(SimPose::Run, 0.0);
        // Remate: pierna de remate bien adelante y en alto.
        assert!(kick.feet[1].x > run.feet[1].x + 0.3);
        assert!(kick.feet[1].z > 0.2);
        // Cabezazo: salto con los dos pies en el aire.
        assert!(header.lift > 0.15);
        assert!(header.contact.iter().all(|c| *c < 0.5));
        assert!(header.feet.iter().all(|foot| foot.z > 0.1));
        // Barrida: cadera baja y pierna extendida.
        assert!(slide.pelvis.z < run.pelvis.z - 0.25);
        assert!(slide.feet[0].x > run.feet[0].x + 0.3);
        // Estirada: el cuerpo va hacia el lado del palo.
        assert!(dive.pelvis.y > 0.1);
        assert!(dive.hands[0].y > 0.3);
        assert!(dive.contact.iter().all(|c| *c < 0.5));
        // Ninguna acción se confunde con la marcha ni entre sí.
        for (a, b) in [
            (kick, header),
            (kick, slide),
            (kick, dive),
            (header, slide),
            (header, dive),
            (slide, dive),
        ] {
            assert_ne!(a, b);
        }
    }

    #[test]
    fn animator_smooths_actions_and_keeps_feet_honest() {
        let mut animator = RigAnimator::new();
        let idle = PoseContext {
            speed: 0.2,
            max_speed: 8.0,
            ..PoseContext::default()
        };
        let dt = 1.0 / 60.0;
        for _ in 0..30 {
            animator.sample(3, SimPose::Idle, idle, dt);
        }
        // El remate recorre anticipación, golpe y recuperación en 0.3 s: la
        // pierna se mueve de a poco, sin saltos, y llega a extenderse.
        let mut last = animator.sample(3, SimPose::Idle, idle, dt);
        let mut max_x = 0.0f32;
        for frame in 0..20 {
            let kick = PoseContext {
                speed: 0.2,
                max_speed: 8.0,
                // La simulación entrega el tiempo restante: 1 al empezar.
                action: 1.0 - frame as f32 / 19.0,
                ..PoseContext::default()
            };
            let current = animator.sample(3, SimPose::Kick, kick, dt);
            assert!(
                (current.feet[1].x - last.feet[1].x).abs() < 0.35,
                "salto en el frame {frame}: {} -> {}",
                last.feet[1].x,
                current.feet[1].x
            );
            max_x = max_x.max(current.feet[1].x);
            last = current;
        }
        assert!(max_x > 0.5, "el remate no llegó: {max_x}");
        // Después de la acción vuelve a la marcha.
        let run = PoseContext {
            speed: 5.0,
            max_speed: 8.0,
            ..PoseContext::default()
        };
        for _ in 0..90 {
            last = animator.sample(3, SimPose::Run, run, dt);
        }
        assert!(last.feet[1].z < 0.35);
        // En ningún cuadro el rig sale de rango.
        for frame in 0..300 {
            let pose = if frame % 60 < 30 {
                SimPose::Run
            } else {
                SimPose::Slide
            };
            let rig = animator.sample(5, pose, run, dt);
            assert!(rig.is_sane(), "frame {frame}");
        }
    }

    #[test]
    fn phase_advances_with_distance_for_the_same_time() {
        let phase_after = |speed: f32| {
            let mut animator = RigAnimator::new();
            let context = PoseContext {
                speed,
                max_speed: 8.0,
                ..PoseContext::default()
            };
            for _ in 0..20 {
                animator.sample(1, SimPose::Run, context, 1.0 / 60.0);
            }
            animator.states[&1].phase
        };
        assert!(phase_after(8.0) > phase_after(2.0));
        assert!(phase_after(2.0) > 0.0);
    }

    #[test]
    fn dribble_foot_follows_the_ball_on_touch() {
        // Con la pelota al pie y en el pico del ciclo de toques, el pie en vuelo
        // se estira hacia ella; fuera del toque vuelve a su zancada.
        let base = GaitInput {
            speed: 4.0,
            phase: 1.3,
            ..GaitInput::default()
        };
        let ball = rb_core::math::Vec2::new(0.42, 0.05);
        let no_touch = GaitInput {
            ball,
            dribble_phase: 0.0,
            ..base
        };
        let touch = GaitInput {
            ball,
            dribble_phase: std::f32::consts::FRAC_PI_2,
            ..base
        };
        let distance_to_ball = |gait: &GaitInput| {
            let rig = rig_for(SimPose::Run, gait);
            (0..2)
                .filter(|index| rig.contact[*index] < 0.5)
                .map(|index| (rig.feet[index].x - ball.x).abs())
                .fold(f32::INFINITY, f32::min)
        };
        assert!(
            distance_to_ball(&touch) < distance_to_ball(&no_touch) - 0.02,
            "sin toque {} vs toque {}",
            distance_to_ball(&no_touch),
            distance_to_ball(&touch)
        );
    }

    #[test]
    fn receiving_the_ball_lowers_the_body_and_finds_the_ball() {
        let base = GaitInput {
            speed: 2.0,
            ..GaitInput::default()
        };
        let ball = rb_core::math::Vec2::new(0.35, 0.1);
        let normal = rig_for(SimPose::Run, &GaitInput { ball, ..base });
        let receiving = rig_for(
            SimPose::Run,
            &GaitInput {
                ball,
                close_control: 1.0,
                ..base
            },
        );
        // El cuerpo se agacha para amortiguar y el pie más cercano busca la
        // pelota.
        assert!(
            receiving.pelvis.z < normal.pelvis.z - 0.02,
            "{} vs {}",
            receiving.pelvis.z,
            normal.pelvis.z
        );
        let nearest = |rig: &PlayerRig| {
            (0..2)
                .map(|index| (rig.feet[index].x - ball.x).abs())
                .fold(f32::INFINITY, f32::min)
        };
        assert!(
            nearest(&receiving) < nearest(&normal),
            "{} vs {}",
            nearest(&receiving),
            nearest(&normal)
        );
    }

    #[test]
    fn arms_swing_opposite_the_legs() {
        // En la carrera la mano de un lado va en contrafase con el pie de ese
        // mismo lado.
        for phase in [0.6f32, 2.0, 3.6, 5.1] {
            let gait = GaitInput {
                speed: 6.0,
                phase,
                ..GaitInput::default()
            };
            let rig = rig_for(SimPose::Run, &gait);
            let legs = leg_targets(&gait);
            for (index, leg) in legs.iter().enumerate() {
                let leg_forward = leg.foot.x;
                let hand_forward = rig.hands[index].x - rig.chest.x;
                assert!(
                    leg_forward * hand_forward <= 0.02,
                    "fase {phase} lado {index}: pie {leg_forward}, mano {hand_forward}"
                );
            }
        }
    }

    #[test]
    fn kick_anticipates_strikes_and_follows_through() {
        let windup = action_at(SimPose::Kick, 0.08);
        let strike = action_at(SimPose::Kick, 0.35);
        let follow = action_at(SimPose::Kick, 0.60);
        let recover = action_at(SimPose::Kick, 0.92);
        // Anticipación: la pierna va atrás antes de golpear.
        assert!(
            windup.feet[1].x < -0.05,
            "sin anticipación: {:?}",
            windup.feet[1]
        );
        // Golpe: pierna extendida adelante.
        assert!(strike.feet[1].x > 0.6, "golpe corto: {:?}", strike.feet[1]);
        // La pierna sigue extendida después del golpe (follow-through)...
        assert!(
            follow.feet[1].x > 0.35,
            "el follow-through no se sostiene: {:?}",
            follow.feet[1]
        );
        // ...y cruza el cuerpo en vez de volver por donde vino.
        assert!(follow.feet[1].y < strike.feet[1].y - 0.05);
        assert!(strike.feet[1].x > recover.feet[1].x + 0.2);
    }

    #[test]
    fn head_looks_toward_the_ball() {
        let gait = |ball: rb_core::math::Vec2| GaitInput {
            speed: 1.0,
            ball,
            ..GaitInput::default()
        };
        let ahead = rig_for(SimPose::Jog, &gait(rb_core::math::Vec2::new(6.0, 0.0)));
        let right = rig_for(SimPose::Jog, &gait(rb_core::math::Vec2::new(2.0, 3.0)));
        let left = rig_for(SimPose::Jog, &gait(rb_core::math::Vec2::new(2.0, -3.0)));
        // La cabeza gira hacia el lado del balón, no queda fija al frente.
        assert!(
            right.head.y > ahead.head.y + 0.01,
            "{:?} vs {:?}",
            right.head,
            ahead.head
        );
        assert!(
            left.head.y < ahead.head.y - 0.01,
            "{:?} vs {:?}",
            left.head,
            ahead.head
        );
        // Y el cuello acompaña menos que la cabeza (no se dobla el cuerpo).
        assert!((right.neck.y - right.chest.y).abs() < (right.head.y - right.chest.y).abs());
    }

    #[test]
    fn idle_pose_breathes_and_shifts_weight_without_lifting_the_feet() {
        let sample = |time: f32| {
            rig_for(
                SimPose::Idle,
                &GaitInput {
                    speed: 0.0,
                    time,
                    ..GaitInput::default()
                },
            )
        };
        let frames: Vec<PlayerRig> = [0.0f32, 1.4, 2.8, 4.2, 5.6]
            .iter()
            .map(|time| sample(*time))
            .collect();
        // El peso se corre de un pie al otro y el torso respira: no es un
        // maniquí congelado.
        let sway = frames
            .iter()
            .map(|rig| rig.pelvis.y)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), y| {
                (min.min(y), max.max(y))
            });
        assert!(sway.1 - sway.0 > 0.01, "sin balanceo quieto: {sway:?}");
        for rig in &frames {
            assert!(rig.is_sane());
            assert!(rig.feet.iter().all(|foot| foot.z.abs() < 1e-4));
            assert!(rig.contact.iter().all(|contact| *contact > 0.9));
        }
    }

    #[test]
    fn hip_height_is_continuous_through_the_gait_cycle() {
        // El apoyo con rampas suaves evita que la cadera salte cuando un pie
        // deja el suelo y el otro lo toma.
        for speed in [1.2f32, 3.5, 6.5] {
            let mut previous: Option<f32> = None;
            let mut worst = 0.0f32;
            for step in 0..=240 {
                let gait = GaitInput {
                    speed,
                    phase: step as f32 / 240.0 * TAU,
                    ..GaitInput::default()
                };
                let rig = rig_for(SimPose::Run, &gait);
                assert!(rig.is_sane(), "velocidad {speed} fase {}", gait.phase);
                if let Some(previous) = previous {
                    worst = worst.max((rig.pelvis.z - previous).abs());
                }
                previous = Some(rig.pelvis.z);
            }
            assert!(worst < 0.02, "cadera con salto de {worst} a {speed} m/s");
        }
    }

    #[test]
    fn header_rises_to_an_apex_and_lands() {
        let ground = action_at(SimPose::Header, 0.02);
        let apex = action_at(SimPose::Header, 0.5);
        let landing = action_at(SimPose::Header, 0.98);
        assert!(
            apex.lift > ground.lift + 0.2,
            "{} vs {}",
            apex.lift,
            ground.lift
        );
        assert!(apex.feet.iter().all(|foot| foot.z > 0.2));
        assert!(landing.lift < 0.05, "no aterrizó: {}", landing.lift);
    }

    /// La barrida se lee como una barrida de fútbol: pierna extendida al
    /// frente, la otra recogida, torso reclinado atrás y mano amortiguando en
    /// el césped, con entrada y recuperación hacia la marcha.
    #[test]
    fn slide_reads_as_a_real_slide() {
        let hold = action_at(SimPose::Slide, 0.5);
        assert!(hold.is_sane());
        // Cadera en el césped y torso reclinado hacia atrás (el pecho queda
        // detrás de la cadera) pero todavía levantado, no acostado del todo.
        assert!(hold.pelvis.z < 0.3, "cadera alta: {}", hold.pelvis.z);
        assert!(
            hold.chest.x < hold.pelvis.x - 0.1,
            "torso no reclinado: pecho {:?} cadera {:?}",
            hold.chest,
            hold.pelvis
        );
        assert!(hold.chest.z > hold.pelvis.z + 0.1);
        // Pierna de barrida extendida al frente y rozando el pasto.
        assert!(hold.feet[0].x > 0.6, "pierna corta: {:?}", hold.feet[0]);
        assert!(hold.feet[0].z < 0.1);
        // La otra pierna queda recogida detrás de la cadera, con la rodilla
        // abierta hacia afuera y por encima del pie (no clavada contra el piso).
        assert!(hold.feet[1].x < hold.pelvis.x, "{:?}", hold.feet[1]);
        assert!(
            hold.knees[1].y > hold.hips[1].y + 0.1,
            "rodilla recogida sin apertura: {:?} cadera {:?}",
            hold.knees[1],
            hold.hips[1]
        );
        assert!(hold.knees[1].z > hold.feet[1].z + 0.05);
        // Un brazo amortigua en el piso y el otro acompaña arriba.
        assert!(
            hold.hands[1].z < 0.1,
            "mano de apoyo alta: {:?}",
            hold.hands[1]
        );
        assert!(hold.hands[0].z > 0.2);
        // Entrada: el cuerpo baja desde la carrera; recuperación: se levanta.
        let entry = action_at(SimPose::Slide, 0.12);
        let late = action_at(SimPose::Slide, 0.9);
        assert!(entry.pelvis.z < action_at(SimPose::Slide, 0.0).pelvis.z - 0.05);
        assert!(late.pelvis.z > hold.pelvis.z + 0.2);
        // Los extremos vuelven a la marcha: la barrida no deja una pose rara.
        let start = action_at(SimPose::Slide, 0.0);
        let end = action_at(SimPose::Slide, 1.0);
        assert!((start.pelvis - end.pelvis).length() < 0.02);
        assert!((start.feet[0] - end.feet[0]).length() < 0.05);
    }

    /// En las acciones ningún miembro se estira como goma: muslo y canilla
    /// conservan su largo y la mano no se separa más que el brazo entero.
    #[test]
    fn action_limbs_keep_their_length() {
        for pose in [
            SimPose::Kick,
            SimPose::Header,
            SimPose::Slide,
            SimPose::Dive,
        ] {
            for step in 0..=20 {
                let phase = step as f32 / 20.0;
                let rig = action_at(pose, phase);
                assert!(rig.is_sane(), "{pose:?} fase {phase}");
                for index in 0..2 {
                    let thigh = (rig.knees[index] - rig.hips[index]).length();
                    let shin = (rig.feet[index] - rig.knees[index]).length();
                    assert!(
                        (thigh - shin).abs() < 1e-3,
                        "{pose:?} lado {index}: muslo {thigh} canilla {shin}"
                    );
                    assert!(
                        (thigh - LEG_LENGTH * 0.5).abs() < 0.02,
                        "{pose:?} lado {index}: tramo estirado {thigh}"
                    );
                    let arm = (rig.hands[index] - rig.shoulders[index]).length();
                    assert!(arm <= 0.551, "{pose:?} lado {index}: brazo {arm}");
                }
            }
        }
    }

    /// La barrida no salta entre cuadros: entrada, sostén y recuperación son
    /// una transición continua.
    #[test]
    fn slide_phases_are_continuous() {
        // La acción dura 0.6 s en la simulación: 36 cuadros a 60 fps.
        let mut previous: Option<PlayerRig> = None;
        let mut worst = 0.0f32;
        for step in 0..=36 {
            let rig = action_at(SimPose::Slide, step as f32 / 36.0);
            if let Some(previous) = previous {
                for (a, b) in [
                    (previous.pelvis, rig.pelvis),
                    (previous.chest, rig.chest),
                    (previous.head, rig.head),
                    (previous.feet[0], rig.feet[0]),
                    (previous.feet[1], rig.feet[1]),
                    (previous.hands[0], rig.hands[0]),
                    (previous.hands[1], rig.hands[1]),
                ] {
                    worst = worst.max((a - b).length());
                }
            }
            previous = Some(rig);
        }
        // El desplome de entrada es rápido a propósito (la pierna sale de una
        // vez), pero un cuadro nunca mueve una articulación más de un tercio
        // del cuerpo: eso ya sería un teletransporte.
        assert!(worst < 0.3, "salto de {worst} m entre cuadros de barrida");
    }

    #[test]
    fn leg_bias_breaks_the_perfect_symmetry_of_the_step() {
        let base = GaitInput {
            speed: 4.0,
            phase: 1.0,
            ..GaitInput::default()
        };
        let symmetric = leg_targets(&base);
        let limping = leg_targets(&GaitInput {
            leg_bias: 0.25,
            ..base
        });
        // El desfase mueve la pierna 2 sin tocar la 1.
        assert_eq!(symmetric[0].foot, limping[0].foot);
        assert_ne!(symmetric[1].foot, limping[1].foot);
        // Y el rig sigue siendo válido para cualquier asimetría.
        for bias in [-0.3f32, -0.1, 0.0, 0.1, 0.3] {
            let rig = rig_for(
                SimPose::Run,
                &GaitInput {
                    leg_bias: bias,
                    ..base
                },
            );
            assert!(rig.is_sane(), "asimetría {bias}");
        }
    }

    #[test]
    fn celebration_rig_raises_arms_hops_and_stays_sane() {
        let still = celebration_rig(&CelebrationGait::default(), false);
        let motion = CelebrationGait {
            arm_raise: 1.0,
            arms_wide: 0.0,
            arms_forward: 0.0,
            hop: 1.0,
            lean: 0.6,
            stride: 0.9,
            crouch: 0.0,
            phase: 1.2,
            time: 0.4,
        };
        let celebrating = celebration_rig(&motion, false);
        // Manos por encima de la cabeza, bien lejos de la pose relajada.
        for index in 0..2 {
            assert!(
                celebrating.hands[index].z > celebrating.head.z,
                "mano {:?} bajo la cabeza {:?}",
                celebrating.hands[index],
                celebrating.head
            );
            assert!(
                celebrating.hands[index].z > still.hands[index].z + 0.3,
                "el brazo no subió"
            );
        }
        // El salto despega los pies y sube la cadera.
        assert!(
            celebrating.pelvis.z > still.pelvis.z + 0.15,
            "{} vs {}",
            celebrating.pelvis.z,
            still.pelvis.z
        );
        assert!(celebrating.feet.iter().all(|foot| foot.z > 0.05));
        assert!(celebrating.is_sane());
        // Determinista: el mismo instante da el mismo rig.
        assert_eq!(celebrating, celebration_rig(&motion, false));
        // Valores raros: no entra en pánico ni devuelve articulaciones NaN.
        let odd = celebration_rig(
            &CelebrationGait {
                arm_raise: f32::NAN,
                arms_wide: f32::NAN,
                arms_forward: f32::INFINITY,
                hop: f32::INFINITY,
                lean: f32::NAN,
                stride: -3.0,
                crouch: f32::NAN,
                phase: f32::NAN,
                time: f32::INFINITY,
            },
            true,
        );
        assert!(odd.is_sane());
        // El arquero conserva su base pero también festeja con los brazos.
        let keeper = celebration_rig(&motion, true);
        assert!(keeper.hands[0].z > keeper.head.z);
    }

    #[test]
    fn celebration_rig_opens_hugs_and_crouches() {
        let base = CelebrationGait {
            arm_raise: 0.8,
            ..CelebrationGait::default()
        };
        let up = celebration_rig(&base, false);
        let wide_gait = CelebrationGait {
            arms_wide: 1.0,
            ..base
        };
        let wide = celebration_rig(&wide_gait, false);
        let hug_gait = CelebrationGait {
            arms_forward: 1.0,
            ..base
        };
        let hug = celebration_rig(&hug_gait, false);
        let still = celebration_rig(&CelebrationGait::default(), false);
        let slide = celebration_rig(
            &CelebrationGait {
                crouch: 1.0,
                ..CelebrationGait::default()
            },
            false,
        );
        for index in 0..2 {
            // Abierto: las manos se van al costado, más que en el festejo arriba.
            let up_side = (up.hands[index].y - up.shoulders[index].y).abs();
            let wide_side = (wide.hands[index].y - wide.shoulders[index].y).abs();
            assert!(wide_side > up_side + 0.1, "{wide_side} vs {up_side}");
            // Abrazo: las manos van hacia adelante del cuerpo.
            assert!(hug.hands[index].x > up.hands[index].x + 0.2);
        }
        // Rodillada: el cuerpo baja y los pies se adelantan, apoyados.
        assert!(slide.pelvis.z < still.pelvis.z - 0.15);
        assert!(slide.feet.iter().all(|foot| foot.x > still.feet[0].x + 0.3));
        assert!(slide.feet.iter().all(|foot| foot.z >= -0.001));
        assert!(slide.is_sane());
        for motion in [&base, &wide_gait, &hug_gait] {
            assert!(celebration_rig(motion, false).is_sane());
        }
    }

    #[test]
    fn rig_from_context_matches_the_live_rig() {
        let context = PoseContext {
            speed: 5.0,
            max_speed: 8.0,
            lateral: 0.4,
            move_dir: rb_core::math::Vec2::new(1.0, 0.2),
            action: 0.5,
            ..PoseContext::default()
        };
        let phase = 1.3f32;
        // La composición en vivo pasa por las capas: la referencia es la misma.
        let expected = layered_rig(
            SimPose::Run,
            &GaitInput {
                speed: 5.0,
                max_speed: 8.0,
                lateral: 0.4,
                move_dir: rb_core::math::Vec2::new(1.0, 0.2),
                action: 0.5,
                phase,
                time: phase * 0.4,
                ..GaitInput::default()
            },
            None,
        );
        assert_eq!(
            rig_from_context(SimPose::Run, &context, phase, 0.0),
            expected
        );
        // Es determinista y la acción con peso extiende la pierna de remate.
        let kick = rig_from_context(SimPose::Kick, &context, phase, 1.0);
        assert_eq!(kick, rig_from_context(SimPose::Kick, &context, phase, 1.0));
        assert!(kick.feet[1].x > expected.feet[1].x + 0.2);
    }
}
