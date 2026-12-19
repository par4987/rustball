//! Festejo de gol realista: contexto del gol, animación del goleador,
//! compañeros cercanos que se acercan a abrazar y dirección de cámara
//! estilo transmisión.
//!
//! Todo es **determinista y sin estado**: cada pieza se parametriza por el
//! tiempo y por los datos del momento del gol (situación, posiciones), así que
//! el mismo cuadro produce siempre el mismo resultado y se puede testear sin
//! abrir ventana.
//!
//! La escena de un festejo se arma en tres capas:
//! 1. [`GoalSituation`] clasifica el gol (empate, victoria agónica, en contra,
//!    del arquero, primer gol, penal) y de ahí sale la animación del goleador.
//! 2. [`CelebrationPlan`] elige los compañeros que estaban cerca de la jugada y
//!    les da un lugar y un tiempo de llegada alrededor del goleador.
//! 3. [`CelebrationPlan::camera_at`] dirige la cámara broadcast: plano del
//!    goleador, plano del grupo, tribuna y corte a la repetición.

use std::f32::consts::PI;

use rb_core::math::Vec2;

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::pitch::{Camera, Vec3};
use rb_core::geometry::PitchGeometry;
use crate::presentation::CelebrationPose;
use crate::text;

// ---------------------------------------------------------------------------
// Utilidades numéricas
// ---------------------------------------------------------------------------

/// Acota a `0..1`; un valor no finito cae a 0.
fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Tiempo saneado: negativo o no finito => 0.
fn non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// Curva suave `0..1` para que las animaciones no corten en seco.
fn smooth(t: f32) -> f32 {
    let t = unit(t);
    t * t * (3.0 - 2.0 * t)
}

/// Interpola dos escalares con `t` recortado.
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * unit(t)
}

/// Punto saneado y acotado a la cancha; un valor no finito cae al centro.
fn pitch_point(point: Vec2, pitch: PitchGeometry) -> Vec2 {
    if point.is_finite() {
        Vec2::new(
            point.x.clamp(0.0, pitch.length),
            point.y.clamp(0.0, pitch.width),
        )
    } else {
        pitch.center()
    }
}

/// Centro de la cancha.
fn pitch_center(pitch: PitchGeometry) -> Vec2 {
    pitch.center()
}

/// Dirección desde `point` hacia el centro de la cancha.
fn toward_center(point: Vec2, pitch: PitchGeometry) -> Vec2 {
    (pitch_center(pitch) - point).normalized_or(Vec2::new(0.0, 1.0))
}

/// Esquina más cercana a `point` (a donde se corre a festejar).
fn corner_direction(point: Vec2, pitch: PitchGeometry) -> Vec2 {
    let point = pitch_point(point, pitch);
    let corner = Vec2::new(
        if point.x < pitch.length * 0.5 {
            0.0
        } else {
            pitch.length
        },
        if point.y < pitch.width * 0.5 {
            0.0
        } else {
            pitch.width
        },
    );
    (corner - point).normalized_or(Vec2::new(0.0, -1.0))
}

/// Ojo de cámara dentro de la cancha ampliada: las cámaras de transmisión
/// viven en la banda, no en la tribuna.
fn clamp_eye(point: Vec2, pitch: PitchGeometry) -> Vec2 {
    Vec2::new(
        point.x.clamp(-5.0, pitch.length + 5.0),
        point.y.clamp(-5.0, pitch.width + 5.0),
    )
}

/// Cámara de presentación: mira `focus` desde `direction * radius`, a `height`
/// metros, apuntando a la altura `target_height`.
fn look_camera(
    focus: Vec2,
    direction: Vec2,
    radius: f32,
    height: f32,
    target_height: f32,
    fov_deg: f32,
    pitch: PitchGeometry,
) -> Camera {
    let focus = pitch_point(focus, pitch);
    let direction = direction.normalized_or(Vec2::new(0.0, 1.0));
    let radius = if radius.is_finite() {
        radius.clamp(4.0, 30.0)
    } else {
        12.0
    };
    let height = if height.is_finite() {
        height.clamp(1.2, 16.0)
    } else {
        4.0
    };
    let target_height = if target_height.is_finite() {
        target_height.clamp(0.2, 3.0)
    } else {
        1.0
    };
    let fov = if fov_deg.is_finite() {
        fov_deg.clamp(20.0, 70.0)
    } else {
        38.0
    };
    let eye = clamp_eye(focus + direction * radius, pitch);
    Camera::in_pitch(
        pitch,
        Vec3::new(eye.x, eye.y, height),
        Vec3::new(focus.x, focus.y, target_height),
        fov.to_radians(),
    )
}

// ---------------------------------------------------------------------------
// Contexto del gol
// ---------------------------------------------------------------------------

/// Datos del gol que definen qué festejo corresponde.
///
/// Es una foto del momento: quién convirtió, cómo y qué significaba el gol
/// para el marcador. La escena elige la animación a partir de esto, sin RNG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GoalFacts {
    /// El gol fue en contra (lo hizo un jugador del equipo que lo recibe).
    pub own_goal: bool,
    /// El autor es arquero.
    pub goalkeeper: bool,
    /// El gol vino de un penal.
    pub penalty: bool,
    /// Es el primer gol del partido.
    pub first_goal: bool,
    /// El gol empata el marcador.
    pub equalizer: bool,
    /// Es el gol de la victoria sobre el final (últimos minutos).
    pub late_winner: bool,
}

/// Situación del gol que elige el festejo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalSituation {
    /// Primer gol del partido.
    Opener,
    /// Gol que empata.
    Equalizer,
    /// Gol de la victoria en el final.
    LateWinner,
    /// Gol en contra.
    OwnGoal,
    /// Gol del arquero.
    Goalkeeper,
    /// Gol de penal.
    Penalty,
    /// Gol corriente, sin contexto especial.
    Routine,
}

impl GoalSituation {
    /// Todas las variantes, para recorrerlas en tests o en capturas de QA.
    pub const ALL: [GoalSituation; 7] = [
        GoalSituation::Opener,
        GoalSituation::Equalizer,
        GoalSituation::LateWinner,
        GoalSituation::OwnGoal,
        GoalSituation::Goalkeeper,
        GoalSituation::Penalty,
        GoalSituation::Routine,
    ];

    /// Clasifica un gol. El orden es de más específico a más general: un gol en
    /// contra de un arquero desde el fondo, en el final y de penal se cuenta
    /// como gol en contra (lo raro manda), y un penal del primer gol se cuenta
    /// como penal.
    pub fn from_facts(facts: GoalFacts) -> Self {
        if facts.own_goal {
            GoalSituation::OwnGoal
        } else if facts.goalkeeper {
            GoalSituation::Goalkeeper
        } else if facts.penalty {
            GoalSituation::Penalty
        } else if facts.late_winner {
            GoalSituation::LateWinner
        } else if facts.equalizer {
            GoalSituation::Equalizer
        } else if facts.first_goal {
            GoalSituation::Opener
        } else {
            GoalSituation::Routine
        }
    }

    /// Datos representativos de la situación (QA, capturas y tests).
    pub fn example_facts(self) -> GoalFacts {
        match self {
            GoalSituation::Opener => GoalFacts {
                first_goal: true,
                ..GoalFacts::default()
            },
            GoalSituation::Equalizer => GoalFacts {
                equalizer: true,
                ..GoalFacts::default()
            },
            GoalSituation::LateWinner => GoalFacts {
                late_winner: true,
                ..GoalFacts::default()
            },
            GoalSituation::OwnGoal => GoalFacts {
                own_goal: true,
                ..GoalFacts::default()
            },
            GoalSituation::Goalkeeper => GoalFacts {
                goalkeeper: true,
                ..GoalFacts::default()
            },
            GoalSituation::Penalty => GoalFacts {
                penalty: true,
                ..GoalFacts::default()
            },
            GoalSituation::Routine => GoalFacts::default(),
        }
    }

    /// Animación del goleador para esta situación.
    pub fn move_for(self) -> CelebrationMove {
        match self {
            GoalSituation::Opener => CelebrationMove::ArmsOpen,
            GoalSituation::Equalizer => CelebrationMove::Fists,
            GoalSituation::LateWinner => CelebrationMove::CornerRun,
            GoalSituation::OwnGoal => CelebrationMove::Hug,
            GoalSituation::Goalkeeper => CelebrationMove::KneeSlide,
            GoalSituation::Penalty => CelebrationMove::Jump,
            GoalSituation::Routine => CelebrationMove::ArmsOpen,
        }
    }

    /// Duración del festejo en segundos (entre 2 y 4, como en una transmisión).
    pub fn duration(self) -> f32 {
        match self {
            GoalSituation::Opener => 3.2,
            GoalSituation::Equalizer => 3.0,
            GoalSituation::LateWinner => 3.8,
            GoalSituation::OwnGoal => 2.8,
            GoalSituation::Goalkeeper => 3.4,
            GoalSituation::Penalty => 3.0,
            GoalSituation::Routine => 2.9,
        }
    }

    /// Etiqueta corta para el cartel del festejo.
    pub fn label(self) -> &'static str {
        match self {
            GoalSituation::Opener => "PRIMER GOL",
            GoalSituation::Equalizer => "GOL DEL EMPATE",
            GoalSituation::LateWinner => "GOL AGÓNICO",
            GoalSituation::OwnGoal => "GOL EN CONTRA",
            GoalSituation::Goalkeeper => "GOL DEL ARQUERO",
            GoalSituation::Penalty => "DE PENAL",
            GoalSituation::Routine => "GOL",
        }
    }

    /// Identificador estable para nombres de archivo (capturas de QA).
    pub fn slug(self) -> &'static str {
        match self {
            GoalSituation::Opener => "opener",
            GoalSituation::Equalizer => "equalizer",
            GoalSituation::LateWinner => "late_winner",
            GoalSituation::OwnGoal => "own_goal",
            GoalSituation::Goalkeeper => "goalkeeper",
            GoalSituation::Penalty => "penalty",
            GoalSituation::Routine => "routine",
        }
    }
}

// ---------------------------------------------------------------------------
// Animación del goleador
// ---------------------------------------------------------------------------

/// Animación del goleador durante el festejo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CelebrationMove {
    /// Brazos abiertos, trotando corto y mirando a la tribuna.
    ArmsOpen,
    /// Puños apretados, saltando y bombeando los brazos.
    Fists,
    /// Deslizamiento de rodillas: frena, se tira y se desliza.
    KneeSlide,
    /// Corre hacia el banderín del córner.
    CornerRun,
    /// Salto vertical con los brazos arriba.
    Jump,
    /// Abrazo con los compañeros que llegaron.
    Hug,
}

impl CelebrationMove {
    /// Todas las variantes.
    pub const ALL: [CelebrationMove; 6] = [
        CelebrationMove::ArmsOpen,
        CelebrationMove::Fists,
        CelebrationMove::KneeSlide,
        CelebrationMove::CornerRun,
        CelebrationMove::Jump,
        CelebrationMove::Hug,
    ];

    /// Nombre legible (HUD / menú).
    pub fn label(self) -> &'static str {
        match self {
            CelebrationMove::ArmsOpen => "Brazos abiertos",
            CelebrationMove::Fists => "Puños",
            CelebrationMove::KneeSlide => "De rodillas",
            CelebrationMove::CornerRun => "Al banderín",
            CelebrationMove::Jump => "Salto",
            CelebrationMove::Hug => "Abrazo",
        }
    }
}

/// Pose completa de un festejo: lo que necesita el rig 3D para armar las
/// articulaciones, más el gesto de brazos y la altura del cuerpo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CelebrationAnim {
    /// Pose base (desplazamiento, salto, brazos arriba, orientación).
    pub pose: CelebrationPose,
    /// Brazos abiertos a los costados 0..1.
    pub arms_wide: f32,
    /// Brazos hacia adelante 0..1 (abrazo).
    pub arms_forward: f32,
    /// Agachado 0..1 (deslizamiento de rodillas).
    pub crouch: f32,
}

impl CelebrationAnim {
    /// Pose neutra: de pie, brazos bajos, sin desplazamiento.
    pub fn neutral() -> Self {
        Self {
            pose: CelebrationPose {
                offset: Vec2::ZERO,
                hop: 0.0,
                arm_raise: 0.2,
                facing: Vec2::new(0.0, -1.0),
                lean: 0.0,
                stride: 0.12,
            },
            arms_wide: 0.0,
            arms_forward: 0.0,
            crouch: 0.0,
        }
    }

    /// Todos los campos finitos y en rango: la pose no deforma al jugador.
    pub fn is_sane(&self) -> bool {
        let pose = &self.pose;
        pose.offset.is_finite()
            && pose.hop.is_finite()
            && (0.0..=1.0).contains(&pose.hop)
            && pose.arm_raise.is_finite()
            && (0.0..=1.0).contains(&pose.arm_raise)
            && pose.facing.is_finite()
            && (pose.facing.length() - 1.0).abs() < 1e-3
            && pose.lean.is_finite()
            && (-1.0..=1.0).contains(&pose.lean)
            && pose.stride.is_finite()
            && (0.0..=1.0).contains(&pose.stride)
            && self.arms_wide.is_finite()
            && (0.0..=1.0).contains(&self.arms_wide)
            && self.arms_forward.is_finite()
            && (0.0..=1.0).contains(&self.arms_forward)
            && self.crouch.is_finite()
            && (0.0..=1.0).contains(&self.crouch)
    }

    /// Mezcla dos poses (`t = 0` deja `self`, `t = 1` deja `other`).
    pub fn blend(self, other: Self, t: f32) -> Self {
        let t = unit(t);
        Self {
            pose: CelebrationPose {
                offset: self.pose.offset.lerp(other.pose.offset, t),
                hop: mix(self.pose.hop, other.pose.hop, t),
                arm_raise: mix(self.pose.arm_raise, other.pose.arm_raise, t),
                facing: self
                    .pose
                    .facing
                    .lerp(other.pose.facing, t)
                    .normalized_or(Vec2::new(0.0, -1.0)),
                lean: mix(self.pose.lean, other.pose.lean, t),
                stride: mix(self.pose.stride, other.pose.stride, t),
            },
            arms_wide: mix(self.arms_wide, other.arms_wide, t),
            arms_forward: mix(self.arms_forward, other.arms_forward, t),
            crouch: mix(self.crouch, other.crouch, t),
        }
    }
}

impl Default for CelebrationAnim {
    fn default() -> Self {
        Self::neutral()
    }
}

/// Animación del goleador en un instante.
///
/// `toward` es la dirección de referencia (hacia dónde corre o mira): en una
/// corrida al banderín apunta a la esquina más cercana; en el resto se usa sólo
/// para orientar el gesto. Función pura: mismo `(movimiento, tiempo, índice,
/// toward)` da siempre la misma pose, sin RNG ni acumuladores.
pub fn move_animation(
    movement: CelebrationMove,
    time: f32,
    index: u32,
    toward: Vec2,
) -> CelebrationAnim {
    let time = non_negative(time);
    let phase = index as f32 * 0.61;
    let toward = toward.normalized_or(Vec2::new(0.0, -1.0));
    let raw = match movement {
        CelebrationMove::ArmsOpen => {
            let sway = (time * 1.7 + phase).sin();
            CelebrationAnim {
                pose: CelebrationPose {
                    offset: Vec2::new(0.45 * sway, 0.18 * (time * 1.1 + phase).cos()),
                    hop: 0.12 + 0.10 * (time * 3.2 + phase).sin().abs(),
                    arm_raise: 0.68 + 0.08 * sway,
                    facing: toward,
                    lean: -0.18 + 0.08 * sway,
                    stride: 0.22,
                },
                arms_wide: 1.0,
                arms_forward: 0.0,
                crouch: 0.0,
            }
        }
        CelebrationMove::Fists => {
            let pump = (time * 6.0 + phase).sin();
            CelebrationAnim {
                pose: CelebrationPose {
                    offset: Vec2::new(0.12 * pump, 0.0),
                    hop: 0.18 + 0.14 * (time * 5.0 + phase).sin().abs(),
                    arm_raise: 0.82 + 0.10 * pump,
                    facing: toward,
                    lean: 0.10 * pump,
                    stride: 0.12,
                },
                arms_wide: 0.25,
                arms_forward: 0.25,
                crouch: 0.0,
            }
        }
        CelebrationMove::KneeSlide => {
            // Se frena y se desliza: arranca corriendo y termina de rodillas.
            let slide = 1.0 - (1.0 - unit(time / 1.4)).powi(2);
            let wobble = (time * 2.4 + phase).sin();
            CelebrationAnim {
                pose: CelebrationPose {
                    offset: toward * (3.6 * slide),
                    hop: 0.0,
                    arm_raise: 0.80 + 0.12 * wobble.abs(),
                    facing: toward,
                    lean: -0.75 - 0.10 * wobble,
                    stride: 1.0 - smooth(time / 0.5),
                },
                arms_wide: 0.55,
                arms_forward: 0.0,
                crouch: 0.65 + 0.30 * slide,
            }
        }
        CelebrationMove::CornerRun => {
            let run = smooth(time / 2.2);
            CelebrationAnim {
                pose: CelebrationPose {
                    offset: toward * (6.0 * run),
                    hop: 0.10 + 0.08 * (time * 9.0 + phase).sin().abs(),
                    arm_raise: 0.45 + 0.10 * (time * 7.0 + phase).sin().abs(),
                    facing: toward,
                    lean: 0.35,
                    stride: 1.0,
                },
                arms_wide: 0.15,
                arms_forward: 0.0,
                crouch: 0.0,
            }
        }
        CelebrationMove::Jump => {
            let jump = (time * 3.4 + phase).sin().abs();
            CelebrationAnim {
                pose: CelebrationPose {
                    offset: Vec2::new(0.10 * (time * 2.0 + phase).sin(), 0.0),
                    hop: jump,
                    arm_raise: 0.90,
                    facing: toward,
                    lean: 0.08 * jump,
                    stride: 0.08,
                },
                arms_wide: 0.45,
                arms_forward: 0.0,
                crouch: 0.0,
            }
        }
        CelebrationMove::Hug => {
            let sway = (time * 2.0 + phase).sin();
            CelebrationAnim {
                pose: CelebrationPose {
                    offset: Vec2::ZERO,
                    hop: 0.03 * sway.abs(),
                    arm_raise: 0.38 + 0.08 * sway.abs(),
                    facing: toward,
                    lean: 0.18 + 0.05 * sway,
                    stride: 0.0,
                },
                arms_wide: 0.0,
                arms_forward: 1.0,
                crouch: 0.0,
            }
        }
    };
    // Entrada suave desde la pose neutra: el festejo nunca arranca con un salto.
    CelebrationAnim::neutral().blend(raw, smooth(time / 0.25))
}

// ---------------------------------------------------------------------------
// Compañeros que se acercan
// ---------------------------------------------------------------------------

/// Radio (metros) dentro del cual un compañero se considera cerca de la jugada.
pub const NEARBY_RADIUS: f32 = 16.0;
/// Máximo de compañeros que corren a abrazar al goleador.
pub const MAX_COMPANIONS: usize = 4;
/// Radio (metros) de los abrazos alrededor del goleador.
const HUG_RADIUS: f32 = 1.25;

/// Carrera de un compañero hacia el goleador: de dónde sale, adónde llega y
/// cuándo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompanionRun {
    /// Dorsal del compañero.
    pub number: u8,
    /// Posición real al momento del gol.
    pub start: Vec2,
    /// Lugar que ocupa alrededor del goleador.
    pub slot: Vec2,
    /// Distancia al goleador al momento del gol (metros).
    pub distance: f32,
    /// Cuándo arranca a correr, en segundos desde el inicio del festejo.
    pub delay: f32,
    /// Cuándo llega al abrazo, en segundos desde el inicio del festejo.
    pub arrive_at: f32,
}

impl CompanionRun {
    /// Avance de la corrida 0..1 (1 = llegó al abrazo).
    pub fn progress(&self, time: f32) -> f32 {
        let time = non_negative(time);
        if time <= self.delay {
            return 0.0;
        }
        let span = (self.arrive_at - self.delay).max(1e-3);
        smooth((time - self.delay) / span)
    }

    /// Posición del compañero en un instante: sale de su puesto real y llega
    /// al abrazo, sin teletransportarse.
    pub fn position(&self, time: f32) -> Vec2 {
        self.start.lerp(self.slot, self.progress(time))
    }

    /// Igual que [`CompanionRun::position`] pero siguiendo al goleador
    /// animado: si el goleador se corrió al banderín o se deslizó, el abrazo
    /// acompaña su posición actual en vez de quedar clavado donde empezó.
    pub fn position_toward(&self, time: f32, anchor: Vec2, base: Vec2) -> Vec2 {
        let target = anchor + (self.slot - base);
        self.start.lerp(target, self.progress(time))
    }

    /// Ya está abrazando.
    pub fn arrived(&self, time: f32) -> bool {
        non_negative(time) >= self.arrive_at
    }
}

/// Elige los compañeros que estaban cerca de la jugada y los ubica alrededor
/// del goleador.
///
/// Sólo entran los que estaban dentro de [`NEARBY_RADIUS`] y nunca más de
/// [`MAX_COMPANIONS`], ordenados por cercanía (con el dorsal como desempate
/// determinista). El resto del equipo no se mueve de su puesto.
pub fn companions_for(scorer: Vec2, teammates: &[(u8, Vec2)]) -> Vec<CompanionRun> {
    companions_for_in(scorer, teammates, PitchGeometry::STANDARD)
}

/// Igual que [`companions_for`] sobre la cancha efectiva `pitch`.
pub fn companions_for_in(
    scorer: Vec2,
    teammates: &[(u8, Vec2)],
    pitch: PitchGeometry,
) -> Vec<CompanionRun> {
    let scorer = pitch_point(scorer, pitch);
    let mut near: Vec<(f32, u8, Vec2)> = teammates
        .iter()
        .filter(|(_, position)| position.is_finite())
        .map(|(number, position)| (scorer.distance(*position), *number, *position))
        .filter(|(distance, _, _)| *distance <= NEARBY_RADIUS && *distance > 0.05)
        .collect();
    near.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.cmp(&b.1))
    });
    near.truncate(MAX_COMPANIONS);
    near.iter()
        .enumerate()
        .map(|(index, (distance, number, start))| {
            // Cada uno llega desde su lado real: el ángulo de salida es el suyo,
            // apenas desfasado para que no se apilen en el mismo lugar.
            let base = (*start - scorer).normalized_or(Vec2::new(0.0, -1.0));
            let angle = base.angle() + index as f32 * 0.55;
            // El abrazo nunca queda más lejos que el punto de partida: el que
            // ya estaba al lado no retrocede para entrar en el círculo.
            let radius = (HUG_RADIUS + 0.12 * index as f32).min((*distance - 0.15).max(0.6));
            let slot = pitch_point(scorer + Vec2::from_angle(angle) * radius, pitch);
            // Corre a velocidad de jugador: los que estaban lejos tardan más
            // en llegar y el abrazo se arma de a uno.
            let delay = 0.10 + 0.06 * index as f32;
            let run_span = (*distance / 5.2).clamp(0.35, 1.9);
            CompanionRun {
                number: *number,
                start: *start,
                slot,
                distance: *distance,
                delay,
                arrive_at: delay + run_span,
            }
        })
        .collect()
}

/// Animación de un compañero: corre desde su puesto y al llegar abraza.
pub fn companion_animation(run: &CompanionRun, time: f32, index: u32) -> CelebrationAnim {
    let time = non_negative(time);
    let phase = index as f32 * 0.9;
    let settled = smooth((time - run.arrive_at) / 0.35);
    let swing = (time * 3.0 + phase).sin();
    let running = CelebrationAnim {
        pose: CelebrationPose {
            offset: Vec2::ZERO,
            hop: 0.10 + 0.08 * (time * 9.0 + phase).sin().abs(),
            arm_raise: 0.25 + 0.10 * (time * 8.0 + phase).sin().abs(),
            facing: (run.slot - run.start).normalized_or(Vec2::new(0.0, -1.0)),
            lean: 0.25,
            stride: 1.0,
        },
        arms_wide: 0.0,
        arms_forward: 0.0,
        crouch: 0.0,
    };
    let hugging = CelebrationAnim {
        pose: CelebrationPose {
            offset: Vec2::ZERO,
            hop: 0.02 * swing.abs(),
            arm_raise: 0.35 + 0.08 * swing.abs(),
            facing: (run.slot - run.start).normalized_or(Vec2::new(0.0, -1.0)),
            lean: 0.20,
            stride: 0.0,
        },
        arms_wide: 0.0,
        arms_forward: 1.0,
        crouch: 0.0,
    };
    CelebrationAnim::neutral().blend(running.blend(hugging, settled), smooth(time / 0.2))
}

/// Animación contenida del compañero que no estaba cerca: sigue en su puesto,
/// levanta los brazos y acompaña desde lejos sin invadir el festejo.
pub fn idle_animation(time: f32, index: u32) -> CelebrationAnim {
    let time = non_negative(time);
    let sway = (time * 2.6 + index as f32 * 0.7).sin();
    CelebrationAnim {
        pose: CelebrationPose {
            offset: Vec2::ZERO,
            hop: 0.0,
            arm_raise: 0.30 + 0.10 * sway.abs(),
            facing: Vec2::new(0.0, -1.0),
            lean: 0.0,
            stride: 0.0,
        },
        arms_wide: 0.15,
        arms_forward: 0.20,
        crouch: 0.0,
    }
}

/// Centro del grupo que festeja: promedio del goleador y de los que se acercan.
pub fn group_center(scorer: Vec2, companions: &[Vec2]) -> Vec2 {
    group_center_in(scorer, companions, PitchGeometry::STANDARD)
}

/// Igual que [`group_center`] sobre la cancha efectiva `pitch`.
pub fn group_center_in(scorer: Vec2, companions: &[Vec2], pitch: PitchGeometry) -> Vec2 {
    let mut sum = pitch_point(scorer, pitch);
    let mut count = 1.0;
    for position in companions {
        if position.is_finite() {
            sum += *position;
            count += 1.0;
        }
    }
    sum / count
}

// ---------------------------------------------------------------------------
// Dirección de cámara
// ---------------------------------------------------------------------------

/// Plano de la cámara de festejo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CelebrationShot {
    /// Primer plano del goleador.
    ScorerCloseUp,
    /// Plano general del grupo que abraza.
    GroupWide,
    /// Tribuna celebrando.
    Stands,
    /// Plano amplio de cierre, para cortar a la repetición.
    ReplayCut,
}

impl CelebrationShot {
    /// Nombre corto para el cartel / tests.
    pub fn label(self) -> &'static str {
        match self {
            CelebrationShot::ScorerCloseUp => "GOLEADOR",
            CelebrationShot::GroupWide => "GRUPO",
            CelebrationShot::Stands => "TRIBUNA",
            CelebrationShot::ReplayCut => "REPETICIÓN",
        }
    }
}

/// Tramo de un plano dentro del festejo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CelebrationShotSlot {
    /// Plano que se ve.
    pub shot: CelebrationShot,
    /// Inicio del tramo (segundos).
    pub start: f32,
    /// Fin del tramo (segundos).
    pub end: f32,
}

/// Plan de planos para una duración: goleador, grupo, tribuna, goleador y
/// corte a la repetición, en proporciones fijas.
pub fn shot_slots(duration: f32) -> Vec<CelebrationShotSlot> {
    let duration = if duration.is_finite() {
        duration.clamp(2.0, 4.0)
    } else {
        3.2
    };
    let layout = [
        (CelebrationShot::ScorerCloseUp, 0.00, 0.30),
        (CelebrationShot::GroupWide, 0.30, 0.56),
        (CelebrationShot::Stands, 0.56, 0.74),
        (CelebrationShot::ScorerCloseUp, 0.74, 0.88),
        (CelebrationShot::ReplayCut, 0.88, 1.00),
    ];
    layout
        .iter()
        .map(|(shot, start, end)| CelebrationShotSlot {
            shot: *shot,
            start: start * duration,
            end: end * duration,
        })
        .collect()
}

/// Plan completo de un festejo: situación, animación, compañeros y cámara.
#[derive(Debug, Clone, PartialEq)]
pub struct CelebrationPlan {
    /// Situación del gol que se festeja.
    pub situation: GoalSituation,
    /// Animación del goleador.
    pub movement: CelebrationMove,
    /// Duración total en segundos.
    pub duration: f32,
    /// Posición del goleador al momento del gol.
    pub scorer: Vec2,
    /// Compañeros cercanos que se acercan, en orden de llegada.
    pub companions: Vec<CompanionRun>,
    /// Planos de cámara.
    pub shots: Vec<CelebrationShotSlot>,
    /// Cancha efectiva del partido: acota posiciones y cámaras a su medida.
    pub pitch: PitchGeometry,
}

impl CelebrationPlan {
    /// Arma el plan de un gol.
    ///
    /// `teammates` son los compañeros en cancha con su dorsal y su posición
    /// real. Todo sale de esos datos: mismo gol, mismo festejo.
    pub fn for_goal(facts: GoalFacts, scorer: Vec2, teammates: &[(u8, Vec2)]) -> Self {
        Self::for_goal_in(facts, scorer, teammates, PitchGeometry::STANDARD)
    }

    /// Igual que [`CelebrationPlan::for_goal`] sobre la cancha efectiva `pitch`.
    pub fn for_goal_in(
        facts: GoalFacts,
        scorer: Vec2,
        teammates: &[(u8, Vec2)],
        pitch: PitchGeometry,
    ) -> Self {
        let scorer = pitch_point(scorer, pitch);
        let situation = GoalSituation::from_facts(facts);
        let companions = companions_for_in(scorer, teammates, pitch);
        let mut movement = situation.move_for();
        // Un abrazo sin nadie cerca no se entiende: cae al festejo de brazos
        // abiertos, que se lee solo.
        if movement == CelebrationMove::Hug && companions.is_empty() {
            movement = CelebrationMove::ArmsOpen;
        }
        let duration = situation.duration();
        Self {
            situation,
            movement,
            duration,
            scorer,
            companions,
            shots: shot_slots(duration),
            pitch,
        }
    }

    /// Etiqueta del cartel ("GOL DEL EMPATE", "DE PENAL"...).
    pub fn label(&self) -> &'static str {
        self.situation.label()
    }

    /// Animación del goleador en un instante.
    pub fn scorer_animation(&self, time: f32, number: u8) -> CelebrationAnim {
        let toward = if self.movement == CelebrationMove::CornerRun {
            corner_direction(self.scorer, self.pitch)
        } else {
            Vec2::new(0.0, -1.0)
        };
        move_animation(self.movement, time, number as u32, toward)
    }

    /// Posición de cada compañero en un instante (mismo orden que
    /// [`CelebrationPlan::companions`]).
    pub fn companion_positions(&self, time: f32) -> Vec<Vec2> {
        self.companions
            .iter()
            .map(|run| run.position(time))
            .collect()
    }

    /// Posición de cada compañero siguiendo al goleador animado en `anchor`.
    pub fn companion_positions_around(&self, time: f32, anchor: Vec2) -> Vec<Vec2> {
        self.companions
            .iter()
            .map(|run| run.position_toward(time, anchor, self.scorer))
            .collect()
    }

    /// Tramo de plano que corresponde a un instante (acotado a la duración).
    pub fn shot_at(&self, time: f32) -> CelebrationShotSlot {
        let time = non_negative(time).min(self.duration);
        self.shots
            .iter()
            .copied()
            .find(|slot| time < slot.end)
            .unwrap_or_else(|| {
                *self.shots.last().unwrap_or(&CelebrationShotSlot {
                    shot: CelebrationShot::ReplayCut,
                    start: 0.0,
                    end: self.duration,
                })
            })
    }

    /// Cámara broadcast del festejo en un instante.
    ///
    /// `scorer` es la posición animada del goleador (puede haberse corrido al
    /// banderín o deslizado) y `group` el centro del grupo que abraza. Cada
    /// plano tiene seguimiento y un zoom leve; el ojo se mantiene dentro de la
    /// cancha ampliada para no meterse en la tribuna.
    pub fn camera_at(&self, time: f32, scorer: Vec2, group: Vec2) -> Camera {
        let time = non_negative(time).min(self.duration);
        let slot = self.shot_at(time);
        let span = (slot.end - slot.start).max(1e-3);
        let local = unit((time - slot.start) / span);
        let scorer = pitch_point(scorer, self.pitch);
        let group = pitch_point(group, self.pitch);
        let center = toward_center(scorer, self.pitch);
        match slot.shot {
            CelebrationShot::ScorerCloseUp => {
                // Primer plano: el goleador grande, la tribuna de fondo, con un
                // vaivén lento y un zoom que cierra apenas.
                let swing = 0.28 * (time * 0.7).sin();
                let direction = center.rotate(swing);
                look_camera(
                    scorer,
                    direction,
                    6.2 - 1.0 * smooth(local),
                    2.2 + 0.4 * smooth(local),
                    1.25,
                    32.0,
                    self.pitch,
                )
            }
            CelebrationShot::GroupWide => {
                // Plano general: sigue el centro del grupo y se acerca suave.
                let direction = toward_center(group, self.pitch).rotate(0.55);
                look_camera(
                    group,
                    direction,
                    13.0 - 1.5 * smooth(local),
                    5.2 - 0.5 * smooth(local),
                    1.0,
                    40.0,
                    self.pitch,
                )
            }
            CelebrationShot::Stands => {
                // Tribuna: la cámara se arrima a la banda más cercana al
                // goleador y mira hacia la tribuna, paneando lento.
                let side = if scorer.y <= self.pitch.width * 0.5 {
                    -1.0
                } else {
                    1.0
                };
                let pan = 4.0 * (local - 0.5);
                let width = self.pitch.width;
                let eye = Vec2::new(
                    scorer.x + pan,
                    if side < 0.0 { 16.0 } else { width - 16.0 },
                );
                let target = Vec2::new(
                    scorer.x + pan * 1.4,
                    if side < 0.0 { -4.0 } else { width + 4.0 },
                );
                let eye = clamp_eye(eye, self.pitch);
                Camera::in_pitch(
                    self.pitch,
                    Vec3::new(eye.x, eye.y, 4.5),
                    Vec3::new(target.x, target.y, 2.0),
                    42f32.to_radians(),
                )
            }
            CelebrationShot::ReplayCut => {
                // Cierre amplio desde el otro lado: el corte natural a la
                // repetición que viene después.
                let direction = toward_center(group, self.pitch).rotate(PI);
                look_camera(
                    group,
                    direction,
                    18.0 - 1.0 * smooth(local),
                    8.5,
                    0.8,
                    46.0,
                    self.pitch,
                )
            }
        }
    }

    /// Opacidad del fundido del festejo: entra desde negro y sale hacia negro
    /// al final, sin tocar el medio.
    pub fn fade(&self, time: f32) -> f32 {
        celebration_fade(time, self.duration)
    }
}

// ---------------------------------------------------------------------------
// Fundidos y cartel
// ---------------------------------------------------------------------------

/// Opacidad del velo del festejo en un instante: 1 al entrar y al salir, 0 en
/// el medio. Los bordes se suavizan para que el corte no se note.
pub fn celebration_fade(time: f32, duration: f32) -> f32 {
    let time = non_negative(time);
    let duration = if duration.is_finite() {
        duration.max(0.5)
    } else {
        3.2
    };
    let entering = 1.0 - smooth(time / 0.35);
    let leaving = smooth((time - (duration - 0.55)) / 0.55);
    entering.max(leaving).clamp(0.0, 1.0)
}

/// Dibuja el cartel de la situación del gol ("GOL DEL EMPATE", "DE PENAL").
///
/// Entra desde arriba con el tiempo y se apoya arriba del centro, lejos de la
/// banda inferior donde va el cartel grande del gol.
pub fn draw_celebration_tag(fb: &mut Framebuffer, label: &str, color: Color, elapsed: f32) {
    let width = fb.width() as i32;
    if width < 8 || label.is_empty() {
        return;
    }
    let elapsed = non_negative(elapsed);
    let enter = smooth(elapsed / 0.3);
    let text_w = text::text_width(label, 2);
    let box_w = text_w + 20;
    let x = (width - box_w) / 2;
    let y = 16 - ((1.0 - enter) * 16.0) as i32;
    fb.blend_rect(x, y, box_w, 26, Color::rgb(4, 8, 12), 0.72 * enter);
    fb.draw_rect(x, y, box_w, 26, color);
    text::draw_text(fb, x + 10, y + 6, label, color, 2);
}

// ---------------------------------------------------------------------------
// Festejo: confeti, bengalas y flashes
// ---------------------------------------------------------------------------

/// Hash entero determinista para repartir partículas sin RNG con estado.
fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    x = x.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 16;
    x
}

/// Confeti del festejo: papelitos de colores que caen en abanico desde arriba.
///
/// Cada partícula sale de un hash de su índice y del tiempo: sin estado ni RNG,
/// el mismo cuadro dibuja exactamente el mismo confeti. `intensity` 0..1 escala
/// la cantidad y `colors` es la paleta (normalmente los colores de los equipos).
pub fn draw_confetti(fb: &mut Framebuffer, time: f32, intensity: f32, colors: &[Color]) {
    let time = non_negative(time);
    let intensity = unit(intensity);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    if width < 4 || height < 4 || intensity <= 0.0 || colors.is_empty() {
        return;
    }
    let count = (120.0 * intensity) as u32;
    let w = width as f32;
    let h = height as f32;
    for index in 0..count {
        let a = hash32(index.wrapping_mul(0x9E37_79B9) ^ 0x51ED_2701);
        let b = hash32(a ^ 0xC2B2_AE35);
        let c = hash32(b ^ 0x1656_67B1);
        // Caída con deriva y vaivén: el papelito no baja en línea recta.
        let fall = 38.0 + (b % 70) as f32;
        let drift = ((a % 90) as f32 - 45.0) * 0.6;
        let sway = (time * 1.6 + (c % 628) as f32 / 100.0).sin() * 9.0;
        let y = ((b % 1000) as f32 / 1000.0 * h + fall * time).rem_euclid(h);
        // Sólo la parte alta del cuadro: el confeti cae sobre el festejo.
        if y > h * 0.78 {
            continue;
        }
        let x = ((a % 1000) as f32 / 1000.0 * w + drift * time + sway).rem_euclid(w);
        let color = colors[(c as usize) % colors.len()];
        // El papelito gira: el brillo cambia con el tiempo.
        let flip = (time * 7.0 + (a % 100) as f32).sin().abs();
        let shade = 0.75 + 0.45 * flip;
        let piece_w = 2 + (b % 2) as i32;
        fb.fill_rect(x as i32, y as i32, piece_w, 2, color.shade(shade));
    }
}

/// Humo de bengalas del festejo: columnas que suben desde la tribuna con un
/// núcleo encendido. Determinista en el tiempo; `tint` es el color del fuego.
pub fn draw_flare_smoke(fb: &mut Framebuffer, time: f32, intensity: f32, tint: Color) {
    let time = non_negative(time);
    let intensity = unit(intensity);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    if width < 8 || height < 8 || intensity <= 0.0 {
        return;
    }
    let count = (10.0 * intensity) as u32;
    let w = width as f32;
    let h = height as f32;
    for index in 0..count {
        let a = hash32(index.wrapping_mul(0xD1B5_4A35) ^ 0xB529_7A4D);
        let b = hash32(a ^ 0x68E3_1DA4);
        let base_x = (a % 1000) as f32 / 1000.0 * w;
        // La bengala arde en la tribuna, arriba del césped.
        let base_y = h * (0.16 + 0.22 * ((b % 1000) as f32 / 1000.0));
        let speed = 0.10 + 0.10 * ((a >> 8) % 100) as f32 / 100.0;
        let cycle = (time * speed + (b % 100) as f32 / 100.0).rem_euclid(1.0);
        let rise = cycle * h * 0.20;
        let x = base_x + (time * 7.0 + a as f32).sin() * 3.0 * cycle;
        let y = base_y - rise;
        // Columna de humo: bocanadas que crecen y se desvanecen al subir.
        for puff in 0..3 {
            let t = (cycle - puff as f32 * 0.08).max(0.0);
            let radius = (2.0 + t * 16.0) as i32;
            let alpha = (1.0 - t) * 0.16 * intensity;
            if alpha <= 0.01 {
                continue;
            }
            soft_disc(
                fb,
                x as i32 + (puff as i32 - 1) * 2,
                y as i32 + puff as i32 * 3,
                radius,
                Color::rgb(168, 172, 180),
                alpha,
            );
        }
        // Núcleo encendido de la bengala: fuego que parpadea.
        let flicker = 0.6 + 0.4 * (time * 17.0 + a as f32 * 0.01).sin().abs();
        let glow = (0.5 + 0.5 * (1.0 - cycle)).clamp(0.0, 1.0);
        let fire = tint.lerp(Color::WHITE, 0.35);
        fb.blend_pixel(x as i32, base_y as i32, fire, 0.85 * glow * flicker * intensity);
        if glow * intensity > 0.4 {
            fb.blend_pixel(
                x as i32,
                base_y as i32 - 1,
                Color::rgb(255, 236, 190),
                0.5 * flicker,
            );
        }
    }
}

/// Disco suave de humo: se apaga hacia el borde en vez de cortar en círculo.
fn soft_disc(fb: &mut Framebuffer, cx: i32, cy: i32, radius: i32, color: Color, alpha: f32) {
    let radius = radius.clamp(1, 24);
    let r2 = (radius * radius) as f32;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let d2 = (dx * dx + dy * dy) as f32;
            if d2 > r2 {
                continue;
            }
            let falloff = 1.0 - (d2 / r2).sqrt();
            let a = alpha * falloff * falloff;
            if a <= 0.004 {
                continue;
            }
            fb.blend_pixel(cx + dx, cy + dy, color, a);
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::PITCH_WIDTH;

    fn near_teammates() -> Vec<(u8, Vec2)> {
        vec![
            (1, Vec2::new(53.0, 35.0)),
            (2, Vec2::new(50.0, 30.0)),
            (3, Vec2::new(60.0, 34.0)),
            (4, Vec2::new(52.5, 45.0)),
            (5, Vec2::new(40.0, 20.0)),
            (6, Vec2::new(90.0, 50.0)),
        ]
    }

    /// Confeti y bengalas: deterministas, con intensidad 0 no pintan nada y
    /// ocupan una parte acotada del cuadro incluso con tiempos rotos.
    #[test]
    fn celebration_particles_are_deterministic_and_bounded() {
        let paint = |draw: &dyn Fn(&mut Framebuffer)| {
            let mut fb = Framebuffer::new(320, 180);
            fb.clear(Color::BLACK);
            draw(&mut fb);
            fb.pixels().to_vec()
        };
        let changed =
            |pixels: &[u32]| pixels.iter().filter(|p| **p != Color::BLACK.0).count();
        let colors = [Color::RED, Color::WHITE, Color::BLUE];
        let confetti = |time: f32, intensity: f32| {
            move |fb: &mut Framebuffer| draw_confetti(fb, time, intensity, &colors)
        };
        // Determinista y sensible al tiempo y a la intensidad.
        assert_eq!(paint(&confetti(4.2, 0.9)), paint(&confetti(4.2, 0.9)));
        assert_ne!(paint(&confetti(4.2, 0.9)), paint(&confetti(5.1, 0.9)));
        // Intensidad 0: no pinta nada.
        assert_eq!(changed(&paint(&confetti(4.2, 0.0))), 0);
        // Ocupa una parte razonable del cuadro, no lo llena.
        let full = changed(&paint(&confetti(4.2, 1.0)));
        assert!(full > 0 && full < 320 * 180 / 2, "confeti: {full}");
        // Bengalas: deterministas, acotadas y sensibles al tiempo.
        let smoke =
            |time: f32| move |fb: &mut Framebuffer| draw_flare_smoke(fb, time, 0.9, Color::RED);
        assert_eq!(paint(&smoke(3.0)), paint(&smoke(3.0)));
        assert_ne!(paint(&smoke(3.0)), paint(&smoke(3.4)));
        let smoke_pixels = changed(&paint(&smoke(3.0)));
        assert!(
            smoke_pixels > 0 && smoke_pixels < 320 * 180 / 2,
            "humo: {smoke_pixels}"
        );
        // Tiempos e intensidades rotos no rompen el dibujo.
        for time in [-3.0, f32::NAN, f32::INFINITY, 1.0e6] {
            let _ = paint(&confetti(time, f32::NAN));
            let _ = paint(&|fb: &mut Framebuffer| draw_flare_smoke(fb, time, 5.0, Color::RED));
        }
        // Cuadros mínimos no panican.
        for (w, h) in [(1usize, 1usize), (2, 2), (5, 3)] {
            let mut fb = Framebuffer::new(w, h);
            draw_confetti(&mut fb, 1.0, 1.0, &colors);
            draw_flare_smoke(&mut fb, 1.0, 1.0, Color::RED);
        }
    }

    /// Costo a demanda de confeti y bengalas:
    /// `cargo test -p rb-render --offline particles_cost_report -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn particles_cost_report() {
        let colors = [Color::RED, Color::WHITE, Color::BLUE, Color::YELLOW];
        for (label, intensity) in [("confeti + bengalas (0.9)", 0.9f32), ("confeti + bengalas (0.5)", 0.5)] {
            let mut fb = Framebuffer::new(1280, 720);
            let frames = 120;
            let start = std::time::Instant::now();
            for frame in 0..frames {
                let time = frame as f32 / 60.0;
                draw_confetti(&mut fb, time, intensity, &colors);
                draw_flare_smoke(&mut fb, time, intensity, Color::RED);
            }
            let per = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
            println!("{label}: {per:.3} ms/cuadro");
        }
    }

    fn scorer() -> Vec2 {
        Vec2::new(52.5, 34.0)
    }

    /// Proyecta un punto y verifica que caiga dentro del cuadro con margen.
    fn assert_in_frame(camera: &Camera, point: Vec2, z: f32, margin: f32) {
        let viewport = (1280u32, 720u32);
        let projected = camera
            .project_point(Vec3::new(point.x, point.y, z), viewport)
            .unwrap_or_else(|| panic!("{point:?} (z {z}) quedó detrás de la cámara"));
        assert!(
            projected.x >= margin && projected.x <= viewport.0 as f32 - margin,
            "{point:?} (z {z}) se fue del cuadro horizontal: x = {}",
            projected.x
        );
        assert!(
            projected.y >= margin && projected.y <= viewport.1 as f32 - margin,
            "{point:?} (z {z}) se fue del cuadro vertical: y = {}",
            projected.y
        );
    }

    #[test]
    fn goal_situation_is_deterministic_and_prioritized() {
        // Lo raro gana: en contra > arquero > penal > agónico > empate > primero.
        let all = GoalFacts {
            own_goal: true,
            goalkeeper: true,
            penalty: true,
            first_goal: true,
            equalizer: true,
            late_winner: true,
        };
        assert_eq!(GoalSituation::from_facts(all), GoalSituation::OwnGoal);
        assert_eq!(
            GoalSituation::from_facts(GoalFacts {
                own_goal: false,
                ..all
            }),
            GoalSituation::Goalkeeper
        );
        assert_eq!(
            GoalSituation::from_facts(GoalFacts {
                own_goal: false,
                goalkeeper: false,
                ..all
            }),
            GoalSituation::Penalty
        );
        assert_eq!(
            GoalSituation::from_facts(GoalFacts {
                own_goal: false,
                goalkeeper: false,
                penalty: false,
                ..all
            }),
            GoalSituation::LateWinner
        );
        assert_eq!(
            GoalSituation::from_facts(GoalFacts {
                own_goal: false,
                goalkeeper: false,
                penalty: false,
                late_winner: false,
                ..all
            }),
            GoalSituation::Equalizer
        );
        assert_eq!(
            GoalSituation::from_facts(GoalFacts {
                equalizer: false,
                ..GoalFacts::default()
            }),
            GoalSituation::Routine
        );
        // Cada situación representativa vuelve a sí misma y es estable.
        for situation in GoalSituation::ALL {
            let facts = situation.example_facts();
            assert_eq!(GoalSituation::from_facts(facts), situation);
            assert_eq!(
                GoalSituation::from_facts(facts),
                GoalSituation::from_facts(facts)
            );
            assert_eq!(situation.move_for(), situation.move_for());
            assert!((2.0..=4.0).contains(&situation.duration()));
        }
    }

    #[test]
    fn different_situations_give_varied_moves() {
        let mut moves: Vec<CelebrationMove> = Vec::new();
        for situation in GoalSituation::ALL {
            let movement = situation.move_for();
            if !moves.contains(&movement) {
                moves.push(movement);
            }
        }
        assert!(
            moves.len() >= 6,
            "el contexto debe dar variedad de festejos, hay {}",
            moves.len()
        );
    }

    #[test]
    fn companions_are_limited_to_nearby_teammates() {
        let mates = near_teammates();
        let plan = CelebrationPlan::for_goal(GoalFacts::default(), scorer(), &mates);
        assert_eq!(plan.companions.len(), MAX_COMPANIONS);
        // Sólo cercanos y ordenados por distancia.
        assert!(plan
            .companions
            .iter()
            .all(|run| run.distance <= NEARBY_RADIUS));
        assert!(plan
            .companions
            .windows(2)
            .all(|pair| pair[0].distance <= pair[1].distance));
        // Cada uno arranca donde estaba de verdad.
        for run in &plan.companions {
            assert!(mates
                .iter()
                .any(|(number, position)| *number == run.number && *position == run.start));
        }
        // Determinista.
        assert_eq!(
            plan,
            CelebrationPlan::for_goal(GoalFacts::default(), scorer(), &mates)
        );
        // Sin compañeros cerca, nadie se acerca.
        let lonely =
            CelebrationPlan::for_goal(GoalFacts::default(), scorer(), &[(9, Vec2::new(5.0, 5.0))]);
        assert!(lonely.companions.is_empty());
        // Y un abrazo sin compañeros cae a brazos abiertos.
        let hug = CelebrationPlan::for_goal(
            GoalFacts {
                own_goal: true,
                ..GoalFacts::default()
            },
            scorer(),
            &[],
        );
        assert_eq!(hug.situation, GoalSituation::OwnGoal);
        assert_eq!(hug.movement, CelebrationMove::ArmsOpen);
    }

    #[test]
    fn companions_converge_on_the_scorer_without_overshooting() {
        let plan = CelebrationPlan::for_goal(GoalFacts::default(), scorer(), &near_teammates());
        let origin = scorer();
        for run in &plan.companions {
            let mut previous = run.position(0.0);
            assert_eq!(previous, run.start);
            for step in 1..=80 {
                let time = step as f32 * 0.05;
                let position = run.position(time);
                // Nunca se aleja del goleador más que al arrancar.
                assert!(position.distance(origin) <= run.start.distance(origin) + 1e-3);
                // Y no salta: la corrida es continua.
                assert!((position - previous).length() < 0.5);
                previous = position;
            }
            assert!(run.arrived(4.0));
            assert!((run.position(4.0).distance(origin) - HUG_RADIUS).abs() < 1.0);
        }
        // Si el goleador se corre, los abrazos lo acompañan.
        let shift = Vec2::new(0.0, -5.0);
        let around = plan.companion_positions_around(4.0, origin + shift);
        for (run, position) in plan.companions.iter().zip(&around) {
            assert!((*position - (run.position(4.0) + shift)).length() < 1e-3);
        }
    }

    #[test]
    fn move_animations_are_valid_deterministic_and_continuous() {
        for movement in CelebrationMove::ALL {
            for index in [0u32, 7] {
                let mut previous = move_animation(movement, 0.0, index, Vec2::new(0.3, -1.0));
                for step in 0..=100 {
                    let time = step as f32 * 0.04;
                    let anim = move_animation(movement, time, index, Vec2::new(0.3, -1.0));
                    assert_eq!(
                        anim,
                        move_animation(movement, time, index, Vec2::new(0.3, -1.0)),
                        "{movement:?} no es determinista"
                    );
                    assert!(anim.is_sane(), "{movement:?} deforma en t={time}");
                    assert!(anim.pose.offset.length() <= 8.0);
                    // Sin saltos de pose entre cuadros consecutivos.
                    assert!(
                        (anim.pose.offset - previous.pose.offset).length() < 0.5,
                        "{movement:?} salta en t={time}"
                    );
                    assert!((anim.pose.arm_raise - previous.pose.arm_raise).abs() < 0.35);
                    assert!((anim.pose.hop - previous.pose.hop).abs() < 0.35);
                    assert!((anim.crouch - previous.crouch).abs() < 0.35);
                    previous = anim;
                }
            }
            // Valores raros: no propaga NaN y cae al instante 0.
            let odd = move_animation(movement, f32::NAN, 0, Vec2::new(f32::NAN, 0.0));
            assert_eq!(odd, move_animation(movement, 0.0, 0, Vec2::new(0.0, -1.0)));
            assert!(odd.is_sane());
            let late = move_animation(movement, 30.0, 2, Vec2::new(1.0, 1.0));
            assert!(late.is_sane());
        }
    }

    #[test]
    fn companion_animation_runs_then_hugs() {
        let plan = CelebrationPlan::for_goal(GoalFacts::default(), scorer(), &near_teammates());
        let run = plan.companions[0];
        let running = companion_animation(&run, 0.2, 0);
        assert!(running.pose.stride > 0.5);
        assert!(running.arms_forward < 0.5);
        let hugging = companion_animation(&run, run.arrive_at + 0.5, 0);
        assert!(hugging.arms_forward > 0.7);
        assert!(hugging.pose.stride < 0.2);
        // Continuo y determinista.
        let mut previous = companion_animation(&run, 0.0, 0);
        for step in 1..=80 {
            let time = step as f32 * 0.05;
            let anim = companion_animation(&run, time, 0);
            assert_eq!(anim, companion_animation(&run, time, 0));
            assert!(anim.is_sane());
            assert!((anim.arms_forward - previous.arms_forward).abs() < 0.4);
            previous = anim;
        }
        // El que no estaba cerca acompaña sin moverse.
        let idle = idle_animation(1.0, 3);
        assert_eq!(idle.pose.offset, Vec2::ZERO);
        assert!(idle.is_sane());
    }

    #[test]
    fn shot_schedule_is_contiguous_and_broadcast_like() {
        for situation in GoalSituation::ALL {
            let plan =
                CelebrationPlan::for_goal(situation.example_facts(), scorer(), &near_teammates());
            assert!((2.0..=4.0).contains(&plan.duration));
            let first = plan.shots.first().copied().expect("hay planos");
            let last = plan.shots.last().copied().expect("hay planos");
            assert_eq!(first.start, 0.0);
            assert_eq!(first.shot, CelebrationShot::ScorerCloseUp);
            assert!((last.end - plan.duration).abs() < 1e-5);
            assert_eq!(last.shot, CelebrationShot::ReplayCut);
            for pair in plan.shots.windows(2) {
                assert!((pair[0].end - pair[1].start).abs() < 1e-5);
            }
            let kinds: Vec<CelebrationShot> = plan.shots.iter().map(|slot| slot.shot).collect();
            assert!(kinds.contains(&CelebrationShot::GroupWide));
            assert!(kinds.contains(&CelebrationShot::Stands));
            // Cada instante cae en un tramo válido.
            for step in 0..=40 {
                let time = plan.duration * step as f32 / 40.0;
                let slot = plan.shot_at(time);
                assert!(slot.start <= time + 1e-4 && time <= slot.end + 1e-4);
            }
        }
    }

    #[test]
    fn celebration_camera_frames_the_group() {
        let plan = CelebrationPlan::for_goal(
            GoalSituation::Opener.example_facts(),
            scorer(),
            &near_teammates(),
        );
        let wide = plan
            .shots
            .iter()
            .find(|slot| slot.shot == CelebrationShot::GroupWide)
            .copied()
            .expect("hay plano general");
        let time = (wide.start + wide.end) * 0.5;
        let positions = plan.companion_positions(time);
        let center = group_center(scorer(), &positions);
        let camera = plan.camera_at(time, scorer(), center);
        // Todos los que festejan entran en cuadro, pies y cabeza.
        let mut members = vec![scorer()];
        members.extend(positions.iter().copied());
        for member in members {
            assert_in_frame(&camera, member, 0.2, 30.0);
            assert_in_frame(&camera, member, 1.8, 30.0);
        }
        // Es un plano más cerrado que la transmisión y con menos FOV.
        let broadcast = Camera::broadcast(scorer());
        let wide_distance = (camera.eye - Vec3::new(scorer().x, scorer().y, 0.0)).length();
        let broadcast_distance = (broadcast.eye - Vec3::new(scorer().x, scorer().y, 0.0)).length();
        assert!(wide_distance < broadcast_distance);
        assert!(camera.fov_y < broadcast.fov_y);
    }

    #[test]
    fn close_up_is_a_real_first_plane() {
        let plan = CelebrationPlan::for_goal(
            GoalSituation::Penalty.example_facts(),
            scorer(),
            &near_teammates(),
        );
        let close = plan.shots[0];
        let time = (close.start + close.end) * 0.5;
        let center = group_center(scorer(), &plan.companion_positions(time));
        let camera = plan.camera_at(time, scorer(), center);
        let projected = camera
            .project_point(Vec3::new(scorer().x, scorer().y, 1.2), (1280, 720))
            .expect("el goleador está en cuadro");
        assert!((projected.x - 640.0).abs() < 220.0);
        assert!((projected.y - 360.0).abs() < 220.0);
        // Primer plano: el ojo queda cerca del goleador.
        let distance = (camera.eye - Vec3::new(scorer().x, scorer().y, 0.0)).length();
        assert!(distance < 12.0, "la cámara quedó lejos: {distance}");
        assert!(camera.fov_y < 45f32.to_radians());
    }

    #[test]
    fn stands_shot_looks_away_from_the_pitch() {
        let plan = CelebrationPlan::for_goal(GoalFacts::default(), scorer(), &[]);
        let stands = plan
            .shots
            .iter()
            .find(|slot| slot.shot == CelebrationShot::Stands)
            .copied()
            .expect("hay plano de tribuna");
        let time = (stands.start + stands.end) * 0.5;
        let camera = plan.camera_at(time, scorer(), scorer());
        // El objetivo está fuera de la cancha, hacia la tribuna.
        let target = camera.target;
        assert!(target.y < 0.0 || target.y > PITCH_WIDTH);
        assert!(camera.eye.is_finite());
    }

    #[test]
    fn celebration_fades_in_and_out() {
        let duration = 3.2;
        assert_eq!(celebration_fade(0.0, duration), 1.0);
        assert!(celebration_fade(0.15, duration) < 1.0);
        assert!(celebration_fade(0.5, duration) < 0.05);
        assert_eq!(celebration_fade(duration * 0.5, duration), 0.0);
        assert!(celebration_fade(duration - 0.2, duration) > 0.5);
        assert_eq!(celebration_fade(duration, duration), 1.0);
        // Nunca se sale de 0..1 ni se rompe con valores raros.
        for step in 0..=100 {
            let fade = celebration_fade(step as f32 * 0.05, duration);
            assert!((0.0..=1.0).contains(&fade));
        }
        assert!(celebration_fade(f32::NAN, duration).is_finite());
        assert!(celebration_fade(1.0, f32::NAN).is_finite());
        assert!(celebration_fade(-1.0, -1.0).is_finite());
    }

    #[test]
    fn group_center_averages_finite_members() {
        let center = group_center(
            Vec2::new(10.0, 10.0),
            &[
                Vec2::new(12.0, 10.0),
                Vec2::new(f32::NAN, 0.0),
                Vec2::new(14.0, 13.0),
            ],
        );
        assert!((center - Vec2::new(12.0, 11.0)).length() < 1e-4);
        // Punto no finito: cae al centro de la cancha, sin propagar NaN.
        assert!(group_center(Vec2::new(f32::NAN, 1.0), &[]).is_finite());
    }
}
