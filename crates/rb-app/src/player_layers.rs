//! Animación en capas: locomoción, fintas y acciones con blending por parte
//! del cuerpo.
//!
//! PES descompone la animación de un jugador en capas por parte del cuerpo
//! (`ANM_..._WALK_HIP_045`, `ANM_..._WALK_045_FACE`, `ANM_..._WALK_HEAD_045`) y
//! mezcla clips con temporizado (`LayerUpdate ... m_moveLayerAnimeTimer`). La
//! locomoción es una matriz de cuatro velocidades (`WALK`, `SLOW`, `NORMAL`,
//! `DASH`) por dos estados de balón (`MOVE_*` sin balón / `DRIBBLE_*` con
//! balón), y las fintas (`FEINT_KIND_*`) y las acciones entran como capas
//! propias.
//!
//! Acá se modela la misma estructura sobre el rig de Rustball:
//!
//! - [`LocomotionSpeed`] y [`LocomotionState`]: los 8 clips de la matriz y el
//!   gesto del tren superior de cada uno.
//! - [`BodyPart`], [`LayerWeights`] y [`blend_layers`]: mezcla por partes, sin
//!   que una capa toque las articulaciones de otra.
//! - [`FeintKind`] y [`FeintMotion`]: catálogo de fintas con gesto propio.
//! - [`layered_rig`]: el rig del cuadro compuesto por capas.
//!
//! Todo es matemática pura y determinista: se testea sin ventana.

use std::f32::consts::PI;

use rb_core::math::Vec2;
use rb_render::Vec3;
use rb_sim::PlayerPose as SimPose;

use crate::player_rig::{rig_for, GaitInput, PlayerRig};

fn clamp01(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn mix(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = clamp01((value - edge0) / (edge1 - edge0).max(1e-6));
    t * t * (3.0 - 2.0 * t)
}

// ---------------------------------------------------------------------------
// Matriz de locomoción (4 velocidades x con/sin balón)
// ---------------------------------------------------------------------------

/// Nivel de velocidad de la matriz de locomoción de PES (M1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LocomotionSpeed {
    Walk,
    Slow,
    Normal,
    Dash,
}

impl LocomotionSpeed {
    pub const ALL: [LocomotionSpeed; 4] = [
        LocomotionSpeed::Walk,
        LocomotionSpeed::Slow,
        LocomotionSpeed::Normal,
        LocomotionSpeed::Dash,
    ];

    /// Clasifica la velocidad real del jugador en el nivel de la matriz.
    pub fn from_speed(speed: f32, max_speed: f32) -> Self {
        let fraction = if speed.is_finite() && max_speed.is_finite() {
            (speed.max(0.0) / max_speed.max(0.1)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if fraction < 0.20 {
            LocomotionSpeed::Walk
        } else if fraction < 0.45 {
            LocomotionSpeed::Slow
        } else if fraction < 0.75 {
            LocomotionSpeed::Normal
        } else {
            LocomotionSpeed::Dash
        }
    }

    pub fn index(self) -> usize {
        match self {
            LocomotionSpeed::Walk => 0,
            LocomotionSpeed::Slow => 1,
            LocomotionSpeed::Normal => 2,
            LocomotionSpeed::Dash => 3,
        }
    }

    /// Fracción de la velocidad máxima que representa el nivel.
    pub fn speed_fraction(self) -> f32 {
        [0.12, 0.32, 0.58, 0.90][self.index()]
    }

    /// Nombre del clip en PES.
    pub fn pes_name(self) -> &'static str {
        ["WALK", "SLOW", "NORMAL", "DASH"][self.index()]
    }

    pub fn label(self) -> &'static str {
        ["Caminar", "Lento", "Normal", "Sprint"][self.index()]
    }
}

/// Clip de la matriz de locomoción: nivel de velocidad y balón.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocomotionState {
    pub speed: LocomotionSpeed,
    pub has_ball: bool,
}

impl LocomotionState {
    /// Clips de la matriz: 4 velocidades x 2 estados de balón.
    pub const CLIPS: usize = 8;

    /// Estado de la matriz que corresponde a la marcha actual.
    ///
    /// El balón cuenta como "llevado" cuando está cerca del pie (mismo umbral
    /// que usa la conducción del rig).
    pub fn from_gait(gait: &GaitInput) -> Self {
        Self {
            speed: LocomotionSpeed::from_speed(gait.speed, gait.max_speed),
            has_ball: gait.ball.length() < 1.5,
        }
    }

    /// Índice 0..8 del clip en la matriz (`velocidad * 2 + balón`).
    pub fn clip_index(self) -> usize {
        self.speed.index() * 2 + usize::from(self.has_ball)
    }

    /// Los 8 clips, en orden de matriz.
    pub fn all() -> [LocomotionState; Self::CLIPS] {
        let mut clips = [LocomotionState {
            speed: LocomotionSpeed::Walk,
            has_ball: false,
        }; Self::CLIPS];
        for (index, clip) in clips.iter_mut().enumerate() {
            clip.speed = LocomotionSpeed::ALL[index / 2];
            clip.has_ball = index % 2 == 1;
        }
        clips
    }

    /// Nombre del clip, estilo PES: `NORMAL · DRIBBLE`.
    pub fn label(self) -> String {
        format!(
            "{} · {}",
            self.speed.pes_name(),
            if self.has_ball { "DRIBBLE" } else { "MOVE" }
        )
    }

    /// Gesto del tren superior que distingue al clip.
    pub fn gesture(self) -> LocomotionGesture {
        let fraction = self.speed.speed_fraction();
        LocomotionGesture {
            // A más velocidad, más apertura y recorrido de brazos.
            arm_balance: 0.20 + 0.80 * fraction,
            // Con balón el cuerpo lo protege: el peso crece con la velocidad
            // porque la pelota se lleva más adelante.
            shield: if self.has_ball {
                0.35 + 0.55 * fraction
            } else {
                0.0
            },
            // La mirada se adelanta al balón; conduciendo se fija más.
            head_lead: if self.has_ball {
                0.55 + 0.35 * fraction
            } else {
                0.15 + 0.45 * fraction
            },
        }
    }
}

/// Ajustes del tren superior de un clip de la matriz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocomotionGesture {
    /// Apertura y recorrido de los brazos para el equilibrio (0..1).
    pub arm_balance: f32,
    /// Protección del balón: torso girado y brazo del lado del balón arriba.
    pub shield: f32,
    /// Adelanto de la mirada sobre el balón.
    pub head_lead: f32,
}

// ---------------------------------------------------------------------------
// Capas por parte del cuerpo
// ---------------------------------------------------------------------------

/// Parte del cuerpo que se mezcla como capa independiente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyPart {
    Legs,
    Torso,
    Arms,
    Head,
}

impl BodyPart {
    pub const ALL: [BodyPart; 4] = [
        BodyPart::Legs,
        BodyPart::Torso,
        BodyPart::Arms,
        BodyPart::Head,
    ];

    pub fn index(self) -> usize {
        match self {
            BodyPart::Legs => 0,
            BodyPart::Torso => 1,
            BodyPart::Arms => 2,
            BodyPart::Head => 3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BodyPart::Legs => "Piernas",
            BodyPart::Torso => "Torso",
            BodyPart::Arms => "Brazos",
            BodyPart::Head => "Cabeza",
        }
    }
}

/// Peso de cada capa en la composición final.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerWeights {
    pub legs: f32,
    pub torso: f32,
    pub arms: f32,
    pub head: f32,
}

impl LayerWeights {
    pub fn all(weight: f32) -> Self {
        let weight = clamp01(weight);
        Self {
            legs: weight,
            torso: weight,
            arms: weight,
            head: weight,
        }
    }

    pub fn get(self, part: BodyPart) -> f32 {
        clamp01(match part {
            BodyPart::Legs => self.legs,
            BodyPart::Torso => self.torso,
            BodyPart::Arms => self.arms,
            BodyPart::Head => self.head,
        })
    }
}

impl Default for LayerWeights {
    fn default() -> Self {
        Self::all(1.0)
    }
}

/// Mezcla una parte del cuerpo de `other` sobre `rig`.
///
/// Sólo toca las articulaciones de esa parte: mezclar los brazos no mueve los
/// pies. `t = 0` deja el rig igual y `t = 1` lo deja exactamente como `other`
/// en esa parte.
pub fn blend_part(rig: &mut PlayerRig, other: &PlayerRig, part: BodyPart, t: f32) {
    let t = clamp01(t);
    if t <= 0.0 {
        return;
    }
    match part {
        BodyPart::Legs => {
            for index in 0..2 {
                rig.hips[index] = mix(rig.hips[index], other.hips[index], t);
                rig.knees[index] = mix(rig.knees[index], other.knees[index], t);
                rig.feet[index] = mix(rig.feet[index], other.feet[index], t);
                rig.contact[index] += (other.contact[index] - rig.contact[index]) * t;
            }
        }
        BodyPart::Torso => {
            rig.pelvis = mix(rig.pelvis, other.pelvis, t);
            rig.chest = mix(rig.chest, other.chest, t);
            rig.lift += (other.lift - rig.lift) * t;
        }
        BodyPart::Arms => {
            for index in 0..2 {
                rig.shoulders[index] = mix(rig.shoulders[index], other.shoulders[index], t);
                rig.elbows[index] = mix(rig.elbows[index], other.elbows[index], t);
                rig.hands[index] = mix(rig.hands[index], other.hands[index], t);
            }
        }
        BodyPart::Head => {
            rig.neck = mix(rig.neck, other.neck, t);
            rig.head = mix(rig.head, other.head, t);
        }
    }
}

/// Compone un rig mezclando capas: para cada parte se usa el rig de esa capa
/// con su peso.
pub fn blend_layers(base: &PlayerRig, layers: &[PlayerRig; 4], weights: LayerWeights) -> PlayerRig {
    let mut rig = *base;
    for part in BodyPart::ALL {
        let weight = weights.get(part);
        if weight > 0.0 {
            blend_part(&mut rig, &layers[part.index()], part, weight);
        }
    }
    rig
}

// ---------------------------------------------------------------------------
// Fintas (FEINT_KIND_*)
// ---------------------------------------------------------------------------

/// Catálogo de fintas, alineado con los `FEINT_KIND_*` de PES (M4, M7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeintKind {
    /// Amague de cuerpo: el torso va a un lado y el balón se va al otro.
    BodyFeint,
    /// Paso por encima del balón.
    StepOver,
    /// Flip-flap: amaga hacia afuera y se va hacia adentro.
    FlipFlap,
    /// Ruleta: gira sobre el balón.
    Roulette,
    /// Arrastre atrás.
    DragBack,
    /// Elástico: enganche corto de un lado al otro.
    Elastico,
}

impl FeintKind {
    pub const ALL: [FeintKind; 6] = [
        FeintKind::BodyFeint,
        FeintKind::StepOver,
        FeintKind::FlipFlap,
        FeintKind::Roulette,
        FeintKind::DragBack,
        FeintKind::Elastico,
    ];

    /// Duración del gesto en segundos.
    pub fn duration(self) -> f32 {
        match self {
            FeintKind::BodyFeint => 0.45,
            FeintKind::StepOver => 0.50,
            FeintKind::FlipFlap => 0.60,
            FeintKind::Roulette => 0.75,
            FeintKind::DragBack => 0.40,
            FeintKind::Elastico => 0.55,
        }
    }

    /// Amplitud del gesto: cuánto mueve la pierna y el torso.
    pub fn intensity(self) -> f32 {
        match self {
            FeintKind::BodyFeint => 0.60,
            FeintKind::StepOver => 1.00,
            FeintKind::FlipFlap => 0.90,
            FeintKind::Roulette => 0.80,
            FeintKind::DragBack => 0.55,
            FeintKind::Elastico => 0.85,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FeintKind::BodyFeint => "Amague de cuerpo",
            FeintKind::StepOver => "Paso por encima",
            FeintKind::FlipFlap => "Flip-flap",
            FeintKind::Roulette => "Ruleta",
            FeintKind::DragBack => "Arrastre atrás",
            FeintKind::Elastico => "Elástico",
        }
    }

    /// Nombre estable en ASCII (capturas y tests).
    pub fn slug(self) -> &'static str {
        match self {
            FeintKind::BodyFeint => "body_feint",
            FeintKind::StepOver => "step_over",
            FeintKind::FlipFlap => "flip_flap",
            FeintKind::Roulette => "roulette",
            FeintKind::DragBack => "drag_back",
            FeintKind::Elastico => "elastico",
        }
    }
}

/// Finta en curso: tipo, avance 0..1 y lado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeintMotion {
    pub kind: FeintKind,
    /// Avance del gesto 0..1.
    pub progress: f32,
    /// Lado del gesto (-1 izquierda, 1 derecha).
    pub side: f32,
}

impl FeintMotion {
    pub fn new(kind: FeintKind, side: f32) -> Self {
        Self {
            kind,
            progress: 0.0,
            side: if side.is_finite() { side.clamp(-1.0, 1.0) } else { 0.0 },
        }
    }

    /// Finta en un instante dado (capturas de QA y tests).
    pub fn at(kind: FeintKind, side: f32, progress: f32) -> Self {
        let mut motion = Self::new(kind, side);
        motion.progress = clamp01(progress);
        motion
    }

    /// Avanza el gesto `dt` segundos.
    pub fn advance(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 {
            self.progress = (self.progress + dt / self.kind.duration().max(1e-3)).min(1.0);
        }
    }

    pub fn done(&self) -> bool {
        self.progress >= 1.0
    }

    /// Peso de la capa: entra en el primer cuarto y sale en el último.
    pub fn weight(&self) -> f32 {
        let progress = clamp01(self.progress);
        smoothstep(0.0, 0.25, progress) * (1.0 - smoothstep(0.75, 1.0, progress))
    }

    /// Impulso del gesto: pico a mitad de la finta.
    pub fn drive(&self) -> f32 {
        (PI * clamp01(self.progress)).sin().max(0.0)
    }
}

/// Rig del gesto de finta: amague del tren superior con la pierna que acompaña.
///
/// La capa se mezcla después por partes (ver [`blend_layers`]), así que este rig
/// describe el gesto completo en su punto más expresivo y el peso de la capa
/// decide cuánto entra.
pub fn feint_rig(base: &PlayerRig, feint: &FeintMotion) -> PlayerRig {
    let mut rig = *base;
    let drive = feint.drive();
    let intensity = feint.kind.intensity();
    let side = if feint.side.is_finite() {
        feint.side.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let lead = if side >= 0.0 { 1usize } else { 0 };
    // Fase del gesto: amague (entra) y salida (explota al otro lado).
    let wind = smoothstep(0.0, 0.45, feint.progress);
    let burst = smoothstep(0.50, 0.85, feint.progress) * (1.0 - smoothstep(0.85, 1.0, feint.progress));

    // Torso: se va al lado del amague y corrige al salir.
    let twist = side * (0.06 * wind - 0.10 * burst) * intensity;
    rig.pelvis = rig.pelvis + Vec3::new(-0.02 * wind * intensity, twist * 0.4, -0.03 * wind);
    rig.chest = rig.chest
        + Vec3::new(
            0.03 * wind * intensity,
            twist,
            -0.02 * wind + 0.02 * burst,
        );

    // Brazos: el del lado del amague abre; el otro cruza el cuerpo.
    for index in 0..2 {
        let sign = if index == 0 { -1.0 } else { 1.0 };
        let open = if index == lead { 1.0 } else { -0.6 };
        rig.elbows[index] = rig.elbows[index]
            + Vec3::new(0.05 * drive, sign * 0.10 * open * drive, 0.10 * open * drive);
        rig.hands[index] = rig.hands[index]
            + Vec3::new(
                0.10 * drive,
                sign * 0.16 * open * drive,
                0.14 * open * drive,
            );
    }

    // Cabeza: mira al lado del amague y corrige al salir.
    rig.head = rig.head
        + Vec3::new(
            0.0,
            side * (0.10 * wind - 0.06 * burst) * intensity,
            0.01 * drive,
        );
    rig.neck = rig.neck + Vec3::new(0.0, side * (0.04 * wind - 0.02 * burst), 0.0);

    // Pierna del amague: pasa por encima del balón (sube la rodilla y cruza).
    let swing = drive * (0.5 + 0.5 * intensity);
    rig.feet[lead] = rig.feet[lead] + Vec3::new(0.16 * swing, -side * 0.10 * swing, 0.20 * swing);
    rig.knees[lead] =
        rig.knees[lead] + Vec3::new(0.10 * swing, -side * 0.05 * swing, 0.12 * swing);
    rig.contact[lead] *= 1.0 - 0.8 * drive;
    rig
}

// ---------------------------------------------------------------------------
// Composición
// ---------------------------------------------------------------------------

/// Aplica el gesto del clip de locomoción (brazos de equilibrio, protección
/// del balón y mirada) sobre el rig de marcha.
fn apply_locomotion_gesture(rig: &mut PlayerRig, state: LocomotionState, gait: &GaitInput) {
    let gesture = state.gesture();
    let ball_side = if gait.ball.y >= 0.0 { 1.0 } else { -1.0 };
    for index in 0..2 {
        let sign = if index == 0 { -1.0 } else { 1.0 };
        // Con balón, el brazo del lado de la pelota protege y el otro compensa.
        let shield = gesture.shield * if sign == ball_side { 1.0 } else { -0.5 };
        rig.hands[index] = rig.hands[index]
            + Vec3::new(
                0.02 * gesture.arm_balance,
                sign * 0.05 * gesture.arm_balance + 0.04 * shield,
                0.02 + 0.05 * gesture.arm_balance + 0.03 * shield,
            );
        rig.elbows[index] = rig.elbows[index]
            + Vec3::new(
                0.0,
                sign * 0.02 * gesture.arm_balance + 0.02 * shield,
                0.01 * gesture.arm_balance,
            );
    }
    // Torso: se abre para proteger el balón del rival.
    rig.chest = rig.chest
        + Vec3::new(-0.01 * gesture.shield, ball_side * 0.03 * gesture.shield, 0.0);
    // Cabeza: sigue al balón cuando lo lleva.
    let to_ball = Vec2::new(gait.ball.x, gait.ball.y).normalized_or(Vec2::new(1.0, 0.0));
    rig.head = rig.head
        + Vec3::new(
            0.01 * gesture.head_lead,
            to_ball.y.clamp(-1.0, 1.0) * 0.03 * gesture.head_lead,
            0.0,
        );
}

/// Rig del cuadro compuesto por capas.
///
/// Parte de la marcha + acción de [`rig_for`] (que ya respeta el apoyo de los
/// pies), le suma el gesto del clip de la matriz de locomoción y, si hay una
/// finta en curso, la mezcla por partes con su peso. Las acciones siguen
/// mandando: una finta no cancela un remate o una estirada.
pub fn layered_rig(pose: SimPose, gait: &GaitInput, feint: Option<&FeintMotion>) -> PlayerRig {
    let mut rig = rig_for(pose, gait);
    apply_locomotion_gesture(&mut rig, LocomotionState::from_gait(gait), gait);
    if let Some(feint) = feint {
        let target = feint_rig(&rig, feint);
        let weight = feint.weight();
        if weight > 0.0 {
            let weights = LayerWeights {
                legs: weight * 0.35,
                torso: weight,
                arms: weight,
                head: weight * 0.8,
            };
            let layers = [target; 4];
            rig = blend_layers(&rig, &layers, weights);
        }
    }
    rig
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_model::{player_mesh, PlayerBuild, PlayerDetail};
    use rb_render::Color;

    const SKIN: Color = Color::rgb(196, 146, 106);

    fn gait(speed: f32, has_ball: bool) -> GaitInput {
        GaitInput {
            speed,
            max_speed: 8.0,
            phase: 1.1,
            ball: if has_ball {
                Vec2::new(0.4, 0.05)
            } else {
                Vec2::new(20.0, 0.0)
            },
            dribble_phase: 1.3,
            ..GaitInput::default()
        }
    }

    #[test]
    fn locomotion_matrix_covers_four_speeds_times_ball() {
        assert_eq!(LocomotionState::all().len(), LocomotionState::CLIPS);
        let mut indices: Vec<usize> = LocomotionState::all()
            .iter()
            .map(|state| state.clip_index())
            .collect();
        indices.sort_unstable();
        indices.dedup();
        assert_eq!(indices, (0..LocomotionState::CLIPS).collect::<Vec<_>>());
        // La clasificación por velocidad respeta los umbrales.
        assert_eq!(LocomotionSpeed::from_speed(0.5, 8.0), LocomotionSpeed::Walk);
        assert_eq!(LocomotionSpeed::from_speed(2.5, 8.0), LocomotionSpeed::Slow);
        assert_eq!(LocomotionSpeed::from_speed(4.5, 8.0), LocomotionSpeed::Normal);
        assert_eq!(LocomotionSpeed::from_speed(7.5, 8.0), LocomotionSpeed::Dash);
        // Valores raros no rompen la clasificación.
        assert_eq!(LocomotionSpeed::from_speed(f32::NAN, 8.0), LocomotionSpeed::Walk);
        // El estado lee el balón cercano del gait.
        assert!(LocomotionState::from_gait(&gait(5.0, true)).has_ball);
        assert!(!LocomotionState::from_gait(&gait(5.0, false)).has_ball);
    }

    #[test]
    fn every_locomotion_clip_has_its_own_gesture() {
        let gestures: Vec<LocomotionGesture> = LocomotionState::all()
            .iter()
            .map(|state| state.gesture())
            .collect();
        for i in 0..gestures.len() {
            for j in (i + 1)..gestures.len() {
                assert_ne!(gestures[i], gestures[j], "clips {i} y {j} iguales");
            }
        }
        // Con balón se protege más y se mira más al balón que sin balón.
        for speed in LocomotionSpeed::ALL {
            let with = LocomotionState {
                speed,
                has_ball: true,
            }
            .gesture();
            let without = LocomotionState {
                speed,
                has_ball: false,
            }
            .gesture();
            assert!(with.shield > without.shield);
            assert!(with.head_lead > without.head_lead);
        }
        // A más velocidad, más apertura de brazos.
        for has_ball in [false, true] {
            let mut previous = 0.0;
            for speed in LocomotionSpeed::ALL {
                let gesture = LocomotionState { speed, has_ball }.gesture();
                assert!(gesture.arm_balance > previous);
                previous = gesture.arm_balance;
            }
        }
    }

    #[test]
    fn blend_part_only_touches_its_own_joints() {
        let base = rig_for(SimPose::Run, &gait(6.0, false));
        let mut other = base;
        other.head = other.head + Vec3::new(0.5, 0.5, 0.5);
        other.chest = other.chest + Vec3::new(0.4, 0.0, 0.4);
        other.hands[0] = other.hands[0] + Vec3::new(0.3, 0.3, 0.3);
        other.feet[0] = other.feet[0] + Vec3::new(0.2, 0.0, 0.2);
        for part in BodyPart::ALL {
            let mut rig = base;
            blend_part(&mut rig, &other, part, 1.0);
            match part {
                BodyPart::Legs => {
                    assert_eq!(rig.feet[0], other.feet[0]);
                    assert_eq!(rig.hands, base.hands);
                    assert_eq!(rig.head, base.head);
                    assert_eq!(rig.chest, base.chest);
                }
                BodyPart::Torso => {
                    assert_eq!(rig.chest, other.chest);
                    assert_eq!(rig.hands, base.hands);
                    assert_eq!(rig.head, base.head);
                    assert_eq!(rig.feet, base.feet);
                }
                BodyPart::Arms => {
                    assert_eq!(rig.hands, other.hands);
                    assert_eq!(rig.head, base.head);
                    assert_eq!(rig.feet, base.feet);
                    assert_eq!(rig.chest, base.chest);
                }
                BodyPart::Head => {
                    assert_eq!(rig.head, other.head);
                    assert_eq!(rig.hands, base.hands);
                    assert_eq!(rig.feet, base.feet);
                    assert_eq!(rig.chest, base.chest);
                }
            }
        }
    }

    #[test]
    fn blend_endpoints_are_exact_and_midpoints_in_between() {
        let base = rig_for(SimPose::Run, &gait(5.0, true));
        let mut other = base;
        other.head = other.head + Vec3::new(0.6, 0.0, 0.3);
        // t = 0 deja el rig intacto; t = 1 es exactamente la otra capa.
        let mut untouched = base;
        blend_part(&mut untouched, &other, BodyPart::Head, 0.0);
        assert_eq!(untouched, base);
        let mut full = base;
        blend_part(&mut full, &other, BodyPart::Head, 1.0);
        assert_eq!(full.head, other.head);
        // t intermedio queda entre las dos.
        let mut half = base;
        blend_part(&mut half, &other, BodyPart::Head, 0.5);
        assert!(half.head.z > base.head.z && half.head.z < other.head.z);
        // Pesos fuera de rango o no finitos se acotan.
        let mut clamped = base;
        blend_part(&mut clamped, &other, BodyPart::Head, f32::NAN);
        assert_eq!(clamped, base);
    }

    #[test]
    fn blend_layers_composes_each_part_with_its_weight() {
        let base = rig_for(SimPose::Run, &gait(5.0, false));
        let mut layers = [base; 4];
        for (index, part) in BodyPart::ALL.iter().enumerate() {
            match part {
                BodyPart::Legs => layers[index].feet[0] = layers[index].feet[0] + Vec3::new(0.0, 0.0, 1.0),
                BodyPart::Torso => layers[index].chest = layers[index].chest + Vec3::new(1.0, 0.0, 0.0),
                BodyPart::Arms => layers[index].hands[1] = layers[index].hands[1] + Vec3::new(0.0, 1.0, 0.0),
                BodyPart::Head => layers[index].head = layers[index].head + Vec3::new(0.0, 0.0, 1.0),
            }
        }
        let composed = blend_layers(&base, &layers, LayerWeights::all(1.0));
        assert_eq!(composed.feet[0], layers[0].feet[0]);
        assert_eq!(composed.chest, layers[1].chest);
        assert_eq!(composed.hands[1], layers[2].hands[1]);
        assert_eq!(composed.head, layers[3].head);
        // Con peso 0 no se aplica ninguna capa.
        assert_eq!(blend_layers(&base, &layers, LayerWeights::all(0.0)), base);
    }

    #[test]
    fn feint_weight_rises_and_falls() {
        let weight = |progress| FeintMotion::at(FeintKind::StepOver, 1.0, progress).weight();
        assert_eq!(weight(0.0), 0.0);
        assert_eq!(weight(1.0), 0.0);
        assert!(weight(0.30) > 0.9);
        assert!(weight(0.15) > weight(0.05));
        assert!(weight(0.85) < weight(0.60));
        // El impulso tiene un pico a mitad de gesto.
        let drive = |progress| FeintMotion::at(FeintKind::StepOver, 1.0, progress).drive();
        assert!(drive(0.5) > drive(0.1));
        assert!(drive(0.5) > drive(0.9));
    }

    #[test]
    fn every_feint_kind_is_distinct_and_deterministic() {
        let base = rig_for(SimPose::Run, &gait(4.0, true));
        let rigs: Vec<PlayerRig> = FeintKind::ALL
            .iter()
            .map(|kind| feint_rig(&base, &FeintMotion::at(*kind, 1.0, 0.5)))
            .collect();
        for i in 0..rigs.len() {
            for j in (i + 1)..rigs.len() {
                assert_ne!(rigs[i], rigs[j], "fintas {i} y {j} iguales");
            }
        }
        // Determinista: misma entrada, mismo rig.
        let once = feint_rig(&base, &FeintMotion::at(FeintKind::Roulette, -1.0, 0.4));
        let twice = feint_rig(&base, &FeintMotion::at(FeintKind::Roulette, -1.0, 0.4));
        assert_eq!(once, twice);
        // El lado del gesto importa.
        assert_ne!(
            feint_rig(&base, &FeintMotion::at(FeintKind::StepOver, 1.0, 0.5)),
            feint_rig(&base, &FeintMotion::at(FeintKind::StepOver, -1.0, 0.5))
        );
    }

    #[test]
    fn locomotion_gesture_changes_upper_body_only() {
        // El gesto del clip (brazos de equilibrio, protección, mirada) no
        // mueve las piernas: el apoyo plantado sigue siendo el de la marcha.
        let carrying = gait(5.0, true);
        let base = rig_for(SimPose::Run, &carrying);
        let mut gesturing = base;
        apply_locomotion_gesture(
            &mut gesturing,
            LocomotionState::from_gait(&carrying),
            &carrying,
        );
        assert_eq!(gesturing.feet, base.feet);
        assert_eq!(gesturing.knees, base.knees);
        assert_eq!(gesturing.hips, base.hips);
        assert_ne!(gesturing.hands, base.hands);
        assert_ne!(gesturing.chest, base.chest);
        assert_ne!(gesturing.head, base.head);
        // Con balón el gesto es más marcado que sin balón.
        let moving = gait(5.0, false);
        let mut moving_rig = rig_for(SimPose::Run, &moving);
        let mut carrying_rig = rig_for(SimPose::Run, &carrying);
        apply_locomotion_gesture(&mut moving_rig, LocomotionState::from_gait(&moving), &moving);
        apply_locomotion_gesture(
            &mut carrying_rig,
            LocomotionState::from_gait(&carrying),
            &carrying,
        );
        let moved = (carrying_rig.chest - rig_for(SimPose::Run, &carrying).chest).length();
        let plain = (moving_rig.chest - rig_for(SimPose::Run, &moving).chest).length();
        assert!(moved > plain, "protección {moved} vs {plain}");
    }

    #[test]
    fn layered_feint_blends_without_jumps() {
        let gait = gait(4.0, true);
        let mut previous = layered_rig(SimPose::Run, &gait, None);
        for step in 1..=40 {
            let feint = FeintMotion::at(FeintKind::FlipFlap, 1.0, step as f32 / 40.0);
            let current = layered_rig(SimPose::Run, &gait, Some(&feint));
            for (a, b) in [
                (previous.head, current.head),
                (previous.hands[0], current.hands[0]),
                (previous.hands[1], current.hands[1]),
                (previous.chest, current.chest),
                (previous.feet[0], current.feet[0]),
            ] {
                assert!((b - a).length() < 0.35, "salto de {a:?} a {b:?} en {step}");
            }
            previous = current;
        }
    }

    #[test]
    fn layered_rig_is_deterministic() {
        let gait = gait(6.0, true);
        let feint = FeintMotion::at(FeintKind::Elastico, -1.0, 0.45);
        let once = layered_rig(SimPose::Sprint, &gait, Some(&feint));
        let twice = layered_rig(SimPose::Sprint, &gait, Some(&feint));
        assert_eq!(once, twice);
    }

    #[test]
    fn layered_rig_fits_the_triangle_budget() {
        // La animación en capas no puede romper el presupuesto de triángulos:
        // 8 clips de locomoción x 6 fintas x 2 niveles de detalle.
        for state in LocomotionState::all() {
            let gait = gait(state.speed.speed_fraction() * 8.0, state.has_ball);
            for kind in FeintKind::ALL {
                for progress in [0.0f32, 0.5, 1.0] {
                    let feint = FeintMotion::at(kind, 1.0, progress);
                    let rig = layered_rig(SimPose::Run, &gait, Some(&feint));
                    for detail in [PlayerDetail::Low, PlayerDetail::High] {
                        let mesh = player_mesh(
                            &rig,
                            Color::RED,
                            SKIN,
                            &PlayerBuild::neutral(),
                            detail,
                        );
                        let limit = if detail == PlayerDetail::High { 1800 } else { 620 };
                        assert!(
                            mesh.triangle_count() <= limit,
                            "{:?} {:?} {:?}: {} triángulos",
                            state,
                            kind,
                            detail,
                            mesh.triangle_count()
                        );
                        assert!(mesh.is_valid());
                    }
                }
            }
        }
    }
}
