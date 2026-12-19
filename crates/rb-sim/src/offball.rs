//! IA de los jugadores sin balón: desmarques, relevos, tercer hombre,
//! creación de espacios, timing de offside, coberturas, marcaje y transición.
//!
//! # Por qué el modelo escala parámetros y no ramas
//!
//! La evidencia de PES 2017 resumida en `docs/PES_HABILIDADES_IA.md` muestra que
//! los selectores de IA no consultan atributos: la habilidad entra por los
//! *parámetros* que consumen esos selectores (`adjustXFromAttackAwareness`,
//! `matchUpLimitDistDefensiveAwareness`, `upperConnectionParam` de Teamwork,
//! `pressRate`, los pesos de stamina por acción y el "parámetro" de los
//! duelos). Este módulo hace lo mismo: la habilidad no cambia *qué* regla se
//! evalúa, cambia *cuánto pesa*.
//!
//! # Capas
//!
//! 1. [`OffBallTrait`]: rasgos de IA derivados de los atributos reales de
//!    [`rb_data::Attributes`], con sus pesos documentados.
//! 2. [`AttributeEffects`]: tabla rasgo -> parámetro de comportamiento
//!    (distancia de marca, radio de emparejamiento, anticipación, error, …).
//! 3. [`ContextState`]: tres contextos (inicio / ataque / defensa) con
//!    histéresis y ventana de transición, como los tres grupos de alineación de
//!    PES (`kickoff` / `attack` / `defence`).
//! 4. [`attack_decision`] y [`defence_decision`]: selectores puros (sin RNG)
//!    que devuelven la intención y el punto objetivo; el motor los mezcla con
//!    su posicionamiento clásico.
//! 5. [`OffBallMetrics`]: lo que se mide del partido.
//!
//! Todo lo de acá es determinista y testeable sin simular un partido.

use rb_core::math::{lerp, Vec2};
use rb_data::Attributes;

use crate::ai::AiRole;
use crate::geometry::PitchGeometry;
use crate::spatial::{
    self, DefenderShadow, IntentHysteresis, SupportBreak, SupportBreakInput,
};
use crate::tactics::{MarkingScheme, PlayingStyle, TeamInstructions};

// ---------------------------------------------------------------------------
// 1. Habilidades: atributos reales -> rasgos de IA
// ---------------------------------------------------------------------------

/// Atributo real del jugador ([`rb_data::Attributes`]) que alimenta un rasgo
/// de IA sin balón.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeField {
    Pace,
    Acceleration,
    Passing,
    Vision,
    Defending,
    Tackling,
    Physical,
    Stamina,
}

impl AttributeField {
    /// Los ocho atributos que participan del modelo sin balón.
    pub const ALL: [AttributeField; 8] = [
        AttributeField::Pace,
        AttributeField::Acceleration,
        AttributeField::Passing,
        AttributeField::Vision,
        AttributeField::Defending,
        AttributeField::Tackling,
        AttributeField::Physical,
        AttributeField::Stamina,
    ];

    /// Valor 1..99 del atributo en un jugador.
    pub fn value(self, attributes: &Attributes) -> u8 {
        match self {
            AttributeField::Pace => attributes.pace,
            AttributeField::Acceleration => attributes.acceleration,
            AttributeField::Passing => attributes.passing,
            AttributeField::Vision => attributes.vision,
            AttributeField::Defending => attributes.defending,
            AttributeField::Tackling => attributes.tackling,
            AttributeField::Physical => attributes.physical,
            AttributeField::Stamina => attributes.stamina,
        }
    }

    /// Etiqueta en español para reportes.
    pub fn label(self) -> &'static str {
        match self {
            AttributeField::Pace => "velocidad",
            AttributeField::Acceleration => "aceleración",
            AttributeField::Passing => "pase",
            AttributeField::Vision => "visión",
            AttributeField::Defending => "defensa",
            AttributeField::Tackling => "entrada",
            AttributeField::Physical => "físico",
            AttributeField::Stamina => "resistencia",
        }
    }
}

/// Rasgo de IA sin balón derivado de uno o más atributos reales.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffBallTrait {
    /// Marcaje: seguimiento del rival, distancia y anticipación del desmarque.
    Marking,
    /// Posicionamiento: lectura del espacio, cobertura y emparejamiento.
    Positioning,
    /// Visión: tercer hombre, espacio libre y disciplina de línea.
    Vision,
    /// Agresividad: compromiso en la presión y en los duelos.
    Aggression,
    /// Velocidad: llegada a la marca y a la corrida.
    Speed,
    /// Aceleración: cierre sobre el balón y anticipación.
    Acceleration,
    /// Resistencia: sostener el esfuerzo del apoyo, la cobertura y la presión.
    Stamina,
    /// Concentración: menos errores, más disciplina de offside.
    Concentration,
    /// Trabajo en equipo: coordinación de línea, coberturas y apoyos.
    Teamwork,
    /// Intercepción: radio para cortar pases y balones sueltos.
    Interception,
}

impl OffBallTrait {
    /// Todos los rasgos, en el orden documentado por [`effect_table`].
    pub const ALL: [OffBallTrait; 10] = [
        OffBallTrait::Marking,
        OffBallTrait::Positioning,
        OffBallTrait::Vision,
        OffBallTrait::Aggression,
        OffBallTrait::Speed,
        OffBallTrait::Acceleration,
        OffBallTrait::Stamina,
        OffBallTrait::Concentration,
        OffBallTrait::Teamwork,
        OffBallTrait::Interception,
    ];

    /// Índice estable (para arreglos y perfiles).
    pub fn index(self) -> usize {
        self as usize
    }

    /// Nombre estable en minúsculas (identificador para reportes).
    pub fn name(self) -> &'static str {
        match self {
            OffBallTrait::Marking => "marking",
            OffBallTrait::Positioning => "positioning",
            OffBallTrait::Vision => "vision",
            OffBallTrait::Aggression => "aggression",
            OffBallTrait::Speed => "speed",
            OffBallTrait::Acceleration => "acceleration",
            OffBallTrait::Stamina => "stamina",
            OffBallTrait::Concentration => "concentration",
            OffBallTrait::Teamwork => "teamwork",
            OffBallTrait::Interception => "interception",
        }
    }

    /// Etiqueta en español.
    pub fn label(self) -> &'static str {
        match self {
            OffBallTrait::Marking => "marcaje",
            OffBallTrait::Positioning => "posicionamiento",
            OffBallTrait::Vision => "visión",
            OffBallTrait::Aggression => "agresividad",
            OffBallTrait::Speed => "velocidad",
            OffBallTrait::Acceleration => "aceleración",
            OffBallTrait::Stamina => "resistencia",
            OffBallTrait::Concentration => "concentración",
            OffBallTrait::Teamwork => "trabajo en equipo",
            OffBallTrait::Interception => "intercepción",
        }
    }

    /// Atributos reales que alimentan el rasgo y con qué peso (suman 1).
    ///
    /// El mapeo traduce los nombres de PES a los atributos que Rustball ya
    /// guarda: `Defence`/`Ball Winning` -> `defending`, `Explosive Power` ->
    /// `acceleration`, `Teamwork` -> `passing` + `stamina` + `vision` (la
    /// conexión del equipo se apoya en el pase y en la lectura), etc.
    pub fn sources(self) -> &'static [(AttributeField, f32)] {
        match self {
            OffBallTrait::Marking => &[(AttributeField::Defending, 1.0)],
            OffBallTrait::Positioning => &[
                (AttributeField::Vision, 0.5),
                (AttributeField::Defending, 0.5),
            ],
            OffBallTrait::Vision => &[(AttributeField::Vision, 1.0)],
            OffBallTrait::Aggression => &[
                (AttributeField::Tackling, 0.6),
                (AttributeField::Physical, 0.4),
            ],
            OffBallTrait::Speed => &[(AttributeField::Pace, 1.0)],
            OffBallTrait::Acceleration => &[(AttributeField::Acceleration, 1.0)],
            OffBallTrait::Stamina => &[(AttributeField::Stamina, 1.0)],
            OffBallTrait::Concentration => &[
                (AttributeField::Vision, 0.4),
                (AttributeField::Stamina, 0.3),
                (AttributeField::Defending, 0.3),
            ],
            OffBallTrait::Teamwork => &[
                (AttributeField::Passing, 0.5),
                (AttributeField::Stamina, 0.3),
                (AttributeField::Vision, 0.2),
            ],
            OffBallTrait::Interception => &[
                (AttributeField::Defending, 0.4),
                (AttributeField::Acceleration, 0.3),
                (AttributeField::Vision, 0.3),
            ],
        }
    }

    /// Valor del rasgo normalizado (0..1) para un jugador.
    pub fn rating(self, attributes: &Attributes) -> f32 {
        let sources = self.sources();
        let total: f32 = sources.iter().map(|(_, weight)| *weight).sum();
        if total <= f32::EPSILON {
            return 0.0;
        }
        let sum: f32 = sources
            .iter()
            .map(|(field, weight)| field.value(attributes) as f32 * *weight)
            .sum();
        (sum / (total * 99.0)).clamp(0.0, 1.0)
    }
}

/// Los diez rasgos de un jugador, normalizados 0..1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TraitProfile {
    ratings: [f32; 10],
}

impl TraitProfile {
    /// Perfil derivado de los atributos reales.
    pub fn from_attributes(attributes: &Attributes) -> Self {
        let mut ratings = [0.0; 10];
        for trait_ in OffBallTrait::ALL {
            ratings[trait_.index()] = trait_.rating(attributes);
        }
        Self { ratings }
    }

    /// Perfil con todos los rasgos en el mismo valor (pruebas y casos límite).
    pub fn uniform(value: f32) -> Self {
        Self {
            ratings: [value.clamp(0.0, 1.0); 10],
        }
    }

    pub fn get(&self, trait_: OffBallTrait) -> f32 {
        self.ratings[trait_.index()]
    }

    /// Todos los rasgos en el orden de [`OffBallTrait::ALL`].
    pub fn ratings(&self) -> [f32; 10] {
        self.ratings
    }

    /// Promedio de los rasgos: una medida rápida del nivel del jugador.
    pub fn average(&self) -> f32 {
        self.ratings.iter().sum::<f32>() / self.ratings.len() as f32
    }
}

// ---------------------------------------------------------------------------
// 2. Tabla rasgo -> efecto
// ---------------------------------------------------------------------------

/// Una fila de la tabla documentada rasgo -> parámetro de comportamiento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectRow {
    pub trait_: OffBallTrait,
    /// Parámetros de [`AttributeEffects`] que escala.
    pub parameters: &'static str,
    /// Efecto observable en la simulación.
    pub effect: &'static str,
}

/// Tabla completa atributo -> efecto (la que consume [`AttributeEffects`]).
///
/// Es la respuesta a "definir una tabla atributo -> efecto": cada rasgo deriva
/// de atributos reales ([`OffBallTrait::sources`]) y escala uno o más
/// parámetros concretos del comportamiento sin balón.
pub const EFFECT_TABLE: [EffectRow; 10] = [
    EffectRow {
        trait_: OffBallTrait::Marking,
        parameters: "mark_gap, mark_reaction",
        effect: "marcaje bajo = marca floja (hasta 2,8 m), llega tarde al desmarque y casi no incomoda; \
                 marcaje alto = marca pegada (0,6 m), reacciona antes e intercepta más",
    },
    EffectRow {
        trait_: OffBallTrait::Positioning,
        parameters: "engage_radius, cover_quality",
        effect: "extiende la distancia a la que se empareja y presiona (5..12 m), mejora el ángulo \
                 y la profundidad de la cobertura y la basculación",
    },
    EffectRow {
        trait_: OffBallTrait::Vision,
        parameters: "run_smartness, anticipation, offside_discipline",
        effect: "elige mejor el espacio libre y el tercer hombre, anticipa el pase y respeta la línea \
                 de offside en vez de arrancar a ciegas",
    },
    EffectRow {
        trait_: OffBallTrait::Aggression,
        parameters: "press_commit",
        effect: "se compromete más en la presión y en el quite: gana más balones y deja más espacio \
                 a las espaldas si lo superan",
    },
    EffectRow {
        trait_: OffBallTrait::Speed,
        parameters: "run_frequency, recovery_speed",
        effect: "llega antes a la marca y a la corrida, y aguanta la persecución del desmarque",
    },
    EffectRow {
        trait_: OffBallTrait::Acceleration,
        parameters: "intercept_reach, anticipation",
        effect: "cierra más rápido sobre el balón: radio extra de intercepción y mejor punto de \
                 encuentro con el pase",
    },
    EffectRow {
        trait_: OffBallTrait::Stamina,
        parameters: "stamina_factor, support_delay",
        effect: "sostiene el esfuerzo: menos retraso en apoyar y cubrir y menos caída con el cansancio",
    },
    EffectRow {
        trait_: OffBallTrait::Concentration,
        parameters: "offside_discipline, error_rate",
        effect: "menos errores: no se duerme en la marca, no rompe la línea y no arranca antes de \
                 tiempo (menos offsides evitables)",
    },
    EffectRow {
        trait_: OffBallTrait::Teamwork,
        parameters: "line_coordination, support_delay, cover_quality",
        effect: "coordina la línea y las coberturas; con conexión alta el apoyo y el relevo llegan sin \
                 espera (umbral PES de 50/70)",
    },
    EffectRow {
        trait_: OffBallTrait::Interception,
        parameters: "intercept_reach",
        effect: "radio extra para cortar pases y balones sueltos: el que lee el pase lo corta antes",
    },
];

/// Tabla rasgo -> efecto en forma de slice (para reportes y tests).
pub fn effect_table() -> &'static [EffectRow] {
    &EFFECT_TABLE
}

/// Parámetros de comportamiento sin balón de un jugador, derivados de sus
/// rasgos. Escalan las decisiones de [`attack_decision`] y
/// [`defence_decision`], y el motor los aplica en el posicionamiento.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttributeEffects {
    /// Distancia que mantiene al rival que marca, en metros (marcaje bajo =
    /// floja, alta = pegada).
    pub mark_gap: f32,
    /// 0..1: rapidez con la que corrige el desmarque del rival.
    pub mark_reaction: f32,
    /// Distancia (m) a la que se empareja/presiona sin balón.
    pub engage_radius: f32,
    /// Radio extra (m) para cortar pases y balones sueltos.
    pub intercept_reach: f32,
    /// Retraso (s) del apoyo y la cobertura por sincronía de equipo.
    pub support_delay: f32,
    /// 0..1: calidad con la que elige el espacio para desmarcarse.
    pub run_smartness: f32,
    /// 0..1: frecuencia con la que rompe o se desmarca.
    pub run_frequency: f32,
    /// 0..1: disciplina para no quedar adelantado (timing de offside).
    pub offside_discipline: f32,
    /// 0..1: calidad del ángulo y la profundidad de cobertura.
    pub cover_quality: f32,
    /// 0..1: ganas de comprometerse en la presión.
    pub press_commit: f32,
    /// 0..1: lectura del pase para interceptarlo.
    pub anticipation: f32,
    /// 0..1: probabilidad de error (marca floja, arranque mal temporizado).
    pub error_rate: f32,
    /// Multiplicador de aguante (0.6..1.1).
    pub stamina_factor: f32,
    /// 0..1: sincronía de la línea defensiva.
    pub line_coordination: f32,
}

impl AttributeEffects {
    /// Efectos a partir de los atributos reales.
    pub fn from_attributes(attributes: &Attributes) -> Self {
        Self::from_profile(&TraitProfile::from_attributes(attributes))
    }

    /// Efectos a partir de un perfil de rasgos.
    ///
    /// Las fórmulas están acotadas a rangos jugables y cada una nombra el
    /// parámetro de PES que la inspira.
    pub fn from_profile(profile: &TraitProfile) -> Self {
        let marking = profile.get(OffBallTrait::Marking);
        let positioning = profile.get(OffBallTrait::Positioning);
        let vision = profile.get(OffBallTrait::Vision);
        let aggression = profile.get(OffBallTrait::Aggression);
        let speed = profile.get(OffBallTrait::Speed);
        let acceleration = profile.get(OffBallTrait::Acceleration);
        let stamina = profile.get(OffBallTrait::Stamina);
        let concentration = profile.get(OffBallTrait::Concentration);
        let teamwork = profile.get(OffBallTrait::Teamwork);
        let interception = profile.get(OffBallTrait::Interception);
        Self {
            // defenceMark.json: distancia de marcaje y continuidad de la marca.
            mark_gap: lerp(
                2.8,
                0.6,
                (marking * 0.8 + positioning * 0.2).clamp(0.0, 1.0),
            ),
            mark_reaction: (0.2 + marking * 0.55 + concentration * 0.25).clamp(0.0, 1.0),
            // defence.json: matchUpLimitDistDefensiveAwareness (5..12 m).
            engage_radius: lerp(5.0, 12.0, positioning),
            // ball winning + explosiveness: alcance del corte.
            intercept_reach: lerp(0.05, 0.7, interception),
            // passSupport.json: maxWaitTime según conexión (Teamwork).
            support_delay: lerp(0.9, 0.15, teamwork),
            run_smartness: (positioning * 0.5 + vision * 0.5).clamp(0.0, 1.0),
            run_frequency: (0.3 + vision * 0.3 + speed * 0.2 + stamina * 0.2).clamp(0.0, 1.0),
            offside_discipline: (concentration * 0.6 + vision * 0.4).clamp(0.0, 1.0),
            cover_quality: (positioning * 0.6 + teamwork * 0.4).clamp(0.0, 1.0),
            press_commit: (aggression * 0.5 + stamina * 0.3 + concentration * 0.2).clamp(0.0, 1.0),
            anticipation: (vision * 0.5 + concentration * 0.3 + acceleration * 0.2).clamp(0.0, 1.0),
            error_rate: (1.0
                - (marking * 0.3 + positioning * 0.25 + concentration * 0.25 + teamwork * 0.2))
                .clamp(0.0, 1.0),
            stamina_factor: 0.6 + stamina * 0.5,
            line_coordination: (teamwork * 0.5 + concentration * 0.3 + positioning * 0.2)
                .clamp(0.0, 1.0),
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Contextos con histéresis
// ---------------------------------------------------------------------------

/// Contexto de forma del equipo para la IA sin balón: equivale a los tres
/// grupos de alineación de PES 2017 (`kickoff` / `attack` / `defence`).
///
/// Es el estado con histéresis que deciden los comportamientos sin balón
/// ([`ContextState`]). La alineación editable de cada grupo vive en
/// [`rb_data::FormationContext`] (`Formation::contexts`), y el único mapeo
/// entre ambos enums es [`ShapeContext::data_context`] (también como
/// `From<ShapeContext> for rb_data::FormationContext`). No son el mismo
/// concepto: éste es un estado de IA que cambia solo durante el partido;
/// aquél es el conjunto de puestos que el usuario edita.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShapeContext {
    /// Saque o reanudación: se congelan los otros dos.
    #[default]
    Kickoff,
    /// Con balón propio.
    Attack,
    /// Sin balón.
    Defence,
}

/// Alias de compatibilidad del nombre anterior de [`ShapeContext`].
///
/// Se mantiene porque `rb-app` todavía lo nombra así; el nombre propio del
/// concepto es `ShapeContext`. No agregar usos nuevos: para pasar a la
/// formación editable está [`ShapeContext::data_context`].
pub type FormationContext = ShapeContext;

impl ShapeContext {
    pub fn label(self) -> &'static str {
        match self {
            ShapeContext::Kickoff => "inicio",
            ShapeContext::Attack => "ataque",
            ShapeContext::Defence => "defensa",
        }
    }

    /// Contexto de alineación de [`rb_data`] equivalente.
    ///
    /// Único mapeo entre los dos enums, en un solo lugar:
    /// `Kickoff -> Kickoff`, `Attack -> WithBall` (el equipo tiene la pelota) y
    /// `Defence -> WithoutBall` (no la tiene).
    pub fn data_context(self) -> rb_data::FormationContext {
        match self {
            ShapeContext::Kickoff => rb_data::FormationContext::Kickoff,
            ShapeContext::Attack => rb_data::FormationContext::WithBall,
            ShapeContext::Defence => rb_data::FormationContext::WithoutBall,
        }
    }
}

impl From<ShapeContext> for rb_data::FormationContext {
    fn from(context: ShapeContext) -> Self {
        context.data_context()
    }
}

/// No cambiar dos veces seguidas antes de este tiempo.
pub const MIN_DWELL: f32 = 0.8;
/// Posesión propia estable que confirma el contexto de ataque.
pub const ATTACK_CONFIRM: f32 = 0.35;
/// Pérdida estable que confirma el contexto de defensa (más lenta que el
/// ataque: evita el ping-pong de un rebote).
pub const DEFENCE_CONFIRM: f32 = 0.5;
/// Ventana de transición tras un cambio de posesión: contra para el que la
/// ganó, contra-presión para el que la perdió.
pub const COUNTER_WINDOW: f32 = 4.0;

/// Estado de contexto de un equipo con histéresis y ventana de transición.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContextState {
    /// Contexto confirmado.
    pub context: ShapeContext,
    /// Segundos desde el último cambio de contexto.
    since_change: f32,
    /// Segundos de posesión (+ propia) o de falta de posesión (-).
    possession_streak: f32,
    /// Segundos restantes de la ventana de transición.
    counter_until: f32,
    /// Último equipo dueño del balón (None = balón suelto o en vuelo).
    last_owner: Option<usize>,
    /// Cambió de contexto en el último [`ContextState::update`].
    pub changed: bool,
}

impl Default for ContextState {
    fn default() -> Self {
        Self::new()
    }
}

impl ContextState {
    pub fn new() -> Self {
        Self {
            context: ShapeContext::Kickoff,
            since_change: 0.0,
            possession_streak: 0.0,
            counter_until: 0.0,
            last_owner: None,
            changed: false,
        }
    }

    /// Avanza el estado. `possession` es el equipo dueño del balón (`None` si
    /// está suelto); `restart` congela el contexto durante una reanudación.
    pub fn update(
        &mut self,
        dt: f32,
        possession: Option<usize>,
        team: usize,
        restart: bool,
    ) -> ShapeContext {
        self.changed = false;
        self.since_change += dt;
        self.counter_until = (self.counter_until - dt).max(0.0);
        if restart {
            return self.context;
        }
        // La ventana de transición se abre sólo cuando el balón cambia de dueño
        // entre equipos: un pase en vuelo (None) no es una recuperación y no
        // debe reiniciarla ni cortarla.
        if let (Some(before), Some(now)) = (self.last_owner, possession) {
            if before != now {
                self.counter_until = COUNTER_WINDOW;
                self.possession_streak = 0.0;
            }
        }
        self.last_owner = possession;
        // Balón suelto o en vuelo: no confirma ni ataque ni defensa.
        if let Some(owner) = possession {
            if owner == team {
                self.possession_streak = self.possession_streak.max(0.0) + dt;
            } else {
                self.possession_streak = self.possession_streak.min(0.0) - dt;
            }
        }
        let target = if self.possession_streak >= ATTACK_CONFIRM {
            ShapeContext::Attack
        } else if self.possession_streak <= -DEFENCE_CONFIRM {
            ShapeContext::Defence
        } else {
            self.context
        };
        if target != self.context && self.since_change >= MIN_DWELL {
            self.context = target;
            self.since_change = 0.0;
            self.changed = true;
        }
        self.context
    }

    /// Fuerza el contexto (por ejemplo al reanudar un saque) y reinicia la
    /// permanencia.
    pub fn force(&mut self, context: ShapeContext) {
        if self.context != context {
            self.context = context;
            self.since_change = 0.0;
        }
    }

    /// ¿Está abierta la ventana de transición (contra o contra-presión)?
    pub fn counter_active(&self) -> bool {
        self.counter_until > 0.0
    }

    /// Segundos restantes de la ventana de transición.
    pub fn counter_remaining(&self) -> f32 {
        self.counter_until
    }

    /// Segundos acumulados de posesión (+) o de defensa (-), para métricas.
    pub fn possession_streak(&self) -> f32 {
        self.possession_streak
    }
}

// ---------------------------------------------------------------------------
// 4a. Selector de ataque sin balón
// ---------------------------------------------------------------------------

/// Qué busca un jugador de campo cuando su equipo tiene el balón.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttackIntent {
    /// Apoyo corto y seguro (salida).
    SupportShort,
    /// Apoyo de progresión (segunda línea).
    SupportProgressive,
    /// Tercer hombre: ofrecerse por delante del receptor para la devolución.
    ThirdMan,
    /// Ruptura al espacio a espaldas de la línea.
    RunInBehind,
    /// Arrastrar la marca para abrir espacio al portador.
    DragMarker,
    /// Crear espacio ocupando el hueco libre.
    CreateSpace,
    /// Lateral que se suma al ataque por su banda.
    Overlap,
    /// Sostener amplitud y posición.
    HoldWidth,
}

impl AttackIntent {
    pub fn label(self) -> &'static str {
        match self {
            AttackIntent::SupportShort => "apoyo corto",
            AttackIntent::SupportProgressive => "apoyo de progresión",
            AttackIntent::ThirdMan => "tercer hombre",
            AttackIntent::RunInBehind => "ruptura al espacio",
            AttackIntent::DragMarker => "arrastrar marca",
            AttackIntent::CreateSpace => "crear espacio",
            AttackIntent::Overlap => "superposición",
            AttackIntent::HoldWidth => "sostener amplitud",
        }
    }

    /// ¿Es una corrida que busca el espacio (y por lo tanto pelea el offside)?
    pub fn is_run(self) -> bool {
        matches!(
            self,
            AttackIntent::RunInBehind | AttackIntent::ThirdMan | AttackIntent::Overlap
        )
    }
}

/// Todo lo que el motor sabe de un jugador sin balón en ataque.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackInput {
    pub pos: Vec2,
    pub base: Vec2,
    pub ball: Vec2,
    pub carrier: Vec2,
    /// Cancha del partido: el centro y el ancho cambian en formato reducido.
    pub pitch: PitchGeometry,
    /// +1 ataca hacia x creciente, -1 hacia x decreciente.
    pub dir: f32,
    /// Línea de offside del equipo atacante (x).
    pub offside_line: f32,
    /// Rival que lo está marcando.
    pub marker: Option<Vec2>,
    /// Puesto entre los compañeros más cercanos al portador (0 = el más cerca).
    pub support_rank: Option<usize>,
    /// El carril portador -> jugador está libre de rivales.
    pub lane_clear: bool,
    /// Compañero que puede hacer de enlace para el tercer hombre.
    pub third_man: Option<Vec2>,
    pub role: AiRole,
    /// Se suma al ataque (nivel de apoyo del equipo, instrucción individual).
    pub joiner: bool,
    pub context: ShapeContext,
    pub countering: bool,
    pub instructions: TeamInstructions,
    pub effects: AttributeEffects,
    pub stamina: f32,
    // -- medidas de la capa espacial (ver `crate::spatial`) --
    /// Sombra del carril portador -> jugador (0 = tapado, 1 = limpio).
    pub lane_shadow: f32,
    /// Desplazamiento lateral sugerido para recuperar línea limpia.
    pub lane_shift: Vec2,
    /// Distancia al rival más cercano del portador (m).
    pub carrier_pressure: f32,
    /// Espacio libre detrás de la última línea rival en este carril (m).
    pub space_behind_line: f32,
    /// Hueco central-lateral disponible (m): la ruptura ataca la diagonal.
    pub central_lateral_gap: f32,
    /// Diferencia de control espacial a favor del equipo (-1..1).
    pub pitch_space: f32,
    /// Bono de complementariedad Fix & Break (0..0.6).
    pub fix_break_bonus: f32,
}

/// Decisión de un jugador sin balón en ataque.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackDecision {
    pub intent: AttackIntent,
    pub target: Vec2,
    /// Cuánto pesa sobre el objetivo base (0..1).
    pub weight: f32,
    /// x relativa a la línea: negativo = habilitado esperando, positivo = riesgo
    /// de offside.
    pub offside_margin: f32,
}

/// Margen de timing respecto de la línea de offside.
///
/// Un jugador disciplinado espera detrás de la línea; uno con poca
/// concentración arranca antes de tiempo, sobre todo en la ventana de contra,
/// y queda adelantado.
pub fn offside_margin(countering: bool, discipline: f32) -> f32 {
    let discipline = discipline.clamp(0.0, 1.0);
    let hold = -1.2 - discipline * 1.6;
    let risk = if countering { 2.5 } else { 1.2 };
    hold + (1.0 - discipline) * risk
}

/// Selector de ataque sin balón (cascada de prioridad, sin RNG).
///
/// Orden: tercer hombre > marcado encima (crear espacio / arrastrar) > apoyo
/// por rango > ruptura al espacio > superposición > sostener amplitud. El
/// estilo y las instrucciones del equipo cambian distancias, pesos y
/// preferencias; los atributos cambian la calidad de cada uno.
///
/// Después de la cascada se aplica la capa espacial ([`refine_attack_decision`]):
/// sombra del carril, apoyo vs ruptura y complementariedad Fix & Break.
pub fn attack_decision(input: &AttackInput) -> AttackDecision {
    let base = attack_decision_base(input);
    refine_attack_decision(input, base)
}

/// Cascada clásica de ataque sin balón, sin la capa espacial.
fn attack_decision_base(input: &AttackInput) -> AttackDecision {
    let effects = input.effects;
    let dir = if input.dir >= 0.0 { 1.0 } else { -1.0 };
    let forward = Vec2::new(dir, 0.0);
    let margin = offside_margin(input.countering, effects.offside_discipline);
    // Nunca se pide un objetivo más adelantado que lo que permite el timing.
    let hold_onside = |target: Vec2| -> Vec2 {
        let relative = (target.x - input.offside_line) * dir;
        if relative > margin {
            Vec2::new(input.offside_line + dir * margin, target.y)
        } else {
            target
        }
    };
    let style = input.instructions.style;

    // 1) Tercer hombre: un compañero de enlace por delante del portador.
    if let Some(link) = input.third_man {
        let rank = input.support_rank.unwrap_or(9);
        let link_gap = (input.carrier - link).length();
        let ahead_of_link = (input.pos.x - link.x) * dir > 1.0;
        // Un defensor no se convierte en tercer hombre salvo que el equipo lo
        // mande al ataque: la línea no se regala.
        let allowed = input.role != AiRole::Defender || input.joiner;
        if allowed && rank <= 2 && link_gap < 18.0 && ahead_of_link && input.lane_clear {
            let depth = 7.0 + effects.run_smartness * 7.0;
            let target = hold_onside(link + forward * depth);
            return AttackDecision {
                intent: AttackIntent::ThirdMan,
                target,
                weight: 0.45 + effects.run_smartness * 0.25,
                offside_margin: margin,
            };
        }
    }

    // 2) Marcado encima: zafarse. El inteligente ocupa el hueco libre; el que
    // tiene más espíritu de equipo arrastra al marcador.
    if let Some(marker) = input.marker {
        let mark_distance = marker.distance(input.pos);
        if mark_distance < 3.2 {
            let side = if input.pos.y >= marker.y { 1.0 } else { -1.0 };
            if effects.run_smartness >= effects.cover_quality {
                // Crear espacio: al lado libre y en línea de pase con el
                // portador, ni delante del offside ni encima de otro puesto.
                let target = hold_onside(Vec2::new(
                    input.carrier.x + forward.x * 3.0,
                    input.pos.y - side * (5.0 + effects.run_smartness * 4.0),
                ));
                return AttackDecision {
                    intent: AttackIntent::CreateSpace,
                    target,
                    weight: 0.35 + effects.run_smartness * 0.25,
                    offside_margin: margin,
                };
            }
            // Arrastrar marca: me voy con el marcador hacia la banda para que el
            // carril del portador quede libre.
            let target = hold_onside(input.pos + Vec2::new(dir * 2.0, side * 7.0));
            return AttackDecision {
                intent: AttackIntent::DragMarker,
                target,
                weight: 0.3 + (1.0 - effects.error_rate) * 0.25,
                offside_margin: margin,
            };
        }
    }

    // 3) Apoyos por rango de cercanía al portador.
    if let Some(rank) = input.support_rank {
        let lateral = if input.pos.y >= input.carrier.y {
            1.0
        } else {
            -1.0
        };
        if rank == 0 && input.pos.distance(input.carrier) < 32.0 {
            // Salida segura: a la altura del portador, un poco atrás, abierto.
            let radius = match style {
                PlayingStyle::Possession => 8.0,
                PlayingStyle::Balanced => 10.0,
                PlayingStyle::Counter => 12.0,
            };
            let target = hold_onside(
                input.carrier - forward * (radius * 0.45) + Vec2::new(0.0, lateral * radius * 0.55),
            );
            return AttackDecision {
                intent: AttackIntent::SupportShort,
                target,
                weight: 0.55 - effects.support_delay.min(0.3),
                offside_margin: margin,
            };
        }
        if rank == 1 && input.pos.distance(input.carrier) < 36.0 {
            // Progresión: delante del portador, en un carril, respetando la
            // línea; el ritmo del equipo estira la oferta.
            let depth = 12.0 + input.instructions.tempo as f32 / 100.0 * 6.0;
            let target =
                hold_onside(input.carrier + forward * depth + Vec2::new(0.0, lateral * 6.0));
            return AttackDecision {
                intent: AttackIntent::SupportProgressive,
                target,
                weight: 0.45 + effects.vision_weight(),
                offside_margin: margin,
            };
        }
    }

    // 4) Ruptura al espacio: delantero, contra o apoyo agresivo. Nunca la
    // última línea salvo que el plan la mande al ataque, y sólo cerca de la
    // jugada: un defensor en su área no corre 18 m hacia adelante.
    let support_level = input.instructions.support_level();
    let near_play = (input.pos.x - input.ball.x) * dir > -18.0;
    let can_run = input.role != AiRole::Defender || input.joiner;
    let wants_run = can_run
        && near_play
        && (input.role == AiRole::Attacker
            || (input.countering && effects.run_frequency > 0.45)
            || (support_level >= 3 && effects.run_frequency > 0.55)
            || (style == PlayingStyle::Counter && effects.run_frequency > 0.4));
    if wants_run && input.stamina > 0.15 {
        let depth = if input.countering { 14.0 } else { 9.0 };
        let target = hold_onside(input.pos + forward * depth);
        return AttackDecision {
            intent: AttackIntent::RunInBehind,
            target,
            weight: 0.25 + effects.run_frequency * 0.2,
            offside_margin: margin,
        };
    }

    // 5) Lateral que se suma por su banda.
    if input.role == AiRole::Defender && support_level >= 2 {
        let target = hold_onside(input.base + forward * 9.0);
        return AttackDecision {
            intent: AttackIntent::Overlap,
            target,
            weight: 0.3,
            offside_margin: margin,
        };
    }

    // 6) Sostener amplitud: la instrucción de amplitud manda sobre la base.
    let center = input.pitch.width / 2.0;
    let width = 0.75 + input.instructions.width as f32 / 100.0 * 0.5;
    let target = Vec2::new(
        input.base.x + dir * 2.0,
        center + (input.base.y - center) * width,
    );
    AttackDecision {
        intent: AttackIntent::HoldWidth,
        target: hold_onside(target),
        weight: 0.22,
        offside_margin: margin,
    }
}

/// Aplica la capa espacial sobre la decisión clásica:
///
/// 1. **Sombra de cobertura**: si el carril al portador está tapado
///    (`lane_shadow < 0.45`), el objetivo se corre lateralmente (`lane_shift`)
///    hasta recuperar línea limpia.
/// 2. **Apoyo vs ruptura**: cuando el motor midió el espacio detrás de la
///    última línea, el modelo de [`spatial::support_or_break`] puede cambiar
///    la intención: apoyo si el portador está presionado o en salida, ruptura
///    si hay espacio a la espalda. Una diferencia chica entre ambos puntajes no
///    cambia nada (la histéresis decide después).
/// 3. **Fix & Break**: el bono de complementariedad suma peso al desmarque.
/// 4. **Diagonal**: en ruptura, el hueco central-lateral corrige el objetivo.
pub fn refine_attack_decision(input: &AttackInput, decision: AttackDecision) -> AttackDecision {
    let mut out = decision;
    // 1) Sombra del carril: correrse perpendicular hasta ver la línea limpia.
    if input.lane_shadow < 0.45 && input.lane_shift.length_sq() > 1e-4 {
        out.target += input.lane_shift;
    }
    // 2) Apoyo vs ruptura sólo con la medición de espacio detrás de la línea.
    if input.space_behind_line > 0.0
        && matches!(
            out.intent,
            AttackIntent::RunInBehind
                | AttackIntent::SupportShort
                | AttackIntent::SupportProgressive
                | AttackIntent::ThirdMan
                | AttackIntent::CreateSpace
                | AttackIntent::DragMarker
        )
    {
        let choice = spatial::support_or_break(&support_break_input(input));
        let close = (choice.support_score - choice.break_score).abs() < 0.12;
        if !close {
            match choice.choice {
                SupportBreak::Break if out.intent != AttackIntent::RunInBehind => {
                    out.intent = AttackIntent::RunInBehind;
                    // La capa espacial ajusta el objetivo clásico, no lo
                    // reemplaza: el posicionamiento base sigue pesando.
                    out.target = out.target.lerp(choice.target, 0.45);
                    out.weight = choice.weight;
                }
                SupportBreak::Support if out.intent == AttackIntent::RunInBehind => {
                    out.intent = AttackIntent::SupportShort;
                    out.target = out.target.lerp(choice.target, 0.45);
                    out.weight = choice.weight;
                }
                _ => {}
            }
        }
    }
    // 3) Fix & Break: el que ataca el hueco dejado por el 9 suma peso.
    if input.fix_break_bonus > 0.0 {
        out.weight = (out.weight + input.fix_break_bonus * 0.5).clamp(0.0, 1.0);
    }
    // 4) Ruptura en diagonal al intervalo central-lateral.
    if out.intent == AttackIntent::RunInBehind && input.central_lateral_gap.abs() > 0.5 {
        out.target.y += input.central_lateral_gap * 0.4;
    }
    // Disciplina de línea: el refinamiento nunca adelanta al jugador más de lo
    // que la cascada base ya permitía. La ruptura se pide desde la posición
    // habilitada; el motor maneja el timing del arranque por separado.
    let dir = if input.dir >= 0.0 { 1.0 } else { -1.0 };
    if (out.target.x - decision.target.x) * dir > 0.0 {
        out.target.x = decision.target.x;
    }
    out
}

/// Traduce las medidas del motor a la entrada del modelo apoyo/ruptura.
pub fn support_break_input(input: &AttackInput) -> SupportBreakInput {
    let style = input.instructions.style;
    let possession_bias = match style {
        PlayingStyle::Possession => 0.85,
        PlayingStyle::Balanced => 0.5,
        PlayingStyle::Counter => 0.15,
    };
    let long_ball_bias = match style {
        PlayingStyle::Possession => 0.2,
        PlayingStyle::Balanced => 0.5,
        PlayingStyle::Counter => 0.85,
    };
    SupportBreakInput {
        pos: input.pos,
        carrier: input.carrier,
        carrier_pressure: input.carrier_pressure,
        build_up: (input.ball.x - input.pitch.center().x) * input.dir < -10.0,
        dir: input.dir,
        offside_line: input.offside_line,
        space_behind_line: input.space_behind_line,
        central_lateral_gap: input.central_lateral_gap,
        triangle_free: input.lane_clear && input.lane_shadow > 0.45,
        role_attacker: input.role == AiRole::Attacker,
        possession_bias,
        long_ball_bias,
        run_frequency: input.effects.run_frequency,
        stamina: input.stamina,
    }
}

/// Desplaza lateralmente un objetivo hasta que el carril desde `carrier` deje
/// de estar en sombra: prueba offsets perpendiculares crecientes a ambos lados
/// y devuelve el primero que alcanza `min_openness`; si ninguno lo logra,
/// devuelve el mejor de todos.
pub fn shift_target_off_shadow(
    carrier: Vec2,
    target: Vec2,
    defenders: &[DefenderShadow],
    min_openness: f32,
    pass_speed: f32,
) -> Vec2 {
    let open = |point: Vec2| spatial::pass_lane_openness(carrier, point, pass_speed, defenders);
    if open(target) >= min_openness {
        return target;
    }
    let segment = target - carrier;
    if segment.length_sq() < 1e-4 {
        return target;
    }
    let side = segment.normalized_or(Vec2::X).perp();
    let mut best = target;
    let mut best_openness = open(target);
    for offset in [2.0f32, 4.0, 6.0, 8.0, 10.0] {
        for sign in [1.0f32, -1.0] {
            let candidate = target + side * (offset * sign);
            let openness = open(candidate);
            if openness >= min_openness {
                return candidate;
            }
            if openness > best_openness {
                best_openness = openness;
                best = candidate;
            }
        }
    }
    best
}

/// Estado con histéresis de la intención de ataque sin balón.
///
/// El motor lo guarda por jugador y lo avanza cada tick: una intención se
/// sostiene 20-30 ticks antes de cambiar, así el jugador no oscila entre
/// apoyo y ruptura cada décima de segundo.
#[derive(Debug, Clone, Copy)]
pub struct AttackIntentState {
    hysteresis: IntentHysteresis,
    last: Option<AttackDecision>,
}

impl Default for AttackIntentState {
    fn default() -> Self {
        Self::new()
    }
}

impl AttackIntentState {
    pub fn new() -> Self {
        Self {
            hysteresis: IntentHysteresis::new(),
            last: None,
        }
    }

    /// Reinicia la intención (cambio de posesión, reanudación).
    pub fn reset(&mut self) {
        self.hysteresis.reset();
        self.last = None;
    }

    /// Avanza un tick del partido.
    pub fn tick(&mut self) {
        self.hysteresis.tick();
    }

    /// Observa una decisión candidata y devuelve la intención vigente. Si la
    /// histéresis todavía sostiene la anterior, devuelve la anterior completa
    /// (con su objetivo) en vez de la candidata.
    pub fn observe(&mut self, candidate: AttackDecision) -> AttackDecision {
        let class = intent_class(candidate.intent);
        let held = self.hysteresis.propose(class, candidate.weight);
        let chosen = if held == class {
            candidate
        } else {
            self.last.unwrap_or(candidate)
        };
        self.last = Some(chosen);
        chosen
    }
}

/// Clasifica una intención fina en apoyo o ruptura para la histéresis.
pub fn intent_class(intent: AttackIntent) -> SupportBreak {
    match intent {
        AttackIntent::RunInBehind | AttackIntent::ThirdMan | AttackIntent::Overlap => {
            SupportBreak::Break
        }
        _ => SupportBreak::Support,
    }
}

impl AttributeEffects {
    /// Peso del apoyo de progresión: la lectura del juego empuja la oferta y el
    /// error la frena.
    pub fn vision_weight(&self) -> f32 {
        (self.run_smartness * 0.2 - self.error_rate * 0.1).clamp(0.0, 0.2)
    }
}

// ---------------------------------------------------------------------------
// 4b. Selector de defensa sin balón
// ---------------------------------------------------------------------------

/// Qué hace un jugador de campo cuando el rival tiene el balón.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefenceIntent {
    /// Entrar a robar o anticipar.
    Press,
    /// Contener de pie, del lado del arco.
    Contain,
    /// Cubrir la espalda del que presiona.
    Cover,
    /// Marcar pegado al rival.
    MarkTight,
    /// Marcar a distancia (llega tarde o cuida la zona).
    MarkLoose,
    /// Seguir el desmarque del rival marcado.
    TrackRun,
    /// Cuidar la zona entre balón y arco.
    ZoneHold,
    /// Subir la línea coordinadamente.
    StepUp,
    /// Bajar la línea.
    Drop,
    /// Paso de trampa de offside.
    Trap,
    /// Contra-presión tras perder el balón.
    CounterPress,
    /// Repliegue ordenado.
    Retreat,
}

impl DefenceIntent {
    pub fn label(self) -> &'static str {
        match self {
            DefenceIntent::Press => "presionar",
            DefenceIntent::Contain => "contener",
            DefenceIntent::Cover => "cubrir",
            DefenceIntent::MarkTight => "marcar pegado",
            DefenceIntent::MarkLoose => "marcar suelto",
            DefenceIntent::TrackRun => "seguir desmarque",
            DefenceIntent::ZoneHold => "cuidar zona",
            DefenceIntent::StepUp => "subir línea",
            DefenceIntent::Drop => "bajar línea",
            DefenceIntent::Trap => "trampa de offside",
            DefenceIntent::CounterPress => "contra-presión",
            DefenceIntent::Retreat => "repliegue",
        }
    }
}

/// Rival marcado, con lo que necesita el modelo para llegar tarde o pegado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkInfo {
    pub pos: Vec2,
    pub vel: Vec2,
    /// Segundos restantes de desmarque en curso del rival.
    pub run_timer: f32,
}

/// Todo lo que el motor sabe de un jugador sin balón en defensa.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefenceInput {
    pub pos: Vec2,
    pub base: Vec2,
    pub ball: Vec2,
    pub carrier: Option<Vec2>,
    pub own_goal: Vec2,
    /// +1 ataca hacia x creciente, -1 hacia x decreciente (dirección del
    /// equipo que defiende).
    pub dir: f32,
    pub offside_line: f32,
    pub mark: Option<MarkInfo>,
    /// Puesto entre los compañeros más cercanos al balón (0 = el que presiona,
    /// 1 = el que cubre).
    pub cover_rank: Option<usize>,
    /// Es el jugador más cercano al portador rival.
    pub is_chaser: bool,
    pub context: ShapeContext,
    /// Ventana de contra-presión tras perder el balón.
    pub counter_pressing: bool,
    pub instructions: TeamInstructions,
    pub effects: AttributeEffects,
    pub stamina: f32,
    pub role: AiRole,
}

/// Decisión de un jugador sin balón en defensa.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefenceDecision {
    pub intent: DefenceIntent,
    pub target: Vec2,
    /// Cuánto pesa sobre el objetivo base (0..1).
    pub weight: f32,
    /// Distancia efectiva que mantiene al rival marcado.
    pub mark_gap: f32,
}

/// Selector de defensa sin balón (cascada de prioridad, sin RNG).
///
/// Orden: contra-presión > presión del más cercano > marcaje del más
/// peligroso > cobertura > línea coordinada/trampa > repliegue > zona. La
/// presión, la línea, el marcaje y la trampa de las instrucciones cambian los
/// objetivos; los atributos cambian la distancia, la reacción, la calidad de
/// cobertura y la disciplina.
pub fn defence_decision(input: &DefenceInput) -> DefenceDecision {
    let effects = input.effects;
    let dir = if input.dir >= 0.0 { 1.0 } else { -1.0 };
    let to_goal = (input.own_goal - input.ball).normalized_or(Vec2::new(-dir, 0.0));
    let scheme = input.instructions.marking;
    let pressing = input.instructions.pressing.factor();
    let gap = marking_gap(effects, scheme, input.context);

    // 1) Contra-presión: el que perdió el balón va a recuperarlo ya.
    if input.counter_pressing
        && input.context == ShapeContext::Defence
        && input.role != AiRole::Goalkeeper
        && input.pos.distance(input.ball) < 22.0
        && input.stamina > 0.12
    {
        // El más cercano ataca el balón; el resto cierra la salida hacia el
        // arco (segundo hombre de la contra-presión).
        let target = if input.is_chaser {
            input.ball + (input.ball - input.pos).normalized_or(Vec2::new(dir, 0.0)) * 1.0
        } else {
            input.ball + to_goal * (2.5 + effects.press_commit * 2.0)
        };
        return DefenceDecision {
            intent: DefenceIntent::CounterPress,
            target,
            weight: 0.45 + effects.press_commit * 0.25,
            mark_gap: gap,
        };
    }

    // 2) Presión del más cercano al portador: con buen posicionamiento se
    // empareja desde más lejos (DEF Awareness de PES), con malo sólo encima.
    if input.is_chaser {
        if let Some(carrier) = input.carrier {
            let distance = input.pos.distance(carrier);
            let target = if distance <= effects.engage_radius {
                // Entra al balón, del lado del arco.
                carrier + to_goal * 0.9
            } else {
                // Contiene: se queda en el camino al arco sin tirarse.
                input.pos.lerp(carrier + to_goal * 2.2, 0.35)
            };
            let intent = if distance <= effects.engage_radius {
                DefenceIntent::Press
            } else {
                DefenceIntent::Contain
            };
            return DefenceDecision {
                intent,
                target,
                weight: 0.55 + effects.press_commit * 0.2,
                mark_gap: gap,
            };
        }
    }

    // 3) Cobertura: el segundo más cercano se ubica entre balón y arco. Va
    // antes que el marcaje porque es el rol del que cubre la espalda del que
    // presiona (el motor lo resuelve igual).
    if input.cover_rank == Some(1) && input.role != AiRole::Attacker {
        let depth = 5.5 + effects.cover_quality * 3.5;
        let lateral = (input.pos.y - input.ball.y).clamp(-8.0, 8.0) * effects.cover_quality * 0.3;
        return DefenceDecision {
            intent: DefenceIntent::Cover,
            target: input.ball + to_goal * depth + Vec2::new(0.0, lateral),
            weight: 0.75,
            mark_gap: gap,
        };
    }

    // 4) Marcaje: al hombre más peligroso (o al asignado), con la distancia que
    // permite su habilidad de marcaje.
    if let Some(mark) = input.mark {
        // Llega tarde si su reacción es baja: apunta a donde el rival estaba.
        let lag_time = (1.0 - effects.mark_reaction) * 0.6;
        let read_pos = mark.pos - mark.vel * lag_time;
        let goal_side =
            read_pos + (input.own_goal - read_pos).normalized_or(Vec2::new(-dir, 0.0)) * gap;
        let intent = if mark.run_timer > 0.0 {
            DefenceIntent::TrackRun
        } else if gap < 1.2 {
            DefenceIntent::MarkTight
        } else {
            DefenceIntent::MarkLoose
        };
        let target = match scheme {
            // Al hombre: pegajoso, siempre del lado del arco.
            MarkingScheme::Man => goal_side,
            // Zonal: cuida la zona entre su puesto y el rival; con buena
            // reacción abandona más la zona para ajustar la marca.
            MarkingScheme::Zonal => {
                let weight = (0.3 + effects.mark_reaction * 0.35).clamp(0.2, 0.65);
                input.base.lerp(goal_side, weight)
            }
        };
        return DefenceDecision {
            intent,
            target,
            weight: 0.6 + effects.mark_reaction * 0.2,
            mark_gap: gap,
        };
    }

    // 5) Línea: trampa, subida coordinada o repliegue de la última línea.
    if input.role == AiRole::Defender {
        if input.instructions.offside_trap
            && (input.pos.x - input.offside_line) * dir < 0.0
            && effects.line_coordination > 0.45
        {
            return DefenceDecision {
                intent: DefenceIntent::Trap,
                target: Vec2::new(input.offside_line + dir * 0.5, input.pos.y),
                weight: 0.6,
                mark_gap: gap,
            };
        }
        if input.context == ShapeContext::Defence && input.pos.distance(input.ball) > 30.0 {
            return DefenceDecision {
                intent: DefenceIntent::Drop,
                target: input.base - Vec2::new(dir, 0.0) * 2.0,
                weight: 0.5,
                mark_gap: gap,
            };
        }
        if input.context == ShapeContext::Defence
            && (input.pos.x - input.offside_line) * dir < -2.0
            && pressing > 1.0
        {
            return DefenceDecision {
                intent: DefenceIntent::StepUp,
                target: Vec2::new(input.offside_line + dir * 1.0, input.pos.y),
                weight: 0.45 + effects.line_coordination * 0.2,
                mark_gap: gap,
            };
        }
    }

    // 6) Repliegue ordenado: lejos del balón y sin contra-presión, se ordena
    // detrás de la línea sin romper la forma.
    if input.context == ShapeContext::Defence
        && input.pos.distance(input.ball) > 26.0
        && input.stamina < 0.8
    {
        return DefenceDecision {
            intent: DefenceIntent::Retreat,
            target: input.base - Vec2::new(dir, 0.0) * (1.5 + effects.stamina_factor * 1.5),
            weight: 0.35,
            mark_gap: gap,
        };
    }

    // 7) Zona: bascular al balón sin abandonar la estructura.
    let zone = input.base.lerp(
        input.ball + to_goal * 6.0,
        0.15 + effects.cover_quality * 0.2,
    );
    DefenceDecision {
        intent: DefenceIntent::ZoneHold,
        target: zone,
        weight: 0.2,
        mark_gap: gap,
    }
}

/// Distancia efectiva al rival marcado, en metros.
///
/// Marcaje bajo = marca floja (hasta ~2,8 m); marcaje alto = pegada (0,6 m).
/// El esquema al hombre aprieta y el zonal suelta; en contexto de defensa se
/// aprieta un poco más.
pub fn marking_gap(effects: AttributeEffects, scheme: MarkingScheme, context: ShapeContext) -> f32 {
    let scheme_factor = match scheme {
        MarkingScheme::Man => 0.8,
        MarkingScheme::Zonal => 1.35,
    };
    let urgency = if context == ShapeContext::Defence {
        0.9
    } else {
        1.0
    };
    (effects.mark_gap * scheme_factor * urgency).clamp(0.35, 3.2)
}

// ---------------------------------------------------------------------------
// 5. Métricas
// ---------------------------------------------------------------------------

/// Métricas de la IA sin balón por equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OffBallMetrics {
    /// Opciones de pase muestreadas para el equipo con balón.
    pub pass_options: [u32; 2],
    /// Desmarques que terminaron en recepción del compañero.
    pub useful_runs: [u32; 2],
    /// Corridas armadas con timing adelantado (riesgo de offside).
    pub risky_runs: [u32; 2],
    /// Cambios a rol de cobertura (segundo hombre del bloque).
    pub covers: [u32; 2],
    /// Balones cortados a un pase rival.
    pub interceptions: [u32; 2],
    /// Offsides provocados por la trampa del equipo que defiende.
    pub offsides_forced: [u32; 2],
    /// Veces que un atacante se contuvo para no quedar adelantado.
    pub offsides_avoided: [u32; 2],
    /// Tercer hombre detectado como opción de pase.
    pub third_man_options: [u32; 2],
    /// Arrastres de marca para abrir espacio.
    pub drag_markers: [u32; 2],
    /// Contra-presiones iniciadas tras perder el balón.
    pub counter_presses: [u32; 2],
    /// Repliegues ordenados registrados.
    pub retreats: [u32; 2],
    /// Goles convertidos.
    pub goals: [u32; 2],
}

impl OffBallMetrics {
    /// Suma otro acumulado: agrega varios partidos en un reporte.
    pub fn accumulate(&mut self, other: &OffBallMetrics) {
        for team in 0..2 {
            self.pass_options[team] += other.pass_options[team];
            self.useful_runs[team] += other.useful_runs[team];
            self.risky_runs[team] += other.risky_runs[team];
            self.covers[team] += other.covers[team];
            self.interceptions[team] += other.interceptions[team];
            self.offsides_forced[team] += other.offsides_forced[team];
            self.offsides_avoided[team] += other.offsides_avoided[team];
            self.third_man_options[team] += other.third_man_options[team];
            self.drag_markers[team] += other.drag_markers[team];
            self.counter_presses[team] += other.counter_presses[team];
            self.retreats[team] += other.retreats[team];
            self.goals[team] += other.goals[team];
        }
    }

    /// Suma de todas las métricas (para reportes).
    pub fn total(&self) -> u32 {
        self.pass_options.iter().sum::<u32>()
            + self.useful_runs.iter().sum::<u32>()
            + self.risky_runs.iter().sum::<u32>()
            + self.covers.iter().sum::<u32>()
            + self.interceptions.iter().sum::<u32>()
            + self.offsides_forced.iter().sum::<u32>()
            + self.offsides_avoided.iter().sum::<u32>()
            + self.third_man_options.iter().sum::<u32>()
            + self.drag_markers.iter().sum::<u32>()
            + self.counter_presses.iter().sum::<u32>()
            + self.retreats.iter().sum::<u32>()
            + self.goals.iter().sum::<u32>()
    }

    /// Ratio de corridas con buen timing (0..1): 1 = todas habilitadas.
    pub fn run_timing_ratio(&self, team: usize) -> f32 {
        let team = team.min(1);
        let total = self.offsides_avoided[team] + self.risky_runs[team];
        if total == 0 {
            return 1.0;
        }
        self.offsides_avoided[team] as f32 / total as f32
    }

    /// Resumen legible en una línea para reportes y HUD.
    pub fn summary(&self) -> String {
        format!(
            "opciones de pase {}-{} · desmarques útiles {}-{} · tercer hombre {}-{} · \
             coberturas {}-{} · intercepciones {}-{} · offsides provocados {}-{} · \
             corridas habilitadas {}-{} (riesgo {}-{}) · contra-presiones {}-{} · goles {}-{}",
            self.pass_options[0],
            self.pass_options[1],
            self.useful_runs[0],
            self.useful_runs[1],
            self.third_man_options[0],
            self.third_man_options[1],
            self.covers[0],
            self.covers[1],
            self.interceptions[0],
            self.interceptions[1],
            self.offsides_forced[0],
            self.offsides_forced[1],
            self.offsides_avoided[0],
            self.offsides_avoided[1],
            self.risky_runs[0],
            self.risky_runs[1],
            self.counter_presses[0],
            self.counter_presses[1],
            self.goals[0],
            self.goals[1],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tactics::TacticalPreset;

    fn attrs(value: u8) -> Attributes {
        let mut attributes = Attributes::default();
        attributes.adjust(value as i32 - 60);
        attributes
    }

    fn instructions(preset: TacticalPreset) -> TeamInstructions {
        preset.instructions()
    }

    fn base_attack() -> AttackInput {
        AttackInput {
            pos: Vec2::new(40.0, 34.0),
            base: Vec2::new(40.0, 34.0),
            ball: Vec2::new(50.0, 34.0),
            carrier: Vec2::new(50.0, 34.0),
            pitch: PitchGeometry::STANDARD,
            dir: 1.0,
            offside_line: 70.0,
            marker: None,
            support_rank: Some(2),
            lane_clear: true,
            third_man: None,
            role: AiRole::Midfielder,
            joiner: true,
            context: ShapeContext::Attack,
            countering: false,
            instructions: instructions(TacticalPreset::Balanced),
            effects: AttributeEffects::from_attributes(&attrs(60)),
            stamina: 0.9,
            lane_shadow: 1.0,
            lane_shift: Vec2::ZERO,
            carrier_pressure: 10.0,
            space_behind_line: 0.0,
            central_lateral_gap: 0.0,
            pitch_space: 0.0,
            fix_break_bonus: 0.0,
        }
    }

    fn base_defence() -> DefenceInput {
        DefenceInput {
            pos: Vec2::new(35.0, 34.0),
            base: Vec2::new(35.0, 34.0),
            ball: Vec2::new(50.0, 34.0),
            carrier: Some(Vec2::new(50.0, 34.0)),
            own_goal: Vec2::new(0.0, 34.0),
            dir: 1.0,
            offside_line: 52.5,
            mark: None,
            cover_rank: None,
            is_chaser: false,
            context: ShapeContext::Defence,
            counter_pressing: false,
            instructions: instructions(TacticalPreset::Balanced),
            effects: AttributeEffects::from_attributes(&attrs(60)),
            stamina: 0.9,
            role: AiRole::Defender,
        }
    }

    #[test]
    fn every_trait_has_sources_that_sum_to_one() {
        for trait_ in OffBallTrait::ALL {
            let sources = trait_.sources();
            assert!(!sources.is_empty(), "{} sin fuentes", trait_.name());
            let total: f32 = sources.iter().map(|(_, weight)| *weight).sum();
            assert!(
                (total - 1.0).abs() < 1e-5,
                "{}: pesos suman {total}",
                trait_.name()
            );
            for (field, _) in sources {
                assert!(AttributeField::ALL.contains(field));
            }
        }
        // Los índices son estables y únicos.
        for (i, trait_) in OffBallTrait::ALL.iter().enumerate() {
            assert_eq!(trait_.index(), i, "{}", trait_.name());
        }
    }

    #[test]
    fn trait_ratings_follow_their_attributes() {
        let mut strong = attrs(40);
        strong.defending = 95;
        assert!(OffBallTrait::Marking.rating(&strong) > OffBallTrait::Marking.rating(&attrs(40)));
        // Un atributo ajeno no cambia el rasgo.
        let mut fast = attrs(40);
        fast.pace = 95;
        assert!(
            (OffBallTrait::Marking.rating(&fast) - OffBallTrait::Marking.rating(&attrs(40))).abs()
                < 1e-6
        );
        // Visión sube Visión y (con defensa) Posicionamiento.
        let mut visionary = attrs(40);
        visionary.vision = 99;
        assert!(OffBallTrait::Vision.rating(&visionary) > OffBallTrait::Vision.rating(&attrs(40)));
        assert!(
            OffBallTrait::Positioning.rating(&visionary)
                > OffBallTrait::Positioning.rating(&attrs(40))
        );
        // La resistencia alimenta Resistencia y Concentración.
        let mut durable = attrs(40);
        durable.stamina = 99;
        assert!(OffBallTrait::Stamina.rating(&durable) > OffBallTrait::Stamina.rating(&attrs(40)));
        assert!(
            OffBallTrait::Concentration.rating(&durable)
                > OffBallTrait::Concentration.rating(&attrs(40))
        );
    }

    #[test]
    fn ratings_are_normalized_and_monotonic() {
        let low = TraitProfile::from_attributes(&attrs(30));
        let high = TraitProfile::from_attributes(&attrs(95));
        for trait_ in OffBallTrait::ALL {
            let l = low.get(trait_);
            let h = high.get(trait_);
            assert!((0.0..=1.0).contains(&l) && (0.0..=1.0).contains(&h));
            assert!(h > l, "{} no crece: {l} -> {h}", trait_.name());
        }
        assert!(high.average() > low.average());
    }

    #[test]
    fn effect_table_documents_every_trait() {
        let table = effect_table();
        assert_eq!(table.len(), OffBallTrait::ALL.len());
        for trait_ in OffBallTrait::ALL {
            let row = table
                .iter()
                .find(|row| row.trait_ == trait_)
                .expect("cada rasgo tiene fila");
            assert!(!row.parameters.is_empty());
            assert!(!row.effect.is_empty());
        }
    }

    #[test]
    fn weak_players_mark_looser_and_intercept_less() {
        let weak = AttributeEffects::from_attributes(&attrs(30));
        let strong = AttributeEffects::from_attributes(&attrs(95));
        assert!(weak.mark_gap > strong.mark_gap, "marca floja vs pegada");
        assert!(weak.mark_reaction < strong.mark_reaction);
        assert!(weak.engage_radius < strong.engage_radius);
        assert!(weak.intercept_reach < strong.intercept_reach);
        assert!(weak.anticipation < strong.anticipation);
        assert!(weak.offside_discipline < strong.offside_discipline);
        assert!(weak.error_rate > strong.error_rate);
        assert!(weak.run_smartness < strong.run_smartness);
        assert!(weak.cover_quality < strong.cover_quality);
        assert!(weak.line_coordination < strong.line_coordination);
        assert!(weak.support_delay > strong.support_delay, "teamwork");
    }

    #[test]
    fn effects_stay_in_playable_ranges() {
        for value in [1u8, 30, 60, 95] {
            let effects = AttributeEffects::from_attributes(&attrs(value));
            assert!(
                (0.6..=2.8).contains(&effects.mark_gap),
                "{}",
                effects.mark_gap
            );
            assert!((0.0..=1.0).contains(&effects.mark_reaction));
            assert!((5.0..=12.0).contains(&effects.engage_radius));
            assert!((0.05..=0.7).contains(&effects.intercept_reach));
            assert!((0.15..=0.9).contains(&effects.support_delay));
            assert!((0.0..=1.0).contains(&effects.run_smartness));
            assert!((0.0..=1.0).contains(&effects.run_frequency));
            assert!((0.0..=1.0).contains(&effects.offside_discipline));
            assert!((0.0..=1.0).contains(&effects.cover_quality));
            assert!((0.0..=1.0).contains(&effects.press_commit));
            assert!((0.0..=1.0).contains(&effects.anticipation));
            assert!((0.0..=1.0).contains(&effects.error_rate));
            assert!((0.6..=1.1).contains(&effects.stamina_factor));
            assert!((0.0..=1.0).contains(&effects.line_coordination));
        }
    }

    #[test]
    fn context_confirms_attack_and_defence_with_hysteresis() {
        let mut state = ContextState::new();
        // Posesión estable propia: ataque en ~1 s (confirmación + permanencia).
        let mut t = 0.0;
        let mut reached = None;
        while t < 1.0 {
            state.update(1.0 / 60.0, Some(0), 0, false);
            t += 1.0 / 60.0;
            if state.context == ShapeContext::Attack {
                reached = Some(t);
                break;
            }
        }
        let reached = reached.expect("llega a ataque");
        assert!(reached <= 1.0, "tardó {reached}");
        // Pérdida estable: defensa en <= 1,2 s.
        let mut t = 0.0;
        let mut reached = None;
        while t < 1.2 {
            state.update(1.0 / 60.0, Some(1), 0, false);
            t += 1.0 / 60.0;
            if state.context == ShapeContext::Defence {
                reached = Some(t);
                break;
            }
        }
        let reached = reached.expect("llega a defensa");
        assert!(reached <= 1.2, "tardó {reached}");
    }

    #[test]
    fn a_bouncing_ball_does_not_oscillate_the_context() {
        let mut state = ContextState::new();
        let mut changes = 0;
        let mut steps = 0u32;
        // 60 s de posesión alternando cada 0,2 s: la histéresis de defensa
        // (0,5 s) no debería dejar que el contexto siga cada rebote.
        for _ in 0..3600 {
            let owner = if steps % 10 < 5 { 0 } else { 1 };
            state.update(1.0 / 60.0, Some(owner), 0, false);
            if state.changed {
                changes += 1;
            }
            steps += 1;
        }
        assert!(changes <= 2, "demasiados cambios de contexto: {changes}");
        // Con posesión estable y larga, el contexto queda en ataque.
        for _ in 0..120 {
            state.update(1.0 / 60.0, Some(0), 0, false);
        }
        assert_eq!(state.context, ShapeContext::Attack);
    }

    #[test]
    fn possession_change_opens_the_counter_window() {
        let mut state = ContextState::new();
        // Saque inicial: tener el balón no es una recuperación.
        for _ in 0..60 {
            state.update(1.0 / 60.0, Some(0), 0, false);
        }
        assert!(!state.counter_active(), "el saque no abre transición");
        // Pérdida: el rival lo toma y se abre la ventana de transición.
        state.update(1.0 / 60.0, Some(1), 0, false);
        assert!(state.counter_active(), "al perder el balón hay transición");
        assert!(state.counter_remaining() > 3.9);
        // Un pase en vuelo (balón sin dueño) no reinicia la ventana.
        for _ in 0..60 {
            state.update(1.0 / 60.0, None, 0, false);
        }
        assert!(state.counter_active());
        assert!(state.counter_remaining() < 3.5);
        // La ventana expira con el reloj.
        for _ in 0..300 {
            state.update(1.0 / 60.0, Some(1), 0, false);
        }
        assert!(!state.counter_active());
        // Recuperar el balón la reabre.
        state.update(1.0 / 60.0, Some(0), 0, false);
        assert!(state.counter_active());
        assert!(state.counter_remaining() > 3.5);
    }

    #[test]
    fn restarts_freeze_the_context() {
        let mut state = ContextState::new();
        for _ in 0..120 {
            state.update(1.0 / 60.0, None, 0, true);
        }
        assert_eq!(state.context, ShapeContext::Kickoff);
        state.force(ShapeContext::Defence);
        assert_eq!(state.context, ShapeContext::Defence);
    }

    #[test]
    fn shape_context_maps_to_the_editable_formation_context() {
        use rb_data::FormationContext as DataContext;
        assert_eq!(ShapeContext::Kickoff.data_context(), DataContext::Kickoff);
        assert_eq!(ShapeContext::Attack.data_context(), DataContext::WithBall);
        assert_eq!(
            ShapeContext::Defence.data_context(),
            DataContext::WithoutBall
        );
        // El mapeo también está como `From`, en el mismo lugar.
        assert_eq!(
            DataContext::from(ShapeContext::Attack),
            DataContext::WithBall
        );
        // El alias de compatibilidad es el mismo tipo.
        let legacy: FormationContext = ShapeContext::Defence;
        assert_eq!(legacy, ShapeContext::Defence);
    }

    #[test]
    fn offside_margin_rewards_discipline() {
        let sharp = offside_margin(true, 0.95);
        let dull = offside_margin(true, 0.1);
        assert!(sharp < 0.0, "el disciplinado espera habilitado: {sharp}");
        assert!(dull > sharp, "el flojo arranca antes: {dull}");
        assert!(offside_margin(false, 0.1) <= offside_margin(true, 0.1));
    }

    #[test]
    fn third_man_beats_plain_support() {
        let mut input = base_attack();
        input.support_rank = Some(1);
        input.third_man = Some(Vec2::new(56.0, 32.0));
        input.pos = Vec2::new(60.0, 34.0);
        let decision = attack_decision(&input);
        assert_eq!(decision.intent, AttackIntent::ThirdMan);
        assert!(
            decision.target.x > input.third_man.unwrap().x,
            "se ofrece adelante"
        );
        assert!(decision.offside_margin < 0.5);
        // Sin enlace, el mismo jugador juega de apoyo.
        input.third_man = None;
        assert_eq!(
            attack_decision(&input).intent,
            AttackIntent::SupportProgressive
        );
    }

    #[test]
    fn being_marked_triggers_an_escape() {
        let mut input = base_attack();
        input.support_rank = Some(3);
        input.pos = Vec2::new(55.0, 34.0);
        input.marker = Some(Vec2::new(55.5, 34.3));
        let escape = attack_decision(&input);
        assert!(matches!(
            escape.intent,
            AttackIntent::CreateSpace | AttackIntent::DragMarker
        ));
        // Un jugador listo crea espacio; uno torpe arrastra la marca.
        let mut smart = input;
        smart.effects.run_smartness = 0.9;
        smart.effects.cover_quality = 0.2;
        assert_eq!(attack_decision(&smart).intent, AttackIntent::CreateSpace);
        let mut blunt = input;
        blunt.effects.run_smartness = 0.1;
        blunt.effects.cover_quality = 0.9;
        assert_eq!(attack_decision(&blunt).intent, AttackIntent::DragMarker);
    }

    #[test]
    fn support_rank_orders_short_and_progressive_options() {
        let mut input = base_attack();
        input.support_rank = Some(0);
        let short = attack_decision(&input);
        assert_eq!(short.intent, AttackIntent::SupportShort);
        assert!(short.target.distance(input.carrier) < 16.0);
        input.support_rank = Some(1);
        let progressive = attack_decision(&input);
        assert_eq!(progressive.intent, AttackIntent::SupportProgressive);
        assert!(progressive.target.x > short.target.x);
    }

    #[test]
    fn styles_change_what_off_ball_players_look_for() {
        let mut input = base_attack();
        input.support_rank = Some(3);
        input.role = AiRole::Attacker;
        input.stamina = 1.0;
        input.instructions = instructions(TacticalPreset::CounterAttack);
        assert_eq!(
            attack_decision(&input).intent,
            AttackIntent::RunInBehind,
            "el contragolpe busca la ruptura"
        );
        // Con posesión y un jugador de apoyo, se prefiere el apoyo corto.
        input.support_rank = Some(0);
        input.role = AiRole::Midfielder;
        input.instructions = instructions(TacticalPreset::TikiTaka);
        assert_eq!(attack_decision(&input).intent, AttackIntent::SupportShort);
    }

    #[test]
    fn instructions_move_the_run_target() {
        let input = AttackInput {
            support_rank: Some(1),
            ..base_attack()
        };
        let low = AttackInput {
            instructions: TeamInstructions {
                tempo: 5,
                ..instructions(TacticalPreset::Balanced)
            },
            ..input
        };
        let high = AttackInput {
            instructions: TeamInstructions {
                tempo: 95,
                ..instructions(TacticalPreset::Balanced)
            },
            ..input
        };
        assert!(
            attack_decision(&high).target.x > attack_decision(&low).target.x,
            "más ritmo estira la oferta de progresión"
        );
    }

    #[test]
    fn marking_skill_decides_how_tight_the_mark_is() {
        let weak = AttributeEffects::from_attributes(&attrs(25));
        let strong = AttributeEffects::from_attributes(&attrs(95));
        let zonal = MarkingScheme::Zonal;
        let man = MarkingScheme::Man;
        let context = ShapeContext::Defence;
        assert!(marking_gap(weak, zonal, context) > marking_gap(strong, zonal, context));
        assert!(marking_gap(weak, man, context) > marking_gap(strong, man, context));
        assert!(marking_gap(strong, man, context) < marking_gap(strong, zonal, context));
        assert!((0.35..=3.2).contains(&marking_gap(weak, zonal, context)));
    }

    #[test]
    fn a_weak_marker_arrives_late_to_the_run() {
        let runner = MarkInfo {
            pos: Vec2::new(55.0, 34.0),
            vel: Vec2::new(7.0, 0.0),
            run_timer: 1.0,
        };
        let input = DefenceInput {
            mark: Some(runner),
            ..base_defence()
        };
        let weak = defence_decision(&DefenceInput {
            effects: AttributeEffects::from_attributes(&attrs(25)),
            ..input
        });
        let strong = defence_decision(&DefenceInput {
            effects: AttributeEffects::from_attributes(&attrs(95)),
            ..input
        });
        assert_eq!(weak.intent, DefenceIntent::TrackRun);
        assert_eq!(strong.intent, DefenceIntent::TrackRun);
        // El flojo queda más lejos del rival: apunta a donde estaba.
        assert!(
            weak.target.distance(runner.pos) > strong.target.distance(runner.pos),
            "flojo {:?} vs bueno {:?}",
            weak.target,
            strong.target
        );
        assert!(strong.mark_gap < weak.mark_gap);
    }

    #[test]
    fn losing_the_ball_triggers_counter_pressing() {
        let input = DefenceInput {
            counter_pressing: true,
            is_chaser: true,
            pos: Vec2::new(48.0, 34.0),
            ..base_defence()
        };
        let decision = defence_decision(&input);
        assert_eq!(decision.intent, DefenceIntent::CounterPress);
        // Sin ventana de transición, no hay contra-presión.
        let quiet = DefenceInput {
            counter_pressing: false,
            ..input
        };
        assert_ne!(defence_decision(&quiet).intent, DefenceIntent::CounterPress);
        // Y el que no es el más cercano cierra la salida hacia el arco.
        let cover = defence_decision(&DefenceInput {
            is_chaser: false,
            ..input
        });
        assert_eq!(cover.intent, DefenceIntent::CounterPress);
        assert!(cover.target.x < input.ball.x, "cubre del lado del arco");
    }

    #[test]
    fn second_defender_covers_between_ball_and_goal() {
        let input = DefenceInput {
            cover_rank: Some(1),
            ..base_defence()
        };
        let decision = defence_decision(&input);
        assert_eq!(decision.intent, DefenceIntent::Cover);
        let to_goal = (input.own_goal - input.ball).normalized_or(-Vec2::X);
        let offset = decision.target - input.ball;
        assert!(offset.dot(to_goal) > 0.0, "se ubica del lado del arco");
        // Mejor posicionamiento = cobertura más profunda.
        let weak = defence_decision(&DefenceInput {
            effects: AttributeEffects::from_attributes(&attrs(20)),
            ..input
        });
        let strong = defence_decision(&DefenceInput {
            effects: AttributeEffects::from_attributes(&attrs(95)),
            ..input
        });
        assert!(strong.target.distance(input.ball) > weak.target.distance(input.ball));
    }

    #[test]
    fn offside_trap_steps_up_only_with_coordination() {
        let input = DefenceInput {
            pos: Vec2::new(40.0, 34.0),
            offside_line: 52.5,
            instructions: TeamInstructions {
                offside_trap: true,
                ..instructions(TacticalPreset::HighPress)
            },
            ..base_defence()
        };
        let smart = defence_decision(&DefenceInput {
            effects: AttributeEffects {
                line_coordination: 0.9,
                ..input.effects
            },
            ..input
        });
        assert_eq!(smart.intent, DefenceIntent::Trap);
        assert!(smart.target.x > input.pos.x, "sube la línea");
        let clumsy = defence_decision(&DefenceInput {
            effects: AttributeEffects {
                line_coordination: 0.1,
                ..input.effects
            },
            ..input
        });
        assert_ne!(
            clumsy.intent,
            DefenceIntent::Trap,
            "sin sincronía no hay paso"
        );
        // Sin la instrucción de trampa tampoco.
        let no_trap = DefenceInput {
            instructions: TeamInstructions {
                offside_trap: false,
                ..input.instructions
            },
            ..input
        };
        assert_ne!(defence_decision(&no_trap).intent, DefenceIntent::Trap);
    }

    #[test]
    fn metrics_summarize_and_ratio_timing() {
        let mut metrics = OffBallMetrics::default();
        assert_eq!(
            metrics.run_timing_ratio(0),
            1.0,
            "sin corridas no se castiga"
        );
        metrics.offsides_avoided = [3, 1];
        metrics.risky_runs = [1, 1];
        assert!((metrics.run_timing_ratio(0) - 0.75).abs() < 1e-5);
        assert!((metrics.run_timing_ratio(1) - 0.5).abs() < 1e-5);
        metrics.goals = [2, 1];
        metrics.interceptions = [4, 2];
        let text = metrics.summary();
        assert!(text.contains("intercepciones 4-2"));
        assert!(text.contains("goles 2-1"));
        assert!(metrics.total() > 0);
    }

    // -- Capa espacial ----------------------------------------------------

    #[test]
    fn a_shadowed_lane_shifts_the_target_sideways() {
        let input = AttackInput {
            lane_shadow: 0.2,
            lane_shift: Vec2::new(0.0, 6.0),
            ..base_attack()
        };
        let base = AttackDecision {
            intent: AttackIntent::SupportShort,
            target: Vec2::new(45.0, 30.0),
            weight: 0.5,
            offside_margin: -2.0,
        };
        let refined = refine_attack_decision(&input, base);
        assert!((refined.target.y - 36.0).abs() < 1e-4, "se corre al lateral");
        // Carril limpio: no toca el objetivo.
        let clean = refine_attack_decision(
            &AttackInput {
                lane_shadow: 0.9,
                ..input
            },
            base,
        );
        assert_eq!(clean.target, base.target);
    }

    #[test]
    fn a_pressed_carrier_invites_support_over_a_break() {
        let input = AttackInput {
            carrier_pressure: 2.0,
            space_behind_line: 12.0,
            lane_clear: true,
            lane_shadow: 0.8,
            instructions: instructions(TacticalPreset::TikiTaka),
            ..base_attack()
        };
        let wanted_break = AttackDecision {
            intent: AttackIntent::RunInBehind,
            target: Vec2::new(75.0, 34.0),
            weight: 0.5,
            offside_margin: -1.0,
        };
        let refined = refine_attack_decision(&input, wanted_break);
        assert_eq!(refined.intent, AttackIntent::SupportShort, "apoyo bajo presión");
    }

    #[test]
    fn space_behind_the_line_invites_a_break() {
        let input = AttackInput {
            carrier_pressure: 9.0,
            space_behind_line: 20.0,
            central_lateral_gap: -7.0,
            lane_clear: true,
            lane_shadow: 0.9,
            instructions: instructions(TacticalPreset::CounterAttack),
            ..base_attack()
        };
        let safe = AttackDecision {
            intent: AttackIntent::SupportProgressive,
            target: Vec2::new(55.0, 34.0),
            weight: 0.4,
            offside_margin: -1.0,
        };
        let refined = refine_attack_decision(&input, safe);
        assert_eq!(refined.intent, AttackIntent::RunInBehind);
        assert!(refined.target.y < 34.0, "diagonal al hueco central-lateral");
    }

    #[test]
    fn fix_and_break_adds_weight_to_the_gap_runner() {
        let input = AttackInput {
            fix_break_bonus: 0.4,
            ..base_attack()
        };
        let base = AttackDecision {
            intent: AttackIntent::RunInBehind,
            target: Vec2::new(60.0, 34.0),
            weight: 0.4,
            offside_margin: -1.0,
        };
        assert!(refine_attack_decision(&input, base).weight > base.weight);
    }

    #[test]
    fn attack_intent_state_holds_the_intent_for_twenty_ticks() {
        let run = AttackDecision {
            intent: AttackIntent::RunInBehind,
            target: Vec2::new(70.0, 34.0),
            weight: 0.7,
            offside_margin: -1.0,
        };
        let support = AttackDecision {
            intent: AttackIntent::SupportShort,
            target: Vec2::new(48.0, 34.0),
            weight: 0.9,
            offside_margin: -1.0,
        };
        let mut state = AttackIntentState::new();
        assert_eq!(state.observe(run).intent, AttackIntent::RunInBehind);
        for tick in 0..19 {
            state.tick();
            let held = state.observe(support);
            assert_eq!(held.intent, AttackIntent::RunInBehind, "tick {tick}");
        }
        // Cumplidos los 20 ticks sostenidos, cambia.
        state.tick();
        assert_eq!(state.observe(support).intent, AttackIntent::SupportShort);
    }

    #[test]
    fn shadow_shift_searches_a_clean_lane() {
        let carrier = Vec2::new(0.0, 0.0);
        let target = Vec2::new(20.0, 0.0);
        let defender = DefenderShadow::new(Vec2::new(10.0, 1.0), Vec2::ZERO, 7.0, 0.2);
        let shifted = shift_target_off_shadow(carrier, target, &[defender], 0.6, 15.0);
        assert!(shifted.distance(target) > 1.0, "se corre del bloqueador");
        let openness = spatial::pass_lane_openness(carrier, shifted, 15.0, &[defender]);
        assert!(openness >= 0.6, "recupera línea limpia: {openness}");
        // Sin rival, no se mueve.
        assert_eq!(shift_target_off_shadow(carrier, target, &[], 0.6, 15.0), target);
    }
}
