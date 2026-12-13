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

/// Altura de cadera con el jugador de pie, en metros.
pub const HIP_HEIGHT: f32 = 0.93;
/// Largo de la pierna extendida (cadera a planta), en metros.
pub const LEG_LENGTH: f32 = 0.96;

/// Mitad del ancho entre caderas y hombros (metros).
const HIP_HALF_WIDTH: f32 = 0.10;
const SHOULDER_HALF_WIDTH: f32 = 0.19;
/// Altura del centro del pecho sobre la cadera.
const TORSO_HEIGHT: f32 = 0.30;
/// Elevación de los hombros sobre el centro del pecho.
const SHOULDER_RISE: f32 = 0.10;
/// Altura del centro de la cabeza sobre el pecho.
const HEAD_HEIGHT: f32 = 0.23;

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

fn smootherstep(t: f32) -> f32 {
    let t = clamp01(t);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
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
    (0.64 - 0.038 * speed.max(0.0)).clamp(0.34, 0.64)
}

/// Excursión horizontal del pie durante el apoyo (de adelante a atrás respecto
/// del cuerpo), en metros. Crece con la velocidad hasta el alcance de la pierna.
pub fn foot_excursion(speed: f32) -> f32 {
    (0.30 + 0.27 * speed.max(0.0)).clamp(0.30, 1.18)
}

/// Reparto de la excursión: el pie aterriza algo adelante y empuja más atrás.
const FRONT_SHARE: f32 = 0.42;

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
    /// Fase del ciclo de marcha en radianes.
    pub phase: f32,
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
            phase: 0.0,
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

fn lerp_rig(from: PlayerRig, to: PlayerRig, t: f32) -> PlayerRig {
    let t = clamp01(t);
    let pair = |a: [Vec3; 2], b: [Vec3; 2]| [mix3(a[0], b[0], t), mix3(a[1], b[1], t)];
    PlayerRig {
        pelvis: mix3(from.pelvis, to.pelvis, t),
        chest: mix3(from.chest, to.chest, t),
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

/// Rodilla de una pierna de dos tramos: se ubica en el punto medio del eje
/// cadera-pie, corrida hacia adelante según cuánto se dobla la pierna.
fn leg_chain(hip: Vec3, foot: Vec3) -> Vec3 {
    let delta = foot - hip;
    let distance = delta.length().min(LEG_LENGTH * 0.999);
    let half = LEG_LENGTH * 0.5;
    let bend = (half * half - (distance * 0.5) * (distance * 0.5)).max(0.0).sqrt();
    let axis = Vec3::new(delta.x, 0.0, delta.z).normalized_or(Vec3::new(0.0, 0.0, -1.0));
    // Perpendicular en el plano x-z, elegida hacia adelante (+x): la rodilla
    // siempre se dobla para adelante, nunca para atrás.
    let mut forward = Vec3::new(axis.z, 0.0, -axis.x);
    if forward.x < 0.0 {
        forward = forward * -1.0;
    }
    hip + delta * 0.5 + forward * bend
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
    /// Fase de zancada -1..1 (adelante positivo), para el balanceo de brazos.
    pub stride: f32,
}

/// Pies del ciclo de marcha. Durante el apoyo el pie retrocede respecto del
/// cuerpo lo que el cuerpo avanza: en coordenadas de mundo queda quieto.
pub fn leg_targets(gait: &GaitInput) -> [LegTarget; 2] {
    let weight = gait.gait_weight();
    let stance = stance_fraction(gait.speed);
    let excursion = foot_excursion(gait.speed) * (0.30 + 0.70 * weight);
    let swing_lift = 0.05 + 0.11 * gait.speed_fraction();
    // Los pasos van en la dirección real de movimiento dentro del modelo: al
    // girar o correr de espaldas el pie apoya hacia donde el cuerpo avanza.
    let direction = gait
        .move_dir
        .normalized_or(rb_core::math::Vec2::new(1.0, 0.0));
    let mut out = [LegTarget {
        foot: Vec3::new(0.0, -HIP_HALF_WIDTH, 0.0),
        contact: 1.0,
        stride: 0.0,
    }; 2];
    for (index, leg) in out.iter_mut().enumerate() {
        let side = side_sign(index);
        let u = ((gait.phase + index as f32 * PI) / TAU).rem_euclid(1.0);
        let (along, height, contact) = if u < stance {
            // Apoyo: de adelante a atrás en línea recta. El pie avanza hacia
            // atrás lo mismo que el cuerpo hacia adelante: queda quieto.
            let k = u / stance.max(1e-4);
            (excursion * (FRONT_SHARE - k), 0.0, 1.0)
        } else {
            // Vuelo: el pie recupera rápido y con altura, con la rodilla alta.
            let k = (u - stance) / (1.0 - stance).max(1e-4);
            (
                excursion * (FRONT_SHARE - 1.0 + smootherstep(k)),
                swing_lift * (PI * k).sin(),
                0.0,
            )
        };
        leg.foot = Vec3::new(
            along * direction.x,
            side * HIP_HALF_WIDTH + along * direction.y,
            height,
        );
        leg.contact = contact;
        leg.stride = (along / (excursion * 0.5).max(0.05)).clamp(-1.0, 1.0);
        // A velocidad casi nula los pies vuelven al apoyo neutro en vez de
        // quedar congelados a mitad de zancada.
        leg.foot = mix3(
            Vec3::new(0.0, side * HIP_HALF_WIDTH, 0.0),
            leg.foot,
            weight,
        );
        leg.contact = lerp(1.0, leg.contact, weight);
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

    // Arranque: paso largo, pie delantero apoyado y trasero empujando.
    if start > 0.0 {
        let front = Vec3::new(0.30 - 0.04 * gait.speed, -HIP_HALF_WIDTH, 0.0);
        let back = Vec3::new(-0.24, HIP_HALF_WIDTH, 0.04 + 0.05 * gait.speed);
        feet[0] = mix3(feet[0], back, start);
        feet[1] = mix3(feet[1], front, start);
        contact = [lerp(contact[0], 1.0, start), lerp(contact[1], 1.0, start)];
    }
    // Detención: pie delantero plantado frenando y peso atrás.
    if stop > 0.0 {
        let front = Vec3::new(0.34, -HIP_HALF_WIDTH, 0.0);
        let back = Vec3::new(-0.26, HIP_HALF_WIDTH, 0.06 + 0.05 * gait.speed);
        feet[0] = mix3(feet[0], back, stop);
        feet[1] = mix3(feet[1], front, stop);
        contact = [lerp(contact[0], 1.0, stop), lerp(contact[1], 1.0, stop)];
    }

    // Cadera: la altura la fija la pierna apoyada (más baja cuanto más lejos
    // está el pie), con la mitad de la corrección para no exagerar el rebote.
    let mut hip_z = HIP_HEIGHT + 0.01 * speed_fraction;
    for index in 0..2 {
        if contact[index] > 0.05 {
            let dx = feet[index].x;
            let dy = feet[index].y - side_sign(index) * HIP_HALF_WIDTH;
            let distance = (dx * dx + dy * dy).sqrt();
            // Largo efectivo algo mayor que la pierna: la punta del pie suma.
            let allowed = feet[index].z + (1.02f32 * 1.02 - distance * distance).max(0.04).sqrt();
            let allowed = HIP_HEIGHT - 0.35 * (HIP_HEIGHT - allowed).max(0.0);
            hip_z = lerp(hip_z, hip_z.min(allowed), contact[index]);
        }
    }
    hip_z -= 0.05 * start + 0.09 * stop;
    if gait.keeper {
        hip_z -= 0.10;
    }
    // Balanceo lateral hacia la pierna de apoyo y micro-balanceo al estar quieto.
    let idle_shift = (1.0 - weight) * (gait.time * 1.7).sin() * 0.012;
    let sway = (contact[1] - contact[0]) * 0.03 * weight + idle_shift;
    let pelvis = Vec3::new(0.0, sway, hip_z);

    // Inclinación: adelante al acelerar/correr, atrás al frenar.
    let lean_forward = (0.02
        + 0.09 * speed_fraction
        + 0.012 * gait.accel
        + 0.07 * start
        - 0.10 * stop)
        .clamp(-0.16, 0.20);
    let tilt = (-gait.lateral * (0.05 + 0.05 * speed_fraction) - turn * gait.lateral * 0.06
        + sway * 0.6)
        .clamp(-0.16, 0.16);
    let breathing = (1.0 - weight) * (gait.time * 2.0).sin() * 0.006;
    let chest = pelvis + Vec3::new(lean_forward, tilt, TORSO_HEIGHT + breathing);
    let twist = -(gait.phase.sin()) * (0.25 + 0.35 * weight);
    let head = chest + Vec3::new(lean_forward * 0.3 + 0.02, tilt * 0.35, HEAD_HEIGHT);

    let mut rig = PlayerRig {
        pelvis,
        chest,
        head,
        shoulders: [
            chest + Vec3::new(twist * 0.04, -SHOULDER_HALF_WIDTH, SHOULDER_RISE),
            chest + Vec3::new(-twist * 0.04, SHOULDER_HALF_WIDTH, SHOULDER_RISE),
        ],
        elbows: [Vec3::new(0.0, 0.0, 0.0); 2],
        hands: [Vec3::new(0.0, 0.0, 0.0); 2],
        hips: [
            pelvis + Vec3::new(0.0, -HIP_HALF_WIDTH, -0.04),
            pelvis + Vec3::new(0.0, HIP_HALF_WIDTH, -0.04),
        ],
        knees: [Vec3::new(0.0, 0.0, 0.0); 2],
        feet,
        contact,
        lift: 0.0,
    };

    // Brazos: balanceo contrario a la pierna del mismo lado.
    for index in 0..2 {
        let side = side_sign(index);
        let stride = legs[index].stride * (0.35 + 0.65 * weight);
        let hand = Vec3::new(
            -stride * (0.16 + 0.12 * speed_fraction) + 0.02,
            side * (SHOULDER_HALF_WIDTH + 0.05),
            0.66 + 0.22 * speed_fraction + 0.05 * stride.abs(),
        );
        let elbow = rig.shoulders[index] + (hand - rig.shoulders[index]) * 0.5
            + Vec3::new(-0.05 - 0.05 * speed_fraction, 0.0, -0.03);
        rig.hands[index] = hand;
        rig.elbows[index] = elbow;
    }

    // Arquero: agachado, manos abiertas y pies más anchos.
    if gait.keeper {
        for index in 0..2 {
            let side = side_sign(index);
            rig.feet[index].y = side * (HIP_HALF_WIDTH + 0.05);
            rig.hands[index] = rig.chest + Vec3::new(0.10, side * 0.40, -0.02);
            rig.elbows[index] = rig.shoulders[index]
                + (rig.hands[index] - rig.shoulders[index]) * 0.5
                + Vec3::new(0.0, side * 0.04, -0.02);
        }
        rig.chest = rig.chest + Vec3::new(0.03, 0.0, -0.01);
        rig.head = rig.head + Vec3::new(0.03, 0.0, -0.02);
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

fn action_rig(base: PlayerRig, pose: SimPose, gait: &GaitInput) -> PlayerRig {
    let mut rig = base;
    let intensity = clamp01(gait.action);
    let side = gait.dive_side.clamp(-1.0, 1.0);
    match pose {
        SimPose::Kick => {
            // Apoyo firme en la pierna 0 y remate con la 1.
            if base.contact[0] < 0.5 {
                rig.feet[0] = Vec3::new(0.0, -HIP_HALF_WIDTH, 0.0);
                rig.contact[0] = 1.0;
            }
            rig.feet[1] = Vec3::new(
                -0.28 + 0.90 * intensity,
                HIP_HALF_WIDTH - 0.03 * intensity,
                0.10 + 0.42 * intensity,
            );
            rig.contact[1] = 0.0;
            rig.pelvis = rig.pelvis + Vec3::new(-0.03 * intensity, 0.0, -0.02 * intensity);
            rig.chest = rig.chest + Vec3::new(-0.10 * intensity, 0.03 * intensity, 0.0);
            rig.head = rig.head + Vec3::new(-0.05 * intensity, 0.0, 0.0);
            rig.hands[0] = rig.chest + Vec3::new(0.28 * intensity, -0.24, -0.16);
            rig.hands[1] = rig.chest + Vec3::new(-0.24 * intensity, 0.26, -0.10);
            for index in 0..2 {
                rig.elbows[index] = rig.shoulders[index]
                    + (rig.hands[index] - rig.shoulders[index]) * 0.5
                    + Vec3::new(-0.03, 0.0, -0.02);
            }
        }
        SimPose::Header => {
            // Salto: el cuerpo sube, las rodillas se recogen y los brazos
            // acompañan el impulso.
            let jump = 0.32 * intensity;
            rig.pelvis = rig.pelvis + Vec3::new(0.02 * intensity, 0.0, jump);
            rig.chest = rig.chest + Vec3::new(0.06 * intensity, 0.0, jump);
            rig.head = rig.head + Vec3::new(0.08 * intensity, 0.0, jump);
            for index in 0..2 {
                let side = side_sign(index);
                rig.hips[index] = rig.hips[index] + Vec3::new(0.0, 0.0, jump);
                rig.feet[index] =
                    Vec3::new(0.12 + 0.10 * intensity, side * HIP_HALF_WIDTH, 0.18 + 0.28 * intensity);
                rig.contact[index] = 0.0;
                rig.hands[index] = rig.shoulders[index]
                    + Vec3::new(0.02, side * 0.10, 0.28 + 0.22 * intensity);
                rig.elbows[index] = rig.shoulders[index]
                    + Vec3::new(-0.02, side * 0.16, 0.10 + 0.10 * intensity);
            }
            rig.lift = jump;
        }
        SimPose::Slide => {
            // Barrida: cadera baja, pierna adelantada al costado de la barrida.
            let lateral = side;
            rig.pelvis = Vec3::new(-0.05, lateral * 0.10, 0.40 - 0.06 * intensity);
            rig.chest = rig.pelvis + Vec3::new(0.12, lateral * 0.14, 0.24);
            rig.head = rig.chest + Vec3::new(0.10, lateral * 0.10, 0.17);
            rig.hips = [
                rig.pelvis + Vec3::new(0.0, -HIP_HALF_WIDTH, -0.02),
                rig.pelvis + Vec3::new(0.0, HIP_HALF_WIDTH, -0.02),
            ];
            rig.feet[0] =
                Vec3::new(0.50 + 0.25 * intensity, lateral * 0.24, 0.02);
            rig.feet[1] = Vec3::new(-0.06, lateral * 0.04 - 0.02, 0.06);
            rig.hands[0] = rig.chest + Vec3::new(-0.10, lateral * 0.34, 0.06);
            rig.hands[1] = rig.chest + Vec3::new(0.16, lateral * 0.28, 0.12);
            rig.lift = 0.04 * intensity;
            rig.contact = [1.0, 0.4];
        }
        SimPose::Dive => {
            // Estirada del arquero: todo el cuerpo vuela hacia el palo.
            let reach = 0.45 + 0.55 * intensity;
            let lateral = side;
            rig.pelvis = Vec3::new(0.02, lateral * 0.30 * reach, 0.52 + 0.12 * reach);
            rig.chest = rig.pelvis + Vec3::new(0.06, lateral * 0.18 * reach, 0.24);
            rig.head = rig.chest + Vec3::new(0.08, lateral * 0.14, 0.17);
            rig.hips = [
                rig.pelvis + Vec3::new(0.0, -HIP_HALF_WIDTH, -0.02),
                rig.pelvis + Vec3::new(0.0, HIP_HALF_WIDTH, -0.02),
            ];
            for index in 0..2 {
                let side = side_sign(index);
                rig.feet[index] = Vec3::new(
                    -0.18 - 0.10 * intensity,
                    lateral * 0.06 + side * 0.03,
                    0.14 + 0.22 * reach,
                );
                rig.hands[index] = rig.chest
                    + Vec3::new(0.22, lateral * (0.46 + 0.45 * reach), 0.10 + 0.16 * reach)
                    + Vec3::new(0.0, side * 0.10, 0.0);
                rig.elbows[index] = rig.shoulders[index]
                    + (rig.hands[index] - rig.shoulders[index]) * 0.5
                    + Vec3::new(0.04, lateral * 0.04, 0.02);
            }
            rig.contact = [0.0, 0.0];
            rig.lift = 0.30 * reach;
        }
        _ => {}
    }
    for index in 0..2 {
        rig.knees[index] = leg_chain(rig.hips[index], rig.feet[index]);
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
            state.accel +=
                (raw_accel.clamp(-25.0, 25.0) - state.accel) * smoothing(ACCEL_RATE, dt);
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
        state.action_weight +=
            (action_target - state.action_weight) * smoothing(rate, dt);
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
            phase: state.phase,
            time: state.time,
        };
        let target = rig_for(rig_pose, &gait);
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
    fn actions_are_visibly_distinct() {
        let kick = action(SimPose::Kick, 1.0);
        let header = action(SimPose::Header, 1.0);
        let slide = action(SimPose::Slide, 1.0);
        let dive = action(SimPose::Dive, 1.0);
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
        let kick = PoseContext {
            speed: 0.2,
            max_speed: 8.0,
            action: 1.0,
            ..PoseContext::default()
        };
        let dt = 1.0 / 60.0;
        for _ in 0..30 {
            animator.sample(3, SimPose::Idle, idle, dt);
        }
        // El remate entra de a poco: el primer cuadro no salta a la pose plena.
        let first = animator.sample(3, SimPose::Kick, kick, dt);
        assert!(first.feet[1].x > 0.02, "no arrancó: {}", first.feet[1].x);
        assert!(first.feet[1].x < 0.45, "saltó: {}", first.feet[1].x);
        let mut last = first;
        for _ in 0..40 {
            last = animator.sample(3, SimPose::Kick, kick, dt);
        }
        assert!(last.feet[1].x > 0.5, "el remate no llegó: {}", last.feet[1].x);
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
}
