//! Motor de partido: reloj, fases, IA, reglas, sustituciones y penales.
//!
//! Coordenadas en metros sobre la cancha del partido: 105 x 68 por defecto
//! (11v11). En fútbol reducido la cancha se escala y las medidas viven en
//! [`PitchGeometry`] (ver [`MatchFormat`]). El equipo local arranca atacando
//! hacia +x y el visitante hacia -x; en el entretiempo se cambian los lados.

use rb_core::math::{FixedStep, Vec2};
use rb_core::rng::Rng;
use rb_core::weather::Weather;
use rb_data::{
    CompetitionRules, Difficulty, PhysicsSettings, PlayerId, PositionLine, TeamColors, TeamId,
    World,
};

use crate::ai::DifficultyParams;
use crate::assist::{
    AssistAction, AssistConfig, AssistLevel, PassPreview, PassPreviewKind,
};
use crate::ball::{MatchBall, PlayerRef, BALL_RADIUS};
use crate::coach::{AiCoach, CoachContext, CoachDecision, CoachPlayer, CoachSnapshot};
use crate::contact::{ContactKind, PlayerContact};
use crate::emotion::{EmotionAspect, EmotionEvent, TeamEmotion, TEAM_TALK_EMOTION_WEIGHT};
use crate::events::{
    CardKind, CardReason, GoalDisallowedReason, MatchEvent, MatchEventKind,
};
use crate::format::MatchFormat;
use crate::geometry::{self, GoalSide, PitchGeometry};
use crate::injury;
use crate::input::{KeeperAction, KeeperActionOption, PlayerInput, ShotKind};
use crate::kits::{self, Rgb};
use crate::modifiers::{MatchModifiers, WinCondition};
use crate::offball::{self, AttributeEffects, ShapeContext};
use crate::player::{
    build_match_team_for_format, MatchPlayer, MatchTeam, BURST_SPEED_FACTOR, DIVE_SPEED_FACTOR,
    SPRINT_SPEED_FACTOR,
};
use crate::positioning::{self, Situation, SituationInput};
use crate::playbook::{
    PlayAssignments, PlayEndReason, PlayError, PlayInfo, PlayKey, PlayKind, PlayLibrary,
    PlayPhase, PlayRole, PlayTransition, SetPlay, MAX_PLAY_BUTTONS,
};
use crate::setpiece::{SetPieceAction, SetPieceOption, SetPieceSkill, SetPieceTaker};
use crate::skills::{PlayerSkill, PlayerSkills, SkillUsage};
use crate::spatial;
use crate::tactics::{
    corner_box_runners, support_joiners, MarkingScheme, MatchPlan, PlayerDuty, PlayingStyle,
    PressingLevel, SetPieceRole, TacticalPreset, TeamInstructions, TeamOrders,
};

// Acciones de PES (pared, centros, amagues, filigranas, arquero, ...). Vive en
// un submódulo para que el motor pueda seguir usando sus campos privados.
#[path = "engine_actions.rs"]
mod actions;
// Realismo del motor (recepción de pases, arqueros, apoyo y presión). También
// en un submódulo para compartir los campos privados del motor.
#[path = "engine_realism.rs"]
mod realism;
// Ajustes de la ola 6 (árbitro, precisión de pases, barridas, apuntado, saque
// del medio, achique del arquero): submódulo con acceso a los campos privados.
#[path = "engine_wave6.rs"]
mod wave6;
// Contactos entre jugadores: barridas que se ejecutan y tocan, separación de
// cuerpos y faltas derivadas del contacto real. Submódulo para compartir los
// campos privados del motor.
#[path = "engine_contact.rs"]
mod contact_engine;
// Escenarios de práctica: estado inicial a medida, objetivos con estrellas y
// código para compartirlos. Submódulo para inicializar el estado interno del
// motor sin abrir los campos privados al resto del crate.
#[path = "scenario.rs"]
mod scenario;

pub use scenario::{
    evaluate_scenario, ScenarioCodeError, ScenarioGoal, ScenarioOutcome, ScenarioSpec,
};

pub const FIXED_DT: f32 = 1.0 / 60.0;

/// Velocidad por defecto del reloj de juego: un partido de 90' se juega en
/// unos 2 minutos y medio de simulación (ritmo comprimido).
pub const DEFAULT_TIME_SCALE: f32 = 12.0;

/// Alcance máximo de un quite de pie (m).
const TACKLE_REACH: f32 = 1.9;
/// Alcance máximo de una barrida (m).
const SLIDE_REACH: f32 = 2.6;
/// Distancia a la que un quite exitoso se queda con la pelota (si no, pica).
const CLEAN_TACKLE_DISTANCE: f32 = 1.25;
/// Distancia al portador rival dentro de la cual un defensor lo encara en 1v1
/// (más lejos no se abandona la marca ni la línea).
const ENGAGE_RADIUS: f32 = 6.0;
/// Distancia máxima a la que un defensor se corre para bloquear un carril de
/// pase: cortar una línea que está al otro lado de la cancha no es defender.
const LANE_BLOCK_RADIUS: f32 = 18.0;
/// Semiancho del corredor central para la métrica de avance por el centro (m).
const CENTRAL_LANE_HALF_WIDTH: f32 = 12.0;
/// Altura máxima a la que el arquero llega con las manos (m): la cruz del arco.
const KEEPER_HANDS_HEIGHT: f32 = 2.6;
/// Radio del tubo de los postes y del travesaño (m): el reglamento admite
/// 12 cm de ancho como máximo. La colisión del balón se mide contra este caño,
/// no contra una heurística de cercanía.
const GOAL_FRAME_RADIUS: f32 = 0.06;
/// Altura a la que el arquero lleva la pelota cuando la tiene en las manos:
/// delante del pecho, a la altura de los guantes (no arrastrada con los pies).
const KEEPER_HOLD_HEIGHT: f32 = 1.05;
/// Retención máxima del arquero con las manos (Ley 12.2, desde 2025): si
/// supera los 8 s, el rival saca de esquina. Es un límite, no una obligación
/// de sacar rápido: el humano puede demorar hasta ahí y la IA juega antes.
const KEEPER_HOLD_LIMIT_SECONDS: f32 = 8.0;
/// Metros que se miran por delante de la carrera del arquero para decidir si
/// conviene soltar el balón al piso antes de cruzar la línea del área.
const KEEPER_RELEASE_LOOKAHEAD: f32 = 1.5;
/// Espera del córner antes del centro: los jugadores entran al área.
const CORNER_RESTART_SECONDS: f32 = 2.5;
/// Resguardo del arco del arquero que defiende un córner (s de juego): cubre
/// el centro, el primer toque y el segundo balón.
const CORNER_GUARD_SECONDS: f32 = 6.0;
/// Distancia mínima del receptor de un saque de arco: un pase al pie demasiado
/// corto deja al arquero cerca de su propio balón y lo expone al doble toque.
const GOAL_KICK_MIN_DISTANCE: f32 = 18.0;
/// Hasta esta distancia un pase cuenta como corto (juego de combinación).
pub const SHORT_PASS_DISTANCE: f32 = 22.0;
/// Desde esta distancia un pase cuenta como largo (pelotazo).
pub const LONG_PASS_DISTANCE: f32 = 30.0;
/// Altura a la que el ejecutor de un lateral sostiene el balón con las manos
/// (Ley 15: se lanza con las manos, desde detrás de la cabeza).
pub const THROW_IN_HOLD_HEIGHT: f32 = 1.95;

/// Pausas de escena (segundos reales) de cada reinicio: el juego se detiene lo
/// suficiente para que el cartel de la jugada (mano, tarjeta, offside, lateral,
/// gol) se vea antes de reanudar. No consumen reloj de juego: son presentación,
/// no tiempo jugado.
const RESTART_HOLD_KICKOFF: f32 = 0.9;
const RESTART_HOLD_THROW_IN: f32 = 1.1;
const RESTART_HOLD_GOAL_KICK: f32 = 0.9;
const RESTART_HOLD_CORNER: f32 = 1.2;
const RESTART_HOLD_FREE_KICK: f32 = 1.5;
const RESTART_HOLD_PENALTY: f32 = 1.6;
/// Pausa mínima cuando el árbitro muestra una tarjeta: el cartel manda sobre
/// cualquier reinicio apurado.
const CARD_SCENE_SECONDS: f32 = 2.0;

/// Ventana (s reales) para rearmar el bloque tras perder el balón: el rearme se
/// mide igual, pero pasado ese tiempo cuenta como incompleto. Ocho segundos
/// cubren la vuelta de un lateral o un volante que se había sumado al ataque.
const REARM_WINDOW: f32 = 8.0;

/// Tope duro (s reales) del seguimiento del rearme: vencida la ventana se sigue
/// insistiendo hasta acá para no dejar el bloque abierto sin registrar. Pasado
/// el tope la transición se abandona y queda como fallida.
const REARM_HARD_WINDOW: f32 = 20.0;

/// Energía mínima para sumarse a la contra-presión: el que está fundido no
/// tiene piernas para salir a recuperar, así que cubre y repliega.
const COUNTER_PRESS_MIN_STAMINA: f32 = 0.30;

/// Intención de un toque con el pie: el motor aplica las habilidades del
/// jugador según el tipo de pase (ver [`crate::skills`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KickIntent {
    /// Pase, centro o despeje común.
    Normal,
    /// Pase filtrado entre líneas: lo mejora `PlayerSkill::IncisivePass`.
    Through,
}

#[derive(Debug, Clone)]
pub struct MatchConfig {
    pub home: TeamId,
    pub away: TeamId,
    pub rules: CompetitionRules,
    pub physics: PhysicsSettings,
    pub seed: u64,
}

impl MatchConfig {
    pub fn friendly(world: &World, home: TeamId, away: TeamId, seed: u64) -> Self {
        Self {
            home,
            away,
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed,
        }
    }

    /// Plan táctico con presets de estilo para cada equipo. Se aplica al
    /// construir el motor con [`MatchEngine::from_setup`].
    pub fn with_presets(self, home: TacticalPreset, away: TacticalPreset) -> MatchSetup {
        self.with_plan(MatchPlan::from_presets(home, away))
    }

    /// Igual que [`MatchConfig::with_presets`] pero con un plan armado a mano.
    pub fn with_plan(self, plan: MatchPlan) -> MatchSetup {
        MatchSetup {
            config: self,
            plan: Some(plan),
            orders: None,
            modifiers: MatchModifiers::standard(),
            format: MatchFormat::default(),
        }
    }

    /// Órdenes por jugador (instrucciones individuales y roles a balón parado)
    /// sin tocar las instrucciones de equipo.
    pub fn with_team_orders(self, home: TeamOrders, away: TeamOrders) -> MatchSetup {
        MatchSetup {
            config: self,
            plan: None,
            orders: Some([home, away]),
            modifiers: MatchModifiers::standard(),
            format: MatchFormat::default(),
        }
    }

    /// Agrega modificadores de reglas o de balón (ver [`MatchModifiers`]).
    /// Sin modificadores el partido se juega con las reglas estándar.
    pub fn with_modifiers(self, modifiers: MatchModifiers) -> MatchSetup {
        MatchSetup {
            config: self,
            plan: None,
            orders: None,
            modifiers,
            format: MatchFormat::default(),
        }
    }

    /// Formato del partido (11v11 por defecto o fútbol reducido). El formato
    /// fija la cancha escalada, el número de jugadores por lado y las reglas
    /// simplificadas del modo reducido.
    pub fn with_format(self, format: MatchFormat) -> MatchSetup {
        MatchSetup {
            config: self,
            plan: None,
            orders: None,
            modifiers: format.default_modifiers(),
            format,
        }
    }
}

/// Configuración de partido más un plan táctico opcional. Es lo que devuelven
/// [`MatchConfig::with_presets`] y [`MatchConfig::with_plan`].
#[derive(Debug, Clone)]
pub struct MatchSetup {
    pub config: MatchConfig,
    pub plan: Option<MatchPlan>,
    /// Órdenes por jugador de cada equipo (0 = local, 1 = visitante).
    pub orders: Option<[TeamOrders; 2]>,
    /// Interruptores de reglas y preset de balón del partido.
    pub modifiers: MatchModifiers,
    /// Formato del partido: 11v11 o reducido (ver [`MatchFormat`]).
    pub format: MatchFormat,
}

impl MatchSetup {
    /// Configuración sola, sin plan: el motor usa las tácticas de cada equipo.
    pub fn new(config: MatchConfig) -> Self {
        Self {
            config,
            plan: None,
            orders: None,
            modifiers: MatchModifiers::standard(),
            format: MatchFormat::default(),
        }
    }

    /// Agrega órdenes por jugador al plan.
    pub fn with_orders(mut self, home: TeamOrders, away: TeamOrders) -> Self {
        self.orders = Some([home, away]);
        self
    }

    /// Reemplaza los modificadores de reglas del partido.
    pub fn with_modifiers(mut self, modifiers: MatchModifiers) -> Self {
        self.modifiers = modifiers;
        self
    }

    /// Reemplaza el formato del partido (ver [`MatchFormat`]).
    pub fn with_format(mut self, format: MatchFormat) -> Self {
        self.format = format;
        self
    }

    /// Construye el motor del partido.
    pub fn engine(self, world: &World) -> MatchEngine {
        MatchEngine::from_setup(world, self)
    }
}

/// Reparto de un balón parado ofensivo: qué jugador cumple qué rol y dónde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetPieceAssignment {
    pub team: usize,
    /// Índice en la plantilla del equipo.
    pub player: usize,
    pub player_id: PlayerId,
    pub role: SetPieceRole,
    pub spot: Vec2,
}

/// Geometría de un córner (o tiro libre ofensivo) para ubicar cada rol.
struct CornerGeometry {
    line_x: f32,
    goal_y: f32,
    near_side: f32,
    inward: f32,
    corner: Vec2,
    to_field: Vec2,
    run: Vec2,
    /// Escala de la cancha: 1.0 en 11v11 y menor en fútbol reducido.
    scale: f32,
}

impl CornerGeometry {
    /// Punto de cada rol. `None` para roles que no se ubican acá.
    fn spot(&self, role: SetPieceRole) -> Option<Vec2> {
        let near = self.near_side;
        let scale = self.scale;
        let (depth, lateral) = match role {
            SetPieceRole::NearPost => (4.5, near * 2.2),
            SetPieceRole::FarPost => (7.0, -near * 3.2),
            SetPieceRole::PenaltySpot => (10.5, near * 0.6),
            SetPieceRole::EdgeOfBox => (13.5, -near * 1.4),
            SetPieceRole::Rebound => (8.2, near * 6.2),
            SetPieceRole::SecondWave => (14.8, near * 5.5),
            SetPieceRole::ShortPass => {
                return Some(self.corner + self.to_field * 8.5 * scale);
            }
            SetPieceRole::Taker => {
                return Some(
                    self.corner + Vec2::new(self.inward * 0.7, near * -0.7) * scale,
                );
            }
            SetPieceRole::StayBack => {
                return Some(Vec2::new(
                    self.line_x + self.inward * 52.5 * scale,
                    self.goal_y - near * 10.0 * scale,
                ));
            }
        };
        Some(
            Vec2::new(
                self.line_x + self.inward * depth * scale,
                self.goal_y + lateral * scale,
            ) + self.run,
        )
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MatchScore {
    pub home_goals: u8,
    pub away_goals: u8,
    pub home_penalties: Option<u8>,
    pub away_penalties: Option<u8>,
}

impl MatchScore {
    pub fn to_result(self) -> rb_comp::MatchResult {
        rb_comp::MatchResult {
            home_goals: self.home_goals,
            away_goals: self.away_goals,
            home_penalties: self.home_penalties,
            away_penalties: self.away_penalties,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MatchStats {
    pub possession: [f32; 2],
    pub shots: [u32; 2],
    pub shots_on_target: [u32; 2],
    /// Remates directos de tiro libre.
    pub free_kick_shots: [u32; 2],
    pub passes: [u32; 2],
    /// Pases que llegaron a un compañero (ver [`MatchStats::pass_accuracy`]).
    pub passes_completed: [u32; 2],
    pub tackles: [u32; 2],
    /// Intentos de quite (ganados o no): mide cuánto se disputa.
    pub tackle_attempts: [u32; 2],
    /// Barridas ejecutadas: el jugador se tiró al piso y se deslizó.
    pub slide_attempts: [u32; 2],
    /// Barridas que llegaron a tocar el cuerpo de un rival.
    pub slide_contacts: [u32; 2],
    /// Contactos físicos registrados entre jugadores (de pie o en barrida).
    pub contacts: [u32; 2],
    /// Faltas cobradas con contacto real registrado.
    pub contact_fouls: [u32; 2],
    /// Juego peligroso sin contacto: tiro libre indirecto, sin tarjeta.
    pub dangerous_plays: [u32; 2],
    /// Duelos 1v1: un defensor encaró al portador a distancia de quite.
    pub duels: [u32; 2],
    /// Duelos 1v1 ganados por el defensor (recuperó o despejó el balón).
    pub duels_won: [u32; 2],
    /// Duelos 1v1 perdidos: el portador conservó el balón (o se cobró falta).
    pub duels_lost: [u32; 2],
    pub fouls: [u32; 2],
    /// Faltas leves que no dieron tarjeta inmediata: alimentan la persistencia.
    pub light_fouls: [u32; 2],
    /// Amarillas por persistencia (reiteración de faltas leves).
    pub persistence_yellows: [u32; 2],
    pub corners: [u32; 2],
    pub offsides: [u32; 2],
    /// Recuperaciones de balón (cambios de posesión ganados).
    pub recoveries: [u32; 2],
    /// Recuperaciones en campo rival: mide la presión alta.
    pub high_recoveries: [u32; 2],
    /// Offsides provocados por la trampa del equipo que defiende.
    pub trap_offsides: [u32; 2],
    /// Veces que la trampa quedó rota: el rival recibió a espaldas de la línea.
    pub trap_breaks: [u32; 2],
    /// Ataques directos lanzados en la ventana de contragolpe.
    pub counter_attacks: [u32; 2],
    pub yellow_cards: [u32; 2],
    pub red_cards: [u32; 2],
    pub saves: [u32; 2],
    /// Atajadas o embolsadas del arquero con las manos (la pelota queda suya).
    pub keeper_hand_saves: [u32; 2],
    /// Remates con altura de vuelo real (pico > 0.5 m): no todos van rasos.
    pub shots_lifted: [u32; 2],
    pub penalties_awarded: [u32; 2],
    pub own_goals: [u32; 2],
    pub injuries: [u32; 2],
    /// Tiempo de posesión por tercio: [equipo][propio, medio, rival].
    pub third_time: [[f32; 3]; 2],
    /// Metros netos ganados hacia el arco rival llevando el balón por el
    /// corredor central: mide el avance por el centro.
    pub central_advance: [f32; 2],
    // -- métricas de acciones avanzadas (PES) --
    /// Paredes (uno-dos) iniciadas.
    pub one_twos: [u32; 2],
    /// Amagues de tiro/pase.
    pub fake_shots: [u32; 2],
    /// Filigranas con el stick derecho.
    pub skill_moves: [u32; 2],
    /// Supercancelaciones.
    pub super_cancels: [u32; 2],
    /// Presiones pedidas al segundo jugador.
    pub second_presses: [u32; 2],
    /// Saques con la mano del arquero (cortos o al hueco).
    pub keeper_hand_distributions: [u32; 2],
    /// Saques largos de volea del arquero.
    pub keeper_punts: [u32; 2],
    /// Salidas del arquero.
    pub keeper_rushes: [u32; 2],
    /// Centros rasos.
    pub low_crosses: [u32; 2],
    /// Centros anticipados.
    pub early_crosses: [u32; 2],
    // -- métricas de jugabilidad fina (pases, centros, arquero, offside) --
    /// Pases rasos cortos (<= [`SHORT_PASS_DISTANCE`]): juego de combinación.
    pub passes_short: [u32; 2],
    /// Pases largos (>= [`LONG_PASS_DISTANCE`]): pelotazos.
    pub passes_long: [u32; 2],
    /// Pases elevados (vuelo real): centros, despejes y pases bombeados.
    pub passes_lofted: [u32; 2],
    /// Pases en juego abierto y con el pie (sin reinicios ni arquero).
    pub passes_open: [u32; 2],
    /// Pases cortos en juego abierto.
    pub passes_short_open: [u32; 2],
    /// Pases largos en juego abierto.
    pub passes_long_open: [u32; 2],
    /// Pases elevados en juego abierto.
    pub passes_lofted_open: [u32; 2],
    /// Centros al área (altos, rasos y anticipados).
    pub crosses: [u32; 2],
    /// Atacantes dentro del área al momento del centro.
    pub cross_box_attackers: [u32; 2],
    /// Máximo de atacantes dentro del área mientras el centro estuvo en vuelo.
    pub cross_box_runners: [u32; 2],
    /// Segundos (reales) que el arquero retuvo el balón.
    pub keeper_hold_time: [f32; 2],
    /// Retención más larga del arquero en el partido (segundos reales).
    pub keeper_hold_max: [f32; 2],
    /// Veces que el arquero tomó el balón con las manos.
    pub keeper_holds: [u32; 2],
    /// Atajadas con las manos que terminaron en despeje (no retenidas).
    pub keeper_parries: [u32; 2],
    /// Estiradas del arquero (intentos de atajada, salga o no el balón).
    pub keeper_dives: [u32; 2],
    /// Salidas del arquero a cortar un centro con las manos.
    pub keeper_claims: [u32; 2],
    /// Recepciones de balón (primer toque de un jugador).
    pub receptions: [u32; 2],
    /// Recepciones yendo al encuentro del balón (el receptor se movió a él).
    pub receptions_meeting: [u32; 2],
    /// Toques en los que algún compañero estaba en posición adelantada.
    pub offside_positions_at_kick: [u32; 2],
    /// Pases dirigidos a un compañero que estaba adelantado al toque.
    pub passes_to_offside: [u32; 2],
    // -- métricas de reglamento (Leyes 12 a 17) --
    /// Laterales ejecutados con las manos.
    pub throw_ins: [u32; 2],
    /// Cesiones al arquero jugadas legalmente con el pie.
    pub keeper_backpass_feet: [u32; 2],
    /// Cesiones al arquero controladas con el pecho (sin manos).
    pub keeper_backpass_chest: [u32; 2],
    /// Cesiones al arquero controladas de cabeza (sin manos).
    pub keeper_backpass_head: [u32; 2],
    /// Cesiones tomadas con la mano: tiro libre indirecto contra el arquero.
    pub keeper_backpass_offences: [u32; 2],
    /// Balones que el arquero bloqueó con el cuerpo cuando no podía usar las
    /// manos (cesión): no los dejó pasar hacia su arco.
    pub keeper_body_blocks: [u32; 2],
    // -- métricas del juego aéreo --
    /// Balones aéreos disputados (duelos de cabeza o de pecho).
    pub aerial_duels: [u32; 2],
    /// Balones aéreos ganados (cabezazo o bajada de pecho).
    pub aerial_won: [u32; 2],
    /// Balones aéreos perdidos contra un rival.
    pub aerial_lost: [u32; 2],
    /// Cabezazos conectados (ofensivos o defensivos).
    pub headers: [u32; 2],
    /// Bajadas de balón con el pecho (control orientado).
    pub chest_controls: [u32; 2],
    /// Cargas ilegales contra el arquero que tenía el balón en las manos.
    pub keeper_challenges: [u32; 2],
    /// Tarjetas que detuvieron el juego (cartel + pausa antes de reanudar).
    pub card_stoppages: [u32; 2],
    /// Segundos reales de juego detenido por escenas de reglamento.
    pub dead_ball_time: f32,
    // -- métricas de la capa espacial --
    /// Pases bombeados por sombra de carril con el bloqueador cerca del pasador.
    pub lob_passes: [u32; 2],
    /// Pases a la corrida (objetivo adelantado a la posición futura).
    pub lead_passes: [u32; 2],
    /// Coberturas corporales efectivas.
    pub shield_holds: [u32; 2],
    /// Faltas por carga por la espalda sin jugar el balón.
    pub shield_fouls: [u32; 2],
    /// Lecturas balísticas del arquero (remates anticipados con su cruce).
    pub ballistic_reads: [u32; 2],
    // -- métricas de jugadas preparadas --
    /// Jugadas preparadas ejecutadas.
    pub plays_executed: [u32; 2],
    /// Segundos reales en fase extendida de jugada preparada.
    pub play_extended_time: [f32; 2],
    // -- métricas de la IA sin balón --
    /// Desmarques, coberturas, intercepciones, offsides y goles de la IA sin
    /// balón (ver [`offball::OffBallMetrics`]).
    pub off_ball: offball::OffBallMetrics,
    /// Transiciones defensivas: jugadores fuera de posición tras la pérdida,
    /// tiempo de rearme del bloque y goles recibidos en contraataque (ver
    /// [`crate::transition::TransitionMetrics`]).
    pub defensive_transitions: [crate::transition::TransitionMetrics; 2],
    /// Activaciones de habilidades de jugador por equipo (ver
    /// [`crate::skills::SkillUsage`]): mide qué habilidades tuvieron efecto.
    pub skill_usage: [SkillUsage; 2],
}

impl MatchStats {
    /// Precisión de pase por equipo (0..100): completados sobre intentos.
    pub fn pass_accuracy(&self) -> [f32; 2] {
        let mut out = [0.0; 2];
        for team in 0..2 {
            if self.passes[team] > 0 {
                let completed = self.passes_completed[team].min(self.passes[team]);
                out[team] = completed as f32 / self.passes[team] as f32 * 100.0;
            }
        }
        out
    }

    /// Porcentaje de posesión redondeado (0..100).
    pub fn possession_percent(&self) -> [f32; 2] {
        let total = self.possession[0] + self.possession[1];
        if total <= 0.0 {
            [50.0, 50.0]
        } else {
            [
                self.possession[0] / total * 100.0,
                self.possession[1] / total * 100.0,
            ]
        }
    }

    /// Porcentaje de remates con vuelo real (pico > 0.5 m) por equipo.
    pub fn lifted_shot_percent(&self) -> [f32; 2] {
        let mut out = [0.0; 2];
        for team in 0..2 {
            if self.shots[team] > 0 {
                out[team] = self.shots_lifted[team] as f32 / self.shots[team] as f32 * 100.0;
            }
        }
        out
    }
}

/// Calificación individual al terminar el partido.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerRating {
    pub team: TeamId,
    pub player: PlayerId,
    pub name: String,
    pub number: u8,
    pub position: rb_data::Position,
    pub goals: u8,
    pub assists: u8,
    pub saves: u16,
    pub tackles: u16,
    pub passes: u16,
    pub minutes: f32,
    pub rating: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartKind {
    Kickoff,
    ThrowIn,
    GoalKick,
    Corner,
    FreeKick,
    Penalty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchPhase {
    Kickoff { team: usize },
    Playing,
    Restart { kind: RestartKind, team: usize },
    Penalty { team: usize },
    /// Tiro libre, córner o penal a cargo del jugador humano.
    SetPiece { team: usize, kind: RestartKind },
    HalfTime,
    ExtraTimeBreak,
    Shootout,
    Finished,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MatchClock {
    /// Segundos de juego transcurridos.
    pub elapsed: f32,
    /// 1..4 (3 y 4 son alargue).
    pub half: u8,
}

impl MatchClock {
    pub fn minute(&self) -> f32 {
        self.elapsed / 60.0
    }
}

#[derive(Debug, Clone)]
struct Shootout {
    team_turn: usize,
    attempts: [u8; 2],
    goals: [u8; 2],
    timer: f32,
    waiting_human: bool,
    idle_timer: f32,
    aim: Vec2,
    power: f32,
    result: Option<ShootoutResult>,
    result_timer: f32,
    /// Palo elegido por el arquero humano en la estirada.
    dive: Option<Vec2>,
}

/// Resultado de un penal de la tanda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShootoutResult {
    Goal,
    Saved,
    Missed,
}

/// Información pública de la tanda para dibujarla.
#[derive(Debug, Clone, PartialEq)]
pub struct ShootoutInfo {
    pub team_turn: usize,
    pub team: TeamId,
    pub attempts: [u8; 2],
    pub goals: [u8; 2],
    pub human_shooting: bool,
    pub waiting_human: bool,
    pub shooter_name: String,
    pub goalkeeper_name: String,
    pub aim: Vec2,
    pub power: f32,
    pub result: Option<ShootoutResult>,
    /// Ronda actual (1-based).
    pub round: u8,
}

/// Cantidad máxima de jugadores humanos locales en un partido (2v2).
pub const MAX_HUMAN_SLOTS: usize = 4;

/// Control humano de un equipo dentro del partido.
#[derive(Debug, Clone)]
struct HumanControl {
    team: usize,
    controlled: Option<usize>,
    /// Si está fijo, el control no cambia de jugador (modo "Ser leyenda").
    fixed: Option<PlayerId>,
    /// Segundos que quedan de seguimiento automático del pase: durante ese
    /// rato el control acompaña al destinatario (o al más cercano al balón) en
    /// vez de quedarse en el que la pasó.
    auto_chase: f32,
}

/// Estado público de una ranura de jugador humano, tal como lo ve la app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HumanSlotInfo {
    /// Índice de la ranura (0..[`MAX_HUMAN_SLOTS`]).
    pub slot: usize,
    /// Equipo que juega esa ranura.
    pub team: usize,
    /// Jugador controlado en este instante.
    pub controlled: Option<PlayerId>,
    /// Jugador fijado (modo "Ser leyenda"), si lo hay.
    pub fixed: Option<PlayerId>,
}

/// Set piece a cargo del jugador humano.
#[derive(Debug, Clone)]
struct SetPieceState {
    kind: RestartKind,
    team: usize,
    taker: usize,
    /// Dirección de apuntado del ejecutor (unitaria) o, para el arquero de un
    /// penal, la dirección elegida para la estirada.
    aim: Vec2,
    /// Palo elegido por el arquero en un penal: y en -1..1 (0 = centro).
    keeper_dive: Vec2,
    /// Potencia elegida por el humano (0..1).
    power: f32,
    /// Ranura humana que ejecuta la pelota parada (si hay humano en el equipo).
    taker_slot: Option<usize>,
    /// Ranura humana que controla al arquero en un penal (si hay humano
    /// defendiendo): sólo ella elige la estirada.
    keeper_slot: Option<usize>,
}

/// Jugada preparada en curso: la elegida para el reinicio, su reparto de roles
/// congelado y la transición de salida.
#[derive(Debug, Clone)]
struct ActivePlay {
    team: usize,
    play: u16,
    kind: PlayKind,
    /// Botón con el que se eligió (1..N).
    button: u8,
    /// Reparto congelado al armar la jugada: jugador de la plantilla y rol.
    assignments: Vec<(usize, PlayRole)>,
    transition: PlayTransition,
    /// El balón ya salió: corre la fase extendida.
    executed: bool,
}

/// Vida máxima (en segundos reales: el vuelo del balón no se acelera) de una
/// jugada de offside sin que nadie toque el balón: pasado ese tiempo no tiene
/// sentido cobrar nada.
const OFFSIDE_PHASE_SECONDS: f32 = 8.0;

/// Ventana de la ley de la ventaja (segundos reales): si el agredido sigue
/// jugando, la falta se perdona; si pierde la pelota, se vuelve al tiro libre.
const ADVANTAGE_SECONDS: f32 = 3.0;

/// Ventana (segundos de juego) en la que una infracción previa del mismo
/// equipo anula un gol: mano o falta antes de convertir.
const GOAL_CANCEL_SECONDS: f32 = 10.0;

/// Segundos que el control humano acompaña un pase propio: alcanza el vuelo
/// más largo jugable y deja de mandar apenas el balón se juega de nuevo.
const AUTO_CHASE_SECONDS: f32 = 2.5;

/// Distancia mínima de los rivales en un balón a tierra.
const DROPPED_BALL_DISTANCE: f32 = 4.0;

/// Tope de retomas de un mismo penal para no colgar la simulación.
const MAX_PENALTY_RETAKES: u8 = 3;

/// Ventana de decisión del humano en pelota parada, en segundos reales (el
/// reloj comprimido no la consume). Al vencer, la IA ejecuta. Es configurable
/// por partido con [`MatchEngine::configure_set_piece_decision`].
const SET_PIECE_SECONDS_DEFAULT: f32 = 10.0;

/// Ley de la ventaja en curso: se puede volver a la falta si no se concreta.
#[derive(Debug, Clone)]
struct Advantage {
    /// Equipo agredido (el que sacaría el tiro libre).
    team: usize,
    /// Lugar de la falta.
    spot: Vec2,
    /// Segundos reales restantes para decidir.
    timer: f32,
}

/// Decisión arbitral sobre una falta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardDecision {
    None,
    Yellow,
    Red,
}

/// Contexto de una falta para decidir la tarjeta (Ley 12).
#[derive(Debug, Clone, Copy, Default)]
struct FoulContext {
    /// El infractor entró en barrida.
    sliding: bool,
    /// Llegó por detrás, sin opción de jugar el balón.
    from_behind: bool,
    /// Fue un intento decidido de quite (no un roce).
    committed: bool,
    /// La falta fue dentro del área del infractor.
    in_box: bool,
    /// Negó una ocasión manifiesta de gol (DOGSO).
    dogso: bool,
    /// Detuvo un ataque prometedor (SPA, Ley 12.3).
    spa: bool,
    /// Entrada con fuerza excesiva: juego brusco grave (Ley 12.3).
    excessive_force: bool,
    /// Protestó la decisión (disidencia).
    dissent: bool,
    /// Entrada temeraria (plancha, por detrás o a velocidad): amarilla.
    reckless: bool,
    /// Acumulación de faltas leves: amarilla por persistencia.
    persistent: bool,
}

/// Tarjeta decidida durante una ventaja: se muestra al reanudarse el juego.
#[derive(Debug, Clone, Copy)]
struct PendingCard {
    team: usize,
    player: usize,
    decision: CardDecision,
    reason: CardReason,
}

/// Tarjeta mostrada en el partido, con su motivo, en orden cronológico.
///
/// Es la secuencia que el HUD puede leer para explicar una expulsión: en la
/// doble amarilla aparecen las dos amarillas (la segunda marcada con
/// `second_yellow`) y la roja que las cierra.
#[derive(Debug, Clone, PartialEq)]
pub struct CardRecord {
    /// Minuto de juego en que se mostró.
    pub minute: f32,
    pub team: TeamId,
    pub player: PlayerId,
    pub card: CardKind,
    pub reason: CardReason,
    /// La tarjeta nació de la segunda amarilla del mismo jugador.
    pub second_yellow: bool,
}

/// Tipo de infracción reciente capaz de anular un gol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InfractionKind {
    Handball,
    Foul,
}

/// Infracción reciente del mismo equipo que puede anular un gol.
#[derive(Debug, Clone, Copy)]
struct Infraction {
    team: usize,
    kind: InfractionKind,
    spot: Vec2,
    at: f32,
}

/// Mano/brazo del equipo atacante en la jugada en curso (Ley 12): si el mismo
/// equipo convierte después, el gol se anula sin depender de una ventana de
/// tiempo, también cuando el toque fue accidental (Ley 10).
#[derive(Debug, Clone, Copy)]
struct HandTouch {
    team: usize,
    spot: Vec2,
}

/// Resultado de un penal ante invasión del área o adelantamiento del arquero
/// (Ley 14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PenaltyOutcome {
    /// El gol vale.
    Goal,
    /// El remate no entró y no corresponde repetirlo.
    Miss,
    /// El penal se repite.
    Retake,
}

/// Situación de la Ley 14 en un penal: quién invadió el área antes del remate y
/// si el arquero se adelantó de su línea.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PenaltySituation {
    /// Invadió el área un atacante (compañero del ejecutor).
    pub attacker_encroach: bool,
    /// Invadió el área un defensor rival.
    pub defender_encroach: bool,
    /// El arquero rival no tenía parte del cuerpo sobre la línea del arco.
    pub keeper_off_line: bool,
}

impl PenaltySituation {
    /// Resultado que corresponde a esta situación según la Ley 14.
    pub fn outcome(self, goal: bool) -> PenaltyOutcome {
        MatchEngine::penalty_outcome(
            goal,
            self.attacker_encroach,
            self.defender_encroach,
            self.keeper_off_line,
        )
    }
}

/// Penal ejecutado a la espera del resultado del remate: la situación se
/// congela en el toque (Ley 14) y se aplica cuando se sabe si fue gol.
#[derive(Debug, Clone, Copy)]
struct PendingPenalty {
    team: usize,
    situation: PenaltySituation,
    /// Ya se tiró la suerte de atajada: el remate sigue de largo hasta el gol o
    /// la salida, sin volver a evaluar guantes.
    save_checked: bool,
}

/// Foto del ataque en el instante del toque de un compañero, para juzgar el
/// offside más tarde: la posición se mide al momento del pase, no cuando llega
/// el balón.
#[derive(Debug, Clone)]
struct OffsidePending {
    /// Equipo atacante que tocó el balón.
    team: usize,
    /// Instante de juego del toque (para caducar la jugada).
    at: f32,
    /// Ventana telemétrica de sanción diferida (s): se acorta cuando la
    /// jugada se resuelve rápido, nunca supera [`OFFSIDE_PHASE_SECONDS`].
    window: f32,
    /// Jugadores de ese equipo en posición adelantada en ese instante.
    players: Vec<usize>,
}

/// Clasificación del último toque en una jugada de offside (Ley 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OffsideTouchKind {
    /// Juego deliberado del rival (control, quite limpio): habilita al atacante.
    DeliberatePlay,
    /// Atajada deliberada del arquero: no habilita.
    DeliberateSave,
    /// Rebote o desvío sin control: no habilita.
    Rebound,
}

/// Cómo se resuelve el receptor de un pase humano, según el nivel de
/// asistencia configurado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PassChoice {
    /// El motor eligió un compañero.
    Assisted(usize),
    /// Pase apuntado a mano en la dirección del stick.
    Manual,
}

/// Centro en vuelo: mientras el balón va al área, los atacantes atacan el
/// punto de caída (y los palos) en vez de replegarse a su puesto.
#[derive(Debug, Clone, Copy)]
struct CrossFlight {
    /// Equipo que centró.
    team: usize,
    /// Jugador que centró (acompaña la jugada por si hay rebote).
    kicker: usize,
    /// Punto de caída estimado al momento del centro.
    target: Vec2,
    /// Segundos reales de vida de la jugada.
    timer: f32,
    /// Máximo de atacantes en el área visto durante el vuelo.
    max_box: u32,
}

/// Rearme defensivo en curso tras una pérdida de balón.
#[derive(Debug, Clone, Copy, Default)]
struct DefensiveRecovery {
    /// Hay una pérdida reciente en seguimiento.
    active: bool,
    /// Segundos reales restantes de la ventana de rearme.
    timer: f32,
    /// Segundos reales restantes del tope duro: agotada la ventana se sigue
    /// hasta este tope para no dejar el bloque abierto sin registrar.
    hard_timer: f32,
    /// Instante real de la pérdida.
    started: f32,
    /// Se decidió contra-presionar en esta transición.
    counter_press: bool,
    /// Ya venció la ventana y se sigue persiguiendo el rearme (se registra
    /// como rearme tardío, no como éxito a tiempo).
    late: bool,
}

pub struct MatchEngine {
    pub config: MatchConfig,
    /// Formato del partido (11v11 o reducido).
    pub format: MatchFormat,
    /// Medidas de la cancha del formato: reglamentarias en 11v11.
    pub pitch: PitchGeometry,
    /// Interruptores de reglas y preset de balón del partido (ver
    /// [`MatchModifiers`]). Se leen en los puntos donde el motor aplica cada
    /// regla; los valores por defecto no cambian el comportamiento clásico.
    modifiers: MatchModifiers,
    /// Asistencia del jugador humano por tipo de acción (y calibración de
    /// sticks). Los valores por defecto son el comportamiento clásico.
    assist: AssistConfig,
    /// Instrucciones tácticas base de cada equipo (Game Plan).
    pub instructions: [TeamInstructions; 2],
    /// Órdenes por jugador de cada equipo (instrucciones individuales y
    /// roles a balón parado), guardadas por [`rb_data::PlayerId`].
    pub orders: [TeamOrders; 2],
    /// Entrenadores de la IA por equipo: eligen el plan y lo ajustan solos.
    coaches: [Option<AiCoach>; 2],
    weather: Weather,
    pub teams: [MatchTeam; 2],
    pub ball: MatchBall,
    pub score: MatchScore,
    pub phase: MatchPhase,
    pub clock: MatchClock,
    pub events: Vec<MatchEvent>,
    /// Tarjetas mostradas con su motivo, en orden: el HUD puede explicar una
    /// expulsión (y su secuencia) sin reconstruirla desde los eventos.
    card_log: Vec<CardRecord>,
    pub stats: MatchStats,
    pub time_scale: f32,
    pub finished: bool,
    /// La última [`MatchEngine::simulate_to_end`] agotó su presupuesto de pasos
    /// sin que el partido terminara.
    simulation_exhausted: bool,
    rng: Rng,
    fixed: FixedStep,
    restart_kind: RestartKind,
    restart_team: usize,
    restart_spot: Vec2,
    restart_timer: f32,
    half_time_timer: f32,
    extra_break_timer: f32,
    sub_check_timer: f32,
    offside_pending: Option<OffsidePending>,
    /// Centro en vuelo (ver [`CrossFlight`]).
    cross_flight: Option<CrossFlight>,
    /// Pase en vuelo hacia un receptor: lo sigue hasta controlarlo.
    pass_flight: Option<realism::PassFlight>,
    /// El próximo toque es un reinicio exento de offside (saque de arco,
    /// lateral o córner). Se consume en [`MatchEngine::kick_ball`].
    offside_exempt_kick: bool,
    /// Ventaja en curso: si no se concreta, se vuelve al tiro libre.
    advantage: Option<Advantage>,
    shootout: Option<Shootout>,
    humans: [Option<HumanControl>; MAX_HUMAN_SLOTS],
    pending_inputs: [PlayerInput; MAX_HUMAN_SLOTS],
    difficulty: Difficulty,
    last_possession_teams: [Option<usize>; MAX_HUMAN_SLOTS],
    last_passer: Option<(PlayerRef, f32)>,
    set_piece: Option<SetPieceState>,
    set_piece_timer: f32,
    /// Ventana de decisión del humano en pelota parada (s reales). Al vencer,
    /// la IA ejecuta. Configurable con
    /// [`MatchEngine::configure_set_piece_decision`].
    set_piece_seconds: f32,
    referee: Vec2,
    referee_facing: Vec2,
    /// Colores de camiseta de cada equipo (0 = local, 1 = visitante) tal como
    /// vienen de los datos: base para resolver el kit del árbitro. Privado
    /// para que no se pueda cambiar sin recalcular `referee_kit`.
    team_colors: [TeamColors; 2],
    /// Camiseta del árbitro ya resuelta contra los cuatro kits en cancha.
    referee_kit: Rgb,
    /// Confianza de cada equipo (-1..1): sube al convertir, baja al recibir.
    momentum: [f32; 2],
    /// Moral de cada equipo (-1..1) por eventos: sube con lo bueno y baja con
    /// lo malo, decae hacia 0 y se resetea a medias en el entretiempo (ver
    /// [`crate::emotion`]).
    emotion: [TeamEmotion; 2],
    /// La moral modula la decisión. Se apaga sólo para medir su efecto con la
    /// misma semilla (tests y reportes).
    emotion_enabled: bool,
    /// Tiempo (s reales) que cada arquero lleva reteniendo la pelota en juego.
    keeper_hold: [f32; 2],
    /// El tiro libre en curso es indirecto (offside, juego peligroso, disidencia).
    free_kick_indirect: bool,
    /// El tiro libre indirecto salió sin que otro jugador tocara el balón.
    indirect_untouched: bool,
    /// Tarjeta decidida durante una ventaja: se muestra al reanudarse.
    pending_card: Option<PendingCard>,
    /// Faltas leves de cada equipo en el período: base de la amarilla por
    /// persistencia. Se resetea al amonestar y al cambiar de período.
    team_fouls_since_card: [u8; 2],
    /// Última infracción del mismo equipo (puede anular un gol cercano).
    last_infraction: Option<Infraction>,
    /// Ejecutor del último reinicio: no puede tocar dos veces el balón.
    restart_taker: Option<PlayerRef>,
    /// Retomas del penal en la jugada (tope de seguridad).
    penalty_retakes: u8,
    /// Penal ejecutado en curso: situación de Ley 14 congelada al rematar.
    pending_penalty: Option<PendingPenalty>,
    /// Palo elegido por el arquero en el penal en curso (y en -1..1): pesa en
    /// la atajada igual que en la tanda.
    penalty_keeper_dive: Vec2,
    /// Segundos de tiempo añadido acumulados en cada mitad (índice = mitad - 1).
    stoppage: [f32; 4],
    /// Pared pendiente: el que abrió espera la devolución del compañero.
    one_two: Option<actions::OneTwo>,
    /// Presión del segundo jugador pedida por el humano de cada ranura.
    second_press: [Option<actions::SecondPress>; MAX_HUMAN_SLOTS],
    /// Tiempo (s) en el que el arquero no puede volver a tomar la pelota con
    /// las manos después de soltarla (Ley 12).
    keeper_release: [f32; 2],
    /// Enfriamiento tras un intento de atajada: un arquero tiene una reacción
    /// por remate, no una tirada por cada paso del balón.
    keeper_save_cooldown: [f32; 2],
    /// Último equipo con control del balón: base para contar recuperaciones.
    last_owner_team: Option<usize>,
    /// Última posición (equipo, x del balón) dentro del corredor central:
    /// referencia para medir el avance por el centro.
    central_last: Option<(usize, f32)>,
    /// Ventana de contragolpe tras recuperar (segundos reales).
    counter_timer: [f32; 2],
    /// Ventana de transición tras un cambio de posesión (segundos reales):
    /// contragolpe para el que ganó el balón, contra-presión para el que lo perdió.
    transition: [f32; 2],
    /// Rearme defensivo en curso por equipo tras una pérdida.
    transition_defence: [DefensiveRecovery; 2],
    /// La trampa de offside acaba de fallar (segundos reales): la línea no
    /// vuelve a subir hasta que se reacomode.
    trap_broken: [f32; 2],
    /// Tiempo real transcurrido (s): la física del balón corre en tiempo real,
    /// así que las ventanas de reglas que dependen del vuelo se miden acá y no
    /// con el reloj de juego acelerado.
    real_time: f32,
    /// Pausa de escena en curso (segundos reales): el reinicio no se ejecuta
    /// hasta que pasó, para que el cartel se vea.
    restart_hold: f32,
    /// Cartel de la escena en curso (segundos reales). A diferencia de
    /// `restart_hold` no bloquea: en un reinicio del humano la ventana de
    /// decisión ya está abierta mientras se ve, y el cartel se cierra al
    /// primer input o cuando vence.
    restart_notice: f32,
    /// Pausa mínima pedida por un cartel (tarjeta): la consume el próximo
    /// reinicio.
    scene_hold: f32,
    /// Ejecutor de lateral que sostiene el balón con las manos mientras espera.
    throw_hold: Option<PlayerRef>,
    /// Último ejecutor de lateral: un gol directo de lateral no vale (Ley 15)
    /// y volver a tocarla antes que otro es doble toque.
    throw_in_taker: Option<PlayerRef>,
    /// Cesión pendiente al arquero de cada equipo: el último toque de un
    /// compañero fue con el pie y el arquero no puede tomarla con las manos
    /// (Ley 12). Se limpia cuando otro jugador la juega.
    keeper_backpass: [bool; 2],
    /// El arquero de cada equipo tiene el balón en las manos (y no jugado con
    /// los pies, donde es un jugador más).
    keeper_holding_hands: [bool; 2],
    /// Segundos de resguardo del arco que le quedan al arquero de cada equipo
    /// después de un córner contra: cubre el centro, el primer toque y el
    /// segundo balón, para que no se vaya persiguiendo la jugada con el arco
    /// vacío.
    corner_guard: [f32; 2],
    /// Última mano/brazo del atacante en la jugada: un gol posterior del mismo
    /// equipo se anula siempre, aunque el toque haya sido accidental
    /// (Leyes 10 y 12). Se limpia cuando el rival toca el balón o hay reinicio.
    hand_touch: Option<HandTouch>,
    /// Reinicio que puso el balón en juego y su ejecutor: resuelve el gol en
    /// propia directo (Leyes 8 y 13-17). Se limpia cuando otro jugador toca el
    /// balón.
    restart_origin: Option<(RestartKind, PlayerRef)>,
    /// Veces que el reinicio en curso se repitió por invasión o mala ejecución
    /// (Leyes 13-17). Evita un bucle infinito de retomas.
    restart_retakes: u8,
    /// Contexto de forma (inicio/ataque/defensa) con histéresis por equipo:
    /// es el estado que eligen los comportamientos sin balón.
    offball_context: [offball::ContextState; 2],
    /// Temporizador del muestreo periódico de métricas sin balón (segundos).
    offball_sample: f32,
    /// Pase en curso para medir precisión (intentos y completados).
    pending_pass: Option<wave6::PendingPass>,
    /// Control espacial del campo (grilla 42x28) recalculado cada cuarto de
    /// segundo: alimenta posicionamiento, coberturas y sombras de pase.
    pitch_control: spatial::PitchControl,
    /// Tiempo restante para el próximo recálculo del control espacial (s).
    pitch_control_timer: f32,
    /// Histéresis de la intención de ataque sin balón por equipo y jugador:
    /// sostiene la intención 20-30 ticks antes de cambiarla. `Cell` porque el
    /// objetivo se calcula en un método de sólo lectura.
    off_ball_intents: [Vec<std::cell::Cell<offball::AttackIntentState>>; 2],
    /// Tipo de partido: amistoso (lesiones raras) o competición.
    match_kind: injury::MatchKind,
    /// Parte médico que venía de antes del partido (lo carga la carrera).
    injury_list: injury::InjuryList,
    /// Lesiones nuevas de este partido, en orden de producción.
    match_injuries: Vec<injury::InjuryRecord>,
    /// Contactos físicos entre jugadores registrados en el partido: la
    /// repetición de una tarjeta puede mostrar los cuerpos que chocaron.
    contacts: Vec<PlayerContact>,
    /// Biblioteca de jugadas preparadas de cada equipo.
    playbooks: [PlayLibrary; 2],
    /// Asignación (tipo de jugada, zona del campo, botón) -> id de jugada.
    play_assignments: [PlayAssignments; 2],
    /// Botón de jugada elegido por cada equipo (1..N, ciclable).
    play_button: [u8; 2],
    /// Jugada preparada en curso (la del último reinicio ofensivo).
    active_play: Option<ActivePlay>,
}

impl MatchEngine {
    pub fn new(world: &World, config: MatchConfig) -> Self {
        Self::new_with_format(world, config, MatchFormat::default())
    }

    /// Construye el motor para un formato de partido: cancha escalada y
    /// `format.per_side()` jugadores por lado en el reducido.
    pub fn new_with_format(world: &World, config: MatchConfig, format: MatchFormat) -> Self {
        let pitch = format.pitch();
        let bench = config.rules.bench_size;
        // Kits en cancha: local, visitante y los arqueros de ambos. Con ellos se
        // elige la camiseta del árbitro más contrastante (ver `crate::kits`).
        let team_colors = [
            world
                .team(config.home)
                .map(|team| team.colors.clone())
                .unwrap_or_default(),
            world
                .team(config.away)
                .map(|team| team.colors.clone())
                .unwrap_or_default(),
        ];
        let referee_kit = kits::referee_kit(&kits::match_kit_colors(&team_colors));
        let mut teams = [
            build_match_team_for_format(world, config.home, 1.0, bench, format),
            build_match_team_for_format(world, config.away, -1.0, bench, format),
        ];
        teams[0].max_subs = config.rules.substitutions;
        teams[1].max_subs = config.rules.substitutions;
        let instructions = [
            TeamInstructions::from_tactics(&teams[0].tactics),
            TeamInstructions::from_tactics(&teams[1].tactics),
        ];
        let off_ball_intents = [
            (0..teams[0].players.len())
                .map(|_| std::cell::Cell::new(offball::AttackIntentState::new()))
                .collect::<Vec<_>>(),
            (0..teams[1].players.len())
                .map(|_| std::cell::Cell::new(offball::AttackIntentState::new()))
                .collect::<Vec<_>>(),
        ];

        let mut engine = Self {
            config,
            format,
            pitch,
            modifiers: format.default_modifiers(),
            assist: AssistConfig::default(),
            instructions,
            orders: [TeamOrders::new(), TeamOrders::new()],
            coaches: [None, None],
            weather: Weather::Clear,
            teams,
            ball: MatchBall::new(),
            score: MatchScore::default(),
            phase: MatchPhase::Playing,
            clock: MatchClock {
                elapsed: 0.0,
                half: 1,
            },
            events: Vec::new(),
            card_log: Vec::new(),
            stats: MatchStats::default(),
            time_scale: DEFAULT_TIME_SCALE,
            finished: false,
            simulation_exhausted: false,
            rng: Rng::new(0),
            fixed: FixedStep::new(FIXED_DT),
            restart_kind: RestartKind::Kickoff,
            restart_team: 0,
            restart_spot: pitch.center(),
            restart_timer: 0.0,
            half_time_timer: 0.0,
            extra_break_timer: 0.0,
            sub_check_timer: 20.0,
            offside_pending: None,
            cross_flight: None,
            pass_flight: None,
            offside_exempt_kick: false,
            advantage: None,
            shootout: None,
            humans: std::array::from_fn(|_| None),
            pending_inputs: [PlayerInput::default(); MAX_HUMAN_SLOTS],
            difficulty: Difficulty::Professional,
            last_possession_teams: [None; MAX_HUMAN_SLOTS],
            last_passer: None,
            set_piece: None,
            set_piece_timer: 0.0,
            set_piece_seconds: SET_PIECE_SECONDS_DEFAULT,
            referee: pitch.center() + Vec2::new(0.0, 8.0),
            referee_facing: Vec2::X,
            team_colors,
            referee_kit,
            momentum: [0.0, 0.0],
            emotion: [TeamEmotion::new(); 2],
            emotion_enabled: true,
            keeper_hold: [0.0; 2],
            free_kick_indirect: false,
            indirect_untouched: false,
            pending_card: None,
            team_fouls_since_card: [0; 2],
            last_infraction: None,
            restart_taker: None,
            penalty_retakes: 0,
            pending_penalty: None,
            penalty_keeper_dive: Vec2::ZERO,
            stoppage: [0.0; 4],
            one_two: None,
            second_press: [None; MAX_HUMAN_SLOTS],
            keeper_release: [0.0; 2],
            keeper_save_cooldown: [0.0; 2],
            last_owner_team: None,
            central_last: None,
            counter_timer: [0.0; 2],
            transition: [0.0; 2],
            transition_defence: [DefensiveRecovery::default(); 2],
            trap_broken: [0.0; 2],
            real_time: 0.0,
            restart_hold: 0.0,
            restart_notice: 0.0,
            scene_hold: 0.0,
            throw_hold: None,
            throw_in_taker: None,
            keeper_backpass: [false; 2],
            keeper_holding_hands: [false; 2],
            corner_guard: [0.0; 2],
            hand_touch: None,
            restart_origin: None,
            restart_retakes: 0,
            offball_context: [offball::ContextState::new(); 2],
            offball_sample: 1.0,
            pending_pass: None,
            pitch_control: spatial::PitchControl::neutral(),
            pitch_control_timer: 0.0,
            off_ball_intents,
            match_kind: injury::MatchKind::Competitive,
            injury_list: injury::InjuryList::new(),
            match_injuries: Vec::new(),
            contacts: Vec::new(),
            playbooks: [PlayLibrary::new(), PlayLibrary::new()],
            play_assignments: [PlayAssignments::new(), PlayAssignments::new()],
            play_button: [1, 1],
            active_play: None,
        };
        engine.rng = Rng::new(engine.config.seed);
        engine.begin_restart(RestartKind::Kickoff, 0, pitch.center());
        engine
    }

    /// Crea el motor desde una configuración con plan táctico: es el camino
    /// para aplicar presets de estilo elegidos desde [`MatchConfig`].
    pub fn from_setup(world: &World, setup: MatchSetup) -> Self {
        let MatchSetup {
            config,
            plan,
            orders,
            modifiers,
            format,
        } = setup;
        let mut engine = Self::new_with_format(world, config, format);
        engine.set_modifiers(format.prepare_modifiers(modifiers));
        if let Some(plan) = plan {
            engine.set_instructions(0, plan.home);
            engine.set_instructions(1, plan.away);
        }
        if let Some(orders) = orders {
            engine.orders = orders;
        }
        engine
    }

    // ------------------------------------------------------------------
    // Consultas
    // ------------------------------------------------------------------

    pub fn team_index(&self, id: TeamId) -> Option<usize> {
        self.teams.iter().position(|t| t.team_id == id)
    }

    pub fn score(&self) -> MatchScore {
        self.score
    }

    pub fn events(&self) -> &[MatchEvent] {
        &self.events
    }

    /// Tarjetas mostradas con su motivo, en orden cronológico: la secuencia
    /// completa de una expulsión (amarilla, segunda amarilla, roja) queda acá.
    pub fn card_log(&self) -> &[CardRecord] {
        &self.card_log
    }

    /// Estado disciplinario de un equipo para el HUD: tarjetas mostradas y
    /// faltas acumuladas hacia la próxima amarilla por persistencia.
    pub fn team_discipline(&self, team: usize) -> crate::discipline::TeamDiscipline {
        let team = team.min(1);
        crate::discipline::TeamDiscipline {
            yellow_cards: self.stats.yellow_cards[team].min(u8::MAX as u32) as u8,
            red_cards: self.stats.red_cards[team].min(u8::MAX as u32) as u8,
            fouls_since_card: self.team_fouls_since_card[team],
        }
    }

    /// Estado disciplinario de un jugador (índice interno del equipo) para su
    /// indicador en el HUD: amarillas acumuladas y faltas hacia la próxima.
    pub fn player_discipline(
        &self,
        team: usize,
        index: usize,
    ) -> Option<crate::discipline::PlayerDiscipline> {
        let team = team.min(1);
        let player = self.teams[team].players.get(index)?;
        Some(crate::discipline::PlayerDiscipline {
            team: self.team_id(team),
            player: player.player_id,
            number: player.number,
            yellow_cards: player.yellow_cards,
            sent_off: player.sent_off,
            fouls_since_card: player.fouls_since_card,
        })
    }

    /// Estado disciplinario de todos los jugadores (cancha, banco y
    /// expulsados) para dibujar el indicador de cada uno.
    pub fn discipline_board(&self) -> Vec<crate::discipline::PlayerDiscipline> {
        let mut board = Vec::new();
        for team in 0..2 {
            for index in 0..self.teams[team].players.len() {
                if let Some(entry) = self.player_discipline(team, index) {
                    board.push(entry);
                }
            }
        }
        board
    }

    pub fn stats(&self) -> &MatchStats {
        &self.stats
    }

    /// Tipo de partido (amistoso o competición): decide la rareza de las
    /// lesiones.
    pub fn match_kind(&self) -> injury::MatchKind {
        self.match_kind
    }

    /// Fija el tipo de partido. En amistoso las lesiones son raras
    /// ([`injury::MatchKind::Friendly`]).
    pub fn set_match_kind(&mut self, kind: injury::MatchKind) {
        self.match_kind = kind;
    }

    /// Atajo de [`MatchEngine::set_match_kind`]: `true` = amistoso.
    pub fn set_friendly(&mut self, friendly: bool) {
        self.match_kind = if friendly {
            injury::MatchKind::Friendly
        } else {
            injury::MatchKind::Competitive
        };
    }

    /// Parte médico previo al partido (bajas de la carrera).
    pub fn injury_list(&self) -> &injury::InjuryList {
        &self.injury_list
    }

    /// Carga el parte médico de la carrera. Los jugadores en cancha que
    /// figuran de baja arrastran su lesión al partido: la grave fuerza el
    /// cambio, la leve lo deja mermado.
    pub fn set_injury_list(&mut self, list: injury::InjuryList) {
        self.injury_list = list;
        for team in 0..2 {
            for index in 0..self.teams[team].players.len() {
                let player_id = self.teams[team].players[index].player_id;
                let Some(record) = self.injury_list.record(player_id) else {
                    continue;
                };
                if record.is_healed() {
                    continue;
                }
                let level = if record.kind.forces_substitution() { 2 } else { 1 };
                let current = self.teams[team].players[index].injury;
                self.teams[team].players[index].injury = current.max(level);
            }
        }
    }

    /// Lesiones nuevas producidas en este partido, en orden cronológico.
    pub fn match_injury_report(&self) -> &[injury::InjuryRecord] {
        &self.match_injuries
    }

    /// Parte médico para guardar al terminar: las bajas previas más las
    /// lesiones de este partido. No descuenta partidos; eso lo hace
    /// [`injury::InjuryList::advance_match`] en la carrera.
    pub fn post_match_injury_list(&self) -> injury::InjuryList {
        let mut list = self.injury_list.clone();
        for record in &self.match_injuries {
            list.register(*record);
        }
        list
    }

    /// Métricas de la IA sin balón del partido.
    pub fn off_ball_metrics(&self) -> &offball::OffBallMetrics {
        &self.stats.off_ball
    }

    /// Contexto de forma del equipo (inicio/ataque/defensa) en este instante.
    ///
    /// Es el estado de la IA sin balón ([`offball::ShapeContext`]); para la
    /// alineación editable que le corresponde usar
    /// [`Self::formation_context_data`].
    pub fn formation_context(&self, team: usize) -> ShapeContext {
        self.offball_context[team.min(1)].context
    }

    /// Contexto de alineación (`rb_data`) que el motor está aplicando al equipo:
    /// `Kickoff` en las reanudaciones y el mapeado del estado sin balón en juego
    /// abierto. Es lo que la UI puede mostrar sin repetir el mapeo.
    pub fn formation_context_data(&self, team: usize) -> rb_data::FormationContext {
        self.teams[team.min(1)].formation_context
    }

    /// Vuelca el estado sin balón a la alineación de cada equipo.
    ///
    /// En juego abierto el contexto de la IA elige los puestos editables
    /// (`Attack` -> con pelota, `Defence` -> sin pelota, ver
    /// [`offball::ShapeContext::data_context`]). En una reanudación manda la
    /// base (`Kickoff`), como siempre: el acomodo de los reinicios tiene su
    /// propia puesta en escena y no debe cambiar de forma. Es O(1) por equipo:
    /// no arma ninguna estructura por cuadro.
    fn sync_formation_contexts(&mut self, restarting: bool) {
        for t in 0..2 {
            let context = if restarting {
                rb_data::FormationContext::Kickoff
            } else {
                self.offball_context[t].context.data_context()
            };
            self.teams[t].formation_context = context;
        }
    }

    /// Calificaciones de los jugadores que sumaron minutos, ordenadas de mejor
    /// a peor.
    pub fn player_ratings(&self) -> Vec<PlayerRating> {
        let mut out = Vec::new();
        for (index, team) in self.teams.iter().enumerate() {
            let rival = &self.teams[1 - index];
            let won = team.score > rival.score;
            let lost = team.score < rival.score;
            for player in team.players.iter() {
                if player.minutes_played <= 0.0 {
                    continue;
                }
                out.push(PlayerRating {
                    team: team.team_id,
                    player: player.player_id,
                    name: player.name.clone(),
                    number: player.number,
                    position: player.position,
                    goals: player.goals,
                    assists: player.assists,
                    saves: player.saves,
                    tackles: player.tackles,
                    passes: player.passes,
                    minutes: player.minutes_played,
                    rating: player.match_rating(won, lost),
                });
            }
        }
        out.sort_by(|a, b| {
            b.rating
                .partial_cmp(&a.rating)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.goals.cmp(&a.goals))
                .then(b.assists.cmp(&a.assists))
        });
        out
    }

    /// Mejor jugador del partido, si ya se jugó algo.
    pub fn man_of_the_match(&self) -> Option<PlayerRating> {
        self.player_ratings().into_iter().next()
    }

    pub fn minute(&self) -> f32 {
        self.clock.minute()
    }

    /// Descuento anunciado de la mitad en curso, en segundos de juego.
    pub fn stoppage_seconds(&self) -> f32 {
        self.added_time()
    }

    /// Segundos que el arquero de `team` lleva reteniendo el balón con las
    /// manos (0 si no lo tiene). La HUD puede mostrar la cuenta de los 8 s de
    /// la Ley 12.2 antes del córner.
    pub fn keeper_hold_seconds(&self, team: usize) -> f32 {
        self.keeper_hold.get(team).copied().unwrap_or(0.0)
    }

    pub fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = scale.clamp(1.0, 500.0);
    }

    pub fn set_difficulty(&mut self, difficulty: Difficulty) {
        self.difficulty = difficulty;
    }

    // ------------------------------------------------------------------
    // Tácticas e instrucciones
    // ------------------------------------------------------------------

    /// Instrucciones efectivas del equipo (0 = local, 1 = visitante).
    ///
    /// El panel de tácticas puede editar `MatchTeam::tactics` en vivo: esos
    /// valores mandan sobre presión, línea, amplitud, ritmo y trampa del plan.
    pub fn instructions(&self, team: usize) -> TeamInstructions {
        let team = team.min(1);
        let mut instructions = self.instructions[team];
        let tactics = &self.teams[team].tactics;
        instructions.pressing = PressingLevel::from_u8(tactics.pressing);
        instructions.defensive_line = tactics.defensive_line;
        instructions.width = tactics.width;
        instructions.tempo = tactics.tempo;
        instructions.offside_trap = tactics.offside_trap;
        // Ventaja en curso: el equipo agredido sigue la jugada con más gente
        // en vez de replegarse (Ley 5: la ventaja se concede para que el
        // agredido ataque, no para que frene).
        if self
            .advantage
            .as_ref()
            .map(|advantage| advantage.team == team)
            .unwrap_or(false)
        {
            instructions.attack_support = (instructions.attack_support + 1).min(3);
        }
        instructions
    }

    /// Instrucciones del equipo sin la superposición en vivo de `tactics`:
    /// es el plan tal como se configuró (preset o Game Plan original).
    pub fn base_instructions(&self, team: usize) -> TeamInstructions {
        self.instructions[team.min(1)]
    }

    /// Cambia las instrucciones de un equipo. Los campos que `rb_data::Tactics`
    /// entiende se escriben también ahí, para que el panel de tácticas y el
    /// resto del juego vean valores coherentes.
    pub fn set_instructions(&mut self, team: usize, instructions: TeamInstructions) {
        if team > 1 {
            return;
        }
        instructions.apply_to_tactics(&mut self.teams[team].tactics);
        self.instructions[team] = instructions;
    }

    /// Aplica un preset de estilo a un equipo.
    pub fn set_team_preset(&mut self, team: usize, preset: TacticalPreset) {
        self.set_instructions(team, preset.instructions());
    }

    /// Órdenes por jugador del equipo (0 = local, 1 = visitante).
    pub fn orders(&self, team: usize) -> &TeamOrders {
        &self.orders[team.min(1)]
    }

    /// Reemplaza las órdenes por jugador de un equipo.
    pub fn set_orders(&mut self, team: usize, orders: TeamOrders) {
        if team > 1 {
            return;
        }
        self.orders[team] = orders;
    }

    /// Índice en la plantilla del partido del jugador con ese id (también
    /// cuenta al banco).
    pub fn player_index(&self, team: usize, player: PlayerId) -> Option<usize> {
        self.teams[team]
            .players
            .iter()
            .position(|p| p.player_id == player)
    }

    /// Instrucción individual de un jugador (por índice en la plantilla).
    pub fn set_player_duty(&mut self, team: usize, player_index: usize, duty: PlayerDuty) {
        if team > 1 {
            return;
        }
        let Some(player) = self.teams[team].players.get(player_index).map(|p| p.player_id) else {
            return;
        };
        self.orders[team].set_duty(player, duty);
    }

    /// Rol de córner de un jugador (por índice en la plantilla).
    pub fn set_corner_role(
        &mut self,
        team: usize,
        player_index: usize,
        role: Option<SetPieceRole>,
    ) {
        if team > 1 {
            return;
        }
        let Some(player) = self.teams[team].players.get(player_index).map(|p| p.player_id) else {
            return;
        };
        self.orders[team].set_corner_role(player, role);
    }

    /// Rol de tiro libre ofensivo de un jugador (por índice en la plantilla).
    pub fn set_free_kick_role(
        &mut self,
        team: usize,
        player_index: usize,
        role: Option<SetPieceRole>,
    ) {
        if team > 1 {
            return;
        }
        let Some(player) = self.teams[team].players.get(player_index).map(|p| p.player_id) else {
            return;
        };
        self.orders[team].set_free_kick_role(player, role);
    }

    /// Aplica un preset a cada equipo: `home` al local y `away` al visitante.
    pub fn apply_presets(&mut self, home: TacticalPreset, away: TacticalPreset) {
        self.set_team_preset(0, home);
        self.set_team_preset(1, away);
    }

    // ------------------------------------------------------------------
    // Entrenador de la IA
    // ------------------------------------------------------------------

    /// ¿El equipo está controlado por un humano? Al humano no se le toca el
    /// plan.
    fn team_is_human(&self, team: usize) -> bool {
        self.humans
            .iter()
            .flatten()
            .any(|human| human.team == team)
    }

    /// Nivel actual del equipo en cancha (promedio de los que juegan).
    fn on_pitch_strength(&self, team: usize) -> f32 {
        let mut sum = 0.0;
        let mut count = 0u32;
        for player in self.teams[team]
            .players
            .iter()
            .filter(|player| player.on_pitch && !player.sent_off)
        {
            sum += player.overall() as f32;
            count += 1;
        }
        if count == 0 {
            55.0
        } else {
            sum / count as f32
        }
    }

    /// Adjunta un entrenador IA al equipo: elige el preset inicial según la
    /// fuerza relativa y lo deja gestionando el plan durante el partido.
    /// Devuelve false si el equipo no existe o lo controla un humano.
    pub fn attach_ai_coach(&mut self, team: usize) -> bool {
        if team > 1 || self.team_is_human(team) {
            return false;
        }
        let coach = AiCoach::new(
            self.on_pitch_strength(team),
            self.on_pitch_strength(1 - team),
        );
        self.set_ai_coach(team, coach);
        true
    }

    /// Adjunta un entrenador ya configurado (por ejemplo con un preset fijo o
    /// con la fuerza completa de [`crate::team_strength`]). Las órdenes por
    /// jugador cargadas a mano se conservan.
    pub fn set_ai_coach(&mut self, team: usize, coach: AiCoach) {
        if team > 1 {
            return;
        }
        let human = self.team_is_human(team);
        let manual = if human {
            self.orders[team].clone()
        } else {
            std::mem::take(&mut self.orders[team])
        };
        self.coaches[team] = Some(coach.with_manual_orders(manual));
        if !human {
            self.force_coach_update(team);
        }
    }

    /// Entrenador del equipo, si tiene uno.
    pub fn ai_coach(&self, team: usize) -> Option<&AiCoach> {
        self.coaches[team.min(1)].as_ref()
    }

    pub fn ai_coach_mut(&mut self, team: usize) -> Option<&mut AiCoach> {
        self.coaches[team.min(1)].as_mut()
    }

    /// Quita el entrenador. El plan que dejó aplicado no se revierte.
    pub fn remove_ai_coach(&mut self, team: usize) -> Option<AiCoach> {
        self.coaches[team.min(1)].take()
    }

    pub fn has_ai_coach(&self, team: usize) -> bool {
        self.coaches[team.min(1)].is_some()
    }

    /// Fuerza una decisión del entrenador ahora (descanso, sustitución o un
    /// test determinista): aplica el plan nuevo y devuelve la decisión si
    /// cambió algo.
    pub fn force_coach_update(&mut self, team: usize) -> Option<CoachDecision> {
        self.update_coach(team, true)
    }

    fn update_coaches(&mut self) {
        for team in 0..2 {
            self.update_coach(team, false);
        }
    }

    fn update_coach(&mut self, team: usize, force: bool) -> Option<CoachDecision> {
        if team > 1 || self.coaches[team].is_none() || self.team_is_human(team) {
            return None;
        }
        let context = self.coach_context(team);
        if !force {
            let wants = self.coaches[team]
                .as_ref()
                .map(|coach| coach.wants_update(&context))
                .unwrap_or(false);
            if !wants {
                return None;
            }
        }
        let snapshot = self.coach_snapshot(team, context);
        let decision = self.coaches[team]
            .as_mut()
            .and_then(|coach| coach.decide(&snapshot));
        let (instructions, orders) = match self.coaches[team].as_ref() {
            Some(coach) => (coach.instructions(), coach.orders().clone()),
            None => return decision,
        };
        self.set_instructions(team, instructions);
        self.orders[team] = orders;
        decision
    }

    /// Contexto del entrenador con el marcador, el minuto, las expulsiones y
    /// las métricas del partido.
    fn coach_context(&self, team: usize) -> CoachContext {
        let total_possession = self.stats.possession[0] + self.stats.possession[1];
        CoachContext {
            minute: self.clock.minute(),
            half: self.clock.half,
            goals_for: self.teams[team].score,
            goals_against: self.teams[1 - team].score,
            red_cards_for: self.stats.red_cards[team] as u8,
            red_cards_against: self.stats.red_cards[1 - team] as u8,
            possession: if total_possession > 0.0 {
                self.stats.possession[team] / total_possession
            } else {
                0.5
            },
            recoveries: self.stats.recoveries[team],
            shots: self.stats.shots[team],
            shots_on_target: self.stats.shots_on_target[team],
        }
    }

    fn coach_snapshot(&self, team: usize, context: CoachContext) -> CoachSnapshot {
        CoachSnapshot::new(
            context,
            self.coach_players(team),
            self.coach_players(1 - team),
        )
    }

    fn coach_players(&self, team: usize) -> Vec<CoachPlayer> {
        self.teams[team]
            .players
            .iter()
            .filter(|player| player.on_pitch && !player.sent_off)
            .map(|player| {
                CoachPlayer::new(
                    player.player_id,
                    player.position,
                    player.attributes,
                    player.height_cm,
                )
            })
            .collect()
    }

    fn finalize_coaches(&mut self) {
        for team in 0..2 {
            if self.coaches[team].is_none() {
                continue;
            }
            let context = self.coach_context(team);
            if let Some(coach) = self.coaches[team].as_mut() {
                coach.finalize(&context);
            }
        }
    }

    pub fn set_weather(&mut self, weather: Weather) {
        self.weather = weather;
    }

    pub fn weather(&self) -> Weather {
        self.weather
    }

    /// Parámetros físicos del partido ajustados por el clima.
    fn effective_physics(&self) -> PhysicsSettings {
        // El preset de balón se aplica sobre la física del mundo; el clima
        // ajusta después el rozamiento. Sin preset no cambia nada.
        let mut physics = self.modifiers.apply_ball_preset(self.config.physics);
        physics.ball_friction =
            (physics.ball_friction * self.weather.ball_friction_factor()).clamp(0.01, 3.0);
        physics
    }

    pub fn difficulty(&self) -> Difficulty {
        self.difficulty
    }

    /// Modificadores de reglas y de balón del partido.
    pub fn modifiers(&self) -> &MatchModifiers {
        &self.modifiers
    }

    /// Reemplaza los modificadores del partido. Se puede llamar antes o
    /// durante el juego: cada regla se consulta en el momento de aplicarse.
    pub fn set_modifiers(&mut self, modifiers: MatchModifiers) {
        // El formato reducido no tiene offside: se mantiene apagado aunque el
        // llamador pase modificadores estándar. Faltas, tarjetas y balón sí
        // quedan como el usuario los configuró.
        self.modifiers = self.format.prepare_modifiers(modifiers);
    }

    /// Asistencia del jugador humano por tipo de acción y calibración de
    /// sticks.
    pub fn assist(&self) -> AssistConfig {
        self.assist
    }

    /// Reemplaza la asistencia del jugador humano. Se puede llamar antes o
    /// durante el partido: cada acción la consulta al ejecutarse.
    pub fn set_assist(&mut self, assist: AssistConfig) {
        self.assist = assist;
    }

    /// Fija el nivel de asistencia de una acción.
    pub fn set_assist_level(&mut self, action: AssistAction, level: AssistLevel) {
        self.assist.set_level(action, level);
    }

    /// Receptor que el motor elegiría para el pase del jugador controlado de
    /// `slot`, para dibujarlo antes de jugarlo (anillo sobre el compañero).
    ///
    /// Devuelve `None` si no hay jugador controlado, si no tiene la pelota o en
    /// pelota parada (ahí manda el ejecutor).
    pub fn pass_preview(&self, slot: usize, kind: PassPreviewKind) -> Option<PassPreview> {
        let team = self.human_team_slot(slot)?;
        let passer = self.controlled_index_slot(slot)?;
        if self.ball.owner != Some(PlayerRef { team, player: passer }) {
            return None;
        }
        if self.set_piece.is_some() {
            return None;
        }
        let direction = self.pending_inputs.get(slot)?.move_dir;
        let receiver = match kind {
            PassPreviewKind::Ground => {
                self.pass_preview_receiver(team, passer, direction)
            }
            PassPreviewKind::Through => self.through_receiver(
                team,
                passer,
                if direction.length_sq() > 0.01 {
                    Some(direction)
                } else {
                    None
                },
            ),
        }?;
        let mate = self.teams[team].players.get(receiver)?;
        Some(PassPreview {
            team,
            player: receiver,
            number: mate.number,
            kind,
        })
    }

    /// Condición de finalización vigente.
    pub fn win_condition(&self) -> WinCondition {
        self.modifiers.win_condition
    }

    /// Habilidad efectiva de la IA de un equipo (0..1). El equipo humano
    /// siempre juega en 0.5; el rival depende de la dificultad elegida.
    fn ai_skill(&self, team: usize) -> f32 {
        if self
            .humans
            .iter()
            .flatten()
            .any(|human| human.team == team)
        {
            return 0.5;
        }
        match self.difficulty {
            Difficulty::Beginner => 0.15,
            Difficulty::Amateur => 0.30,
            Difficulty::Regular => 0.45,
            Difficulty::Professional => 0.60,
            Difficulty::TopPlayer => 0.75,
            Difficulty::Superstar => 0.90,
        }
    }

    /// Parámetros de IA de un equipo. El equipo del humano usa el perfil
    /// neutro: la dificultad solo cambia al rival.
    fn difficulty_params(&self, team: usize) -> DifficultyParams {
        if self
            .humans
            .iter()
            .flatten()
            .any(|human| human.team == team)
        {
            DifficultyParams::neutral()
        } else {
            DifficultyParams::for_difficulty(self.difficulty)
        }
    }

    // ------------------------------------------------------------------
    // Control humano
    // ------------------------------------------------------------------

    /// Asigna un equipo al jugador humano de la ranura 0 (`None` lo libera).
    pub fn set_human_team(&mut self, team: Option<usize>) -> bool {
        self.set_human_team_slot(0, team)
    }

    /// Asigna un equipo a una ranura de jugador humano
    /// (0..[`MAX_HUMAN_SLOTS`]). Varias ranuras pueden compartir equipo
    /// (co-op / 2v2); `None` libera la ranura. Devuelve true si la ranura
    /// quedó configurada.
    pub fn set_human_team_slot(&mut self, slot: usize, team: Option<usize>) -> bool {
        match team {
            Some(t) => self.set_human_slot(slot, t, None),
            None => {
                self.clear_human_slot(slot);
                false
            }
        }
    }

    /// Configura una ranura humana: equipo y, opcionalmente, el jugador que
    /// controla. Se permiten varias ranuras por equipo, pero un jugador no
    /// puede estar controlado por dos ranuras a la vez: si `player` ya está
    /// tomado (o no está en cancha), no cambia nada y devuelve false.
    pub fn set_human_slot(&mut self, slot: usize, team: usize, player: Option<PlayerId>) -> bool {
        if slot >= MAX_HUMAN_SLOTS || team >= 2 {
            return false;
        }
        let requested = match player {
            Some(id) => {
                let Some(index) = self.teams[team]
                    .players
                    .iter()
                    .position(|p| p.player_id == id)
                else {
                    return false;
                };
                let available = {
                    let p = &self.teams[team].players[index];
                    p.on_pitch && !p.sent_off
                };
                if !available || self.controlled_by_other(slot, team, index) {
                    return false;
                }
                Some(index)
            }
            None => None,
        };
        self.humans[slot] = Some(HumanControl {
            team,
            controlled: None,
            fixed: None,
            auto_chase: 0.0,
        });
        self.pending_inputs[slot] = PlayerInput::default();
        self.last_possession_teams[slot] = None;
        match requested {
            Some(index) => self.claim_controlled(slot, index),
            None => self.select_controlled(slot),
        }
        true
    }

    /// Libera una ranura humana (equipo, jugador controlado y fijado).
    /// Devuelve true si había una ranura configurada.
    pub fn clear_human_slot(&mut self, slot: usize) -> bool {
        if slot >= MAX_HUMAN_SLOTS {
            return false;
        }
        let had = self.humans[slot].take().is_some();
        self.pending_inputs[slot] = PlayerInput::default();
        self.last_possession_teams[slot] = None;
        had
    }

    /// Ranuras humanas activas, en orden de ranura.
    pub fn human_slots(&self) -> Vec<HumanSlotInfo> {
        self.humans
            .iter()
            .enumerate()
            .filter_map(|(slot, human)| {
                let human = human.as_ref()?;
                Some(HumanSlotInfo {
                    slot,
                    team: human.team,
                    controlled: human.controlled.and_then(|index| {
                        self.teams
                            .get(human.team)?
                            .players
                            .get(index)
                            .map(|p| p.player_id)
                    }),
                    fixed: human.fixed,
                })
            })
            .collect()
    }

    /// Ranuras humanas que juegan en `team`, en orden de ranura.
    pub fn human_slots_for_team(&self, team: usize) -> Vec<usize> {
        self.humans
            .iter()
            .enumerate()
            .filter(|(_, human)| human.as_ref().map(|h| h.team) == Some(team))
            .map(|(slot, _)| slot)
            .collect()
    }

    pub fn human_team(&self) -> Option<usize> {
        self.human_team_slot(0)
    }

    pub fn human_team_slot(&self, slot: usize) -> Option<usize> {
        self.humans
            .get(slot)
            .and_then(|human| human.as_ref())
            .map(|human| human.team)
    }

    /// Cantidad de ranuras humanas activas.
    pub fn human_count(&self) -> usize {
        self.humans.iter().filter(|human| human.is_some()).count()
    }

    /// Jugador controlado por una ranura.
    pub fn controlled_player(&self, slot: usize) -> Option<PlayerId> {
        let team = self.human_team_slot(slot)?;
        let index = self.controlled_index_slot(slot)?;
        self.teams.get(team)?.players.get(index).map(|p| p.player_id)
    }

    pub fn controlled_index(&self) -> Option<usize> {
        self.controlled_index_slot(0)
    }

    pub fn controlled_index_slot(&self, slot: usize) -> Option<usize> {
        self.humans.get(slot)?.as_ref()?.controlled
    }

    /// Fija el control al jugador actual de la ranura (modo jugador único).
    pub fn lock_human_player(&mut self, slot: usize) -> Option<PlayerId> {
        let team = self.human_team_slot(slot)?;
        let index = self.controlled_index_slot(slot)?;
        let id = self.teams[team].players[index].player_id;
        if let Some(human) = self.humans.get_mut(slot).and_then(|h| h.as_mut()) {
            human.fixed = Some(id);
        }
        Some(id)
    }

    pub fn unlock_human_player(&mut self, slot: usize) {
        if let Some(human) = self.humans.get_mut(slot).and_then(|h| h.as_mut()) {
            human.fixed = None;
        }
    }

    pub fn fixed_human_player(&self, slot: usize) -> Option<PlayerId> {
        self.humans.get(slot)?.as_ref()?.fixed
    }

    /// Sustituciones que le quedan a un equipo.
    pub fn remaining_substitutions(&self, team: usize) -> u8 {
        self.teams
            .get(team)
            .map(|t| t.max_subs.saturating_sub(t.subs_used))
            .unwrap_or(0)
    }

    /// ¿Se puede hacer un cambio ahora mismo?
    ///
    /// En fútbol sólo se cambia con el juego detenido: balón fuera de juego,
    /// pelota parada, saque de inicio o entretiempo. Con el balón en juego no
    /// hay cambio, y tampoco en la tanda de penales ni con el partido terminado.
    pub fn substitutions_allowed(&self) -> bool {
        match self.phase {
            MatchPhase::Kickoff { .. }
            | MatchPhase::Restart { .. }
            | MatchPhase::Penalty { .. }
            | MatchPhase::SetPiece { .. }
            | MatchPhase::HalfTime
            | MatchPhase::ExtraTimeBreak => true,
            MatchPhase::Playing | MatchPhase::Shootout | MatchPhase::Finished => false,
        }
    }

    /// Jugadores disponibles en el banco de un equipo.
    pub fn bench_players(&self, team: usize) -> Vec<PlayerId> {
        self.teams
            .get(team)
            .map(|t| {
                t.bench_indices()
                    .into_iter()
                    .map(|i| t.players[i].player_id)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Sustitución manual (la usa el jugador humano).
    pub fn substitute(
        &mut self,
        team: usize,
        out: PlayerId,
        incoming: PlayerId,
    ) -> Result<(), String> {
        if team >= 2 {
            return Err("equipo inválido".into());
        }
        if !self.substitutions_allowed() {
            return Err("sólo se puede cambiar con el juego detenido".into());
        }
        let out_index = self.teams[team]
            .players
            .iter()
            .position(|p| p.player_id == out)
            .ok_or("jugador saliente inexistente")?;
        let in_index = self.teams[team]
            .players
            .iter()
            .position(|p| p.player_id == incoming)
            .ok_or("jugador entrante inexistente")?;
        if !self.teams[team].players[out_index].on_pitch
            || self.teams[team].players[in_index].on_pitch
        {
            return Err("el saliente debe estar en cancha y el entrante en el banco".into());
        }
        if self.teams[team].players[in_index].has_played {
            return Err("un jugador que ya jugó no puede volver a entrar (Ley 3)".into());
        }
        if self.teams[team].subs_used >= self.teams[team].max_subs {
            return Err("no quedan sustituciones".into());
        }
        // Nunca dos arqueros en cancha: un arquero del banco sólo entra por el
        // arquero (o por un expulsado que dejó el arco vacío).
        let incoming_keeper = self.teams[team].players[in_index].is_goalkeeper();
        let outgoing_keeper = self.teams[team].players[out_index].is_goalkeeper();
        if incoming_keeper
            && !outgoing_keeper
            && self.teams[team].goalkeepers_on_pitch() >= 1
        {
            return Err("ya hay un arquero en cancha".into());
        }
        self.do_substitution(team, out_index, in_index);
        Ok(())
    }

    /// Sustitución automática razonable: el más cansado por el mejor del banco.
    /// Devuelve (sale, entra) si se hizo.
    pub fn quick_substitution(&mut self, team: usize) -> Option<(PlayerId, PlayerId)> {
        if team >= 2
            || !self.substitutions_allowed()
            || self.teams[team].subs_used >= self.teams[team].max_subs
        {
            return None;
        }
        let bench = self.teams[team].bench_indices();
        if bench.is_empty() {
            return None;
        }
        let out = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .min_by(|(_, a), (_, b)| {
                a.stamina
                    .partial_cmp(&b.stamina)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)?;
        let incoming = bench
            .into_iter()
            .filter(|i| !self.teams[team].players[*i].is_goalkeeper())
            .max_by_key(|i| self.teams[team].players[*i].overall())?;
        let out_id = self.teams[team].players[out].player_id;
        let in_id = self.teams[team].players[incoming].player_id;
        self.do_substitution(team, out, incoming);
        Some((out_id, in_id))
    }

    /// Encola la entrada del jugador humano de la ranura 0.
    pub fn apply_input(&mut self, input: PlayerInput) {
        self.apply_input_slot(0, input);
    }

    pub fn apply_input_slot(&mut self, slot: usize, input: PlayerInput) {
        if let Some(pending) = self.pending_inputs.get_mut(slot) {
            pending.merge(input);
        }
    }

    /// Asigna `index` a la ranura y libera ese jugador de cualquier otra ranura
    /// (así nunca hay dos humanos controlando al mismo jugador).
    fn claim_controlled(&mut self, slot: usize, index: usize) {
        let Some(team) = self.human_team_slot(slot) else {
            return;
        };
        let id = self.teams[team].players[index].player_id;
        for other in 0..MAX_HUMAN_SLOTS {
            if other == slot {
                continue;
            }
            if let Some(human) = self.humans[other].as_mut() {
                if human.team != team {
                    continue;
                }
                if human.controlled == Some(index) {
                    human.controlled = None;
                }
                if human.fixed == Some(id) {
                    human.fixed = None;
                }
            }
        }
        if let Some(human) = self.humans[slot].as_mut() {
            human.controlled = Some(index);
        }
    }

    /// Otra ranura (distinta de `slot`) reserva a ese jugador del equipo, sea
    /// porque lo controla o porque lo tiene fijado.
    fn controlled_by_other(&self, slot: usize, team: usize, index: usize) -> bool {
        let id = self.teams[team].players[index].player_id;
        self.humans.iter().enumerate().any(|(other, human)| {
            other != slot
                && human
                    .as_ref()
                    .map(|h| h.team == team && (h.controlled == Some(index) || h.fixed == Some(id)))
                    .unwrap_or(false)
        })
    }

    fn select_controlled(&mut self, slot: usize) {
        let Some(team) = self.human_team_slot(slot) else {
            return;
        };
        // Modo jugador fijo: no se cambia de control mientras siga en cancha.
        if let Some(fixed_id) = self.humans[slot].as_ref().and_then(|h| h.fixed) {
            if let Some(index) = self.teams[team]
                .players
                .iter()
                .position(|p| p.player_id == fixed_id)
            {
                let available = {
                    let player = &self.teams[team].players[index];
                    player.on_pitch && !player.sent_off
                };
                if available {
                    self.claim_controlled(slot, index);
                    return;
                }
            }
            if let Some(human) = self.humans[slot].as_mut() {
                human.fixed = None;
            }
        }
        // Con la pelota, se controla al que la tiene (salvo que otra ranura ya
        // lo esté controlando: cada humano lleva un jugador distinto).
        if let Some(owner) = self.ball.owner {
            if owner.team == team
                && self.teams[team].players[owner.player].on_pitch
                && !self.controlled_by_other(slot, team, owner.player)
            {
                self.claim_controlled(slot, owner.player);
                return;
            }
        }
        // Tras un pase propio, el control acompaña al destinatario (o al más
        // cercano al balón) para que lo busque, en vez de quedarse en el que
        // la pasó. La ventana dura poco: apenas el balón tiene dueño se
        // cancela y un cambio manual manda sobre ella.
        let chasing = self.ball.owner.is_none()
            && self.humans[slot]
                .as_ref()
                .map(|human| human.auto_chase > 0.0)
                .unwrap_or(false);
        if chasing {
            let receiver = self
                .pass_flight
                .filter(|pass| pass.team == team)
                .map(|pass| pass.player);
            let candidate = receiver
                .filter(|index| self.can_auto_chase(slot, team, *index))
                .or_else(|| {
                    self.teams[team]
                        .players
                        .iter()
                        .enumerate()
                        .filter(|(i, p)| {
                            p.on_pitch
                                && !p.sent_off
                                && !p.is_goalkeeper()
                                && !self.controlled_by_other(slot, team, *i)
                        })
                        .min_by(|(_, a), (_, b)| {
                            a.pos
                                .distance_sq(self.ball.pos)
                                .partial_cmp(&b.pos.distance_sq(self.ball.pos))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .map(|(i, _)| i)
                });
            if let Some(candidate) = candidate {
                self.claim_controlled(slot, candidate);
                return;
            }
        }
        let current_valid = self
            .controlled_index_slot(slot)
            .map(|index| {
                let player = &self.teams[team].players[index];
                player.on_pitch
                    && !player.sent_off
                    && !self.controlled_by_other(slot, team, index)
            })
            .unwrap_or(false);
        if current_valid {
            return;
        }
        // La selección automática prefiere jugadores de campo: al arquero se
        // llega cambiando con el botón de cambio (dentro del área) o si la tiene.
        let best = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                p.on_pitch
                    && !p.sent_off
                    && !p.is_goalkeeper()
                    && !self.controlled_by_other(slot, team, *i)
            })
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance_sq(self.ball.pos)
                    .partial_cmp(&b.pos.distance_sq(self.ball.pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i);
        if let Some(human) = self.humans[slot].as_mut() {
            human.controlled = best;
        }
    }

    /// ¿Puede la ranura tomar a este jugador durante el seguimiento del pase?
    /// Sólo jugadores de campo en cancha y libres para esa ranura.
    fn can_auto_chase(&self, slot: usize, team: usize, index: usize) -> bool {
        let Some(player) = self.teams[team].players.get(index) else {
            return false;
        };
        player.on_pitch
            && !player.sent_off
            && !player.is_goalkeeper()
            && !self.controlled_by_other(slot, team, index)
    }

    /// Arranca (o renueva) la ventana de seguimiento del pase para una ranura.
    fn start_auto_chase(&mut self, slot: usize) {
        if let Some(human) = self.humans[slot].as_mut() {
            human.auto_chase = AUTO_CHASE_SECONDS;
        }
    }

    fn switch_controlled(&mut self, slot: usize) {
        let Some(team) = self.human_team_slot(slot) else {
            return;
        };
        let current = self.controlled_index_slot(slot);
        let in_box = self.pitch.in_penalty_area(self.ball.pos, self.defending_goal_side(team));
        let mut candidates: Vec<(usize, f32)> = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                p.on_pitch
                    && !p.sent_off
                    && (in_box || !p.is_goalkeeper())
                    && !self.controlled_by_other(slot, team, *i)
            })
            .map(|(i, p)| (i, p.pos.distance_sq(self.ball.pos)))
            .collect();
        candidates.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        if candidates.is_empty() {
            return;
        }
        let next = candidates
            .iter()
            .position(|(i, _)| Some(*i) == current)
            .map(|p| (p + 1) % candidates.len())
            .unwrap_or(0);
        if let Some(human) = self.humans[slot].as_mut() {
            human.controlled = Some(candidates[next].0);
        }
    }

    /// Aplica movimiento y acciones de todos los jugadores humanos.
    fn apply_human(&mut self, dt: f32) {
        for slot in 0..MAX_HUMAN_SLOTS {
            self.apply_human_slot(slot, dt);
        }
    }

    fn apply_human_slot(&mut self, slot: usize, dt: f32) {
        let Some(team) = self.human_team_slot(slot) else {
            self.pending_inputs[slot].clear_actions();
            return;
        };
        if let Some(human) = self.humans[slot].as_mut() {
            human.auto_chase = (human.auto_chase - dt).max(0.0);
        }
        // Al cambiar la posesión, se re-selecciona el jugador más útil.
        let current_possession = self.ball.owner.map(|o| o.team);
        if self.last_possession_teams[slot] != current_possession {
            self.last_possession_teams[slot] = current_possession;
            if current_possession != Some(team) {
                if let Some(human) = self.humans[slot].as_mut() {
                    human.controlled = None;
                }
            }
            // El balón volvió a tener dueño: el seguimiento del pase terminó.
            if current_possession.is_some() {
                if let Some(human) = self.humans[slot].as_mut() {
                    human.auto_chase = 0.0;
                }
            }
        }
        self.select_controlled(slot);

        if self.set_piece.is_some() {
            let piece = self.set_piece.as_ref().map(|piece| (piece.team, piece.kind));
            let involved = piece
                .map(|(piece_team, kind)| {
                    piece_team == team
                        || (kind == RestartKind::Penalty && 1 - piece_team == team)
                })
                .unwrap_or(false);
            if involved {
                self.handle_set_piece_input(slot);
            } else {
                self.pending_inputs[slot].clear_actions();
            }
            return;
        }

        // En modo jugador fijo no se cambia de control: la ranura conserva su
        // jugador y no puede pisar al de otro humano.
        if self.pending_inputs[slot].switch && self.fixed_human_player(slot).is_none() {
            let direction = self.pending_inputs[slot].move_dir;
            let directed = direction.length_sq() > 0.01;
            match self.assist.switch_player {
                // Manual: sin dirección no hay cambio; con dirección sólo se
                // busca al compañero de esa dirección (sin vuelta cíclica).
                AssistLevel::Manual => {
                    if directed {
                        self.switch_controlled_towards(slot, direction);
                    }
                }
                // Semi: el comportamiento clásico (dirigido con vuelta cíclica).
                AssistLevel::Semi => {
                    if directed {
                        if !self.switch_controlled_towards(slot, direction) {
                            self.switch_controlled(slot);
                        }
                    } else {
                        self.switch_controlled(slot);
                    }
                }
                // Automático: elige solo el jugador más útil.
                AssistLevel::Automatico => self.switch_controlled(slot),
            }
            // El cambio manual manda sobre el seguimiento automático del pase.
            if let Some(human) = self.humans[slot].as_mut() {
                human.auto_chase = 0.0;
            }
        }
        let Some(controlled) = self.controlled_index_slot(slot) else {
            self.pending_inputs[slot].clear_actions();
            return;
        };
        let input = self.pending_inputs[slot];

        // Supercancelación: corta la animación en curso antes que nada, para
        // que el movimiento de este paso mande.
        if input.super_cancel {
            self.super_cancel(team, controlled);
        }

        if input.stop {
            // Freno en seco: se clava y mira hacia donde pidió.
            self.brake_player(team, controlled, input.move_dir);
        } else if input.moving() {
            let pos = self.teams[team].players[controlled].pos;
            let target =
                self.pitch.clamp_to_pitch(pos + input.move_dir.normalized_or_zero() * 10.0);
            self.teams[team].players[controlled].target = target;
            self.teams[team].players[controlled].sprint = input.sprint;
        } else {
            self.teams[team].players[controlled].sprint = false;
        }

        // Presión del segundo jugador: otro compañero va al portador rival.
        if input.second_press {
            self.request_second_press(slot);
        }

        // Acciones del arquero (saques con mano/pie o salida). La dirección y
        // la potencia que elige el humano mandan en el saque.
        if let Some(action) = input.keeper_action {
            if self.keeper_action(
                team,
                controlled,
                action,
                input.move_dir,
                input.shot_power,
            ) {
                self.pending_inputs[slot].clear_actions();
                return;
            }
        }

        let owner = PlayerRef {
            team,
            player: controlled,
        };
        // Pisar la pelota / control cerrado.
        if input.closed_control {
            self.step_on_ball(owner);
        }
        if self.ball.owner == Some(owner) {
            let pos = self.teams[team].players[controlled].pos;
            if input.fake {
                self.fake_gesture(owner, input.move_dir);
            } else if input.one_two {
                self.one_two_pass(owner, input.move_dir);
            } else if input.shoot {
                let distance = pos.distance(self.attacking_goal(team));
                let aimed = input.move_dir.length_sq() > 0.01;
                if input.manual_aim
                    || (self.assist.shot == AssistLevel::Manual && aimed)
                {
                    // Apuntado a mano (o nivel Manual): manda el stick.
                    self.shoot_manual(
                        owner,
                        distance,
                        input.shot_power,
                        input.move_dir,
                        input.shot_kind,
                    );
                } else {
                    // Semi: apuntado lateral clásico. Automático: al palo libre.
                    let aim = match self.assist.shot {
                        AssistLevel::Automatico => self.open_goal_offset(team),
                        _ => input.move_dir.y.clamp(-1.0, 1.0),
                    };
                    self.shoot_aimed_kind(
                        owner,
                        distance,
                        input.shot_power,
                        aim,
                        input.shot_kind,
                        1.0,
                    );
                }
            } else if input.through {
                let aim = if input.move_dir.length_sq() > 0.01 {
                    Some(input.move_dir)
                } else {
                    None
                };
                self.through_pass_aimed(owner, aim);
                if self.ball.owner != Some(owner) {
                    self.start_auto_chase(slot);
                }
            } else if input.pass {
                self.human_pass(owner, input.move_dir, input.pass_kind, input.manual_aim);
                if self.ball.owner != Some(owner) {
                    self.start_auto_chase(slot);
                }
            }
        } else if input.tackle {
            let direction = if input.move_dir.length_sq() > 0.01 {
                input.move_dir.normalized_or_zero()
            } else {
                self.teams[team].players[controlled].facing
            };
            let opponent = self.ball.owner.filter(|o| o.team != team);
            let controlled_pos = self.teams[team].players[controlled].pos;
            let rival_pos = opponent
                .map(|o| self.teams[o.team].players[o.player].pos)
                .unwrap_or(controlled_pos);
            let distance = controlled_pos.distance(rival_pos);
            // De cerca se entra de pie; lejos (o sin rival con la pelota), la
            // barrida es el último recurso.
            let close = opponent.is_some() && distance < TACKLE_REACH;
            if !close && self.teams[team].players[controlled].slide_timer <= 0.0 {
                self.start_slide(team, controlled, direction, 0.6);
            }
            if let Some(opponent) = opponent {
                let sliding = self.teams[team].players[controlled].slide_timer > 0.0;
                let reach = if sliding { SLIDE_REACH } else { TACKLE_REACH };
                if distance < reach {
                    self.try_tackle_committed(team, controlled, opponent, close);
                }
            }
        }
        if input.skill {
            if self.ball.owner == Some(owner) {
                let direction = if input.skill_dir.length_sq() > 0.01 {
                    input.skill_dir
                } else {
                    input.move_dir
                };
                self.skill_move(owner, direction);
            } else {
                self.teams[team].players[controlled].burst_timer = 0.35;
            }
        }
        self.pending_inputs[slot].clear_actions();
    }

    /// Dirección de ataque actual del equipo (puede cambiar en el entretiempo).
    pub fn attacking_dir(&self, team: usize) -> f32 {
        self.teams[team].attacking_dir
    }

    fn defending_goal_side(&self, team: usize) -> GoalSide {
        geometry::defending_goal(self.teams[team].attacking_dir)
    }

    fn attacking_goal(&self, team: usize) -> Vec2 {
        self.pitch.goal_center(geometry::attacking_goal(self.teams[team].attacking_dir))
    }

    /// Segundos reglamentarios de cada mitad del tiempo regular.
    ///
    /// Sale de las reglas del partido (`match_minutes`, con un mínimo de 10'):
    /// es la duración efectiva que HUD, repetición y resumen consultan en vez
    /// de suponer 45 minutos.
    pub fn half_seconds(&self) -> f32 {
        (self.config.rules.match_minutes.max(10) as f32 / 2.0) * 60.0
    }

    /// Segundos de cada parte del alargue.
    pub fn extra_part_seconds(&self) -> f32 {
        15.0 * 60.0
    }

    /// Reloj efectivo del partido: duración de las mitades y del alargue.
    pub fn half_clock(&self) -> rb_core::time::HalfClock {
        rb_core::time::HalfClock::new(self.half_seconds(), self.extra_part_seconds())
    }

    /// Inicio reglamentario de la mitad `half` en segundos acumulados.
    pub fn half_start(&self, half: u8) -> f32 {
        self.half_clock().start(half)
    }

    /// Fin reglamentario de la mitad `half` en segundos acumulados.
    pub fn half_end(&self, half: u8) -> f32 {
        self.half_clock().end(half)
    }

    /// Duración reglamentaria de la mitad `half` en segundos.
    pub fn half_regulation_seconds(&self, half: u8) -> f32 {
        self.half_clock().regulation(half)
    }

    /// Descuento anunciado de una mitad ya cerrada (evento `AddedTime`).
    pub fn announced_added_seconds(&self, half: u8) -> f32 {
        if half == 0 {
            return 0.0;
        }
        self.events
            .iter()
            .filter_map(|event| match event.kind {
                MatchEventKind::AddedTime { seconds } => Some(seconds as f32),
                _ => None,
            })
            .nth(half as usize - 1)
            .unwrap_or(0.0)
    }

    /// Inicio real (reloj acumulado) de la mitad `half`: lo reglamentario de las
    /// mitades anteriores más el descuento que se jugó en cada una.
    pub fn half_start_elapsed(&self, half: u8) -> f32 {
        let half = half.clamp(1, 4);
        let clock = self.half_clock();
        (1..half)
            .map(|previous| clock.regulation(previous) + self.announced_added_seconds(previous))
            .sum()
    }

    /// Segundos jugados de la mitad en curso (sin las mitades anteriores).
    pub fn seconds_into_half(&self) -> f32 {
        (self.clock.elapsed - self.half_start_elapsed(self.clock.half)).max(0.0)
    }

    /// Registra tiempo perdido en la mitad en curso (goles, tarjetas, cambios,
    /// lesiones, penales).
    fn add_stoppage(&mut self, seconds: f32) {
        let index = (self.clock.half.max(1) - 1).min(3) as usize;
        self.stoppage[index] += seconds.max(0.0);
    }

    /// Tiempo añadido de la mitad en curso según lo que pasó en ella.
    fn added_time(&self) -> f32 {
        let index = (self.clock.half.max(1) - 1).min(3) as usize;
        (30.0 + self.stoppage[index]).clamp(30.0, 300.0)
    }

    /// Tiempo añadido que se va a jugar en la mitad en curso, en segundos.
    pub fn added_time_seconds(&self) -> u16 {
        self.added_time().round() as u16
    }

    fn event(&mut self, kind: MatchEventKind) {
        self.events.push(MatchEvent {
            minute: self.clock.minute(),
            kind,
        });
    }

    fn team_id(&self, team: usize) -> TeamId {
        self.teams[team].team_id
    }

    fn player_id(&self, team: usize, player: usize) -> PlayerId {
        self.teams[team].players[player].player_id
    }

    // ------------------------------------------------------------------
    // Bucle principal
    // ------------------------------------------------------------------

    pub fn step(&mut self, dt: f32) {
        let steps = self.fixed.advance(dt);
        for _ in 0..steps {
            self.fixed_update();
        }
    }

    /// Pasos de simulación que puede necesitar el partido completo.
    ///
    /// Se deriva de su duración real (reglamentaria, más alargue y descuentos
    /// máximos si las reglas los permiten) dividida por el reloj comprimido
    /// ([`MatchEngine::time_scale`]), más el tiempo real que no corre el reloj
    /// de juego (entretiempo, carteles de los reinicios, ventanas de decisión y
    /// tanda), con un margen. Un guard fijo se quedaba corto con partidos largos
    /// o a ritmo 1x y [`MatchEngine::simulate_to_end`] volvía en silencio.
    pub fn simulation_step_budget(&self) -> u32 {
        let extra_time = if self.config.rules.extra_time {
            2.0 * self.extra_part_seconds()
        } else {
            0.0
        };
        // Tope de descuento (300 s) por cada mitad que se pueda jugar.
        let halves = if self.config.rules.extra_time { 4.0 } else { 2.0 };
        let game_seconds = 2.0 * self.half_seconds() + extra_time + 300.0 * halves;
        // Pausas a ritmo real: entretiempo, carteles de los reinicios, tanda y
        // ventanas de decisión del humano.
        let real_seconds = 600.0;
        let steps = (game_seconds / self.time_scale.max(1.0) + real_seconds) / FIXED_DT;
        (steps * 1.5).ceil() as u32
    }

    /// Simula el resto del partido.
    ///
    /// Devuelve `true` si el partido terminó. Si se agota el presupuesto de
    /// pasos ([`MatchEngine::simulation_step_budget`]) devuelve `false` y queda
    /// avisado en [`MatchEngine::simulation_exhausted`]: antes volvía en
    /// silencio y el partido quedaba a medias sin que nadie lo supiera.
    pub fn simulate_to_end(&mut self) -> bool {
        let budget = self.simulation_step_budget();
        self.simulate_steps(budget)
    }

    fn simulate_steps(&mut self, budget: u32) -> bool {
        let mut steps = 0u32;
        while !self.finished && steps < budget {
            self.fixed_update();
            steps += 1;
        }
        self.simulation_exhausted = !self.finished;
        self.finished
    }

    /// `true` si la última [`MatchEngine::simulate_to_end`] se quedó sin
    /// presupuesto antes de terminar el partido.
    pub fn simulation_exhausted(&self) -> bool {
        self.simulation_exhausted
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn result(&self) -> Option<MatchScore> {
        if self.finished {
            Some(self.score)
        } else {
            None
        }
    }

    fn fixed_update(&mut self) {
        if self.finished {
            return;
        }
        let dt = FIXED_DT;
        self.real_time += dt;
        // El cartel de la escena se apaga en tiempo real, aunque el juego ya
        // haya seguido: en un reinicio humano no bloquea la decisión.
        self.restart_notice = (self.restart_notice - dt).max(0.0);

        match self.phase {
            MatchPhase::HalfTime => {
                self.half_time_timer -= dt;
                if self.half_time_timer <= 0.0 {
                    self.begin_restart(RestartKind::Kickoff, 1, self.pitch.center());
                }
                return;
            }
            MatchPhase::ExtraTimeBreak => {
                self.extra_break_timer -= dt;
                if self.extra_break_timer <= 0.0 {
                    let kick = if self.clock.half == 3 { 0 } else { 1 };
                    self.begin_restart(RestartKind::Kickoff, kick, self.pitch.center());
                }
                return;
            }
            MatchPhase::Shootout => {
                self.step_shootout(dt);
                return;
            }
            MatchPhase::SetPiece { .. } => {
                // La ventana de decisión corre en tiempo real: el reloj
                // comprimido (time_scale) no debe comerse los segundos que el
                // humano tiene para elegir dirección y potencia.
                let game_dt = dt;
                self.clock.elapsed += game_dt;
                self.set_piece_timer -= dt;
                self.update_ai(dt);
                self.apply_penalty_setup();
                self.move_players(dt, game_dt);
                if self.set_piece_timer <= 0.0 {
                    self.auto_take_set_piece();
                }
                self.check_clock();
                return;
            }
            MatchPhase::Finished => return,
            _ => {}
        }

        let game_dt = dt * self.time_scale;

        match self.phase {
            MatchPhase::Kickoff { .. }
            | MatchPhase::Restart { .. }
            | MatchPhase::Penalty { .. } => {
                // Un reinicio que ejecuta el humano no espera nada: ni la pausa
                // de escena ni el tiempo muerto del saque. La ventana de
                // decisión (y su temporizador) se abre ya; el cartel queda como
                // aviso no bloqueante y se cierra al primer input.
                if self.restart_goes_to_human_set_piece() {
                    self.execute_restart();
                    self.check_clock();
                    return;
                }
                // Pausa de escena: el cartel de la jugada (mano, tarjeta,
                // offside, lateral) se ve antes de reanudar. Es presentación
                // pura: no corre el reloj de juego ni avanza la simulación, así
                // que el partido se juega igual que sin la pausa.
                if self.restart_hold > 0.0 {
                    self.restart_hold -= dt;
                    self.stats.dead_ball_time += dt;
                    return;
                }
                self.clock.elapsed += game_dt;
                self.restart_timer -= game_dt;
                // El árbitro también se reubica para el reinicio.
                self.update_referee(dt);
                self.move_players(dt, game_dt);
                if self.restart_timer <= 0.0 {
                    self.execute_restart();
                }
                self.check_clock();
                return;
            }
            MatchPhase::Playing => {
                self.clock.elapsed += game_dt;
                // La pausa de un cartel en una ventaja se enfría si el juego
                // sigue: no puede estirar un reinicio futuro sin relación.
                self.scene_hold = (self.scene_hold - dt).max(0.0);
            }
            _ => return,
        }

        self.update_coaches();
        self.update_ai(dt);
        self.update_referee(dt);
        self.update_momentum(dt);
        self.update_emotion(game_dt);
        self.move_players(dt, game_dt);
        if self.ball.owner.is_none() {
            let physics = self.effective_physics();
            // Física sub-pasada a 240 Hz (4 sub-pasos por tick de 60 Hz): el
            // tick externo no cambia, pero un remate fuerte ya no atraviesa
            // postes ni travesaño y la comba se integra mejor.
            self.ball.step_substepped(dt, &physics);
        }
        // Árbitro tocado por el balón (Ley 9): el juego sigue salvo que el
        // toque termine en gol, corte un ataque prometedor o cambie la
        // posesión; en esos casos se reanuda con balón a tierra para el último
        // equipo que tocó, en el punto de contacto.
        if self.ball.owner.is_none()
            && self.ball.speed() > 12.0
            && self.ball.pos.distance(self.referee) < wave6::REFEREE_CONTACT_RADIUS
        {
            if self.handle_referee_ball_touch() {
                self.drop_ball(self.ball.pos);
                self.check_clock();
                return;
            }
        }
        // Interferencia de un adelantado sin tocar el balón (Ley 11): tapar al
        // arquero o ir al balón se cobra antes del toque.
        if self.check_offside_interference() {
            self.check_clock();
            return;
        }
        self.update_possession();
        // Un pase se completa si el balón llega a un compañero: se resuelve
        // apenas cambia el dueño o el último toque.
        self.advance_pass_attempt(dt);
        // La jugada puede habérsele venido encima al árbitro (balón rápido o
        // portador que lo encara): se corre antes de la próxima decisión.
        self.keep_referee_clear();
        self.track_central_advance();
        self.track_tactical_events(dt);
        // Ley 14: en cuanto alguien controla la pelota, el penal en curso
        // terminó sin gol (un rebote ya no se resuelve como penal).
        if self.ball.owner.is_some() && self.pending_penalty.is_some() {
            self.resolve_penalty_kick(false);
            self.check_clock();
            return;
        }
        self.update_advantage(dt);
        // Primero las reglas del balón: si ya cruzó la línea es gol o salida y el
        // arquero no puede embolsarlo después. Su atajada se evalúa antes de la
        // línea, en check_goalkeeper_save.
        if self.check_ball_rules() {
            self.check_clock();
            return;
        }
        self.check_goalkeeper_save(dt);
        self.update_possession_stats(game_dt);
        self.update_substitutions(game_dt);
        self.check_clock();
    }

    // ---------------------------------------------------------------------
    // Reinicios y fases
    // ---------------------------------------------------------------------

    /// Espera (segundos de juego) antes de ejecutar un reinicio. En el fútbol
    /// reducido los saques y córners se juegan rápido.
    fn restart_wait(&self, kind: RestartKind) -> f32 {
        let base = match kind {
            RestartKind::Kickoff => 1.0,
            RestartKind::ThrowIn => 0.6,
            RestartKind::GoalKick => 1.0,
            // El córner espera a que los jugadores entren al área: la jugada
            // se arma antes del centro.
            RestartKind::Corner => CORNER_RESTART_SECONDS,
            RestartKind::FreeKick => 0.8,
            RestartKind::Penalty => 1.4,
        };
        if self.format.quick_restarts() {
            (base * 0.35).max(0.15)
        } else {
            base
        }
    }

    /// Pausa de presentación de un reinicio. El reducido la acorta para que el
    /// juego no se corte tanto.
    fn restart_hold_for(&self, kind: RestartKind) -> f32 {
        let base = match kind {
            RestartKind::Kickoff => RESTART_HOLD_KICKOFF,
            RestartKind::ThrowIn => RESTART_HOLD_THROW_IN,
            RestartKind::GoalKick => RESTART_HOLD_GOAL_KICK,
            RestartKind::Corner => RESTART_HOLD_CORNER,
            RestartKind::FreeKick => RESTART_HOLD_FREE_KICK,
            RestartKind::Penalty => RESTART_HOLD_PENALTY,
        };
        if self.format.quick_restarts() {
            base * 0.4
        } else {
            base
        }
    }

    fn begin_restart(&mut self, kind: RestartKind, team: usize, spot: Vec2) {
        // Un reinicio nuevo cierra la jugada preparada anterior: la fase
        // extendida termina acá (salida por lateral/fondo, falta, nuevo saque).
        let played = self
            .active_play
            .as_ref()
            .map(|active| active.executed)
            .unwrap_or(false);
        if played {
            self.end_active_play(PlayEndReason::Restart);
        } else {
            self.active_play = None;
        }
        // Una tarjeta diferida se muestra al detenerse el juego.
        self.flush_pending_card();
        // Un pase en curso no llega a destino si el juego se detiene.
        self.fail_pending_pass();
        self.set_piece = None;
        // Un reinicio cierra cualquier penal en curso que no se haya resuelto.
        self.pending_penalty = None;
        self.penalty_keeper_dive = Vec2::ZERO;
        self.last_passer = None;
        self.ball.pos = self.pitch.clamp_to_pitch(spot);
        self.ball.velocity = Vec2::ZERO;
        self.ball.height = 0.0;
        self.ball.vertical_velocity = 0.0;
        self.ball.owner = None;
        self.offside_pending = None;
        self.pass_flight = None;
        // Un reinicio cierra la secuencia: la mano anterior ya no anula nada.
        self.hand_touch = None;
        // El árbitro se corre del punto de reanudación: no debe quedar encima
        // del ejecutor ni del área de saque.
        if self.referee.distance(self.ball.pos) < 4.0 {
            let away = (self.referee - self.ball.pos)
                .normalized_or((self.pitch.center() - self.ball.pos).normalized_or(Vec2::X));
            self.referee = self.pitch.clamp_to_pitch(self.ball.pos + away * 4.5);
            self.referee_facing = -away;
        }
        // Las posesiones que nacen de un reinicio no son recuperaciones.
        self.last_owner_team = None;
        self.advantage = None;
        self.free_kick_indirect = false;
        self.indirect_untouched = false;
        self.restart_taker = None;
        self.restart_origin = None;
        self.restart_retakes = 0;
        self.restart_kind = kind;
        self.restart_team = team.min(1);
        self.restart_spot = spot;
        // El balón de un lateral se sostiene con las manos, no en el piso.
        if kind == RestartKind::ThrowIn {
            self.ball.height = THROW_IN_HOLD_HEIGHT;
        }
        self.throw_hold = None;
        self.throw_in_taker = None;
        self.keeper_backpass = [false; 2];
        self.keeper_holding_hands = [false; 2];
        self.restart_timer = self.restart_wait(kind);
        // Pausa de escena: lo que pida el cartel (una tarjeta) manda, y cada
        // reinicio tiene su mínimo para que se vea la jugada.
        let hold = self.restart_hold_for(kind).max(self.scene_hold);
        self.scene_hold = 0.0;
        // El cartel sigue en pantalla como aviso aunque el juego no se detenga.
        self.restart_notice = hold;
        // Un reinicio que ejecuta el humano no espera: la ventana de decisión
        // se abre en el primer paso, con el cartel encima pero sin bloquear. La
        // IA conserva la pausa: hace legible su jugada.
        self.restart_hold = if self.restart_goes_to_human_set_piece() {
            0.0
        } else {
            hold
        };
        // La reanudación se acomoda con la formación base (inicio): el contexto
        // sin balón queda congelado hasta que el juego vuelve a correr.
        self.sync_formation_contexts(true);
        self.phase = match kind {
            RestartKind::Kickoff => MatchPhase::Kickoff { team },
            RestartKind::Penalty => MatchPhase::Penalty { team },
            other => MatchPhase::Restart { kind: other, team },
        };
        if kind == RestartKind::Kickoff {
            self.setup_kickoff(team);
            self.event(MatchEventKind::Kickoff {
                team: self.team_id(team),
            });
        }
        if kind == RestartKind::Penalty {
            self.setup_penalty(team);
        }
        // Jugada preparada: se resuelve por (tipo, zona, botón) y se arma el
        // reparto del área antes de acomodar a los jugadores.
        if let Some(play_kind) = PlayKind::from_restart(kind) {
            self.arm_active_play(team, play_kind, spot);
        }
        self.enforce_restart_distance(kind, team);
        // El saque de arco tiene su propia formación de salida y de presión.
        // Como el córner, el acomodo se arma en partidos jugables: en una
        // simulación IA vs IA las métricas agregadas no deben correrse.
        let playable = self.human_count() > 0;
        if playable && kind == RestartKind::GoalKick {
            self.setup_goal_kick(team);
        }
        // El córner se juega con el área poblada: se acomodan los dos equipos.
        if kind == RestartKind::Corner {
            self.setup_corner(team);
            // El arquero que lo defiende mantiene el resguardo del arco durante
            // la jugada y su segundo balón (ver `corner_defence_active`).
            self.corner_guard[1 - team] = CORNER_GUARD_SECONDS;
        }
        // La barrera se arma en cualquier tiro libre cercano al arco, no sólo
        // cuando lo ejecuta el humano.
        if kind == RestartKind::FreeKick {
            // En el fútbol reducido no hay barrera: se patea directo.
            if self.format.wall_enabled() {
                self.setup_wall(team);
            }
            self.setup_free_kick_attack(team);
            if playable {
                self.setup_free_kick_defence(team);
            }
        }
    }

    /// Tiro libre con su carácter: directo (faltas, mano) o indirecto
    /// (offside, juego peligroso, disidencia). El indirecto no puede terminar
    /// en gol sin que otro jugador toque el balón.
    fn begin_free_kick(&mut self, team: usize, spot: Vec2, indirect: bool) {
        // En el reducido todo tiro libre es directo.
        let indirect = indirect && !self.format.direct_free_kicks();
        self.begin_restart(RestartKind::FreeKick, team, spot);
        self.free_kick_indirect = indirect;
    }

    /// Si el tiro libre pendiente es indirecto (lo pinta la HUD).
    pub fn free_kick_is_indirect(&self) -> bool {
        self.free_kick_indirect
    }

    /// Escena de detención en curso: tipo de reinicio y segundos reales que le
    /// quedan al cartel (mano, tarjeta, offside). Es sólo presentación: en un
    /// reinicio del humano el cartel puede seguir visible con la ventana de
    /// decisión ya abierta, así que no anuncia una espera.
    pub fn restart_scene(&self) -> Option<(RestartKind, f32)> {
        if self.restart_notice > 0.0 {
            Some((self.restart_kind, self.restart_notice))
        } else {
            None
        }
    }

    fn setup_kickoff(&mut self, kicking: usize) {
        // Un córner anterior no deja resguardo pendiente en el nuevo período.
        self.corner_guard = [0.0; 2];
        self.ball.pos = self.pitch.center();
        for t in 0..2 {
            let dir = self.teams[t].attacking_dir;
            let goal = self.pitch.goal_center(self.defending_goal_side(t));
            let count = self.teams[t].players.len();
            for i in 0..count {
                let p = &self.teams[t].players[i];
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                let base = self.teams[t].formation_base(p);
                let mut pos = base;
                if dir > 0.0 {
                    pos.x = pos.x.min(self.pitch.center().x - 1.0);
                } else {
                    pos.x = pos.x.max(self.pitch.center().x + 1.0);
                }
                // El arquero no se aleja de su arco.
                if p.is_goalkeeper() {
                    pos = Vec2::new(
                        goal.x + dir * 2.0,
                        goal.y + (p.pos.y - goal.y).clamp(-4.0, 4.0),
                    );
                }
                self.teams[t].players[i].pos = pos;
                self.teams[t].players[i].target = pos;
                self.teams[t].players[i].vel = Vec2::ZERO;
            }
        }
        // Un delantero del equipo que saca, cerca de la pelota.
        let taker = self.pick_player(kicking, |p| !p.is_goalkeeper());
        if let Some(i) = taker {
            self.teams[kicking].players[i].pos =
                self.pitch.center() - Vec2::new(self.teams[kicking].attacking_dir * 0.6, 0.0);
            self.teams[kicking].players[i].target = self.teams[kicking].players[i].pos;
        }
        // Ley 8: salvo el que saca, nadie puede estar dentro del círculo
        // central (9.15 m del balón) ni cruzado de mitad al saque inicial.
        for t in 0..2 {
            let dir = self.teams[t].attacking_dir;
            let count = self.teams[t].players.len();
            for i in 0..count {
                if t == kicking && taker == Some(i) {
                    continue;
                }
                let p = &mut self.teams[t].players[i];
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                let delta = p.pos - self.pitch.center();
                if delta.length() < self.pitch.center_circle_radius {
                    let away = delta.normalized_or(Vec2::new(-dir, 0.0));
                    p.pos = self.pitch.center() + away * (self.pitch.center_circle_radius + 0.2);
                }
                // Cada equipo en su propia mitad.
                if dir > 0.0 {
                    p.pos.x = p.pos.x.min(self.pitch.center().x - 0.5);
                } else {
                    p.pos.x = p.pos.x.max(self.pitch.center().x + 0.5);
                }
                p.pos = self.pitch.clamp_to_pitch(p.pos);
                p.target = p.pos;
            }
        }
    }

    /// Coloca a un jugador en un punto de reanudación. Con `snap` se teletransporta
    /// (partido jugable, la jugada se arma de una); sin `snap` sólo se fija el
    /// objetivo y el jugador llega caminando, para no distorsionar las métricas
    /// agregadas de una simulación IA vs IA.
    fn place_at_restart(&mut self, team: usize, index: usize, spot: Vec2, snap: bool) {
        let spot = self.pitch.clamp_to_pitch(spot);
        let p = &mut self.teams[team.min(1)].players[index];
        if snap {
            p.pos = spot;
            p.vel = Vec2::ZERO;
        }
        p.target = spot;
    }

    /// Saque de arco: el arquero saca y los dos equipos se acomodan. El que
    /// saca se abre para la salida (defensores a los costados del área, medios
    /// escalonados, delanteros altos); el rival presiona afuera del área con la
    /// línea de medios detrás y la defensa cerca del medio campo. Inspirado en
    /// `setplayGuideGoalKick.o` de PES (ver docs/PES_POSICIONAMIENTO.md).
    fn setup_goal_kick(&mut self, team: usize) {
        let team = team.min(1);
        let playable = self.human_count() > 0;
        let dir = self.teams[team].attacking_dir;
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        let line_x = own_goal.x;
        let center_y = self.pitch.center().y;
        // El arquero ejecutor se para junto al balón.
        if let Some(gk) = self.teams[team].goalkeeper_index() {
            let spot = Vec2::new(self.ball.pos.x - dir * 0.8, self.ball.pos.y);
            self.place_at_restart(team, gk, spot, true);
        }
        for t in 0..2 {
            let taking = t == team;
            for i in 0..self.teams[t].players.len() {
                let p = &self.teams[t].players[i];
                if !p.on_pitch || p.sent_off || p.is_goalkeeper() {
                    continue;
                }
                let line = p.position.line();
                // Sólo se acomodan las líneas que participan de la jugada: la
                // salida del que saca y la presión del rival. El resto mantiene
                // su puesto de formación para no romper el partido.
                let affected = if taking {
                    matches!(line, PositionLine::Defense | PositionLine::Midfield)
                } else {
                    true
                };
                if !affected {
                    continue;
                }
                // Desplazamiento lateral real de su puesto en la formación.
                let slot_y = self.teams[t]
                    .formation
                    .slots
                    .get(p.formation_slot)
                    .map(|slot| slot.y)
                    .unwrap_or(0.5);
                let offset = (slot_y - 0.5) * self.pitch.width;
                // Avance desde el arco que se saca, en metros.
                let advance = if taking {
                    match line {
                        PositionLine::Defense => {
                            16.0 + 6.0 * (offset.abs() / (self.pitch.width / 2.0).max(1.0))
                        }
                        PositionLine::Midfield => 34.0,
                        PositionLine::Attack => 48.0,
                        PositionLine::Goalkeeper => 8.0,
                    }
                } else {
                    match line {
                        PositionLine::Defense => 46.0,
                        PositionLine::Midfield => 30.0,
                        // Afuera del área grande: presión sobre la salida.
                        PositionLine::Attack => geometry::PENALTY_AREA_DEPTH + 2.2,
                        PositionLine::Goalkeeper => 8.0,
                    }
                };
                // Las distancias de la salida se piensan en metros de cancha
                // reglamentaria: en el reducido se escalan con el campo.
                let advance = advance * self.pitch.scale();
                let lateral = if taking {
                    match line {
                        PositionLine::Defense => offset * 1.15,
                        PositionLine::Midfield => offset * 1.05,
                        PositionLine::Attack => offset * 0.9,
                        PositionLine::Goalkeeper => offset,
                    }
                } else {
                    match line {
                        PositionLine::Defense => offset * 0.9,
                        PositionLine::Midfield => offset * 0.75,
                        // Los que presionan se cierran al centro del arco.
                        PositionLine::Attack => offset * 0.35,
                        PositionLine::Goalkeeper => offset,
                    }
                };
                let spot = Vec2::new(line_x + dir * advance, center_y + lateral);
                self.place_at_restart(t, i, spot, playable);
            }
        }
    }

    /// Córner: acomoda a los dos equipos como en un centro real. Los atacantes
    /// van al área (primer palo, segundo, punto penal, frontal, rebote), uno
    /// ofrece el pase corto y otro ejecuta; los defensores los marcan del lado
    /// del arco, cubren el primer palo y la frontal, y el arquero se queda en la
    /// línea. Se aplica al iniciar el reinicio y se sostiene mientras dura.
    fn setup_corner(&mut self, attacking: usize) {
        let playable = self.human_count() > 0;
        for (team, index, spot) in self.corner_plan(attacking, 0.0) {
            // En un partido jugable los atacantes se paran de una en el área
            // para que el centro tenga destinatario. En la simulación rápida
            // IA vs IA se mueven por objetivos: ubicarlos a mano distorsiona
            // las métricas agregadas del partido.
            let p = &mut self.teams[team].players[index];
            if playable && team == attacking {
                p.pos = spot;
                p.vel = Vec2::ZERO;
            }
            p.target = spot;
            p.sprint = true;
        }
    }

    /// Reparto de un balón parado ofensivo: jugador, rol y punto.
    pub fn corner_assignments(&self, attacking: usize) -> Vec<SetPieceAssignment> {
        self.corner_assignments_at(attacking, 0.0, self.ball.pos)
    }

    fn corner_assignments_at(
        &self,
        attacking: usize,
        progress: f32,
        corner: Vec2,
    ) -> Vec<SetPieceAssignment> {
        let dir = self.teams[attacking].attacking_dir;
        let side = geometry::attacking_goal(dir);
        let line_x = self.pitch.goal_x(side);
        let goal_y = self.pitch.center().y;
        let corner = self.pitch.clamp_to_pitch(corner);
        let near_side = if corner.y < goal_y { -1.0 } else { 1.0 };
        let inward = -dir;
        let progress = progress.clamp(0.0, 1.0);
        let run = Vec2::new(dir * progress * 1.4, -near_side * progress * 0.9);
        let to_field = (self.pitch.center() - corner).normalized_or(Vec2::X);
        let geometry = CornerGeometry {
            line_x,
            goal_y,
            near_side,
            inward,
            corner,
            to_field,
            run,
            scale: self.pitch.scale(),
        };
        self.set_piece_roles(attacking, RestartKind::Corner)
            .into_iter()
            .filter_map(|(player, role)| {
                let spot = geometry.spot(role)?;
                Some(SetPieceAssignment {
                    team: attacking,
                    player,
                    player_id: self.teams[attacking].players[player].player_id,
                    role,
                    spot: self.pitch.clamp_to_pitch(spot),
                })
            })
            .collect()
    }

    /// Elige qué jugador cumple cada rol de balón parado ofensivo: primero las
    /// asignaciones manuales del equipo y después, por orden de cabeceo, los
    /// mejores para cada puesto. El ejecutor, el pase corto y el que se queda
    /// se eligen por técnica y por precaución.
    fn set_piece_roles(
        &self,
        attacking: usize,
        kind: RestartKind,
    ) -> Vec<(usize, SetPieceRole)> {
        let instructions = self.instructions(attacking);
        let orders = &self.orders[attacking];
        // Candidatos: jugadores de campo en cancha, del mejor al peor cabeceador.
        let mut candidates: Vec<usize> = self.teams[attacking]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|(i, _)| i)
            .collect();
        candidates.sort_by(|a, b| {
            let pa = &self.teams[attacking].players[*a];
            let pb = &self.teams[attacking].players[*b];
            pb.header_rating()
                .partial_cmp(&pa.header_rating())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(pa.formation_slot.cmp(&pb.formation_slot))
                .then(a.cmp(b))
        });
        let manual = |index: usize| match kind {
            RestartKind::Corner => orders.corner_role(self.teams[attacking].players[index].player_id),
            RestartKind::FreeKick => {
                orders.free_kick_role(self.teams[attacking].players[index].player_id)
            }
            _ => None,
        };
        let mut used = vec![false; self.teams[attacking].players.len()];
        let mut assigned: Vec<(usize, SetPieceRole)> = Vec::new();
        // Primero se reservan las asignaciones manuales que no son de área: el
        // ejecutor, el pase corto y el que se queda elegidos a mano no deben
        // ser absorbidos por el reparto automático del área.
        for role in [
            SetPieceRole::Taker,
            SetPieceRole::ShortPass,
            SetPieceRole::StayBack,
        ] {
            if let Some(index) = candidates
                .iter()
                .copied()
                .find(|index| !used[*index] && manual(*index) == Some(role))
            {
                used[index] = true;
                assigned.push((index, role));
            }
        }
        let find_manual = |used: &[bool], role: SetPieceRole| -> Option<usize> {
            candidates
                .iter()
                .copied()
                .find(|index| !used[*index] && manual(*index) == Some(role))
        };

        // Roles de área: los que pide el nivel de apoyo, más los manuales.
        let mut wanted: Vec<SetPieceRole> = SetPieceRole::BOX_ROLES
            .iter()
            .copied()
            .take(corner_box_runners(instructions.support_level()))
            .collect();
        for index in &candidates {
            if let Some(role) = manual(*index) {
                if role.is_box() && !wanted.contains(&role) {
                    wanted.push(role);
                }
            }
        }
        for role in wanted {
            let chosen = find_manual(&used, role).or_else(|| {
                candidates
                    .iter()
                    .copied()
                    .find(|index| !used[*index])
            });
            if let Some(index) = chosen {
                used[index] = true;
                assigned.push((index, role));
            }
        }

        // Ejecutor: el mejor centro del equipo.
        let taker = if assigned.iter().any(|(_, role)| *role == SetPieceRole::Taker) {
            None
        } else {
            find_manual(&used, SetPieceRole::Taker).or_else(|| {
            candidates
                .iter()
                .copied()
                .filter(|index| !used[*index])
                .max_by(|a, b| {
                    let pa = &self.teams[attacking].players[*a];
                    let pb = &self.teams[attacking].players[*b];
                    let score = |p: &MatchPlayer| {
                        p.attributes.passing as f32 * 0.6
                            + p.attributes.vision as f32 * 0.25
                            + p.attributes.ball_control as f32 * 0.15
                    };
                    score(pa)
                        .partial_cmp(&score(pb))
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(b.cmp(a))
                })
            })
        };
        if let Some(index) = taker {
            used[index] = true;
            assigned.push((index, SetPieceRole::Taker));
        }

        // Pase corto: un pie técnico, no un cabeceador.
        let short = if assigned
            .iter()
            .any(|(_, role)| *role == SetPieceRole::ShortPass)
        {
            None
        } else {
            find_manual(&used, SetPieceRole::ShortPass).or_else(|| {
            candidates
                .iter()
                .copied()
                .filter(|index| !used[*index])
                .max_by(|a, b| {
                    let pa = &self.teams[attacking].players[*a];
                    let pb = &self.teams[attacking].players[*b];
                    let score = |p: &MatchPlayer| {
                        p.attributes.passing as f32 * 0.5
                            + p.attributes.ball_control as f32 * 0.3
                            + p.attributes.dribbling as f32 * 0.2
                    };
                    score(pa)
                        .partial_cmp(&score(pb))
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(b.cmp(a))
                })
            })
        };
        if let Some(index) = short {
            used[index] = true;
            assigned.push((index, SetPieceRole::ShortPass));
        }

        // El que se queda: un defensor, preferentemente el que peor cabecea.
        let stay = if assigned
            .iter()
            .any(|(_, role)| *role == SetPieceRole::StayBack)
        {
            None
        } else {
            find_manual(&used, SetPieceRole::StayBack).or_else(|| {
            candidates
                .iter()
                .copied()
                .filter(|index| !used[*index])
                .min_by(|a, b| {
                    let pa = &self.teams[attacking].players[*a];
                    let pb = &self.teams[attacking].players[*b];
                    let rank = |p: &MatchPlayer| {
                        (
                            u8::from(!p.position.is_defender()),
                            p.header_rating(),
                            p.formation_slot,
                            p.player_id.raw(),
                        )
                    };
                    rank(pa)
                        .0
                        .cmp(&rank(pb).0)
                        .then(
                            rank(pa)
                                .1
                                .partial_cmp(&rank(pb).1)
                                .unwrap_or(std::cmp::Ordering::Equal),
                        )
                        .then(rank(pa).2.cmp(&rank(pb).2))
                        .then(rank(pa).3.cmp(&rank(pb).3))
                })
            })
        };
        if let Some(index) = stay {
            assigned.push((index, SetPieceRole::StayBack));
        }

        // Si hay una pelota parada en curso manda el ejecutor elegido a mano:
        // se intercambia con el rol que tenía para no desarmar la jugada (el
        // que deja de sacar ocupa el puesto del nuevo, igual que en el motor).
        if let Some(piece) = self.set_piece.as_ref() {
            if piece.team == attacking && piece.kind == kind {
                if let Some(taker_pos) = assigned
                    .iter()
                    .position(|(_, role)| *role == SetPieceRole::Taker)
                {
                    let planned = assigned[taker_pos].0;
                    if planned != piece.taker {
                        if let Some(other) = assigned
                            .iter()
                            .position(|(index, _)| *index == piece.taker)
                        {
                            assigned[other].0 = planned;
                        }
                        assigned[taker_pos].0 = piece.taker;
                    }
                }
            }
        }

        assigned
    }

    /// Reparto de posiciones de un córner para ambos equipos, con el avance de
    /// la jugada (`progress` 0..1): los atacantes se abren hacia el arco y los
    /// marcadores los acompañan. Devuelve `(equipo, jugador, punto)`.
    fn corner_plan(&self, attacking: usize, progress: f32) -> Vec<(usize, usize, Vec2)> {
        // Una jugada preparada manda sobre el reparto automático mientras el
        // córner se está ejecutando.
        if let Some(active) = self.active_play.as_ref() {
            if active.team == attacking && active.kind == PlayKind::Corner && !active.executed {
                if let Some(spots) = self.play_box_spots(attacking, progress) {
                    let mut plan = self.box_plan_from_spots(attacking, &spots);
                    // El ejecutor acompaña desde el córner.
                    let dir = self.teams[attacking].attacking_dir;
                    let taker = self
                        .set_piece
                        .as_ref()
                        .filter(|piece| piece.team == attacking)
                        .map(|piece| piece.taker)
                        .or_else(|| self.assigned_taker(attacking, RestartKind::Corner))
                        .or_else(|| self.nearest_outfield(attacking, self.ball.pos));
                    if let Some(taker) = taker {
                        let spot = self.ball.pos + Vec2::new(-dir * 0.7, 0.0);
                        plan.push((attacking, taker, self.pitch.clamp_to_pitch(spot)));
                    }
                    return plan;
                }
            }
        }
        let defending = 1 - attacking;
        let dir = self.teams[attacking].attacking_dir;
        let side = geometry::attacking_goal(dir);
        let line_x = self.pitch.goal_x(side);
        let goal_y = self.pitch.center().y;
        let corner = self.pitch.clamp_to_pitch(self.ball.pos);
        let near_side = if corner.y < goal_y { -1.0 } else { 1.0 };
        let inward = -dir;
        let to_field = (self.pitch.center() - corner).normalized_or(Vec2::X);
        let assignments = self.corner_assignments_at(attacking, progress, corner);
        let mut plan: Vec<(usize, usize, Vec2)> = assignments
            .iter()
            .map(|assignment| (attacking, assignment.player, assignment.spot))
            .collect();

        let mut defenders: Vec<usize> = self.teams[defending]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|(i, _)| i)
            .collect();
        defenders.sort_by_key(|i| {
            let p = &self.teams[defending].players[*i];
            let priority = match p.role {
                crate::ai::AiRole::Defender => 0,
                crate::ai::AiRole::Midfielder => 1,
                crate::ai::AiRole::Attacker => 2,
                crate::ai::AiRole::Goalkeeper => 3,
            };
            (priority, p.formation_slot, *i)
        });
        // Un marcador por atacante del área, del lado del arco (gol-side).
        let box_spots: Vec<Vec2> = assignments
            .iter()
            .filter(|assignment| assignment.role.is_box())
            .map(|assignment| assignment.spot)
            .collect();
        for (rank, attacker_spot) in box_spots.iter().enumerate() {
            if let Some(d) = defenders.get(rank) {
                let mark = *attacker_spot
                    + Vec2::new(dir * 0.95, if rank % 2 == 0 { 0.45 } else { -0.45 });
                plan.push((defending, *d, self.pitch.clamp_to_pitch(mark)));
            }
        }
        // Primer palo, frontal y pase corto.
        let extra = [
            Vec2::new(line_x + inward * 1.4, goal_y + near_side * 3.2),
            Vec2::new(line_x + inward * 16.2, goal_y),
            corner + to_field * 12.5,
        ];
        for (rank, spot) in extra.iter().enumerate() {
            if let Some(d) = defenders.get(5 + rank) {
                plan.push((defending, *d, self.pitch.clamp_to_pitch(*spot)));
            }
        }
        // El arquero defiende la línea, levemente volcado al lado del córner.
        if let Some(gk) = self.teams[defending].goalkeeper_index() {
            plan.push((
                defending,
                gk,
                Vec2::new(line_x + inward * 0.6, goal_y + near_side * 0.6),
            ));
        }
        plan
    }

    /// Si hay un córner en curso, `(equipo que lo ejecuta, avance 0..1)` para
    /// animar la jugada previa al centro.
    fn corner_progress(&self) -> Option<(usize, f32)> {
        match self.phase {
            MatchPhase::Restart {
                kind: RestartKind::Corner,
                team,
            } => Some((
                team,
                1.0 - (self.restart_timer / self.restart_wait(RestartKind::Corner)).clamp(0.0, 1.0),
            )),
            MatchPhase::SetPiece {
                kind: RestartKind::Corner,
                team,
            } => Some((
                team,
                1.0 - (self.set_piece_timer / self.set_piece_seconds.max(0.1)).clamp(0.0, 1.0),
            )),
            _ => None,
        }
    }

    /// Corre a un jugador hasta que esté a `min` metros de `spot` sin salirse
    /// de la cancha: si el borde lo devuelve, lo empuja hacia adentro.
    fn push_to_distance(
        pitch: PitchGeometry,
        pos: Vec2,
        spot: Vec2,
        min: f32,
        fallback: Vec2,
    ) -> Vec2 {
        let delta = pos - spot;
        if delta.length() >= min {
            return pos;
        }
        let away = delta.normalized_or(fallback);
        let pushed = pitch.clamp_to_pitch(spot + away * min);
        if pushed.distance(spot) >= min - 0.01 {
            return pushed;
        }
        let inward = (pitch.center() - spot).normalized_or(Vec2::X);
        pitch.clamp_to_pitch(spot + inward * min)
    }

    /// Distancias mínimas que deben respetar los rivales en cada reinicio
    /// (Leyes 13 a 17). No mueve al ejecutor ni a sus compañeros.
    fn enforce_restart_distance(&mut self, kind: RestartKind, team: usize) {
        let spot = self.ball.pos;
        let rival = 1 - team;
        let fallback = Vec2::new(-self.teams[rival].attacking_dir, 0.0);
        let min_distance = match kind {
            RestartKind::FreeKick | RestartKind::Corner => Some(self.pitch.center_circle_radius + 0.3),
            RestartKind::ThrowIn => Some(2.2),
            _ => None,
        };
        if let Some(min) = min_distance {
            for i in 0..self.teams[rival].players.len() {
                let p = &mut self.teams[rival].players[i];
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                p.pos = MatchEngine::push_to_distance(self.pitch, p.pos, spot, min, fallback);
                p.target = p.pos;
            }
        }
        if kind == RestartKind::GoalKick {
            let side = self.defending_goal_side(team);
            for i in 0..self.teams[rival].players.len() {
                let p = &mut self.teams[rival].players[i];
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                if self.pitch.in_penalty_area(p.pos, side) {
                    p.pos.x = match side {
                        GoalSide::Left => self.pitch.penalty_area_depth + 0.5,
                        GoalSide::Right => {
                            self.pitch.length - self.pitch.penalty_area_depth - 0.5
                        }
                    };
                    p.pos = self.pitch.clamp_to_pitch(p.pos);
                    p.target = p.pos;
                }
            }
        }
    }

    fn setup_penalty(&mut self, team: usize) {
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        let spot = self.pitch.penalty_spot(side);
        self.ball.pos = spot;
        let shooter = self
            .pick_player(team, |p| !p.is_goalkeeper())
            .unwrap_or(0);
        let keeper = self
            .teams
            .get(1 - team)
            .and_then(|t| t.goalkeeper_index())
            .unwrap_or(0);
        for t in 0..2 {
            let count = self.teams[t].players.len();
            for i in 0..count {
                if !self.teams[t].players[i].on_pitch || self.teams[t].players[i].sent_off {
                    continue;
                }
                if t == team && i == shooter {
                    self.teams[t].players[i].pos = spot - Vec2::new(
                        self.teams[t].attacking_dir * 0.8,
                        0.0,
                    );
                } else if t == 1 - team && i == keeper {
                    self.teams[t].players[i].pos =
                        Vec2::new(self.pitch.goal_x(side), self.pitch.center().y);
                } else {
                    // Fuera del área y además fuera del semicírculo de 9.15 m
                    // del punto penal (el arco del área chica no alcanza).
                    let mut pos = self.teams[t].players[i].pos;
                    pos.y = pos.y.clamp(8.0, self.pitch.width - 8.0);
                    let limit = self.pitch.penalty_spot_distance
                        + self.pitch.center_circle_radius
                        + 0.5;
                    match side {
                        GoalSide::Left => pos.x = pos.x.max(limit),
                        GoalSide::Right => pos.x = pos.x.min(self.pitch.length - limit),
                    }
                    self.teams[t].players[i].pos = pos;
                }
                self.teams[t].players[i].target = self.teams[t].players[i].pos;
                self.teams[t].players[i].vel = Vec2::ZERO;
            }
        }
    }

    /// ¿Este reinicio lo ejecuta el humano como pelota parada? (La IA, y el
    /// saque inicial, que no tiene ventana de decisión, esperan la escena.)
    fn restart_goes_to_human_set_piece(&self) -> bool {
        let human_team = |team: usize| {
            self.humans
                .iter()
                .flatten()
                .any(|human| human.team == team)
        };
        let taking = human_team(self.restart_team);
        match self.restart_kind {
            // Un penal con un humano en cancha siempre se ejecuta a la vista:
            // el pateador apunta y el arquero elige su estirada.
            RestartKind::Penalty => taking || human_team(1 - self.restart_team),
            RestartKind::FreeKick
            | RestartKind::Corner
            | RestartKind::ThrowIn
            | RestartKind::GoalKick => taking,
            // El saque inicial no tiene ventana de decisión: se saca solo.
            RestartKind::Kickoff => false,
        }
    }

    fn execute_restart(&mut self) {
        // La escena ya se vio: el reinicio se ejecuta.
        self.restart_hold = 0.0;
        // El juego se reanuda: la infracción que habilitaba anular un gol ya no
        // corre y la cuenta de retomas del penal se cierra.
        self.last_infraction = None;
        self.penalty_retakes = 0;
        let human_set_piece = self.restart_goes_to_human_set_piece();
        if human_set_piece {
            self.enter_set_piece();
            return;
        }
        match self.restart_kind {
            RestartKind::Penalty => {
                self.take_penalty(self.restart_team);
            }
            RestartKind::Kickoff => {
                let team = self.restart_team;
                // Ley 8: el rival debe estar fuera del círculo central. Si
                // invade, el saque se repite.
                if self.restart_retakes < 2 && self.kickoff_invaded(team) {
                    self.retake_restart(RestartKind::Kickoff, team, false);
                    return;
                }
                // Saca el jugador que quedó en el círculo central (el que
                // acomodó `setup_kickoff`), no el mejor de la plantilla en
                // cualquier lugar de la cancha: si no, el balón salía del
                // medio y aparecía pegado a un jugador lejano.
                if let Some(i) = self.nearest_outfield(team, self.pitch.center()) {
                    let dir = self.teams[team].attacking_dir;
                    let spot = self.pitch.center() - Vec2::new(dir * 0.6, 0.0);
                    let taker = &mut self.teams[team].players[i];
                    taker.pos = spot;
                    taker.target = spot;
                    taker.vel = Vec2::ZERO;
                    taker.facing = Vec2::new(dir, 0.0);
                    self.give_ball_to(team, i);
                    self.ball.pos = self.pitch.center();
                    // El que saca es el ejecutor del reinicio: su gol en propia
                    // directo da córner (Ley 8).
                    self.restart_origin = Some((RestartKind::Kickoff, PlayerRef { team, player: i }));
                }
                self.phase = MatchPhase::Playing;
            }
            kind => {
                // La IA ejecuta el reinicio de verdad: córner como centro,
                // lateral como lanzamiento, tiro libre como remate/pase. Antes
                // se entregaba el balón al más cercano y el reinicio se
                // convertía en jugada abierta.
                let team = self.restart_team;
                let spot = self.restart_spot;
                let taker = if kind == RestartKind::GoalKick {
                    self.teams[team].goalkeeper_index()
                } else {
                    self.assigned_taker(team, kind)
                        .or_else(|| self.nearest_outfield(team, spot))
                        .or_else(|| self.nearest_player(team, spot))
                };
                let Some(i) = taker else {
                    self.phase = MatchPhase::Playing;
                    return;
                };
                let behind = if kind == RestartKind::ThrowIn {
                    Vec2::ZERO
                } else {
                    Vec2::new(self.teams[team].attacking_dir * -0.4, 0.0)
                };
                self.teams[team].players[i].pos = self.pitch.clamp_to_pitch(spot + behind);
                self.teams[team].players[i].target = self.teams[team].players[i].pos;
                self.teams[team].players[i].vel = Vec2::ZERO;

                let goal = self.attacking_goal(team);
                let mut aim = (goal - spot)
                    .normalized_or(Vec2::new(self.teams[team].attacking_dir, 0.0));
                if kind == RestartKind::ThrowIn {
                    // El lateral se saca desde la línea y mirando al campo.
                    self.teams[team].players[i].facing =
                        (self.pitch.center() - spot).normalized_or(Vec2::new(-self.teams[team].attacking_dir, 0.0));
                    if let Some(receiver) = self.best_pass_option(team, i, true) {
                        let mate = self.teams[team].players[receiver].pos;
                        aim = (mate - spot).normalized_or(aim);
                    }
                }
                let taken = self.take_set_piece(
                    kind,
                    team,
                    i,
                    aim,
                    0.6,
                    kind == RestartKind::GoalKick || kind == RestartKind::ThrowIn,
                );
                if taken {
                    self.phase = MatchPhase::Playing;
                }
            }
        }
    }

    /// Si hay una set piece humana: (posición del balón, dirección de apuntado,
    /// segundos restantes antes del saque automático).
    pub fn set_piece_state(&self) -> Option<(Vec2, Vec2, f32)> {
        self.set_piece
            .as_ref()
            .map(|piece| (self.ball.pos, piece.aim, self.set_piece_timer))
    }

    /// Ventana de decisión de la pelota parada en segundos reales (por defecto
    /// 10). Al vencer, la IA ejecuta la jugada.
    pub fn set_piece_decision_seconds(&self) -> f32 {
        self.set_piece_seconds
    }

    /// Ajusta la ventana de decisión de las pelotas paradas (segundos reales,
    /// acotada a 2..30). Si hay una jugada en curso, el temporizador restante se
    /// recorta al nuevo valor: el cambio se nota de inmediato.
    pub fn configure_set_piece_decision(&mut self, seconds: f32) {
        self.set_piece_seconds = seconds.clamp(2.0, 30.0);
        if self.set_piece.is_some() {
            self.set_piece_timer = self.set_piece_timer.min(self.set_piece_seconds);
        }
    }

    pub fn set_piece_kind(&self) -> Option<RestartKind> {
        self.set_piece.as_ref().map(|piece| piece.kind)
    }

    /// Potencia elegida por el humano en la set piece en curso (0..1).
    pub fn set_piece_power(&self) -> Option<f32> {
        self.set_piece.as_ref().map(|piece| piece.power)
    }

    /// Palo elegido por el arquero humano en la set piece de penal en curso:
    /// y en -1..1 (0 = centro). `None` si no hay penal esperando ejecución.
    pub fn set_piece_keeper_dive(&self) -> Option<Vec2> {
        self.set_piece
            .as_ref()
            .filter(|piece| piece.kind == RestartKind::Penalty)
            .map(|piece| piece.keeper_dive)
    }

    /// Habilidad relevante de la pelota parada en curso: pase en un lateral,
    /// remate en un tiro libre, centro en un córner, distribución en un saque
    /// de arco o definición en un penal.
    pub fn set_piece_skill(&self) -> Option<SetPieceSkill> {
        self.set_piece
            .as_ref()
            .and_then(|piece| SetPieceSkill::for_restart(piece.kind))
    }

    /// Opciones disponibles en la pelota parada en curso, con su tecla
    /// sugerida y cuál se destaca: la app arma el panel desde acá en vez de una
    /// lista fija.
    pub fn set_piece_options(&self) -> Vec<SetPieceOption> {
        let Some(piece) = self.set_piece.as_ref() else {
            return Vec::new();
        };
        let distance = self.ball.pos.distance(self.attacking_goal(piece.team));
        crate::setpiece::options_for_restart(piece.kind, distance, self.free_kick_indirect)
    }

    /// Distancia del balón al arco que ataca el equipo que ejecuta la pelota
    /// parada en curso (para el panel y la mira).
    pub fn set_piece_distance_to_goal(&self) -> Option<f32> {
        self.set_piece
            .as_ref()
            .map(|piece| self.ball.pos.distance(self.attacking_goal(piece.team)))
    }

    /// Ejecutores elegibles de un tipo de pelota parada para `team`, ordenados
    /// por la habilidad relevante (mejor primero; desempate estable por puesto).
    ///
    /// Sólo entran jugadores en cancha y no expulsados del equipo que reinicia.
    /// El arquero sólo entra en el saque de arco: en el penal el arquero es el
    /// que ataja y su palo se elige aparte con
    /// [`MatchEngine::set_piece_keeper_dive`].
    pub fn eligible_set_piece_takers(
        &self,
        team: usize,
        kind: RestartKind,
    ) -> Vec<SetPieceTaker> {
        let Some(skill) = SetPieceSkill::for_restart(kind) else {
            return Vec::new();
        };
        let team = team.min(1);
        let mut takers: Vec<SetPieceTaker> = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off)
            .filter(|(_, p)| kind == RestartKind::GoalKick || !p.is_goalkeeper())
            .map(|(index, p)| SetPieceTaker {
                index,
                player: p.player_id,
                skill,
                rating: skill.rating(&p.attributes, p.is_goalkeeper()),
                is_goalkeeper: p.is_goalkeeper(),
                is_current: false,
            })
            .collect();
        takers.sort_by(|a, b| {
            b.rating
                .cmp(&a.rating)
                .then(a.is_goalkeeper.cmp(&b.is_goalkeeper))
                .then(
                    self.teams[team].players[a.index]
                        .formation_slot
                        .cmp(&self.teams[team].players[b.index].formation_slot),
                )
                .then(a.index.cmp(&b.index))
        });
        takers
    }

    /// Ejecutores elegibles de la pelota parada en curso (vacío si no hay).
    pub fn set_piece_takers(&self) -> Vec<SetPieceTaker> {
        let Some(piece) = self.set_piece.as_ref() else {
            return Vec::new();
        };
        let mut takers = self.eligible_set_piece_takers(piece.team, piece.kind);
        for taker in &mut takers {
            taker.is_current = taker.index == piece.taker;
        }
        takers
    }

    /// Ejecutor actual de la pelota parada en curso.
    pub fn set_piece_taker(&self) -> Option<SetPieceTaker> {
        let piece = self.set_piece.as_ref()?;
        let skill = SetPieceSkill::for_restart(piece.kind)?;
        let player = self.teams[piece.team].players.get(piece.taker)?;
        Some(SetPieceTaker {
            index: piece.taker,
            player: player.player_id,
            skill,
            rating: skill.rating(&player.attributes, player.is_goalkeeper()),
            is_goalkeeper: player.is_goalkeeper(),
            is_current: true,
        })
    }

    /// Ranura humana que ejecuta la pelota parada en curso (si hay).
    pub fn set_piece_taker_slot(&self) -> Option<usize> {
        self.set_piece.as_ref().and_then(|piece| piece.taker_slot)
    }

    /// Arquero que ataja el penal en curso: es un rol separado del pateador.
    pub fn set_piece_keeper(&self) -> Option<PlayerId> {
        let piece = self.set_piece.as_ref()?;
        if piece.kind != RestartKind::Penalty {
            return None;
        }
        let team = 1 - piece.team;
        let keeper = self.teams[team].goalkeeper_index()?;
        Some(self.teams[team].players[keeper].player_id)
    }

    /// Ranura humana que controla al arquero en el penal en curso (si hay).
    pub fn set_piece_keeper_slot(&self) -> Option<usize> {
        self.set_piece.as_ref().and_then(|piece| piece.keeper_slot)
    }

    /// Cambia el ejecutor de la pelota parada en curso por `index` (índice en la
    /// plantilla del equipo). Devuelve `false` si no hay pelota parada o el
    /// jugador no es elegible. El balón queda en el punto del reinicio, al pie
    /// del nuevo ejecutor.
    pub fn select_set_piece_taker(&mut self, index: usize) -> bool {
        let Some((kind, team, current)) = self
            .set_piece
            .as_ref()
            .map(|piece| (piece.kind, piece.team, piece.taker))
        else {
            return false;
        };
        if index == current {
            return false;
        }
        if !self
            .eligible_set_piece_takers(team, kind)
            .iter()
            .any(|taker| taker.index == index)
        {
            return false;
        }
        // Elegir ejecutor es un input del humano: cierra el cartel de la escena.
        self.restart_notice = 0.0;
        self.change_set_piece_taker(kind, team, current, index);
        true
    }

    /// Rota el ejecutor de la pelota parada en curso `delta` puestos en la lista
    /// de elegibles (1 = siguiente, -1 = anterior) y devuelve el nuevo ejecutor.
    pub fn rotate_set_piece_taker(&mut self, delta: isize) -> Option<SetPieceTaker> {
        let (kind, team, current) = self
            .set_piece
            .as_ref()
            .map(|piece| (piece.kind, piece.team, piece.taker))?;
        let takers = self.eligible_set_piece_takers(team, kind);
        if takers.is_empty() {
            return None;
        }
        let next = match takers.iter().position(|taker| taker.index == current) {
            Some(position) => (position as isize + delta).rem_euclid(takers.len() as isize) as usize,
            None if delta >= 0 => 0,
            None => takers.len() - 1,
        };
        let index = takers[next].index;
        if index != current {
            self.restart_notice = 0.0;
            self.change_set_piece_taker(kind, team, current, index);
        }
        self.set_piece_taker()
    }

    fn nearest_outfield(&self, team: usize, point: Vec2) -> Option<usize> {
        self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance_sq(point)
                    .partial_cmp(&b.pos.distance_sq(point))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
    }

    // ------------------------------------------------------------------
    // Jugadas preparadas (playbook)
    // ------------------------------------------------------------------

    /// Biblioteca de jugadas preparadas del equipo (0 = local, 1 = visitante).
    pub fn play_library(&self, team: usize) -> &PlayLibrary {
        &self.playbooks[team.min(1)]
    }

    /// Biblioteca editable del equipo: alta, baja y edición de jugadas.
    pub fn play_library_mut(&mut self, team: usize) -> &mut PlayLibrary {
        &mut self.playbooks[team.min(1)]
    }

    /// Alta de una jugada en la biblioteca del equipo.
    pub fn add_play(&mut self, team: usize, play: SetPlay) -> Result<(), PlayError> {
        self.playbooks[team.min(1)].add(play)
    }

    /// Baja de una jugada: también borra sus asignaciones.
    pub fn remove_play(&mut self, team: usize, id: u16) -> Option<SetPlay> {
        let team = team.min(1);
        self.play_assignments[team].clear_play(id);
        self.playbooks[team].remove(id)
    }

    /// Asignaciones (tipo, zona, botón) -> jugada del equipo.
    pub fn play_assignments(&self, team: usize) -> &PlayAssignments {
        &self.play_assignments[team.min(1)]
    }

    /// Asignaciones editables del equipo.
    pub fn play_assignments_mut(&mut self, team: usize) -> &mut PlayAssignments {
        &mut self.play_assignments[team.min(1)]
    }

    /// Asigna una jugada a una clave. Falla si la jugada no está en la
    /// biblioteca o si el botón no es válido.
    pub fn set_play_assignment(
        &mut self,
        team: usize,
        key: PlayKey,
        play: u16,
    ) -> Result<(), PlayError> {
        let team = team.min(1);
        if self.playbooks[team].get(play).is_none() {
            return Err(PlayError::NotFound);
        }
        self.play_assignments[team].set(key, play)
    }

    /// Borra la asignación de una clave y devuelve la jugada que tenía.
    pub fn clear_play_assignment(&mut self, team: usize, key: PlayKey) -> Option<u16> {
        self.play_assignments[team.min(1)].clear(key)
    }

    /// Jugada resuelta para (tipo, posición del balón, botón), si hay.
    pub fn resolve_play(
        &self,
        team: usize,
        kind: PlayKind,
        spot: Vec2,
        button: u8,
    ) -> Option<u16> {
        let team = team.min(1);
        self.play_assignments[team].resolve(kind, spot, self.teams[team].attacking_dir, button)
    }

    /// Botón de jugada elegido por el equipo.
    pub fn play_button(&self, team: usize) -> u8 {
        self.play_button[team.min(1)]
    }

    /// Fija el botón de jugada (1..=[`MAX_PLAY_BUTTONS`]).
    pub fn set_play_button(&mut self, team: usize, button: u8) -> bool {
        if button == 0 || button > MAX_PLAY_BUTTONS {
            return false;
        }
        self.play_button[team.min(1)] = button;
        true
    }

    /// Contexto de la jugada en curso: tipo de reinicio y posición del balón.
    fn play_context(&self, team: usize) -> Option<(PlayKind, Vec2)> {
        if let Some(active) = self.active_play.as_ref() {
            if active.team == team {
                return Some((active.kind, self.ball.pos));
            }
        }
        match self.phase {
            MatchPhase::Restart { kind, team: t } | MatchPhase::SetPiece { kind, team: t }
                if t == team =>
            {
                PlayKind::from_restart(kind).map(|kind| (kind, self.restart_spot))
            }
            _ => None,
        }
    }

    /// Cicla el botón de jugada en el contexto actual y devuelve la jugada
    /// resuelta. Si el reinicio todavía no se ejecutó, rearma la jugada con el
    /// botón nuevo.
    pub fn cycle_play(&mut self, team: usize, delta: isize) -> Option<u16> {
        let team = team.min(1);
        let (kind, spot) = self.play_context(team)?;
        let dir = self.teams[team].attacking_dir;
        let next =
            self.play_assignments[team].cycle(kind, spot, dir, self.play_button[team], delta)?;
        self.play_button[team] = next;
        // Rearma siempre que el reinicio siga en curso: si no había jugada
        // armada (la biblioteca estaba vacía al empezar el saque, o la jugada
        // se asignó después), el disparo también sirve para elegir la primera.
        if !self
            .active_play
            .as_ref()
            .map(|active| active.executed)
            .unwrap_or(false)
        {
            self.arm_active_play(team, kind, spot);
        }
        self.resolve_play(team, kind, spot, next)
    }

    /// Cicla entre las jugadas activas de la biblioteca (sin depender del
    /// contexto): devuelve la elegida.
    pub fn cycle_active_play(&self, team: usize, delta: isize) -> Option<u16> {
        let team = team.min(1);
        let current = self.active_play.as_ref().map(|active| active.play);
        self.playbooks[team].cycle_active(current, delta)
    }

    /// Información pública de la jugada preparada en curso.
    pub fn active_play_info(&self) -> Option<PlayInfo> {
        let active = self.active_play.as_ref()?;
        let name = self.playbooks[active.team]
            .get(active.play)
            .map(|play| play.name.clone())
            .unwrap_or_default();
        Some(PlayInfo {
            team: active.team,
            play: active.play,
            name,
            kind: active.kind,
            button: active.button,
            phase: active.transition.phase,
            seconds_left: active.transition.seconds_left(),
        })
    }

    /// Fase de la jugada preparada en curso.
    pub fn play_phase(&self) -> Option<PlayPhase> {
        self.active_play
            .as_ref()
            .map(|active| active.transition.phase)
    }

    /// Segundos que le quedan a la fase extendida de la jugada en curso.
    pub fn play_seconds_left(&self) -> Option<f32> {
        self.active_play
            .as_ref()
            .map(|active| active.transition.seconds_left())
    }

    /// Elige la jugada asignada para el reinicio y congela el reparto de roles.
    fn arm_active_play(&mut self, team: usize, kind: PlayKind, spot: Vec2) {
        let button = self.play_button[team];
        let Some(id) = self.resolve_play(team, kind, spot, button) else {
            self.active_play = None;
            return;
        };
        let Some(play) = self.playbooks[team].get(id).cloned() else {
            self.active_play = None;
            return;
        };
        let assignments = self.assign_play_roles(team, &play);
        self.active_play = Some(ActivePlay {
            team,
            play: id,
            kind,
            button,
            assignments,
            transition: PlayTransition::ready(team, id),
            executed: false,
        });
        let team_id = self.team_id(team);
        self.event(MatchEventKind::PlaySelected {
            team: team_id,
            kind,
            play: id,
            button,
        });
    }

    /// Reparte los roles de la jugada entre los jugadores en cancha: respeta
    /// los asignados a mano y elige al mejor para cada rol si no.
    fn assign_play_roles(&self, team: usize, play: &SetPlay) -> Vec<(usize, PlayRole)> {
        let restart_kind = match play.kind {
            PlayKind::Corner => RestartKind::Corner,
            PlayKind::FreeKick => RestartKind::FreeKick,
            PlayKind::ThrowIn => RestartKind::ThrowIn,
        };
        let taker = self
            .set_piece
            .as_ref()
            .filter(|piece| piece.team == team)
            .map(|piece| piece.taker)
            .or_else(|| self.assigned_taker(team, restart_kind));
        let mut used: Vec<usize> = taker.into_iter().collect();
        let mut assignments = Vec::new();
        for instruction in &play.instructions {
            let explicit = instruction.player.filter(|index| {
                !used.contains(index)
                    && self.teams[team]
                        .players
                        .get(*index)
                        .map(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
                        .unwrap_or(false)
            });
            let candidate = explicit.or_else(|| {
                let mut candidates: Vec<usize> = self.teams[team]
                    .players
                    .iter()
                    .enumerate()
                    .filter(|(i, p)| {
                        p.on_pitch && !p.sent_off && !p.is_goalkeeper() && !used.contains(i)
                    })
                    .map(|(i, _)| i)
                    .collect();
                candidates.sort_by(|a, b| {
                    let score = |index: usize| {
                        let p = &self.teams[team].players[index];
                        let attributes = p.attributes;
                        match instruction.role {
                            PlayRole::NearPost
                            | PlayRole::FarPost
                            | PlayRole::Block
                            | PlayRole::Decoy => p.header_rating(),
                            PlayRole::CheckBack | PlayRole::ShortPass => {
                                attributes.passing as f32 * 0.5
                                    + attributes.ball_control as f32 * 0.3
                                    + attributes.dribbling as f32 * 0.2
                            }
                            PlayRole::SecondWave => {
                                attributes.shooting as f32 * 0.6
                                    + attributes.finishing as f32 * 0.4
                            }
                        }
                    };
                    score(*b)
                        .partial_cmp(&score(*a))
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(a.cmp(b))
                });
                candidates.first().copied()
            });
            if let Some(index) = candidate {
                used.push(index);
                assignments.push((index, instruction.role));
            }
        }
        assignments
    }

    /// Puntos del área de la jugada preparada en curso: (jugador, rol, punto).
    /// `progress` 0..1 anima los movimientos; cada instrucción con `delay`
    /// entra más tarde.
    fn play_box_spots(
        &self,
        team: usize,
        progress: f32,
    ) -> Option<Vec<(usize, PlayRole, Vec2)>> {
        let active = self.active_play.as_ref().filter(|active| active.team == team)?;
        let play = self.playbooks[team].get(active.play)?;
        let ball = self.pitch.clamp_to_pitch(self.ball.pos);
        let dir = self.teams[team].attacking_dir;
        let line_x = self.pitch.goal_x(geometry::attacking_goal(dir));
        let goal_y = self.pitch.center().y;
        let near = if ball.y < goal_y { -1.0 } else { 1.0 };
        let inward = -dir;
        let to_field = (self.pitch.center() - ball).normalized_or(Vec2::X);
        let progress = progress.clamp(0.0, 1.0);
        let mut spots = Vec::new();
        for (player, role) in &active.assignments {
            let delay = play
                .instruction(*role)
                .map(|instruction| instruction.delay)
                .unwrap_or(0.0);
            let step = ((progress - delay) / (1.0 - delay).max(0.05)).clamp(0.0, 1.0);
            let run = Vec2::new(dir * step * 1.4, -near * step * 0.9) * 0.35;
            let spot = match role {
                PlayRole::Block => Vec2::new(line_x + inward * 5.2, goal_y + near * 0.6),
                PlayRole::NearPost => Vec2::new(line_x + inward * 4.8, goal_y + near * 2.4),
                PlayRole::FarPost => Vec2::new(line_x + inward * 7.2, goal_y - near * 3.2),
                PlayRole::CheckBack => {
                    Vec2::new(line_x + inward * 13.0, goal_y + near * 2.0)
                        - Vec2::new(dir * step * 3.0, 0.0)
                }
                PlayRole::Decoy => Vec2::new(
                    line_x + inward * (4.2 + step * 1.8),
                    goal_y + near * (3.4 - step * 6.0),
                ),
                PlayRole::ShortPass => ball + to_field * 8.5,
                PlayRole::SecondWave => {
                    Vec2::new(line_x + inward * 15.5, goal_y + near * 5.0)
                }
            };
            let offset = if role.is_box() { run } else { Vec2::ZERO };
            spots.push((*player, *role, self.pitch.clamp_to_pitch(spot + offset)));
        }
        Some(spots)
    }

    /// Reparto de posiciones de un balón parado ofensivo: atacantes en sus
    /// puntos y defensores marcando (el señuelo arrastra a su marca).
    fn box_plan_from_spots(
        &self,
        team: usize,
        spots: &[(usize, PlayRole, Vec2)],
    ) -> Vec<(usize, usize, Vec2)> {
        let defending = 1 - team;
        let dir = self.teams[team].attacking_dir;
        let mut plan: Vec<(usize, usize, Vec2)> = spots
            .iter()
            .filter(|(_, role, _)| role.is_box())
            .map(|(player, _, spot)| (team, *player, *spot))
            .collect();
        let mut defenders: Vec<usize> = self.teams[defending]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|(i, _)| i)
            .collect();
        defenders.sort_by_key(|i| {
            let p = &self.teams[defending].players[*i];
            let priority = match p.role {
                crate::ai::AiRole::Defender => 0,
                crate::ai::AiRole::Midfielder => 1,
                crate::ai::AiRole::Attacker => 2,
                crate::ai::AiRole::Goalkeeper => 3,
            };
            (priority, p.formation_slot, *i)
        });
        for (rank, (_, role, spot)) in spots
            .iter()
            .filter(|(_, role, _)| role.is_box())
            .enumerate()
        {
            let Some(defender) = defenders.get(rank) else {
                break;
            };
            // El marcador del señuelo lo persigue de cerca: el señuelo arrastra
            // la marca hacia donde corre.
            let offset = match role {
                PlayRole::Decoy => Vec2::new(dir * 0.6, 0.0),
                _ => Vec2::new(dir * 0.95, if rank % 2 == 0 { 0.45 } else { -0.45 }),
            };
            plan.push((
                defending,
                *defender,
                self.pitch.clamp_to_pitch(*spot + offset),
            ));
        }
        if let Some(gk) = self.teams[defending].goalkeeper_index() {
            plan.push((
                defending,
                gk,
                Vec2::new(
                    self.pitch.goal_x(geometry::attacking_goal(dir)) - dir * 0.6,
                    self.pitch.center().y,
                ),
            ));
        }
        plan
    }

    /// Plan de la jugada preparada para la fase extendida. Se suelta si el
    /// rival se lleva la pelota (la defensa repliega).
    fn play_attack_plan(&self) -> Option<Vec<(usize, usize, Vec2)>> {
        let active = self.active_play.as_ref()?;
        if !active.executed || !active.transition.is_extended() {
            return None;
        }
        if self
            .ball
            .owner
            .map(|owner| owner.team != active.team)
            .unwrap_or(false)
        {
            return None;
        }
        let team = active.team;
        let spots = self.play_box_spots(team, 1.0)?;
        Some(self.box_plan_from_spots(team, &spots))
    }

    /// Destinatario del centro de la jugada preparada en curso: el jugador
    /// preferido de la jugada o el que cumple su rol objetivo.
    fn play_cross_target(&self, team: usize) -> Option<usize> {
        let active = self.active_play.as_ref().filter(|active| active.team == team)?;
        let play = self.playbooks[team].get(active.play)?;
        let eligible = |index: usize| {
            self.teams[team]
                .players
                .get(index)
                .map(|p| p.on_pitch && !p.sent_off)
                .unwrap_or(false)
        };
        play.preferred_target
            .filter(|index| eligible(*index))
            .or_else(|| {
                let role = play.target_role?;
                active
                    .assignments
                    .iter()
                    .find(|(_, assigned)| *assigned == role)
                    .map(|(index, _)| *index)
            })
    }

    /// Timing (0..1) de la jugada preparada en curso; 0.5 si no hay jugada.
    fn active_play_timing(&self, team: usize) -> f32 {
        self.active_play
            .as_ref()
            .filter(|active| active.team == team)
            .and_then(|active| self.playbooks[team].get(active.play))
            .map(|play| play.timing)
            .unwrap_or(0.5)
    }

    /// La jugada preparada ya salió: arranca su fase extendida y se registra.
    fn mark_play_executed(&mut self) {
        let Some(active) = self.active_play.as_mut() else {
            return;
        };
        if active.executed {
            return;
        }
        active.executed = true;
        active.transition.executed();
        let team = active.team;
        let play = active.play;
        self.stats.plays_executed[team] += 1;
        let team_id = self.team_id(team);
        self.event(MatchEventKind::PlayExecuted { team: team_id, play });
    }

    /// Cierra la jugada preparada en curso con su motivo.
    fn end_active_play(&mut self, reason: PlayEndReason) {
        let Some(active) = self.active_play.take() else {
            return;
        };
        let team_id = self.team_id(active.team);
        self.event(MatchEventKind::PlayEnded {
            team: team_id,
            play: active.play,
            reason,
        });
    }

    /// Avanza la transición de salida de la jugada preparada: se mantiene en el
    /// área mientras el equipo atacante conserve la pelota en zona de ataque,
    /// con histéresis y tope de tiempo.
    fn update_play_transition(&mut self, dt: f32) {
        let Some(active) = self.active_play.as_ref() else {
            return;
        };
        if !active.executed {
            return;
        }
        let team = active.team;
        let mut transition = active.transition;
        let possession = self.ball.owner.map(|owner| owner.team);
        let reason = transition.update(
            dt,
            possession,
            self.ball.pos,
            self.teams[team].attacking_dir,
        );
        if let Some(reason) = reason {
            self.end_active_play(reason);
            return;
        }
        if let Some(active) = self.active_play.as_mut() {
            active.transition = transition;
        }
        self.stats.play_extended_time[team] += dt;
    }

    /// Prepara un tiro libre, córner o penal para que lo ejecute el humano
    /// (o, en un penal, para que el arquero humano elija su estirada).
    fn enter_set_piece(&mut self) {
        let kind = self.restart_kind;
        if kind == RestartKind::FreeKick {
            self.setup_wall(self.restart_team);
        }
        let team = self.restart_team;
        let spot = self.restart_spot;

        if kind == RestartKind::Penalty {
            self.setup_penalty(team);
        }
        let taker = if kind == RestartKind::GoalKick {
            self.teams[team].goalkeeper_index().unwrap_or(0)
        } else {
            self.assigned_taker(team, kind)
                .or_else(|| self.nearest_outfield(team, spot))
                .unwrap_or(0)
        };
        let dir = self.teams[team].attacking_dir;
        // En un lateral el ejecutor se para en la línea, mirando al campo, y
        // sostiene el balón con las manos; en el resto de los reinicios espera
        // detrás del balón.
        let throw_in = kind == RestartKind::ThrowIn;
        let behind = if throw_in {
            spot
        } else {
            spot - Vec2::new(dir, 0.0).normalized_or(Vec2::X) * 0.9
        };
        self.teams[team].players[taker].pos = self.pitch.clamp_to_pitch(behind);
        self.teams[team].players[taker].target = self.teams[team].players[taker].pos;
        self.teams[team].players[taker].vel = Vec2::ZERO;
        if throw_in {
            self.teams[team].players[taker].facing =
                (self.pitch.center() - spot).normalized_or(Vec2::new(-dir, 0.0));
        }
        self.give_ball_to(team, taker);
        self.ball.pos = spot;
        // La ventana de decisión de una pelota parada no es retención con las
        // manos: el contador de 8 s (Ley 12.2) arranca en cero y no corre
        // mientras el ejecutor elige dirección y potencia. En el saque de arco
        // el balón está en el piso, a los pies del arquero, no en sus manos.
        self.keeper_hold = [0.0; 2];
        self.keeper_holding_hands[team] = false;
        if throw_in {
            // Balón en las manos del que saca: el HUD y el render lo ven arriba.
            self.ball.height = THROW_IN_HOLD_HEIGHT;
            self.throw_hold = Some(PlayerRef {
                team,
                player: taker,
            });
        }

        let goal = self.attacking_goal(team);
        let aim = (goal - spot).normalized_or(Vec2::new(dir, 0.0));
        let taker_slot = self.assign_set_piece_taker_slot(team, taker);
        let keeper_slot = if kind == RestartKind::Penalty {
            self.assign_penalty_keeper_slot(1 - team)
        } else {
            None
        };
        self.set_piece = Some(SetPieceState {
            kind,
            team,
            taker,
            aim,
            keeper_dive: Vec2::ZERO,
            power: 0.6,
            taker_slot,
            keeper_slot,
        });
        self.set_piece_timer = match kind {
            RestartKind::Kickoff => 3.0,
            // Ventana de decisión configurable (por defecto 10 s): al vencer,
            // la IA ejecuta la jugada.
            _ => self.set_piece_seconds,
        };
        self.phase = MatchPhase::SetPiece { team, kind };
    }

    /// Elige qué ranura humana ejecuta la pelota parada: la que ya controla al
    /// ejecutor o, si no, la primera del equipo. Las demás no pueden patearla.
    fn assign_set_piece_taker_slot(&mut self, team: usize, taker: usize) -> Option<usize> {
        let slots = self.human_slots_for_team(team);
        let slot = slots
            .iter()
            .copied()
            .find(|slot| self.controlled_index_slot(*slot) == Some(taker))
            .or_else(|| slots.first().copied())?;
        self.claim_controlled(slot, taker);
        Some(slot)
    }

    /// En un penal, la primera ranura del equipo que defiende controla al
    /// arquero para elegir la estirada; las demás conservan su jugador.
    fn assign_penalty_keeper_slot(&mut self, team: usize) -> Option<usize> {
        let slot = self.human_slots_for_team(team).first().copied()?;
        if let Some(keeper) = self.teams[team].goalkeeper_index() {
            self.claim_controlled(slot, keeper);
        }
        Some(slot)
    }

    /// Cambia el ejecutor de la pelota parada en curso: intercambia su lugar con
    /// el nuevo, le entrega el balón y actualiza la ranura humana que ejecuta.
    /// En un penal sólo se mueve el pateador: el arquero que ataja conserva su
    /// ranura y su palo elegido.
    fn change_set_piece_taker(
        &mut self,
        kind: RestartKind,
        team: usize,
        previous: usize,
        taker: usize,
    ) {
        let team = team.min(1);
        let spot = self.pitch.clamp_to_pitch(self.restart_spot);
        let dir = self.teams[team].attacking_dir;
        let throw_in = kind == RestartKind::ThrowIn;
        let behind = if throw_in {
            spot
        } else {
            self.pitch.clamp_to_pitch(spot - Vec2::new(dir, 0.0).normalized_or(Vec2::X) * 0.9)
        };
        let taker_pos = self.teams[team].players[taker].pos;
        let previous_gk = self.teams[team].players[previous].is_goalkeeper();
        let taker_gk = self.teams[team].players[taker].is_goalkeeper();
        // En el saque de arco el arquero tiene un lugar propio: si deja de
        // ejecutar vuelve al arco, y si pasa a ejecutar va al balón.
        if kind == RestartKind::GoalKick && previous_gk {
            let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
            let goal_spot = Vec2::new(own_goal.x + dir * 2.0, own_goal.y);
            self.place_at_restart(team, previous, goal_spot, true);
            self.place_at_restart(team, taker, behind, true);
        } else if kind == RestartKind::GoalKick && taker_gk {
            let base = self.teams[team].formation_base(&self.teams[team].players[previous]);
            self.place_at_restart(team, taker, behind, true);
            self.place_at_restart(team, previous, base, true);
        } else {
            // Intercambio de lugares: el que deja de sacar ocupa el puesto que
            // tenía el nuevo (en un córner puede ser un puesto del área).
            self.place_at_restart(team, previous, taker_pos, true);
            self.place_at_restart(team, taker, behind, true);
        }
        let goal = self.attacking_goal(team);
        self.teams[team].players[taker].facing = if throw_in {
            (self.pitch.center() - spot).normalized_or(Vec2::new(-dir, 0.0))
        } else {
            (goal - behind).normalized_or(Vec2::new(dir, 0.0))
        };
        // El balón pasa al nuevo ejecutor (en el lateral lo sostiene con las
        // manos) y se queda en el punto del reinicio.
        self.keeper_holding_hands[team] = false;
        self.give_ball_to(team, taker);
        self.ball.pos = spot;
        if throw_in {
            self.ball.height = THROW_IN_HOLD_HEIGHT;
            self.throw_hold = Some(PlayerRef {
                team,
                player: taker,
            });
        } else {
            self.throw_hold = None;
        }
        // La ranura humana que ejecuta pasa a controlar al nuevo ejecutor.
        let slot = self.assign_set_piece_taker_slot(team, taker);
        let previous_id = self.teams[team].players[previous].player_id;
        let taker_id = self.teams[team].players[taker].player_id;
        if let Some(piece) = self.set_piece.as_mut() {
            piece.taker = taker;
            piece.taker_slot = slot;
        }
        let team_id = self.team_id(team);
        self.event(MatchEventKind::SetPieceTakerChanged {
            team: team_id,
            kind,
            previous: previous_id,
            taker: taker_id,
        });
    }

    fn handle_set_piece_input(&mut self, slot: usize) {
        let Some((kind, team, taker, taker_slot, keeper_slot, mut aim, mut dive)) =
            self.set_piece.as_ref().map(|piece| {
                (
                    piece.kind,
                    piece.team,
                    piece.taker,
                    piece.taker_slot,
                    piece.keeper_slot,
                    piece.aim,
                    piece.keeper_dive,
                )
            })
        else {
            return;
        };
        let Some(human_team) = self.human_team_slot(slot) else {
            self.pending_inputs[slot].clear_actions();
            return;
        };
        let input = self.pending_inputs[slot];
        // Cambio de ejecutor pedido por la ranura que saca: rota la lista de
        // elegibles y no ejecuta en el mismo paso.
        if human_team == team
            && Some(slot) == taker_slot
            && (input.taker_next || input.taker_prev)
        {
            self.rotate_set_piece_taker(if input.taker_next { 1 } else { -1 });
            self.pending_inputs[slot].clear_actions();
            return;
        }
        // Sólo una ranura ejecuta y sólo una elige la estirada del arquero: con
        // varios humanos en el mismo equipo no hay dos pateadores a la vez.
        if human_team == team {
            if Some(slot) != taker_slot {
                self.pending_inputs[slot].clear_actions();
                return;
            }
            // El primer input cierra el cartel de la escena: la pelota parada
            // ya se podía jugar mientras se veía.
            if set_piece_input_used(&input) {
                self.restart_notice = 0.0;
            }
            if input.moving() {
                aim = input.move_dir.normalized_or(aim);
            }
            let power = input.shot_power.clamp(0.15, 1.0);
            if let Some(piece) = self.set_piece.as_mut() {
                piece.aim = aim;
                piece.power = power;
            }
            if input.shoot || input.pass || input.set_piece_action.is_some() {
                let taken = match input.set_piece_action {
                    Some(action) => {
                        self.take_set_piece_action(kind, team, taker, aim, power, action)
                    }
                    None => self.take_set_piece(kind, team, taker, aim, power, input.pass),
                };
                self.set_piece = None;
                if taken {
                    self.phase = MatchPhase::Playing;
                }
            }
        } else if kind == RestartKind::Penalty {
            // El humano defiende el penal: elige el palo de la estirada.
            if Some(slot) != keeper_slot {
                self.pending_inputs[slot].clear_actions();
                return;
            }
            if set_piece_input_used(&input) {
                self.restart_notice = 0.0;
            }
            if input.move_dir.length_sq() > 0.01 {
                dive = Vec2::new(0.0, input.move_dir.y.clamp(-1.0, 1.0));
            }
            if let Some(piece) = self.set_piece.as_mut() {
                piece.keeper_dive = dive;
            }
        }
        self.pending_inputs[slot].clear_actions();
    }

    /// Mantiene el orden de un penal mientras espera la ejecución: el arquero
    /// sobre la línea (el humano se corre lateralmente hacia el palo elegido) y
    /// todos los demás fuera del área y del semicírculo de 9.15 m.
    fn apply_penalty_setup(&mut self) {
        let Some(piece) = self.set_piece.as_ref() else {
            return;
        };
        if piece.kind != RestartKind::Penalty {
            return;
        }
        let shooter_team = piece.team;
        let taker = piece.taker;
        let dive = piece.keeper_dive;
        let keeper_slot = piece.keeper_slot;
        let keeper_team = 1 - shooter_team;
        let side = geometry::attacking_goal(self.teams[shooter_team].attacking_dir);
        let line_x = self.pitch.goal_x(side);
        let goal_y = self.pitch.center().y;
        let keeper = self.teams[keeper_team].goalkeeper_index();
        if let Some(k) = keeper {
            let human_keeper = keeper_slot.is_some();
            // Se corre lateralmente, pero sin abandonar el centro: una estirada
            // completa deja el otro palo regalado.
            let reach = 1.4;
            let p = &mut self.teams[keeper_team].players[k];
            p.pos.x = line_x;
            p.vel.x = 0.0;
            p.target = if human_keeper {
                Vec2::new(line_x, goal_y + dive.y.clamp(-1.0, 1.0) * reach)
            } else {
                Vec2::new(line_x, goal_y)
            };
            // Que el control visible siga al arquero mientras dura el penal:
            // sólo la ranura designada, no todas las humanas del equipo.
            if human_keeper {
                if let Some(slot) = keeper_slot {
                    self.claim_controlled(slot, k);
                }
            }
        }
        // Nadie más puede invadir: si no, cada penal terminaría en retoma.
        let spot = self.pitch.penalty_spot(side);
        let limit = self.pitch.penalty_spot_distance + self.pitch.center_circle_radius + 0.5;
        for t in 0..2 {
            for i in 0..self.teams[t].players.len() {
                if !self.teams[t].players[i].on_pitch || self.teams[t].players[i].sent_off {
                    continue;
                }
                if t == shooter_team && i == taker {
                    continue;
                }
                if t == keeper_team && Some(i) == keeper {
                    continue;
                }
                let pos = self.teams[t].players[i].pos;
                let inside = self.pitch.in_penalty_area(pos, side)
                    || pos.distance(spot) < self.pitch.center_circle_radius + 0.5;
                if !inside {
                    continue;
                }
                let p = &mut self.teams[t].players[i];
                p.pos.y = p.pos.y.clamp(8.0, self.pitch.width - 8.0);
                match side {
                    GoalSide::Left => p.pos.x = p.pos.x.max(limit),
                    GoalSide::Right => {
                        p.pos.x = p.pos.x.min(self.pitch.length - limit);
                    }
                }
                p.pos = self.pitch.clamp_to_pitch(p.pos);
                p.target = p.pos;
            }
        }
    }

    /// Palo elegido por el arquero en el penal en curso, si lo hay (para HUD y
    /// demos).
    pub fn penalty_keeper_dive(&self) -> Option<Vec2> {
        self.pending_penalty?;
        Some(self.penalty_keeper_dive)
    }

    /// Un penal ya rematado está en ejecución (falta que el balón entre o salga).
    pub fn penalty_in_play(&self) -> bool {
        self.pending_penalty.is_some()
    }

    /// Arma la barrera defensiva a 9.15 m del balón en un tiro libre.
    fn setup_wall(&mut self, attacking: usize) {
        let defending = 1 - attacking;
        let ball = self.ball.pos;
        let goal = self.pitch.goal_center(self.defending_goal_side(defending));
        // La barrera sólo tiene sentido si el tiro libre es cerca del arco.
        if ball.distance(goal) > 40.0 {
            return;
        }
        let to_goal = (goal - ball).normalized_or(Vec2::new(-1.0, 0.0));
        // La barrera cubre el palo cercano: se arma sobre la línea balón-palo y
        // se escalona hacia el centro, donde el arquero cierra el palo lejano
        // desde su bisectriz. La geometría vive en `crate::spatial`.
        let near_sign = if ball.y >= goal.y { 1.0 } else { -1.0 };
        let near_post = Vec2::new(goal.x, goal.y + near_sign * self.pitch.goal_width / 2.0);
        let spots = spatial::defensive_wall(ball, goal, near_post, 3);
        let wall_center = spots.first().copied().unwrap_or(ball + to_goal * spatial::WALL_DISTANCE);
        let mut candidates: Vec<(usize, f32)> = self.teams[defending]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|(i, p)| (i, p.pos.distance_sq(wall_center)))
            .collect();
        candidates.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        for (offset, (index, _)) in candidates.into_iter().take(spots.len()).enumerate() {
            let spot = spots[offset];
            let player = &mut self.teams[defending].players[index];
            player.pos = spot;
            player.target = spot;
            player.vel = Vec2::ZERO;
        }
        // El arquero cubre el palo lejano desde la línea: con el balón parado no
        // sale a achicar como en juego abierto (ARQ-01 · move free kick).
        if let Some(gk) = self.teams[defending].goalkeeper_index() {
            let far_post = Vec2::new(goal.x, goal.y - near_sign * self.pitch.goal_width / 2.0);
            let mut spot = goal.lerp(far_post, 0.6);
            spot.x += self.teams[defending].attacking_dir * 0.35;
            let spot = self.pitch.clamp_to_pitch(spot);
            let p = &mut self.teams[defending].players[gk];
            p.pos = spot;
            p.target = spot;
            p.vel = Vec2::ZERO;
        }
    }

    /// Tiro libre ofensivo: puebla el área con los roles elegidos, igual que un
    /// córner pero sin ejecutor ni pase corto. El ejecutor lo elige
    /// [`MatchEngine::execute_restart`].
    fn setup_free_kick_attack(&mut self, attacking: usize) {
        let dir = self.teams[attacking].attacking_dir;
        let goal = self.pitch.goal_center(geometry::attacking_goal(dir));
        let ball = self.ball.pos;
        // Sólo tiene sentido cerca del arco rival y en su campo.
        if ball.distance(goal) > 38.0 || (ball.x - self.pitch.center().x) * dir < -5.0 {
            return;
        }
        let playable = self.human_count() > 0;
        let near_side = if ball.y < self.pitch.center().y { -1.0 } else { 1.0 };
        let geometry = CornerGeometry {
            line_x: self.pitch.goal_x(geometry::attacking_goal(dir)),
            goal_y: self.pitch.center().y,
            near_side,
            inward: -dir,
            corner: ball,
            to_field: (self.pitch.center() - ball).normalized_or(Vec2::X),
            run: Vec2::ZERO,
            scale: self.pitch.scale(),
        };
        // Una jugada preparada manda sobre el reparto manual/automático.
        let play_spots = self
            .active_play
            .as_ref()
            .filter(|active| active.team == attacking && active.kind == PlayKind::FreeKick)
            .and_then(|_| self.play_box_spots(attacking, 0.0));
        if let Some(spots) = play_spots {
            for (index, role, spot) in spots {
                if !role.is_box() {
                    continue;
                }
                let p = &mut self.teams[attacking].players[index];
                if playable {
                    p.pos = spot;
                    p.vel = Vec2::ZERO;
                }
                p.target = spot;
                p.sprint = true;
            }
            // Ley 13: el atacante deja al menos 1 m desde la barrera.
            self.keep_attackers_off_wall(attacking, 1.0);
            return;
        }
        for (index, role) in self.set_piece_roles(attacking, RestartKind::FreeKick) {
            if !role.is_box() {
                continue;
            }
            let Some(spot) = geometry.spot(role) else {
                continue;
            };
            let spot = self.pitch.clamp_to_pitch(spot);
            let p = &mut self.teams[attacking].players[index];
            if playable {
                p.pos = spot;
                p.vel = Vec2::ZERO;
            }
            p.target = spot;
            p.sprint = true;
        }
        // Ley 13: el atacante deja al menos 1 m desde la barrera.
        self.keep_attackers_off_wall(attacking, 1.0);
    }

    /// Corre a los atacantes que quedaron a menos de `min` metros de un defensor
    /// de la barrera (Ley 13): el que se pega a la barrera estorba el saque y
    /// comete infracción.
    fn keep_attackers_off_wall(&mut self, attacking: usize, min: f32) {
        let ball = self.ball.pos;
        let wall: Vec<Vec2> = self.teams[1 - attacking]
            .players
            .iter()
            .filter(|p| {
                p.on_pitch
                    && !p.sent_off
                    && p.pos.distance(ball) < self.pitch.center_circle_radius + 1.5
            })
            .map(|p| p.pos)
            .collect();
        if wall.is_empty() {
            return;
        }
        for p in self.teams[attacking].players.iter_mut() {
            if !p.on_pitch || p.sent_off {
                continue;
            }
            for w in &wall {
                let delta = p.pos - *w;
                if delta.length() < min {
                    let away = delta
                        .normalized_or((self.pitch.center() - *w).normalized_or(Vec2::X));
                    p.pos = self.pitch.clamp_to_pitch(*w + away * (min + 0.15));
                    p.target = p.pos;
                    p.vel = Vec2::ZERO;
                }
            }
        }
    }

    /// Coberturas del tiro libre rival: además de la barrera, los defensores
    /// que sobran marcan a los atacantes que pueblan el área, uno cubre el
    /// palo lejano y otro el borde del área para el rebote. Inspirado en
    /// `setplayGuideFreeKick*.o` y `defenceMark.o` de PES.
    fn setup_free_kick_defence(&mut self, attacking: usize) {
        let attacking = attacking.min(1);
        let defending = 1 - attacking;
        let playable = self.human_count() > 0;
        let ball = self.ball.pos;
        let goal = self.pitch.goal_center(self.defending_goal_side(defending));
        if ball.distance(goal) > 40.0 {
            return;
        }
        let to_goal = (goal - ball).normalized_or(Vec2::new(-1.0, 0.0));
        let wall_center = ball + to_goal * 9.15;
        // Los de la barrera no se tocan: los ubicó `setup_wall`.
        let mut defenders: Vec<usize> = self.teams[defending]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.on_pitch
                    && !p.sent_off
                    && !p.is_goalkeeper()
                    && p.pos.distance(wall_center) >= 3.0
            })
            .map(|(i, _)| i)
            .collect();
        defenders.sort_by(|a, b| {
            self.teams[defending].players[*a]
                .formation_slot
                .cmp(&self.teams[defending].players[*b].formation_slot)
                .then(a.cmp(b))
        });
        if defenders.is_empty() {
            return;
        }
        let side = geometry::attacking_goal(self.teams[attacking].attacking_dir);
        // Atacantes que pueblan el área, del más cercano al arco al más lejano.
        let mut attackers: Vec<(usize, Vec2)> = self.teams[attacking]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .filter(|(_, p)| self.pitch.in_penalty_area(p.target, side))
            .map(|(i, p)| (i, p.target))
            .collect();
        attackers.sort_by(|a, b| {
            a.1.distance(goal)
                .partial_cmp(&b.1.distance(goal))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.0.cmp(&b.0))
        });
        // Se reservan los dos últimos para palo lejano y rebote.
        let spare = defenders.len().saturating_sub(attackers.len()).min(2);
        let markers = defenders.len() - spare;
        for ((_, target), marker) in attackers.iter().take(markers).zip(defenders.iter()) {
            // Del lado del arco, un paso y medio por delante del atacante.
            let to_own_goal = (goal - *target).normalized_or(to_goal);
            let spot = *target + to_own_goal * 1.5;
            self.place_at_restart(defending, *marker, spot, playable);
        }
        let mut spare_iter = defenders.iter().skip(markers);
        let far_post = Vec2::new(
            goal.x - to_goal.x * 0.8,
            goal.y + if ball.y < goal.y { 3.2 } else { -3.2 },
        );
        if spare > 0 {
            if let Some(index) = spare_iter.next() {
                self.place_at_restart(defending, *index, far_post, playable);
            }
        }
        if spare > 1 {
            if let Some(index) = spare_iter.next() {
                let rebound = Vec2::new(
                    goal.x - to_goal.x * 9.0,
                    self.pitch.center().y + if ball.y < self.pitch.center().y { 4.0 } else { -4.0 },
                );
                self.place_at_restart(defending, *index, rebound, playable);
            }
        }
    }

    /// Ejecutor elegido a mano para un córner o tiro libre, si lo hay.
    fn assigned_taker(&self, team: usize, kind: RestartKind) -> Option<usize> {
        self.teams[team]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| {
                p.on_pitch
                    && !p.sent_off
                    && match kind {
                        RestartKind::Corner => {
                            self.orders[team].corner_role(p.player_id)
                                == Some(SetPieceRole::Taker)
                        }
                        RestartKind::FreeKick => {
                            self.orders[team].free_kick_role(p.player_id)
                                == Some(SetPieceRole::Taker)
                        }
                        _ => false,
                    }
            })
            .map(|(index, _)| index)
    }

    /// Rival más cercano al balón dentro de `limit`, salvo el arquero parado en
    /// su propia línea de gol entre los postes (la Ley se lo permite).
    fn encroaching_rival(&self, team: usize, limit: f32) -> Option<usize> {
        let spot = self.ball.pos;
        let defending = 1 - team;
        let (mouth_min, mouth_max) = self.pitch.goal_mouth_y();
        let own_goal = self.pitch.goal_center(self.defending_goal_side(defending));
        let mut best: Option<(usize, f32)> = None;
        for (i, p) in self.teams[defending].players.iter().enumerate() {
            if !p.on_pitch || p.sent_off {
                continue;
            }
            // El arquero sobre su línea, entre los postes, no invade.
            let on_line = (p.pos.x - own_goal.x).abs() < 0.4
                && p.pos.y > mouth_min - 0.5
                && p.pos.y < mouth_max + 0.5;
            if on_line {
                continue;
            }
            let distance = p.pos.distance(spot);
            if distance < limit && best.map(|(_, d)| distance < d).unwrap_or(true) {
                best = Some((i, distance));
            }
        }
        best.map(|(i, _)| i)
    }

    /// Rearma el reinicio conservando la cuenta de retomas (para no colgar el
    /// partido si nadie respeta la distancia).
    fn retake_restart(&mut self, kind: RestartKind, team: usize, indirect: bool) {
        let retakes = self.restart_retakes + 1;
        let spot = self.ball.pos;
        if kind == RestartKind::FreeKick {
            self.begin_free_kick(team, spot, indirect);
        } else {
            self.begin_restart(kind, team, spot);
        }
        self.restart_retakes = retakes;
    }

    /// Procedimiento previo a un saque (Leyes 13-17): invasión del rival,
    /// foul throw o demora. Devuelve true si el saque no debe ejecutarse porque
    /// la jugada se rearmó o se sancionó.
    ///
    /// En el tiro libre se puede jugar rápido aunque el rival no se repliegue
    /// (Ley 13): ahí sólo se amonesta si está encima del balón. En córner y
    /// saque de arco la invasión se retoma.
    fn restart_procedure(&mut self, kind: RestartKind, team: usize, taker: usize) -> bool {
        if self.restart_retakes >= 2 {
            return false;
        }
        match kind {
            RestartKind::ThrowIn => {
                // Foul throw: los pies del ejecutor van en la línea o afuera
                // del campo (Ley 15). Si están adentro, lateral para el rival.
                let taker_pos = self.teams[team].players[taker].pos;
                if taker_pos.y > 0.25 && taker_pos.y < self.pitch.width - 0.25 {
                    self.retake_restart(RestartKind::ThrowIn, 1 - team, false);
                    return true;
                }
                // Rival a menos de 2 m: demora el reinicio (amarilla, Ley 12).
                if let Some(rival) = self.encroaching_rival(team, 2.0) {
                    self.show_card(1 - team, rival, CardDecision::Yellow, CardReason::Foul);
                    self.retake_restart(RestartKind::ThrowIn, team, false);
                    return true;
                }
            }
            RestartKind::Corner => {
                // Ley 17: si el rival invade los 9.15 m, el córner se repite.
                if self
                    .encroaching_rival(team, self.pitch.center_circle_radius - 0.2)
                    .is_some()
                {
                    self.retake_restart(RestartKind::Corner, team, false);
                    return true;
                }
            }
            RestartKind::GoalKick => {
                // Ley 16: el rival debe estar fuera del área hasta el saque.
                let side = self.defending_goal_side(team);
                let invaded = self.teams[1 - team].players.iter().any(|p| {
                    p.on_pitch && !p.sent_off && self.pitch.in_penalty_area(p.pos, side)
                });
                if invaded {
                    self.retake_restart(RestartKind::GoalKick, team, false);
                    return true;
                }
            }
            RestartKind::FreeKick => {
                // Tiro libre rápido: se deja jugar, pero el rival que se para
                // encima del balón demora el reinicio (amarilla, Ley 12).
                if let Some(rival) = self.encroaching_rival(team, 2.0) {
                    self.show_card(1 - team, rival, CardDecision::Yellow, CardReason::Foul);
                }
            }
            _ => {}
        }
        false
    }

    /// ¿Un rival está dentro del círculo central en el saque inicial? (Ley 8)
    fn kickoff_invaded(&self, team: usize) -> bool {
        self.teams[1 - team].players.iter().any(|p| {
            p.on_pitch
                && !p.sent_off
                && p.pos.distance(self.pitch.center()) < self.pitch.center_circle_radius - 0.3
        })
    }

    /// Ejecuta la pelota parada con los botones clásicos: `is_pass` elige el
    /// pase y el resto deja la acción principal (remate cerca del arco, centro
    /// lejos).
    fn take_set_piece(
        &mut self,
        kind: RestartKind,
        team: usize,
        taker: usize,
        aim: Vec2,
        power: f32,
        is_pass: bool,
    ) -> bool {
        let action = if is_pass {
            Some(SetPieceAction::Pass)
        } else {
            None
        };
        self.take_set_piece_inner(kind, team, taker, aim, power, action)
    }

    /// Ejecuta la pelota parada con una acción elegida de la lista de opciones
    /// ([`MatchEngine::set_piece_options`]): el remate directo al arco está
    /// disponible a cualquier distancia.
    fn take_set_piece_action(
        &mut self,
        kind: RestartKind,
        team: usize,
        taker: usize,
        aim: Vec2,
        power: f32,
        action: SetPieceAction,
    ) -> bool {
        self.take_set_piece_inner(kind, team, taker, aim, power, Some(action))
    }

    fn take_set_piece_inner(
        &mut self,
        kind: RestartKind,
        team: usize,
        taker: usize,
        aim: Vec2,
        power: f32,
        action: Option<SetPieceAction>,
    ) -> bool {
        // El pase corto (y el saque corto del arquero) comparten el camino de
        // pase; el resto de las acciones juega la pelota al frente.
        let is_pass = matches!(
            action,
            Some(SetPieceAction::Pass) | Some(SetPieceAction::ShortKick)
        );
        // Reglas de procedimiento del saque: si se rearma, no se ejecuta.
        if !matches!(kind, RestartKind::Penalty | RestartKind::Kickoff)
            && self.restart_procedure(kind, team, taker)
        {
            return false;
        }
        // Saque de arco, lateral y córner: no hay offside directo del reinicio.
        self.offside_exempt_kick = matches!(
            kind,
            RestartKind::ThrowIn | RestartKind::GoalKick | RestartKind::Corner
        );
        let owner = PlayerRef {
            team,
            player: taker,
        };
        let pos = self.teams[team].players[taker].pos;
        let goal = self.attacking_goal(team);
        let goal_side = geometry::attacking_goal(self.teams[team].attacking_dir);

        match kind {
            RestartKind::Penalty => {
                // Palo del arquero: lo eligió el humano o lo sortea la IA. Se
                // guarda para la atajada (misma geometría que la tanda).
                let keeper_team = 1 - team;
                let keeper = self.teams[keeper_team].goalkeeper_index();
                let human_keeper = !self.human_slots_for_team(keeper_team).is_empty();
                let dive = if human_keeper {
                    self.set_piece
                        .as_ref()
                        .map(|piece| piece.keeper_dive)
                        .unwrap_or(Vec2::ZERO)
                } else {
                    Vec2::new(0.0, self.rng.range_f32(-0.9, 0.9))
                };
                self.penalty_keeper_dive = dive;
                if let Some(k) = keeper {
                    self.teams[keeper_team].players[k].dive_timer = 0.45;
                }
                // Ley 14: la invasión del área y el adelantamiento del arquero
                // se juzgan en el instante del remate; el resultado se aplica
                // después, cuando se sabe si el balón entró.
                self.pending_penalty = Some(PendingPenalty {
                    team,
                    situation: self.penalty_situation_for(team, Some(taker)),
                    save_checked: false,
                });
                let distance = pos.distance(goal);
                let penalty_scale =
                    self.teams[team].players[taker].skills().penalty_spread_scale();
                if penalty_scale < 1.0 {
                    self.stats.skill_usage[team].record(PlayerSkill::PenaltySpecialist);
                }
                self.shoot_aimed_kind(
                    owner,
                    distance,
                    power,
                    aim.y.clamp(-1.0, 1.0),
                    ShotKind::Normal,
                    0.5 * penalty_scale,
                );
            }
            RestartKind::Corner => {
                // Punto de centro apuntado: el humano mueve el stick y la IA
                // apunta al centro del área.
                let aimed = Vec2::new(
                    match goal_side {
                        GoalSide::Left => 6.0,
                        GoalSide::Right => self.pitch.length - 6.0,
                    },
                    (self.pitch.width / 2.0 + aim.y.clamp(-1.0, 1.0) * 7.0)
                        .clamp(8.0, self.pitch.width - 8.0),
                );
                // Destinatario de la jugada preparada: el centro va a él
                // aunque haya otro cabeceador mejor ubicado.
                let play_target = self.play_cross_target(team);
                // El centro busca a un compañero que ataca el área: el más
                // cercano al punto apuntado y con mejor remate.
                let mut best: Option<(usize, f32)> = None;
                if play_target.is_none() {
                    for (i, mate) in self.teams[team].players.iter().enumerate() {
                        if i == taker
                            || !mate.on_pitch
                            || mate.sent_off
                            || mate.is_goalkeeper()
                            || !self.pitch.in_penalty_area(mate.pos, goal_side)
                        {
                            continue;
                        }
                        let score = -mate.pos.distance(aimed)
                            + mate.attributes.finishing as f32 * 0.04
                            + if mate.break_timer > 0.0 { 6.0 } else { 0.0 };
                        if best.map(|(_, s)| score > s).unwrap_or(true) {
                            best = Some((i, score));
                        }
                    }
                }
                let (target, receiver) = match play_target.or(best.map(|(i, _)| i)) {
                    Some(i) => {
                        let mate = &self.teams[team].players[i];
                        (
                            self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.25),
                            Some(i),
                        )
                    }
                    None => (aimed, None),
                };
                let distance = pos.distance(target);
                // Timing de la jugada: más anticipación, centro más colgado.
                let timing = self.active_play_timing(team);
                let apex =
                    ((2.8 + distance * 0.06) * (0.85 + timing * 0.30)).clamp(3.0, 5.8);
                self.arc_kick(owner, target, apex, true, receiver);
            }
            RestartKind::FreeKick => {
                let distance = pos.distance(goal);
                // Sin acción explícita se conserva el criterio de siempre:
                // remate cerca del arco y centro lejos.
                let action = action.unwrap_or(if distance < 32.0 {
                    SetPieceAction::Shot
                } else {
                    SetPieceAction::Cross
                });
                match action {
                    SetPieceAction::Pass => {
                        if let Some(receiver) = self.best_pass_option(team, taker, true) {
                            let mate_pos = self.teams[team].players[receiver].pos;
                            self.pass_to(owner, mate_pos, Some(receiver), true);
                        }
                    }
                    SetPieceAction::Shot => {
                        // Remate directo al arco: está siempre, también en un
                        // indirecto (donde el gol directo no vale pero la
                        // acción se ejecuta y se indica).
                        self.free_kick_shot(owner, distance, power, aim.y);
                    }
                    _ => {
                        let play_target = self.play_cross_target(team);
                        let target = match play_target {
                            Some(index) => {
                                let mate = &self.teams[team].players[index];
                                self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.25)
                            }
                            None => Vec2::new(
                                match goal_side {
                                    GoalSide::Left => 12.0,
                                    GoalSide::Right => self.pitch.length - 12.0,
                                },
                                (self.pitch.width / 2.0 + aim.y.clamp(-1.0, 1.0) * 8.0)
                                    .clamp(8.0, self.pitch.width - 8.0),
                            ),
                        };
                        self.arc_kick(owner, target, 5.5, true, play_target);
                    }
                }
            }
            RestartKind::ThrowIn => {
                // Lateral con las manos (Ley 15): el balón sale de las manos a
                // la altura de la cabeza y llega al campo como un lanzamiento.
                let mut target = match self.play_cross_target(team) {
                    Some(index) => self.pitch.clamp_to_pitch(self.teams[team].players[index].pos),
                    None => self.pitch.clamp_to_pitch(pos + aim * (12.0 + power * 18.0)),
                };
                // Tiene que entrar al campo: si el apuntado se va por la línea,
                // se corrige hacia adentro.
                if pos.y <= 0.5 {
                    target.y = target.y.max(2.0);
                } else if pos.y >= self.pitch.width - 0.5 {
                    target.y = target.y.min(self.pitch.width - 2.0);
                }
                self.throw_ball_in(owner, target, power);
            }
            RestartKind::GoalKick => {
                // El saque de arco es un despeje largo y elevado de verdad: la
                // IA no lo juega raso. Se busca un receptor adelantado y, si no
                // hay, se manda al espacio con arco. Un pase corto al pie deja
                // al arquero junto al balón: puede volver a tocarlo (doble
                // toque) y regalar un tiro libre indirecto dentro del área.
                let receiver = if is_pass {
                    self.best_pass_option(team, taker, true).filter(|i| {
                        self.teams[team].players[*i].pos.distance(pos) >= GOAL_KICK_MIN_DISTANCE
                    })
                } else {
                    None
                };
                let target = match receiver {
                    Some(i) => {
                        let mate = &self.teams[team].players[i];
                        self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.5)
                    }
                    None => self.pitch.clamp_to_pitch(pos + aim * (35.0 + power * 35.0)),
                };
                let distance = pos.distance(target);
                let apex = (4.0 + power * 3.0 + distance * 0.06).clamp(5.0, 11.0);
                self.arc_kick(owner, target, apex, true, receiver);
            }
            _ => {}
        }
        // La jugada preparada ya salió: arranca su fase extendida.
        if PlayKind::from_restart(kind).is_some() {
            self.mark_play_executed();
        }
        // El ejecutor queda marcado: si vuelve a tocar el balón antes que
        // cualquier otro, es doble toque (Leyes 13 a 17). Además, un tiro libre
        // indirecto sigue "virgen" hasta que otro lo toque: un gol directo no
        // valdría.
        self.restart_taker = Some(owner);
        self.indirect_untouched = self.free_kick_indirect;
        // Origen del reinicio: si el ejecutor convierte en su propia puerta sin
        // que otro toque el balón, la matriz de reinicios lo manda a córner.
        self.restart_origin = Some((kind, owner));
        // La exención vale sólo para el toque del reinicio.
        self.offside_exempt_kick = false;
        true
    }

    fn auto_take_set_piece(&mut self) {
        // La IA ejecuta: el cartel de la escena ya no tiene a quién esperar.
        self.restart_notice = 0.0;
        let Some((kind, team, taker, aimed)) = self
            .set_piece
            .as_ref()
            .map(|piece| (piece.kind, piece.team, piece.taker, piece.aim))
        else {
            return;
        };
        let goal = self.attacking_goal(team);
        let pos = self.teams[team].players[taker].pos;
        let (aim, power) = if kind == RestartKind::Penalty {
            // La IA ejecuta: elige un palo según la puntería del pateador. Si el
            // humano ya había apuntado, se respeta su dirección.
            let offset = if aimed.y.abs() > 0.05 {
                aimed.y.clamp(-0.95, 0.95)
            } else {
                let finishing = self.teams[team].players[taker].attributes.finishing as f32;
                let spread = (0.45 + finishing / 220.0).clamp(0.4, 0.9);
                self.rng.range_f32(-spread, spread)
            };
            (
                Vec2::new(self.teams[team].attacking_dir, offset),
                0.7 + self.rng.range_f32(0.0, 0.15),
            )
        } else {
            (
                (goal - pos).normalized_or(Vec2::X),
                0.6,
            )
        };
        let taken = self.take_set_piece(kind, team, taker, aim, power, false);
        self.set_piece = None;
        if taken {
            self.phase = MatchPhase::Playing;
        }
    }

    fn give_ball_to(&mut self, team: usize, player: usize) {
        self.ball.owner = Some(PlayerRef { team, player });
        self.ball.last_touch = Some(PlayerRef { team, player });
        self.ball.velocity = Vec2::ZERO;
        self.ball.height = 0.0;
        self.ball.vertical_velocity = 0.0;
        // Entrega directa al arquero (balón a tierra, reinicio): la recibe como
        // una toma con las manos. Una cesión se resuelve en update_possession,
        // que la baja al pie.
        if self.teams[team].players[player].is_goalkeeper() {
            self.keeper_holding_hands[team] = true;
        }
        self.teams[team].players[player].touches += 1;
    }

    // ---------------------------------------------------------------------
    // IA
    // ---------------------------------------------------------------------

    fn update_ai(&mut self, dt: f32) {
        for t in 0..2 {
            for p in self.teams[t].players.iter_mut() {
                p.action_cooldown = (p.action_cooldown - dt).max(0.0);
                p.tackle_cooldown = (p.tackle_cooldown - dt).max(0.0);
                p.run_timer = (p.run_timer - dt).max(0.0);
                p.break_timer = (p.break_timer - dt).max(0.0);
                p.kick_timer = (p.kick_timer - dt).max(0.0);
                p.burst_timer = (p.burst_timer - dt).max(0.0);
                p.jump_timer = (p.jump_timer - dt).max(0.0);
                p.dive_timer = (p.dive_timer - dt).max(0.0);
                p.slide_timer = (p.slide_timer - dt).max(0.0);
                p.decision_timer = (p.decision_timer - dt).max(0.0);
                p.close_control_timer = (p.close_control_timer - dt).max(0.0);
            }
        }
        for team in 0..2 {
            self.keeper_save_cooldown[team] = (self.keeper_save_cooldown[team] - dt).max(0.0);
        }
        // Resguardo del arco tras un córner: corre con el juego reanudado, no
        // durante la espera del saque.
        if matches!(self.phase, MatchPhase::Playing) {
            for guard in self.corner_guard.iter_mut() {
                *guard = (*guard - dt).max(0.0);
            }
        }
        // Control espacial del campo y reloj de histéresis de las intenciones
        // sin balón: la grilla se refresca 4 veces por segundo y cada
        // intención avanza un tick por paso del partido.
        self.refresh_pitch_control(dt);
        for team in 0..2 {
            for state in &self.off_ball_intents[team] {
                let mut value = state.get();
                value.tick();
                state.set(value);
            }
        }

        // Estado de las acciones que duran varios pasos (pared, segundo
        // jugador, liberación del arquero).
        self.tick_action_state(dt);
        // El pase en vuelo se sigue hasta que alguien lo controla.
        self.tick_pass_flight(dt);
        // Ventana de transición: se enfría con el reloj real.
        for value in self.transition.iter_mut() {
            *value = (*value - dt).max(0.0);
        }

        // Contexto de forma por equipo (inicio/ataque/defensa) con histéresis:
        // un rebote no cambia la forma y una reanudación la congela.
        let restarting = matches!(
            self.phase,
            MatchPhase::Kickoff { .. }
                | MatchPhase::Restart { .. }
                | MatchPhase::SetPiece { .. }
                | MatchPhase::Penalty { .. }
        );
        let possession_now = self.ball.owner.map(|owner| owner.team);
        for t in 0..2 {
            self.offball_context[t].update(dt, possession_now, t, restarting);
        }
        self.sync_formation_contexts(restarting);
        // Rearme defensivo: cierra la transición abierta por una pérdida en
        // cuanto el bloque vuelve a su forma (o vence la ventana).
        self.update_defensive_recovery(dt);

        // Un centro en vuelo caduca si nadie lo juega o si el balón ya tiene
        // dueño: la jugada terminó.
        if let Some(mut cross) = self.cross_flight {
            cross.timer -= dt;
            let side = geometry::attacking_goal(self.teams[cross.team].attacking_dir);
            let in_box = self.teams[cross.team]
                .players
                .iter()
                .filter(|p| {
                    p.on_pitch
                        && !p.sent_off
                        && !p.is_goalkeeper()
                        && self.pitch.in_penalty_area(p.pos, side)
                })
                .count() as u32;
            cross.max_box = cross.max_box.max(in_box);
            if cross.timer <= 0.0 || self.ball.owner.is_some() {
                self.stats.cross_box_runners[cross.team] += cross.max_box;
                self.cross_flight = None;
            } else {
                self.cross_flight = Some(cross);
            }
        }

        // El arquero no puede retener la pelota para siempre.
        self.update_keeper_hold(dt);

        let ball_pos = self.ball.pos;
        let possession = self.ball.owner.map(|o| o.team);
        // Transición de salida de la jugada preparada: se sostiene en el área
        // mientras se conserve la pelota en ataque, con histéresis y tope.
        self.update_play_transition(dt);
        // En un córner, los jugadores asignados sostienen su posición en el
        // área y se mueven con la jugada en vez de volver a la formación.
        let corner_plan = self
            .corner_progress()
            .map(|(team, progress)| self.corner_plan(team, progress))
            .or_else(|| self.play_attack_plan());

        let mut chaser = [None::<usize>; 2];
        for t in 0..2 {
            let mut best: Option<(usize, f32)> = None;
            let defending_side = self.defending_goal_side(t);
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                // El que acaba de patear no puede volver a tocar el balón: no
                // es el que persigue (el arquero tras su saque, sobre todo).
                if p.kick_timer > 0.0 {
                    continue;
                }
                if p.is_goalkeeper()
                    && !self.pitch.in_penalty_area(ball_pos, defending_side)
                {
                    continue;
                }
                let d = p.pos.distance_sq(ball_pos);
                if best.map(|(_, bd)| d < bd).unwrap_or(true) {
                    best = Some((i, d));
                }
            }
            chaser[t] = best.map(|(i, _)| i);
        }

        if let Some(owner) = self.ball.owner {
            // En una pelota parada el ejecutor espera la decisión del humano (o
            // el temporizador): la IA no debe jugarla por su cuenta.
            let human_owner = self.humans.iter().any(|human| {
                human
                    .as_ref()
                    .map(|h| h.team == owner.team && h.controlled == Some(owner.player))
                    .unwrap_or(false)
            });
            if !human_owner && self.set_piece.is_none() {
                self.owner_decision(owner, dt);
            }
        }

        let owner_ref = self.ball.owner;
        let pass_flight = self.pass_flight;
        let reactions = [
            self.difficulty_params(0).reaction,
            self.difficulty_params(1).reaction,
        ];
        for t in 0..2 {
            let count = self.teams[t].players.len();
            let press_factor = self.instructions(t).pressing.factor();
            for i in 0..count {
                if !self.teams[t].players[i].on_pitch || self.teams[t].players[i].sent_off {
                    continue;
                }
                // El dueño no re-evalúa su objetivo... salvo el arquero: su
                // objetivo con la pelota lo mantiene saliendo hacia la cancha,
                // y uno viejo (el que perseguía el balón cerca de su arco) lo
                // hacía caminar hacia adentro de su propio arco con la pelota.
                let owns_ball = owner_ref == Some(PlayerRef { team: t, player: i });
                let is_keeper = self.teams[t].players[i].is_goalkeeper();
                if owns_ball && !is_keeper {
                    continue;
                }
                // La reacción de la IA: no re-evalúa su objetivo en cada paso,
                // así una dificultad baja juega "un poco tarde".
                let refresh = self.teams[t].players[i].decision_timer <= 0.0;
                if refresh {
                    self.arm_break_run(t, i, possession, reactions[t]);
                }
                let corner_target = corner_plan.as_ref().and_then(|plan| {
                    plan.iter()
                        .find(|(plan_team, plan_player, _)| *plan_team == t && *plan_player == i)
                        .map(|(_, _, spot)| *spot)
                });
                let target = if owns_ball && is_keeper {
                    // Siempre fresco: no espera el temporizador de decisión.
                    self.keeper_target(t, i)
                } else if let Some(spot) = corner_target {
                    spot
                } else if refresh {
                    self.compute_target(t, i, chaser[t], possession)
                } else {
                    self.teams[t].players[i].target
                };
                let player = &mut self.teams[t].players[i];
                if refresh {
                    // El cansado reacciona y decide más tarde.
                    player.decision_timer = reactions[t].max(0.02)
                        * crate::fitness::decision_delay_factor(player.stamina);
                }
                player.target = target;
                let pressing = owner_ref.map(|o| o.team != t).unwrap_or(false);
                // El que presiona va a fondo, no trota detrás del rival.
                player.sprint = player.pos.distance(target) > 6.0
                    || (pressing && Some(i) == chaser[t])
                    || (pressing && player.pos.distance(ball_pos) < 12.0 * press_factor)
                    // El receptor del pase y el arquero que sale o se tira
                    // también van a fondo.
                    || pass_flight
                        .map(|pass| pass.team == t && pass.player == i)
                        .unwrap_or(false)
                    || (player.is_goalkeeper()
                        && (player.dive_timer > 0.0 || player.pos.distance(target) > 1.5));
            }
        }

        // El segundo jugador pedido por el humano va a presionar al portador.
        self.apply_second_press();

        // En una set piece, los rivales deben mantenerse a distancia.
        let set_piece_team = self.set_piece.as_ref().map(|piece| piece.team);
        if let Some(piece_team) = set_piece_team {
            let ball_pos = self.ball.pos;
            for t in 0..2 {
                if t == piece_team {
                    continue;
                }
                for player in self.teams[t].players.iter_mut() {
                    if player.on_pitch && !player.sent_off {
                        let distance = player.pos.distance(ball_pos);
                        if distance < 9.15 {
                            player.target = self.pitch.clamp_to_pitch(
                                ball_pos
                                    + (player.pos - ball_pos).normalized_or(Vec2::X) * 11.0,
                            );
                        }
                    }
                }
            }
        }

        if self.set_piece.is_none() {
            // Barrida en curso: se mide contra el balón (no sólo contra el
            // centro del portador) y puede jugar un balón suelto.
            self.resolve_slide_contacts();
            // Presión: el rival más cercano al que lleva la pelota va al quite;
            // el segundo cubre y no roba por mera proximidad. La presión y la
            // agresividad de entradas del Game Plan escalan la intensidad, y
            // con presión alta el segundo también puede doblar el quite.
            for t in 0..2 {
                let Some(owner) = self.ball.owner else { break };
                if owner.team == t {
                    continue;
                }
                let plan = self.instructions(t);
                let press_factor = plan.pressing.factor();
                let tackle_factor = 0.5 + plan.aggression_factor() * 1.1;
                let double_press = plan.pressing == PressingLevel::High;
                let rival_pos = self.teams[owner.team].players[owner.player].pos;
                let pressers = self.closest_players(t, rival_pos, if double_press { 3 } else { 2 });
                let params = self.difficulty_params(t);
                let in_box =
                    self.pitch.in_penalty_area(rival_pos, self.defending_goal_side(t));
                // Al arquero que tiene el balón en las manos no se le intenta
                // quitar: la IA no comete esa falta (el humano sí puede, y la
                // paga con tarjeta en `keeper_challenge_foul`).
                let keeper_holding = self.teams[owner.team].players[owner.player]
                    .is_goalkeeper()
                    && self.keeper_holding_hands[owner.team];
                for (rank, (index, distance)) in pressers.into_iter().enumerate() {
                    let is_keeper = self.teams[t].players[index].is_goalkeeper();
                    if is_keeper && !in_box {
                        continue;
                    }
                    if keeper_holding {
                        continue;
                    }
                    let can_tackle = rank == 0 || (rank == 1 && double_press);
                    if can_tackle && distance <= TACKLE_REACH {
                        // Intento de quite: probabilidad por segundo, no por paso.
                        let rate = (0.9 + params.aggression * 1.1)
                            * press_factor
                            * tackle_factor;
                        if self.rng.chance(rate * dt) {
                            self.try_tackle_committed(t, index, owner, distance < 1.3);
                        }
                    } else if rank == 0 && distance > 2.0 && distance < 5.5 && !in_box {
                        // Barrida cuando el rival se escapa y no se llega de pie.
                        let slide_rate =
                            0.15 * params.aggression * press_factor * tackle_factor;
                        let ready = self.teams[t].players[index].slide_timer <= 0.0
                            && self.teams[t].players[index].tackle_cooldown <= 0.0;
                        if ready && self.rng.chance(slide_rate * dt) {
                            let direction = (rival_pos - self.teams[t].players[index].pos)
                                .normalized_or(Vec2::X);
                            self.start_slide(t, index, direction, 0.55);
                            self.teams[t].players[index].tackle_cooldown = 0.8;
                        }
                    }
                }
            }
        }

        // Foto periódica de las métricas sin balón (no un conteo por paso).
        self.offball_sample = (self.offball_sample - dt).max(0.0);
        if self.offball_sample <= 0.0 {
            self.offball_sample = 2.0;
            self.sample_off_ball_metrics();
        }

        self.apply_human(dt);
    }

    /// Cuenta recuperaciones, contragolpes y roturas de la trampa, y envejece
    /// las ventanas tácticas. Se llama una vez por paso de juego real.
    fn track_tactical_events(&mut self, dt: f32) {
        for t in 0..2 {
            self.counter_timer[t] = (self.counter_timer[t] - dt).max(0.0);
            self.trap_broken[t] = (self.trap_broken[t] - dt).max(0.0);
        }
        let Some(owner) = self.ball.owner else {
            return;
        };
        let team = owner.team;
        if self.last_owner_team == Some(team) {
            return;
        }
        let first = self.last_owner_team.is_none();
        self.last_owner_team = Some(team);
        if first {
            // El saque inicial no es una recuperación.
            return;
        }
        // Transición: el que ganó el balón lanza el contragolpe y el que lo
        // perdió decide entre contra-presionar y replegarse según su plan.
        let loser = 1 - team;
        let loss_advance =
            (self.ball.pos.x - self.pitch.center().x) * self.teams[loser].attacking_dir;
        let mode = crate::transition::transition_mode(
            self.instructions(loser).pressing,
            loss_advance,
        );
        let counter_press = mode == crate::transition::TransitionMode::CounterPress;
        self.transition[team] = 2.5;
        self.transition[loser] = if counter_press { 2.5 } else { 0.0 };
        self.stats.recoveries[team] += 1;
        // Métricas del rearme defensivo: cuántos quedaron fuera de puesto y
        // cuántos adelantados respecto del balón al perder, y cuánto tarda el
        // bloque en ordenarse.
        let out_of_position = self.out_of_position_players(loser);
        let ahead_of_ball = self.players_ahead_of_ball(loser);
        let metrics = &mut self.stats.defensive_transitions[loser];
        metrics.losses += 1;
        metrics.out_of_position_at_loss += out_of_position;
        metrics.max_out_of_position = metrics.max_out_of_position.max(out_of_position);
        metrics.ahead_of_ball_at_loss += ahead_of_ball;
        metrics.max_ahead_of_ball = metrics.max_ahead_of_ball.max(ahead_of_ball);
        if counter_press {
            metrics.counter_presses += 1;
        }
        // Si había un rearme en curso del mismo equipo, la nueva pérdida lo
        // cierra sin éxito: el bloque no llegó a armarse en esa transición.
        if self.transition_defence[loser].active {
            self.close_unfinished_recovery(loser);
        }
        self.transition_defence[loser] = DefensiveRecovery {
            active: true,
            timer: REARM_WINDOW,
            hard_timer: REARM_HARD_WINDOW,
            started: self.real_time,
            counter_press,
            late: false,
        };
        // Contra-presión: si el que perdió el balón tiene gente cerca y su
        // plan lo permite, va a recuperarlo en vez de replegarse.
        let nearest_loser = self
            .closest_players(loser, self.ball.pos, 1)
            .first()
            .map(|(_, distance)| *distance)
            .unwrap_or(f32::MAX);
        if counter_press && nearest_loser < 12.0 {
            self.stats.off_ball.counter_presses[loser] += 1;
        }
        let dir = self.teams[team].attacking_dir;
        if (self.ball.pos.x - self.pitch.center().x) * dir > 0.0 {
            self.stats.high_recoveries[team] += 1;
        }
        if self.instructions(team).style == PlayingStyle::Counter {
            self.counter_timer[team] = 4.0;
        }
        // La trampa del rival: si un delantero recibió a espaldas de la línea,
        // la trampa se rompió y el atacante encara mano a mano.
        let rival = 1 - team;
        let p = &self.teams[team].players[owner.player];
        let attacker_behind = p.role == crate::ai::AiRole::Attacker || p.break_timer > 0.0;
        if attacker_behind && self.instructions(rival).offside_trap {
            let line = self.opponent_offside_line(team);
            if (self.ball.pos.x - line) * dir > 0.0 {
                self.stats.trap_breaks[rival] += 1;
                self.trap_broken[rival] = 1.0;
            }
        }
    }

    /// Métrica de avance por el centro: por cada paso con el balón dominado
    /// dentro del corredor central, suma los metros netos ganados hacia el arco
    /// rival. Cambiar de dueño (o salir del corredor) reinicia la referencia,
    /// así no se mezclan jugadas distintas.
    fn track_central_advance(&mut self) {
        let Some(owner) = self.ball.owner else {
            self.central_last = None;
            return;
        };
        if (self.ball.pos.y - self.pitch.center().y).abs() > CENTRAL_LANE_HALF_WIDTH {
            self.central_last = None;
            return;
        }
        let dir = self.teams[owner.team].attacking_dir;
        if let Some((team, last_x)) = self.central_last {
            if team == owner.team {
                let forward = (self.ball.pos.x - last_x) * dir;
                if forward > 0.0 {
                    self.stats.central_advance[owner.team] += forward;
                }
            }
        }
        self.central_last = Some((owner.team, self.ball.pos.x));
    }

    // ---------------------------------------------------------------------
    // Rearme defensivo tras la pérdida
    // ---------------------------------------------------------------------

    /// Lleva el seguimiento del rearme del bloque: cierra la transición cuando
    /// el equipo volvió a su forma, cuando venció el tope duro o cuando se
    /// abandona. Vencida la ventana no se deja de seguir: el rearme que llega
    /// tarde se registra como tardío en vez de darse por bueno.
    fn update_defensive_recovery(&mut self, dt: f32) {
        for team in 0..2 {
            let recovery = self.transition_defence[team];
            if !recovery.active {
                continue;
            }
            if self.block_rearmed(team) {
                let elapsed = (self.real_time - recovery.started).max(0.0);
                let metrics = &mut self.stats.defensive_transitions[team];
                if recovery.late {
                    metrics.late_rearms += 1;
                    metrics.late_rearm_seconds += elapsed;
                } else {
                    metrics.rearmed += 1;
                    metrics.rearm_seconds += elapsed;
                }
                self.transition_defence[team].active = false;
            } else if recovery.hard_timer <= dt {
                // Ni en el tope se armó el bloque: se abandona y queda la
                // métrica del problema, en vez de contarlo como rearme.
                self.stats.defensive_transitions[team].abandoned_rearms += 1;
                self.transition_defence[team].active = false;
            } else {
                let mut next = recovery;
                next.hard_timer = (recovery.hard_timer - dt).max(0.0);
                if recovery.timer <= dt {
                    if !recovery.late {
                        self.stats.defensive_transitions[team].failed_rearms += 1;
                        next.late = true;
                    }
                    next.timer = 0.0;
                } else {
                    next.timer = recovery.timer - dt;
                }
                self.transition_defence[team] = next;
            }
        }
    }

    /// Cierra un rearme en curso que no llegó a completarse (por ejemplo porque
    /// el equipo volvió a perder el balón antes de rearmar).
    fn close_unfinished_recovery(&mut self, team: usize) {
        let recovery = self.transition_defence[team];
        if !recovery.active {
            return;
        }
        let metrics = &mut self.stats.defensive_transitions[team];
        if recovery.late {
            metrics.abandoned_rearms += 1;
        } else {
            metrics.failed_rearms += 1;
        }
        self.transition_defence[team].active = false;
    }

    /// Puesto defensivo de un jugador: su base de formación coordinada con la
    /// altura del bloque. Es la referencia para medir si está fuera de puesto.
    fn defensive_slot(&self, team: usize, index: usize) -> Vec2 {
        let player = &self.teams[team].players[index];
        let base = self.tactical_base(team, player, false);
        // En el rearme el bloque se cierra con más urgencia que en defensa
        // posicional: respeta las distancias entre líneas.
        self.coordinate_defending_block_with_urgency(team, index, base, 1.6)
    }

    /// Jugadores de campo que quedaron más lejos que la tolerancia de rearme
    /// respecto de su puesto defensivo.
    fn out_of_position_players(&self, team: usize) -> u32 {
        self.teams[team]
            .on_pitch_indices()
            .into_iter()
            .filter(|index| !self.teams[team].players[*index].is_goalkeeper())
            .filter(|index| {
                let pos = self.teams[team].players[*index].pos;
                let slot = self.defensive_slot(team, *index);
                crate::transition::excess_distance(
                    pos,
                    slot,
                    crate::transition::REARM_TOLERANCE,
                ) > 0.0
            })
            .count() as u32
    }

    /// Jugadores de campo adelantados respecto del balón (más de 2 m hacia el
    /// arco rival): son los que se sumaron al ataque y tienen que volver.
    fn players_ahead_of_ball(&self, team: usize) -> u32 {
        let dir = self.teams[team].attacking_dir;
        let ball_advance = self.ball.pos.x * dir;
        self.teams[team]
            .on_pitch_indices()
            .into_iter()
            .filter(|index| !self.teams[team].players[*index].is_goalkeeper())
            .filter(|index| self.teams[team].players[*index].pos.x * dir > ball_advance + 2.0)
            .count() as u32
    }

    /// ¿El bloque defensivo ya está armado? Los que contra-presionan no
    /// cuentan: están yendo al balón a propósito.
    fn block_rearmed(&self, team: usize) -> bool {
        let mut outfield = 0u32;
        for index in self.teams[team].on_pitch_indices() {
            if self.teams[team].players[index].is_goalkeeper() {
                continue;
            }
            outfield += 1;
            if self.is_counter_presser(team, index) {
                continue;
            }
            let pos = self.teams[team].players[index].pos;
            let slot = self.defensive_slot(team, index);
            if crate::transition::excess_distance(pos, slot, crate::transition::REARM_TOLERANCE)
                > 0.0
            {
                return false;
            }
        }
        outfield > 0
    }

    /// ¿Este jugador es de los que salen a contra-presionar en la transición?
    fn is_counter_presser(&self, team: usize, index: usize) -> bool {
        if !self.transition_defence[team].counter_press {
            return false;
        }
        // La contra-presión dura la ventana de transición: agotada, todos
        // vuelven al bloque.
        if self.transition[team] <= 0.0 {
            return false;
        }
        if self.teams[team].players[index].is_goalkeeper() {
            return false;
        }
        // Sin piernas no se contra-presiona: el cansado cubre y repliega.
        if self.teams[team].players[index].stamina < COUNTER_PRESS_MIN_STAMINA {
            return false;
        }
        let limit =
            crate::transition::counter_press_limit(self.instructions(team).pressing);
        if limit == 0 {
            return false;
        }
        let mut closest: Vec<usize> = self
            .closest_players(team, self.ball.pos, limit + 2)
            .into_iter()
            .map(|(index, _)| index)
            .filter(|index| !self.teams[team].players[*index].is_goalkeeper())
            .collect();
        closest.truncate(limit);
        closest.contains(&index)
    }

    /// Objetivo de un jugador durante el rearme: contra-presionar si el plan lo
    /// pide y le toca, o volver al puesto defensivo sin perseguir la jugada.
    fn recovery_target(
        &self,
        team: usize,
        index: usize,
        chaser: Option<usize>,
    ) -> Option<Vec2> {
        let recovery = self.transition_defence[team];
        if !recovery.active {
            return None;
        }
        if self.teams[team].players[index].is_goalkeeper() {
            return Some(self.keeper_target(team, index));
        }
        let slot = self.defensive_slot(team, index);
        if self.is_counter_presser(team, index) {
            let decision = offball::defence_decision(&self.defence_off_ball_input(
                team, index, slot, chaser,
            ));
            if decision.intent == offball::DefenceIntent::CounterPress {
                return Some(self.pitch.clamp_to_pitch(
                    slot.lerp(decision.target, decision.weight.max(0.55)),
                ));
            }
        }
        // Repliegue: se vuelve al puesto. El perseguidor que no contra-presiona
        // contiene (retrasa) en vez de tirarse a robar y dejar la espalda libre.
        let mut target = slot;
        if Some(index) == chaser {
            if let Some(owner) = self.ball.owner {
                let carrier = self.teams[owner.team].players[owner.player].pos;
                let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
                let contain = carrier
                    + (own_goal - carrier).normalized_or(-Vec2::new(
                        self.teams[team].attacking_dir,
                        0.0,
                    )) * 2.2;
                target = slot.lerp(contain, 0.3);
            }
        }
        Some(self.pitch.clamp_to_pitch(target))
    }

    /// Mantiene al árbitro a distancia reglamentaria del balón aunque la
    /// jugada se le venga encima entre dos actualizaciones de su movimiento.
    fn keep_referee_clear(&mut self) {
        let ball = self.ball.pos;
        if self.referee.distance(ball) >= 2.4 {
            return;
        }
        let away = (self.referee - ball).normalized_or(Vec2::Y);
        let mut spot = self.pitch.clamp_to_pitch(ball + away * 2.6);
        if spot.distance(ball) < 2.4 {
            // Pegado a la banda: se corre hacia adentro de la cancha.
            let inward = (self.pitch.center() - ball).normalized_or(Vec2::X);
            spot = self.pitch.clamp_to_pitch(ball + inward * 2.6);
        }
        if spot.distance(ball) >= 2.4 {
            self.referee = spot;
            self.referee_facing = (ball - spot).normalized_or(self.referee_facing);
        }
    }

    /// Arma un arranque al espacio de un delantero cuando su equipo tiene el
    /// balón cerca de la línea. El timing no es perfecto: a veces arranca antes
    /// de tiempo y queda adelantado (riesgo de offside), otras espera atrás.
    fn arm_break_run(
        &mut self,
        team: usize,
        index: usize,
        possession: Option<usize>,
        interval: f32,
    ) {
        let effects = self.off_ball_effects(team, index);
        let countering = self.offball_context[team].counter_active();
        let p = &self.teams[team].players[index];
        // Un delantero siempre puede romper; un volante se suma a la ruptura en
        // la ventana de contra si su desmarque es bueno: es el relevo que llega.
        let can_break = !p.is_goalkeeper()
            && (p.role == crate::ai::AiRole::Attacker
                || (countering
                    && p.role == crate::ai::AiRole::Midfielder
                    && effects.run_frequency > 0.55));
        if !can_break {
            self.teams[team].players[index].break_timer = 0.0;
            return;
        }
        match possession {
            Some(t) if t == team => {}
            // El rival tiene el balón: se terminó la corrida.
            Some(_) => {
                self.teams[team].players[index].break_timer = 0.0;
                return;
            }
            // Balón en el aire tras un pase: la corrida sigue hasta el balón.
            None => return,
        }
        if p.break_timer > 0.0 || p.injury >= 2 {
            return;
        }
        let dir = self.teams[team].attacking_dir;
        let line = self.opponent_offside_line(team);
        let relative = (p.pos.x - line) * dir;
        // Sólo tiene sentido cerca de la línea y con el balón adelante.
        if !(-28.0..=12.0).contains(&relative) {
            return;
        }
        if (self.ball.pos.x - self.pitch.center().x) * dir <= 0.0 {
            return;
        }
        // Cuánto tarda en llegar a la línea: la ventana dura hasta pasar la
        // línea y quedarse ahí un rato. Así el timing puede fallar.
        let to_line = ((line - p.pos.x) * dir).max(0.0);
        let speed = p.effective_speed().max(1.0);
        let params = self.difficulty_params(team);
        // El estilo cambia las ganas de arrancar: el contragolpe vive del
        // desmarque (más aún en la ventana tras recuperar) y la posesión
        // prefiere apoyar antes que romper.
        let style = match self.instructions(team).style {
            PlayingStyle::Counter if self.counter_timer[team] > 0.0 => 1.4,
            PlayingStyle::Counter => 1.15,
            PlayingStyle::Possession => 0.9,
            PlayingStyle::Balanced => 1.0,
        };
        // Probabilidad por segundo, escalada por el intervalo de decisión.
        // La transición (recién recuperado el balón) anima a romper la línea,
        // pero con mesura: arrancar de más regala offsides.
        let transition = if self.transition[team] > 0.0 { 1.15 } else { 1.0 };
        // El desmarque propio también pesa: el que lee el juego y tiene piernas
        // arranca más que el que no.
        // La frecuencia de desmarque del jugador ya pesa en `attack_decision`
        // (profundidad y peso de la corrida): acá se mantiene la probabilidad
        // histórica para no romper el equilibrio del partido.
        let risk = (0.35 + params.off_ball * 0.45) * style * transition;
        if !self.rng.chance((risk * interval).clamp(0.0, 0.5)) {
            return;
        }
        // Error de timing: margen positivo = arrancó antes de tiempo. La
        // disciplina de línea (concentración + visión) acota el error: el flojo
        // arranca a ciegas y regala offsides; el bueno espera habilitado.
        let jitter = self.rng.range_f32(-2.0, 1.0);
        let margin = jitter * (1.0 - effects.offside_discipline).max(0.15)
            - effects.offside_discipline * 0.5;
        let window = (to_line / speed + self.rng.range_f32(0.9, 2.2)).clamp(1.0, 5.5);
        let p = &mut self.teams[team].players[index];
        p.break_line = margin;
        p.break_timer = window;
        if margin <= 0.0 {
            self.stats.off_ball.offsides_avoided[team] += 1;
        } else {
            self.stats.off_ball.risky_runs[team] += 1;
        }
    }

    // ------------------------------------------------------------------
    // IA sin balón: habilidades del jugador y decisiones
    // ------------------------------------------------------------------

    /// Efectos de comportamiento sin balón derivados de los atributos de un
    /// jugador (ver [`crate::offball::AttributeEffects`]).
    fn off_ball_effects(&self, team: usize, index: usize) -> AttributeEffects {
        let player = &self.teams[team].players[index];
        let mut effects = AttributeEffects::from_attributes(&player.attributes);
        // Habilidades del jugador: se suman a los rasgos derivados de atributos.
        let skills = player.skills();
        effects.anticipation = (effects.anticipation + skills.anticipation_bonus()).clamp(0.0, 1.0);
        effects.mark_reaction =
            (effects.mark_reaction + skills.mark_reaction_bonus()).clamp(0.0, 1.0);
        effects.intercept_reach += skills.intercept_reach_bonus();
        effects.mark_gap *= skills.mark_gap_scale();
        // Aura de líder: los compañeros cercanos con `Leader` mejoran la lectura,
        // la cobertura y la sincronía de línea.
        let aura = self.leader_aura(team, index);
        if aura > 0.0 {
            effects.anticipation = (effects.anticipation + aura * 0.06).clamp(0.0, 1.0);
            effects.cover_quality = (effects.cover_quality + aura * 0.05).clamp(0.0, 1.0);
            effects.line_coordination =
                (effects.line_coordination + aura * 0.08).clamp(0.0, 1.0);
        }
        effects
    }

    /// Aura de liderazgo (0..1) que recibe un jugador de sus compañeros en
    /// cancha: la más fuerte de las que estén a [`crate::skills::LEADER_RADIUS_M`].
    fn leader_aura(&self, team: usize, index: usize) -> f32 {
        let me = &self.teams[team].players[index];
        let mut aura: f32 = 0.0;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == index || !mate.on_pitch || mate.sent_off {
                continue;
            }
            let distance = me.pos.distance(mate.pos);
            aura = aura.max(mate.skills().leader_aura(distance));
        }
        aura
    }

    /// Sincronía media de la línea defensiva de un equipo (0..1): trabajo en
    /// equipo, concentración y posicionamiento de sus jugadores de campo.
    fn team_line_coordination(&self, team: usize) -> f32 {
        let mut total = 0.0;
        let mut count = 0u32;
        for (_, player) in self.teams[team].on_pitch() {
            if player.is_goalkeeper() {
                continue;
            }
            total += AttributeEffects::from_attributes(&player.attributes).line_coordination;
            count += 1;
        }
        if count == 0 {
            0.5
        } else {
            total / count as f32
        }
    }

    /// Enlace para el tercer hombre: compañero entre el portador y este jugador,
    /// más cerca del portador y con un carril razonable.
    fn third_man_link(&self, team: usize, index: usize, carrier: Vec2) -> Option<Vec2> {
        let me = self.teams[team].players[index].pos;
        let segment = me - carrier;
        let length_sq = segment.length_sq();
        if length_sq < 4.0 {
            return None;
        }
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == index || !mate.on_pitch || mate.sent_off || mate.is_goalkeeper() {
                continue;
            }
            // Entre el portador y yo: proyección dentro del segmento.
            let t = (mate.pos - carrier).dot(segment) / length_sq;
            if !(0.12..0.92).contains(&t) {
                continue;
            }
            // No sirve un enlace que está lejísimos del carril.
            let lateral = (mate.pos - (carrier + segment * t)).length();
            if lateral > 7.0 {
                continue;
            }
            let score = mate.pos.distance(carrier) + lateral;
            if best.map(|(_, b)| score < b).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        best.map(|(i, _)| self.teams[team].players[i].pos)
    }

    /// Entrada del selector de ataque sin balón para un jugador.
    fn attack_off_ball_input(
        &self,
        team: usize,
        index: usize,
        carrier: Vec2,
        base: Vec2,
    ) -> offball::AttackInput {
        let player = &self.teams[team].players[index];
        let offside_line = self.offside_line(team);
        let carrier_pressure = self.nearest_opponent_distance(team, carrier);
        let pass_speed = Self::pass_speed_for(player.pos.distance(carrier));
        let defenders = self.defender_shadows(team);
        let raw_shadow =
            spatial::pass_lane_openness(carrier, player.pos, pass_speed, &defenders);
        // El control espacial rival sobre el punto medio del carril agrava la
        // sombra: no es lo mismo un rival lejos que uno que domina la zona.
        let midpoint = (carrier + player.pos) * 0.5;
        let lane_shadow =
            raw_shadow * (1.0 - self.pitch_control.control(midpoint, 1 - team) * 0.3);
        let shifted = offball::shift_target_off_shadow(
            carrier,
            player.pos,
            &defenders,
            0.45,
            pass_speed,
        );
        offball::AttackInput {
            pos: player.pos,
            base,
            ball: self.ball.pos,
            carrier,
            pitch: self.pitch,
            dir: self.teams[team].attacking_dir,
            offside_line,
            marker: self.nearest_opponent(team, player.pos).map(|rival| rival.pos),
            support_rank: self.support_rank(team, index, carrier),
            lane_clear: self.pass_lane_clear(team, carrier, player.pos),
            third_man: self.third_man_link(team, index, carrier),
            role: player.role,
            joiner: self.is_attack_joiner(team, index),
            context: self.offball_context[team].context,
            countering: self.offball_context[team].counter_active(),
            instructions: self.instructions(team),
            effects: self.off_ball_effects(team, index),
            stamina: player.stamina,
            lane_shadow,
            lane_shift: shifted - player.pos,
            carrier_pressure,
            space_behind_line: self.space_behind_line(team, player.pos, offside_line),
            central_lateral_gap: self.central_lateral_gap(team, player.pos),
            pitch_space: self.pitch_control.space_score(player.pos, team),
            fix_break_bonus: self.fix_break_bonus(team, index, carrier),
        }
    }

    /// Entrada del selector de defensa sin balón para un jugador.
    fn defence_off_ball_input(
        &self,
        team: usize,
        index: usize,
        base: Vec2,
        chaser: Option<usize>,
    ) -> offball::DefenceInput {
        let player = &self.teams[team].players[index];
        let mark = self
            .marking_target(team, index, base)
            .map(|rival| offball::MarkInfo {
                pos: rival.pos,
                vel: rival.vel,
                run_timer: rival.run_timer,
            });
        // Puesto dentro del bloque defensivo, no entre los once: un delantero
        // que sale a presionar no es el que cubre. El segundo hombre del bloque
        // (defensas y volantes) es el que hace la cobertura.
        let cover_rank = self
            .closest_players(team, self.ball.pos, 11)
            .iter()
            .filter(|(i, _)| {
                let p = &self.teams[team].players[*i];
                !p.is_goalkeeper() && p.role != crate::ai::AiRole::Attacker
            })
            .position(|(i, _)| *i == index);
        offball::DefenceInput {
            pos: player.pos,
            base,
            ball: self.ball.pos,
            carrier: self
                .ball
                .owner
                .map(|owner| self.teams[owner.team].players[owner.player].pos),
            own_goal: self.pitch.goal_center(self.defending_goal_side(team)),
            dir: self.teams[team].attacking_dir,
            // La línea que sostiene el equipo es su propio segundo último
            // defensor: la misma que el rival intenta romper.
            offside_line: self.opponent_offside_line(1 - team),
            mark,
            cover_rank,
            is_chaser: chaser == Some(index),
            context: self.offball_context[team].context,
            counter_pressing: self.offball_context[team].counter_active(),
            instructions: self.instructions(team),
            effects: self.off_ball_effects(team, index),
            stamina: player.stamina,
            role: player.role,
        }
    }

    /// Foto periódica de las métricas de la IA sin balón: opciones de pase del
    /// equipo con balón, tercer hombre disponible, arrastres de marca y
    /// coberturas. Se muestrea cada dos segundos para que los números sean
    /// comparables entre partidos (no es un conteo por paso).
    fn sample_off_ball_metrics(&mut self) {
        let possession = self.ball.owner.map(|owner| owner.team);
        let mut pass_options = [0u32; 2];
        let mut third_man = [0u32; 2];
        let mut drags = [0u32; 2];
        let mut covers = [0u32; 2];
        let mut retreats = [0u32; 2];
        for team in 0..2 {
            let indices: Vec<usize> = self.teams[team].on_pitch_indices();
            match possession {
                Some(owner) if owner == team => {
                    let Some(carrier_index) = self.ball.owner.map(|owner| owner.player) else {
                        continue;
                    };
                    let carrier = self.teams[team].players[carrier_index].pos;
                    pass_options[team] = positioning::pass_options(
                        &self.teams[team],
                        &self.teams[1 - team],
                        carrier_index,
                        30.0,
                    ) as u32;
                    for index in indices {
                        if index == carrier_index
                            || self.teams[team].players[index].is_goalkeeper()
                        {
                            continue;
                        }
                        let base = {
                            let player = &self.teams[team].players[index];
                            self.tactical_base(team, player, true)
                        };
                        let decision = offball::attack_decision(&self.attack_off_ball_input(
                            team, index, carrier, base,
                        ));
                        match decision.intent {
                            offball::AttackIntent::ThirdMan => third_man[team] += 1,
                            offball::AttackIntent::DragMarker => drags[team] += 1,
                            _ => {}
                        }
                    }
                }
                Some(_) => {
                    let chaser = self
                        .closest_players(team, self.ball.pos, 1)
                        .first()
                        .map(|(index, _)| *index);
                    for index in indices {
                        if self.teams[team].players[index].is_goalkeeper() {
                            continue;
                        }
                        let base = {
                            let player = &self.teams[team].players[index];
                            self.tactical_base(team, player, false)
                        };
                        let decision = offball::defence_decision(
                            &self.defence_off_ball_input(team, index, base, chaser),
                        );
                        match decision.intent {
                            offball::DefenceIntent::Cover => covers[team] += 1,
                            offball::DefenceIntent::Retreat => retreats[team] += 1,
                            _ => {}
                        }
                    }
                }
                None => {}
            }
        }
        for team in 0..2 {
            self.stats.off_ball.pass_options[team] += pass_options[team];
            self.stats.off_ball.third_man_options[team] += third_man[team];
            self.stats.off_ball.drag_markers[team] += drags[team];
            self.stats.off_ball.covers[team] += covers[team];
            self.stats.off_ball.retreats[team] += retreats[team];
        }
    }

    fn compute_target(
        &self,
        team: usize,
        index: usize,
        chaser: Option<usize>,
        possession: Option<usize>,
    ) -> Vec2 {
        let p = &self.teams[team].players[index];
        let dir = self.teams[team].attacking_dir;
        let ball = self.ball.pos;

        if p.is_goalkeeper() {
            return self.keeper_target(team, index);
        }

        let has_possession = possession == Some(team);
        // Pase en vuelo hacia este jugador: va al encuentro del balón en vez
        // de seguir su corrida y desentenderse de la jugada.
        if let Some(target) = self.receiver_target(team, index) {
            return target;
        }
        // Un delantero que arrancó va a buscar el balón filtrado, aunque no sea
        // el más cercano: la corrida es suya.
        if p.break_timer > 0.0 && self.ball.owner.is_none() {
            let toward = (ball - p.pos).dot(Vec2::new(dir, 0.0)) > 0.0;
            if toward && p.pos.distance(ball) < 24.0 {
                return self.pitch.clamp_to_pitch(self.intercept_point(p.pos, p.effective_speed()));
            }
        }
        let mut base = self.tactical_base(team, p, has_possession);
        // Coordinación de la línea con el balón: el bloque sin balón acompaña la
        // altura de la jugada (ni clavado atrás ni colgado en ataque) y el que
        // tiene el balón no adelanta la defensa más allá de la pelota. Con el
        // balón suelto se coordina sólo si hay una transición abierta: el
        // rearme no es excusa para que el bloque quede partido.
        if has_possession {
            base = self.coordinate_attacking_line(team, index, base);
        } else if possession.is_some() || self.transition_defence[team].active {
            base = self.coordinate_defending_block(team, index, base);
        }

        // Rearme tras una pérdida: los que se habían sumado vuelven a su puesto
        // (o contra-presionan, si el plan lo pide) y el bloque se cierra
        // respetando las distancias entre líneas.
        if !has_possession {
            if let Some(target) = self.recovery_target(team, index, chaser) {
                return target;
            }
        }

        if Some(index) == chaser {
            if has_possession {
                return self.pitch.clamp_to_pitch(ball - Vec2::new(dir * 4.0, 0.0));
            }
            // Árbol de decisión del que encara al portador rival: presionar,
            // contener o replegar (ver `crate::decisions::press_choice`).
            if let Some(owner) = self.ball.owner {
                let carrier = self.teams[owner.team].players[owner.player].pos;
                let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
                let to_goal = (own_goal - carrier).normalized_or(-Vec2::new(dir, 0.0));
                let carrier_to_goal = carrier.distance(own_goal);
                // Compañeros entre el portador y nuestro arco: la cobertura.
                let cover_behind = self.teams[team]
                    .players
                    .iter()
                    .enumerate()
                    .filter(|(i, q)| {
                        *i != index
                            && q.on_pitch
                            && !q.sent_off
                            && !q.is_goalkeeper()
                            && (q.pos - carrier).dot(to_goal) > 0.5
                            && (q.pos - carrier).length() < carrier_to_goal
                    })
                    .count();
                let choice = crate::decisions::press_choice(
                    p.pos.distance(carrier),
                    carrier_to_goal,
                    cover_behind,
                    self.pitch.in_penalty_area(carrier, self.defending_goal_side(team)),
                    self.instructions(team).pressing.factor(),
                    p.stamina,
                );
                match choice {
                    crate::decisions::PressChoice::Contain => {
                        // Jockey: del lado del arco, a un paso del portador,
                        // sin tirarse a robar.
                        return self.pitch.clamp_to_pitch(carrier + to_goal * 1.7);
                    }
                    crate::decisions::PressChoice::Recover => {
                        return self.pitch.clamp_to_pitch(base);
                    }
                    crate::decisions::PressChoice::Press => {}
                }
            }
            // Anticipación: a menor dificultad, persigue la pelota donde está
            // en vez de interceptar su trayectoria.
            let point = self.intercept_point(p.pos, p.effective_speed());
            let anticipation = (self.difficulty_params(team).anticipation
                * self.emotion_factor(team, EmotionAspect::Anticipation))
            .clamp(0.25, 1.0);
            let mut target = ball.lerp(point, anticipation);
            // De cerca, corta la salida hacia el arco en vez de perseguir la
            // pelota: el rival tiene que ir hacia el arco para progresar.
            if let Some(owner) = self.ball.owner {
                let carrier = self.teams[owner.team].players[owner.player].pos;
                if p.pos.distance(carrier) < 6.0 {
                    let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
                    let block = carrier
                        + (own_goal - carrier).normalized_or(-Vec2::new(dir, 0.0)) * 0.8;
                    target = target.lerp(block, 0.6);
                }
            }
            return self.pitch.clamp_to_pitch(target);
        }

        // Contra-presión: el equipo acaba de perder el balón y los más cercanos
        // van a cerrar la salida en vez de volver trotando. Sólo los primeros
        // del bloque: si todos abandonan su puesto, la contra rival es un tramite.
        if !has_possession && possession.is_some() && self.offball_context[team].counter_active()
        {
            let among_first = self
                .closest_players(team, self.ball.pos, 3)
                .iter()
                .any(|(i, _)| *i == index);
            if among_first && p.pos.distance(ball) < 14.0 {
                let decision = offball::defence_decision(&self.defence_off_ball_input(
                    team, index, base, chaser,
                ));
                if decision.intent == offball::DefenceIntent::CounterPress {
                    return self.pitch.clamp_to_pitch(base.lerp(decision.target, decision.weight));
                }
            }
        }

        // Presión coordinada: con presión alta el segundo más cercano ya no
        // dobla a lo bruto sobre el portador: corta su mejor opción de pase.
        if !has_possession && possession.is_some() {
            if let Some(owner) = self.ball.owner {
                let carrier = self.teams[owner.team].players[owner.player].pos;
                let second = self.closest_players(team, carrier, 2);
                let is_second = second.get(1).map(|(i, _)| *i == index).unwrap_or(false);
                let high = self.instructions(team).pressing == PressingLevel::High;
                if is_second && high {
                    // Se para en la línea portador-receptor, más cerca del
                    // portador: corta el pase sin abandonar la cobertura.
                    if let Some(option) = self.best_pass_option(owner.team, owner.player, true) {
                        let option_pos = self.teams[owner.team].players[option].pos;
                        // No más de 3 m del portador: sigue siendo presión.
                        let cut = carrier
                            + (option_pos - carrier).normalized_or(-Vec2::new(dir, 0.0)) * 3.0;
                        return self.pitch.clamp_to_pitch(cut);
                    }
                    let side = if p.pos.y >= carrier.y { 1.0 } else { -1.0 };
                    let spot = carrier + Vec2::new(-dir * 1.0, side * 1.2);
                    return self.pitch.clamp_to_pitch(spot);
                }
            }
        }

        // Centro en vuelo: los compañeros atacan el balón. El más cercano al
        // punto de caída va al balón, el siguiente ocupa el primer palo y un
        // tercero el segundo. Nadie se vuelve a su puesto con el centro en el
        // aire: la jugada se sostiene hasta el toque.
        if let Some(cross) = self.cross_flight {
            if cross.team == team && self.ball.owner.is_none() && !p.is_goalkeeper() {
                // Un centro aéreo se ataca donde va a caer; uno raso, en el
                // punto al que se jugó.
                let landing = if self.ball.is_airborne() {
                    self.ball_landing_point()
                } else {
                    cross.target
                };
                let goal = self.attacking_goal(team);
                if index == cross.kicker {
                    // El que centró acompaña por si hay rebote.
                    return self.pitch.clamp_to_pitch(Vec2::new(goal.x - dir * 16.0, landing.y));
                }
                let mut candidates: Vec<(usize, f32)> = self.teams[team]
                    .players
                    .iter()
                    .enumerate()
                    .filter(|(i, q)| {
                        // Atacan el centro los de arriba, no la línea
                        // defensiva (que debe sostener el contraataque rival).
                        *i != cross.kicker
                            && q.on_pitch
                            && !q.sent_off
                            && !q.is_goalkeeper()
                            && q.role != crate::ai::AiRole::Defender
                    })
                    .map(|(i, q)| (i, q.pos.distance(landing)))
                    .collect();
                candidates.sort_by(|a, b| {
                    a.1.partial_cmp(&b.1)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(a.0.cmp(&b.0))
                });
                if let Some(rank) = candidates.iter().position(|(i, _)| *i == index) {
                    let near_sign = if landing.y >= goal.y { 1.0 } else { -1.0 };
                    let target = match rank {
                        0 => Some(landing),
                        1 => Some(Vec2::new(goal.x - dir * 5.0, goal.y + near_sign * 3.0)),
                        2 => Some(Vec2::new(goal.x - dir * 8.0, goal.y - near_sign * 5.0)),
                        _ => None,
                    };
                    if let Some(target) = target {
                        return self.pitch.clamp_to_pitch(target);
                    }
                }
            }
        }

        if has_possession {
            let carrier = self
                .ball
                .owner
                .map(|o| self.teams[o.team].players[o.player].pos)
                .unwrap_or(ball);
            let carrier_pressure = self.nearest_opponent_distance(team, carrier);
            let ball_shift = Vec2::new(
                (ball.x - self.pitch.center().x) * 0.30,
                (ball.y - self.pitch.center().y) * 0.25,
            );
            let mut target = base + ball_shift;
            // Estilo: la posesión juega más junto al portador; el contragolpe
            // estira el equipo para atacar el espacio.
            let plan = self.instructions(team);
            target += Vec2::new(
                match plan.style {
                    PlayingStyle::Possession => -2.0,
                    PlayingStyle::Balanced => 0.0,
                    PlayingStyle::Counter => 3.0,
                } * dir,
                0.0,
            );
            // Apoyo: ni amontonado sobre el que tiene la pelota ni lejos.
            let off_ball = self.difficulty_params(team).off_ball.max(0.2);
            let to_carrier = carrier - p.pos;
            let dist_to_carrier = to_carrier.length();
            // Apoyo estructurado: los dos compañeros más cercanos ofrecen
            // opciones reales (en línea de pase limpia) en vez de correr todos
            // hacia adelante. El primero juega de salida segura; el segundo,
            // de progresión.
            let mut support_added = false;
            if let Some(rank) = self.support_rank(team, index, carrier) {
                if rank < 2 && dist_to_carrier < 32.0 {
                    if let Some(spot) = self.support_spot(team, index, carrier, rank) {
                        // El primer apoyo se compromete más: es la salida.
                        let weight = if rank == 0 {
                            (0.45 + off_ball * 0.35).clamp(0.45, 0.80)
                        } else {
                            (0.30 + off_ball * 0.30).clamp(0.30, 0.60)
                        };
                        target = target.lerp(spot, weight);
                        support_added = true;
                    }
                }
            }
            if !support_added {
                target += Vec2::new(dir * 6.0, 0.0);
            }
            if dist_to_carrier < 8.0 {
                target += (p.pos - carrier).normalized_or(Vec2::Y)
                    * (8.0 - dist_to_carrier)
                    * 0.8
                    * off_ball;
            }
            // Desmarque: si un rival lo marca encima, se escapa al espacio.
            if let Some(mark) = self.nearest_opponent(team, p.pos) {
                let marking = mark.pos.distance(p.pos);
                if marking < 2.5 {
                    let side = if p.pos.y >= mark.pos.y { 1.0 } else { -1.0 };
                    target += Vec2::new(dir * 2.0, side * 5.0) * off_ball;
                }
            }
            // Si el que lleva la pelota está presionado, ofrece una opción corta.
            if carrier_pressure < 2.5 && dist_to_carrier < 24.0 {
                let short = carrier - Vec2::new(dir * 3.0, 0.0);
                target = target.lerp(short, 0.45);
            }
            // Balón en zona de centro (banda del tercio ofensivo): la jugada se
            // prepara metiendo gente al área.
            let crossing_zone = (ball.y - self.pitch.center().y).abs() > 16.0
                && (ball.x - self.pitch.center().x) * dir > 20.0;
            if p.role == crate::ai::AiRole::Attacker {
                // Con el balón en el último tercio el delantero acompaña
                // hasta el área; lejos de ahí se mantiene cerca de su puesto.
                let deep_attack = (ball.x - self.pitch.center().x) * dir > 15.0;
                let run = if deep_attack {
                    22.0
                } else if p.run_timer > 0.0 {
                    12.0
                } else {
                    5.0
                };
                let line = self.opponent_offside_line(team);
                // Timing del desmarque: normalmente espera detrás de la línea;
                // en un arranque se pasa (a veces de más) y queda adelantado.
                let edge = if p.break_timer > 0.0 {
                    p.break_line
                } else {
                    -1.5
                };
                let desired_x = if dir > 0.0 {
                    let line_x = (line + edge).clamp(2.0, self.pitch.length - 2.0);
                    // Atacando en el último tercio manda la línea rival (se
                    // pisa el área si hace falta); lejos, el puesto propio.
                    if deep_attack {
                        line_x
                    } else {
                        line_x.min(base.x + run)
                    }
                } else {
                    let line_x = (line + edge).clamp(2.0, self.pitch.length - 2.0);
                    if deep_attack {
                        line_x
                    } else {
                        line_x.max(base.x - run)
                    }
                };
                target.x = desired_x;
                // Buscar canal si está marcado.
                if let Some(mark) = self.nearest_opponent(team, p.pos) {
                    if mark.pos.distance(p.pos) < 4.0 {
                        let side = if p.pos.y > mark.pos.y { 1.0 } else { -1.0 };
                        target.y += side * 6.0;
                    }
                }
                if p.break_timer > 0.0 {
                    // Arranque al espacio: se abre al canal más libre en vez de
                    // correr pegado al marcador.
                    if let Some(mark) = self.nearest_opponent(team, p.pos) {
                        let side = if p.pos.y >= mark.pos.y { 1.0 } else { -1.0 };
                        target.y += side * 4.0;
                    }
                }
                // Balón en zona de centro: el delantero ataca el área (primer
                // y segundo palo) en vez de quedarse esperando en la línea.
                // Respeta la línea de offside para no quedar adelantado antes
                // del centro.
                if crossing_zone {
                    let goal = self.attacking_goal(team);
                    let near_sign = if ball.y >= goal.y { 1.0 } else { -1.0 };
                    let post = if index % 2 == 0 {
                        Vec2::new(goal.x - dir * 5.0, goal.y + near_sign * 3.0)
                    } else {
                        Vec2::new(goal.x - dir * 8.0, goal.y - near_sign * 5.0)
                    };
                    // La línea incluye al balón: con el centro profundo se
                    // puede pisar el área sin quedar adelantado.
                    let line = self.offside_line(team);
                    let onside_x = if dir > 0.0 {
                        post.x.min(line - 0.5)
                    } else {
                        post.x.max(line + 0.5)
                    };
                    target = target.lerp(Vec2::new(onside_x, post.y), 0.65);
                }
            } else if p.run_timer > 0.0 {
                // Un mediocampista que pasó sigue de largo.
                target += Vec2::new(dir * 8.0, 0.0);
            }
            let advanced = (ball.x - self.pitch.center().x) * dir > 12.0;
            // Nivel de apoyo al ataque: sólo los primeros jugadores del equipo
            // acompañan la jugada; el resto sostiene su puesto.
            let support_level = self.instructions(team).support_level();
            let joiner = self.is_attack_joiner(team, index);
            // El nivel 2 reproduce el comportamiento clásico del motor; 1 y 3
            // lo ajustan para que el nivel signifique algo sin romper el
            // equilibrio histórico.
            let legacy = support_level == 2;
            if advanced && (joiner || legacy) {
                // Laterales que se suman al ataque por su banda.
                if matches!(
                    p.position,
                    rb_data::Position::Lb | rb_data::Position::Rb
                ) {
                    let same_side = (p.pos.y - self.pitch.center().y)
                        * (ball.y - self.pitch.center().y)
                        > 0.0;
                    if same_side {
                        target += Vec2::new(dir * 9.0, 0.0);
                    }
                }
                // Un volante llega al área como segunda línea.
                if p.role == crate::ai::AiRole::Midfielder {
                    target += Vec2::new(dir * 5.0, 0.0);
                }
            }
            // Centro en preparación: la segunda línea pisa el área (primer y
            // segundo palo) para que el centro tenga destinatario, en vez de
            // quedarse toda la jugada en la frontal.
            if crossing_zone && p.role == crate::ai::AiRole::Midfielder && joiner {
                let goal = self.attacking_goal(team);
                let spot = Vec2::new(
                    goal.x - dir * 11.0,
                    goal.y + if index % 2 == 0 { 4.5 } else { -4.5 },
                );
                let line = self.offside_line(team);
                let onside_x = if dir > 0.0 {
                    spot.x.min(line - 0.5)
                } else {
                    spot.x.max(line + 0.5)
                };
                target = target.lerp(Vec2::new(onside_x, spot.y), 0.55);
            }
            // El delantero ya tiene su lógica de línea de offside: no se lo
            // empuja desde acá o quedaría adelantado.
            if p.role != crate::ai::AiRole::Attacker {
                if joiner {
                    // Cuanto más apoyo, más metros acompaña cada uno.
                    target += Vec2::new(dir * (support_level as f32 - 2.0) * 4.0, 0.0);
                } else if advanced && !legacy {
                    // El que no se suma no se queda colgado arriba.
                    target -= Vec2::new(dir * 2.0, 0.0);
                }
            }
            // IA sin balón: desmarque, tercer hombre, arrastre de marca y
            // apoyo. El posicionamiento clásico sigue mandando; esta capa lo
            // ajusta según la habilidad del jugador y la estrategia del equipo.
            let effects = self.off_ball_effects(team, index);
            let candidate = offball::attack_decision(&self.attack_off_ball_input(
                team, index, carrier, base,
            ));
            // Histéresis temporal: la intención sin balón se sostiene 20-30
            // ticks antes de cambiarse, así el jugador no oscila entre apoyo y
            // ruptura cada décima de segundo.
            let decision = if let Some(state) = self.off_ball_intents[team].get(index) {
                let mut value = state.get();
                let held = value.observe(candidate);
                state.set(value);
                held
            } else {
                candidate
            };
            // Una corrida en curso manda: no se frena al que ya arrancó al
            // espacio para ofrecerle un apoyo.
            let running = p.break_timer > 0.0
                || (p.role == crate::ai::AiRole::Attacker && p.run_timer > 0.0);
            if !running {
                target = target.lerp(decision.target, decision.weight);
            }
            // Disciplina de línea: el que quedó adelantado sin ser el portador
            // ni el destinatario de un pase vuelve a habilitarse en vez de
            // esperar un pase que nunca llega (y regalar un offside). El margen
            // depende de su timing: el flojo tarda en reaccionar y queda
            // expuesto; el disciplinado espera con margen.
            let is_carrier = self
                .ball
                .owner
                .map(|owner| owner.team == team && owner.player == index)
                .unwrap_or(false);
            let is_receiver = self
                .pass_flight
                .map(|pass| pass.team == team && pass.player == index)
                .unwrap_or(false);
            if !is_carrier && !is_receiver {
                let line = self.offside_line(team);
                // Se corrige al que YA quedó adelantado (no a una corrida bien
                // temporizada): el disciplinado vuelve con margen; el flojo
                // tarda en reaccionar y sigue expuesto.
                let relative = (p.pos.x - line) * dir;
                if relative > 0.0 {
                    let pull = (relative + 1.0).min(8.0)
                        * (0.2 + effects.offside_discipline * 0.8);
                    target.x -= dir * pull;
                }
            }
            return self.pitch.clamp_to_pitch(target);
        }

        if possession.is_some() {
            // Instrucción individual: marcaje al hombre asignado.
            if let PlayerDuty::ManMark(marked) = self.orders[team].duty(p.player_id) {
                if let Some(opponent) = self.teams[1 - team]
                    .players
                    .iter()
                    .find(|q| q.on_pitch && !q.sent_off && q.player_id == marked)
                {
                    let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
                    let target = opponent.pos
                        + (own_goal - opponent.pos).normalized_or(Vec2::new(-dir, 0.0)) * 0.9;
                    return self.pitch.clamp_to_pitch(target);
                }
            }
            // 1v1: si el portador rival está a distancia de jugada, el defensor
            // más cercano (y el segundo) lo encaran en vez de mirar la jugada
            // de lejos. Antes sólo lo hacía el único perseguidor, por eso los
            // rivales "sólo miraban correr" cuando el balón estaba dominado.
            if let Some(engage) = self.engage_target(team, index) {
                return self.pitch.clamp_to_pitch(engage);
            }
            // Cobertura: el segundo defensor más cercano se ubica entre la
            // pelota y el arco propio, con profundidad según su lectura del
            // espacio (PES: `coverDist` 5,5 m y ajustes por conciencia).
            if p.position.is_defender() && self.is_second_closest_defender(team, index) {
                let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
                let to_goal = (own_goal - ball).normalized_or(Vec2::new(-dir, 0.0));
                let effects = self.off_ball_effects(team, index);
                let depth = 5.5 + effects.cover_quality * 3.5;
                let lateral = (p.pos.y - ball.y).clamp(-8.0, 8.0) * effects.cover_quality * 0.3;
                let cover = ball + to_goal * depth + Vec2::new(0.0, lateral);
                // Control espacial: la cobertura se corre al hueco más
                // peligroso del rival en vez de quedarse en el punto nominal.
                let dangerous = self.pitch_control.best_nearby(cover, 1 - team, 5.0);
                return self.pitch.clamp_to_pitch(cover.lerp(dangerous, 0.25));
            }
            // Defender: según el esquema de marcaje.
            if let Some(mark) = self.marking_target(team, index, base) {
                let plan = self.instructions(team);
                let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
                let effects = self.off_ball_effects(team, index);
                // Distancia de marca: la habilidad de marcaje decide si se pega
                // al rival o se queda mirando (PES: `defenceMark` y matchup por
                // DEF Awareness).
                let gap = offball::marking_gap(
                    effects,
                    plan.marking,
                    self.offball_context[team].context,
                );
                let goal_side =
                    mark.pos + (own_goal - mark.pos).normalized_or(Vec2::new(-dir, 0.0)) * gap;
                let mut target = match plan.marking {
                    // Al hombre: se pega al rival, siempre del lado del arco,
                    // pero con correa: seguir a un rival que se va del puesto
                    // no puede romper el bloque (era la causa de que la línea
                    // quedara atravesada). La correa crece con la reacción.
                    MarkingScheme::Man => {
                        let leash = 14.0 + effects.mark_reaction * 8.0;
                        if goal_side.distance(base) > leash {
                            base + (goal_side - base).normalized_or(Vec2::X) * leash
                        } else {
                            goal_side
                        }
                    }
                    // Zonal: se cuida la zona entre la formación y el marcado;
                    // la presión y la reacción al desmarque deciden cuánto se
                    // abandona la zona.
                    MarkingScheme::Zonal => {
                        let weight = (0.28
                            + plan.pressing.factor() * 0.18
                            + (effects.mark_reaction - 0.5) * 0.12)
                            .clamp(0.15, 0.62);
                        // La zona también tiene correa: el zonal se corre al
                        // rival, pero no cruza la cancha detrás de él.
                        let blended = base.lerp(goal_side, weight);
                        let leash = 9.0 + effects.mark_reaction * 6.0;
                        if blended.distance(base) > leash {
                            base + (blended - base).normalized_or(Vec2::X) * leash
                        } else {
                            blended
                        }
                    }
                };
                // Bloqueo de líneas: los que no están en el duelo se paran en
                // el carril del mejor receptor rival, sin soltar su marca.
                if let Some((lane, weight)) = self.block_lane_target(team, index, base) {
                    target = target.lerp(lane, weight);
                }
                return self.pitch.clamp_to_pitch(target);
            }
        }

        // Mantenerse habilitado: cuando el equipo no tiene el balón, el
        // delantero no espera adelantado de la última línea rival. Si viene un
        // despeje o la recuperación, llega a la pelota habilitado en vez de
        // quedar en offside sin haber hecho nada.
        if p.role == crate::ai::AiRole::Attacker && possession != Some(team) {
            let line = self.offside_line(team);
            if dir > 0.0 {
                base.x = base.x.min(line - 0.3);
            } else {
                base.x = base.x.max(line + 0.3);
            }
        }

        base
    }

    /// Con el balón propio, la defensa no se adelanta más que la pelota cuando
    /// la jugada está en campo propio: la línea sube con el ataque, no antes.
    fn coordinate_attacking_line(&self, team: usize, index: usize, base: Vec2) -> Vec2 {
        let p = &self.teams[team].players[index];
        if !p.position.is_defender() {
            return base;
        }
        let dir = self.teams[team].attacking_dir;
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        let ball_advance = (self.ball.pos.x - own_goal.x) * dir;
        let base_advance = (base.x - own_goal.x) * dir;
        // En campo propio la línea no puede jugar adelantada de la pelota: si el
        // balón está en el área, los defensores están en el área.
        if ball_advance < 45.0 {
            let cap = ball_advance + 6.0;
            if base_advance > cap {
                return Vec2::new(own_goal.x + dir * cap, base.y);
            }
        }
        base
    }

    /// Altura coordinada de la línea defensiva de un equipo sin balón, medida
    /// como avance (m) desde su propio arco.
    ///
    /// La línea acompaña al balón con una separación que fija la instrucción de
    /// línea (18 m con línea alta, 34 m con línea baja), nunca cruza más de
    /// ~10 m la mitad de cancha ni queda pegada al arco.
    fn coordinated_line_advance(&self, team: usize) -> f32 {
        let dir = self.teams[team].attacking_dir;
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        let ball_advance = (self.ball.pos.x - own_goal.x) * dir;
        let plan = self.instructions(team);
        // La presión alta juega el bloque más adelante y la baja lo repliega:
        // la altura de la línea no es sólo la instrucción de línea.
        // Las distancias están pensadas en una cancha reglamentaria: en el
        // reducido se escalan con el campo (en 11v11 la escala es 1.0).
        let scale = self.pitch.scale();
        let line_offset = ((34.0
            - plan.defensive_line as f32 * 0.16
            - (plan.pressing.factor() - 1.0) * 8.0)
            .clamp(12.0, 40.0))
            * scale;
        (ball_advance - line_offset).clamp(
            6.0 * scale,
            (ball_advance - 3.0 * scale).max(6.0 * scale).min(62.0 * scale),
        )
    }

    /// Coordina la altura del bloque sin balón con la jugada.
    ///
    /// La línea defensiva acompaña al balón (ni clavada 50 m atrás ni adelantada
    /// de más) y las líneas de adelante se mantienen a distancia de equipo, no
    /// colgadas en ataque. Es la respuesta a "mi línea avanza y sus delanteros
    /// se quedan en posición ofensiva": el bloque entero se mueve junto.
    ///
    /// Además, un delantero que defiende respeta la línea de offside rival: se
    /// queda habilitado en vez de esperar un pase que nunca podría recibir.
    fn coordinate_defending_block(&self, team: usize, index: usize, base: Vec2) -> Vec2 {
        self.coordinate_defending_block_with_urgency(team, index, base, 1.0)
    }

    /// Igual que [`MatchEngine::coordinate_defending_block`] pero con una
    /// urgencia que aprieta el bloque: en el rearme tras una pérdida las líneas
    /// se cierran más que en defensa posicional.
    fn coordinate_defending_block_with_urgency(
        &self,
        team: usize,
        index: usize,
        base: Vec2,
        urgency: f32,
    ) -> Vec2 {
        let p = &self.teams[team].players[index];
        if p.is_goalkeeper() {
            return base;
        }
        let dir = self.teams[team].attacking_dir;
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        let base_advance = (base.x - own_goal.x) * dir;
        let back_advance = self.coordinated_line_advance(team);
        // Distancia de cada línea a la última: el bloque se arma escalonado y
        // no como una fila de once jugadores.
        let offset = match p.role {
            crate::ai::AiRole::Attacker => 28.0,
            crate::ai::AiRole::Midfielder => 15.0,
            _ => 0.0,
        };
        let anchor = back_advance + offset;
        // La defensa manda la línea; el resto del bloque la acompaña más suave.
        let weight =
            ((if p.position.is_defender() { 0.85 } else { 0.55 }) * urgency).clamp(0.0, 1.0);
        let mut desired = base_advance + (anchor - base_advance) * weight;
        // El delantero respeta el offside: no se queda detrás de la última
        // línea rival esperando un pase que, recibido así, no valdría.
        if p.role == crate::ai::AiRole::Attacker {
            let line = self.offside_line(team);
            let line_advance = (line - own_goal.x) * dir;
            desired = desired.min(line_advance - 0.3);
        }
        Vec2::new(own_goal.x + dir * desired, base.y)
    }

    /// Punto estimado donde un jugador puede interceptar el balón.
    ///
    /// Itera unas pocas veces: con la distancia al balón en el tiempo `t` se
    /// estima la posición futura (el balón frena por fricción) y se recalcula
    /// el tiempo que tardaría el jugador en llegar ahí.
    fn intercept_point(&self, player_pos: Vec2, speed: f32) -> Vec2 {
        let ball = self.ball.pos;
        let velocity = self.ball.velocity;
        if velocity.length_sq() < 0.01 || speed <= 0.1 {
            return ball;
        }
        let friction =
            self.config.physics.ball_friction * self.weather.ball_friction_factor();
        let mut t = player_pos.distance(ball) / speed;
        for _ in 0..4 {
            let decay = (1.0 - friction * t * 0.5).clamp(0.15, 1.0);
            let future = ball + velocity * (t * decay);
            t = player_pos.distance(future) / speed;
        }
        let decay = (1.0 - friction * t * 0.5).clamp(0.15, 1.0);
        self.pitch.clamp_to_pitch(ball + velocity * (t * decay))
    }

    /// Punto estimado de caída del balón: resuelve el tiempo de vuelo vertical
    /// y descuenta la resistencia del aire en el horizontal.
    fn ball_landing_point(&self) -> Vec2 {
        let physics = self.effective_physics();
        let gravity = physics.gravity.max(0.1);
        let height = self.ball.height.max(0.0);
        let vertical = self.ball.vertical_velocity;
        let flight = ((vertical + (vertical * vertical + 2.0 * gravity * height).sqrt())
            / gravity)
            .max(0.0);
        let decay = (1.0 - physics.ball_air_drag * flight * 0.5).clamp(0.25, 1.0);
        self.pitch.clamp_to_pitch(self.ball.pos + self.ball.velocity * (flight * decay))
    }

    /// Registra un centro en vuelo: la jugada sigue viva y los compañeros
    /// atacan el área hasta que alguien toque el balón o se agote el tiempo.
    fn start_cross_flight(&mut self, team: usize, kicker: usize, target: Vec2) {
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        let in_box = self.teams[team]
            .players
            .iter()
            .filter(|p| {
                p.on_pitch
                    && !p.sent_off
                    && !p.is_goalkeeper()
                    && self.pitch.in_penalty_area(p.pos, side)
            })
            .count() as u32;
        self.cross_flight = Some(CrossFlight {
            team,
            kicker,
            target,
            timer: 2.5,
            max_box: in_box,
        });
    }

    /// Objetivo de marcación: prioriza rivales peligrosos (cerca del arco y
    /// del balón, desmarcándose) y evita que dos defensores marquen al mismo
    /// hombre: si un compañero está claramente más cerca de ese rival, se
    /// elige la siguiente amenaza.
    fn marking_target(&self, team: usize, index: usize, point: Vec2) -> Option<&MatchPlayer> {
        let other = 1 - team;
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        let ball = self.ball.pos;
        let marker_pos = self.teams[team].players[index].pos;
        let marker_effects = self.off_ball_effects(team, index);
        // Con buena anticipación se sigue el desmarque del rival; sin ella se
        // reacciona tarde y el rival se escapa de la marca.
        let run_weight = 4.0 * (0.5 + marker_effects.anticipation);
        // Un defensor coordinado evita marcar de más al mismo hombre.
        let redundancy_margin = 1.0 + marker_effects.mark_reaction * 1.5;
        let redundant = |opponent: &MatchPlayer| {
            self.teams[team].players.iter().enumerate().any(|(i, q)| {
                i != index
                    && q.on_pitch
                    && !q.sent_off
                    && !q.is_goalkeeper()
                    && q.pos.distance(opponent.pos) + redundancy_margin
                        < marker_pos.distance(opponent.pos)
            })
        };
        let score = |p: &MatchPlayer| {
            p.pos.distance(point) - p.run_timer.min(1.0) * run_weight
                // Peligro: el que está cerca del arco y del balón pesa más.
                + p.pos.distance(own_goal) * 0.10
                + p.pos.distance(ball) * 0.06
        };
        let mut best: Option<(&MatchPlayer, f32)> = None;
        let mut fallback: Option<(&MatchPlayer, f32)> = None;
        for opponent in self.teams[other]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
        {
            let value = score(opponent);
            if fallback.map(|(_, s)| value < s).unwrap_or(true) {
                fallback = Some((opponent, value));
            }
            if redundant(opponent) {
                continue;
            }
            if best.map(|(_, s)| value < s).unwrap_or(true) {
                best = Some((opponent, value));
            }
        }
        best.or(fallback).map(|(p, _)| p)
    }

    /// Punto de cierre 1v1 contra el portador rival.
    ///
    /// Sólo se devuelve para los dos jugadores de campo más cercanos al
    /// portador y si ya están a distancia de jugada: el primero ataca el
    /// balón del lado del arco y el segundo cierra en cobertura corta. Así el
    /// duelo no depende de que el balón esté suelto: con el rival dominando
    /// también se lo encara.
    fn engage_target(&self, team: usize, index: usize) -> Option<Vec2> {
        let owner = self.ball.owner?;
        if owner.team == team {
            return None;
        }
        let carrier = self.teams[owner.team].players[owner.player].pos;
        let distance = self.teams[team].players[index].pos.distance(carrier);
        if distance > ENGAGE_RADIUS {
            return None;
        }
        let rank = self
            .closest_players(team, carrier, 3)
            .iter()
            .position(|(i, _)| *i == index)?;
        if rank > 1 {
            return None;
        }
        let effects = self.off_ball_effects(team, index);
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        let to_goal = (own_goal - carrier)
            .normalized_or(-Vec2::new(self.teams[team].attacking_dir, 0.0));
        // El primero va al balón; el segundo cierra a distancia de quite sin
        // regalar el mano a mano.
        let depth = if rank == 0 {
            0.75
        } else {
            (1.9 - effects.cover_quality * 0.5).max(1.2)
        };
        Some(carrier + to_goal * depth)
    }

    /// Punto del carril de pase más peligroso del rival, cercano a la base del
    /// defensor, con el peso con que debe mezclarse sobre su marca.
    ///
    /// Es la parte de "bloquear líneas" de la defensa: sin soltar al hombre,
    /// el defensor se corre para cortar la mejor opción de pase del portador.
    fn block_lane_target(&self, team: usize, index: usize, base: Vec2) -> Option<(Vec2, f32)> {
        let owner = self.ball.owner?;
        if owner.team == team {
            return None;
        }
        let option = self.best_pass_option(owner.team, owner.player, true)?;
        let from = self.teams[owner.team].players[owner.player].pos;
        let to = self.teams[owner.team].players[option].pos;
        let segment = to - from;
        let length_sq = segment.length_sq();
        if length_sq < 4.0 {
            return None;
        }
        // Proyección de la base sobre el carril, dentro del tramo útil.
        let t = ((base - from).dot(segment) / length_sq).clamp(0.2, 0.75);
        let spot = from + segment * t;
        if spot.distance(base) > LANE_BLOCK_RADIUS {
            return None;
        }
        // Ligeramente del lado del arco propio: cortar por delante, no por detrás.
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        let goal_side = (own_goal - spot).normalized_or(Vec2::X) * 0.8;
        let effects = self.off_ball_effects(team, index);
        let weight = (0.12 + effects.mark_reaction * 0.22).clamp(0.12, 0.34);
        Some((self.pitch.clamp_to_pitch(spot + goal_side), weight))
    }

    fn nearest_opponent(&self, team: usize, point: Vec2) -> Option<&MatchPlayer> {
        let other = 1 - team;
        self.teams[other]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
            .min_by(|a, b| {
                a.pos
                    .distance_sq(point)
                    .partial_cmp(&b.pos.distance_sq(point))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    fn nearest_opponent_distance(&self, team: usize, point: Vec2) -> f32 {
        self.nearest_opponent(team, point)
            .map(|p| p.pos.distance(point))
            .unwrap_or(30.0)
    }

    // ---------------------------------------------------------------------
    // Capa espacial: control del campo, sombras, apoyo/ruptura
    // ---------------------------------------------------------------------

    /// Defensores rivales como sombras de cobertura para un carril de pase.
    fn defender_shadows(&self, team: usize) -> Vec<spatial::DefenderShadow> {
        let reaction = self.difficulty_params(1 - team).reaction;
        self.teams[1 - team]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
            .map(|p| {
                spatial::DefenderShadow::new(p.pos, p.vel, p.effective_speed(), reaction)
            })
            .collect()
    }

    /// Velocidad horizontal estimada de un pase según la distancia: la misma
    /// escala que usa [`MatchEngine::pass_to`] para el pase raso.
    fn pass_speed_for(distance: f32) -> f32 {
        (distance * 0.50 + 2.0).clamp(7.0, 24.0)
    }

    /// Sombra (0 = tapado, 1 = limpio) del carril `from -> to` del equipo.
    fn lane_shadow(&self, team: usize, from: Vec2, to: Vec2) -> f32 {
        let defenders = self.defender_shadows(team);
        let speed = Self::pass_speed_for(from.distance(to));
        spatial::pass_lane_openness(from, to, speed, &defenders)
    }

    /// Grilla de control espacial en este instante: cada jugador en cancha
    /// aporta su tiempo de llegada según posición, velocidad y reacción.
    fn compute_pitch_control(&self) -> spatial::PitchControl {
        let mut players = Vec::with_capacity(22);
        for t in 0..2 {
            let reaction = self.difficulty_params(t).reaction;
            for p in self
                .teams[t]
                .players
                .iter()
                .filter(|p| p.on_pitch && !p.sent_off)
            {
                players.push((
                    spatial::PlayerMotion::new(p.pos, p.vel, p.effective_speed(), reaction),
                    t,
                ));
            }
        }
        spatial::PitchControl::compute(&players)
    }

    /// Recalcula la grilla de control cada cuarto de segundo (no en cada paso).
    fn refresh_pitch_control(&mut self, dt: f32) {
        self.pitch_control_timer -= dt;
        if self.pitch_control_timer > 0.0 {
            return;
        }
        self.pitch_control_timer = 0.25;
        self.pitch_control = self.compute_pitch_control();
    }

    /// Espacio libre detrás de la última línea rival en el carril del jugador.
    fn space_behind_line(&self, team: usize, pos: Vec2, offside_line: f32) -> f32 {
        let dir = self.teams[team].attacking_dir;
        let goal = self.pitch.goal_center(geometry::attacking_goal(dir));
        let depth_point = Vec2::new(goal.x - dir * 6.0, pos.y);
        let depth = ((depth_point.x - offside_line) * dir).max(0.0);
        if depth <= 0.0 {
            return 0.0;
        }
        // La presencia rival en la zona descuenta espacio útil.
        let rival = self.nearest_opponent_distance(
            team,
            Vec2::new(offside_line + dir * depth * 0.5, pos.y),
        );
        (depth - rival * 0.35).clamp(0.0, 40.0)
    }

    /// Hueco central-lateral más cercano de la línea rival (m, con signo hacia
    /// el intervalo): la ruptura ataca esa diagonal.
    fn central_lateral_gap(&self, team: usize, pos: Vec2) -> f32 {
        let mut ys: Vec<f32> = self.teams[1 - team]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|p| p.pos.y)
            .collect();
        if ys.len() < 2 {
            return 0.0;
        }
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut best = (f32::MAX, 0.0f32);
        for pair in ys.windows(2) {
            let center = (pair[0] + pair[1]) * 0.5;
            let gap = pair[1] - pair[0];
            // Cerca y ancho: el hueco que vale la pena atacar.
            let score = (center - pos.y).abs() - gap * 0.15;
            if score < best.0 {
                best = (score, center - pos.y);
            }
        }
        best.1.clamp(-20.0, 20.0)
    }

    /// Bono Fix & Break: si el 9 o el mediapunta fijan con un apoyo, el
    /// extremo o segundo punta del sector recibe premio para atacar el hueco.
    fn fix_break_bonus(&self, team: usize, index: usize, carrier: Vec2) -> f32 {
        let player = &self.teams[team].players[index];
        let Some((_, fixer)) = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                *i != index && p.on_pitch && !p.sent_off && !p.is_goalkeeper()
            })
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance_sq(carrier)
                    .partial_cmp(&b.pos.distance_sq(carrier))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        else {
            return 0.0;
        };
        let input = spatial::FixBreakInput {
            fixer_chooses_support: fixer.pos.distance(carrier) < 10.0,
            fixer_is_nine_or_ten: fixer.role == crate::ai::AiRole::Attacker,
            receiver_same_sector: (player.pos.y - fixer.pos.y).abs() < 18.0,
            receiver_is_wide_or_second_striker: player.role == crate::ai::AiRole::Attacker
                && (player.pos.y - self.pitch.center().y).abs() > 6.0,
            space_in_gap: (player.pos - fixer.pos).length(),
        };
        spatial::fix_and_break_bonus(&input)
    }

    /// Si el defensor es el segundo más cercano a la pelota (el que cubre).
    fn is_second_closest_defender(&self, team: usize, index: usize) -> bool {
        let mut defenders: Vec<(usize, f32)> = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && p.position.is_defender())
            .map(|(i, p)| (i, p.pos.distance_sq(self.ball.pos)))
            .collect();
        defenders.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        defenders
            .get(1)
            .map(|(i, _)| *i == index)
            .unwrap_or(false)
    }

    /// Posición base ajustada por táctica: amplitud, altura de línea, presión,
    /// estilo y trampa de offside.
    fn tactical_base(&self, team: usize, player: &MatchPlayer, has_possession: bool) -> Vec2 {
        let plan = self.instructions(team);
        let tactics = &self.teams[team].tactics;
        let dir = self.teams[team].attacking_dir;
        let mut base = self.teams[team].formation_base(player);
        // Amplitud: con balón se estira, sin balón se compacta un poco.
        let width = if has_possession {
            0.72 + plan.width as f32 / 100.0 * 0.58
        } else {
            0.66 + plan.width as f32 / 100.0 * 0.52
        };
        base.y = self.pitch.width / 2.0
            + (base.y - self.pitch.width / 2.0) * width;
        let attack_shift = (tactics.attacking as f32 - 50.0) / 50.0 * 6.0;
        // Altura de la línea: ±8 m respecto de la formación original.
        let line_shift = (plan.defensive_line as f32 - 50.0) / 50.0 * 8.0;
        // Presión: el bloque acompaña hacia arriba si se presiona alto y se
        // repliega si se espera atrás.
        let press_shift = match plan.pressing {
            PressingLevel::Low => -2.5,
            PressingLevel::Medium => 0.0,
            PressingLevel::High => 3.5,
        };
        // Estilo: la posesión acompaña el balón; el contragolpe espera.
        let style_shift = match plan.style {
            PlayingStyle::Possession => 1.5,
            PlayingStyle::Balanced => 0.0,
            PlayingStyle::Counter => -1.5,
        };
        // Trampa del offside: sube la línea mientras defiende, salvo que la
        // trampa acabe de quedar rota (ahí el equipo retrocede a cubrir). La
        // sincronía de la línea (trabajo en equipo + concentración) decide
        // cuánto se anima a subir cada uno.
        let line_discipline = AttributeEffects::from_attributes(&player.attributes)
            .line_coordination;
        let trap_shift =
            if plan.offside_trap && !has_possession && self.trap_broken[team] <= 0.0 {
                5.0 * (0.4 + line_discipline * 0.6)
            } else {
                0.0
            };
        // Actitud según marcador y tiempo: el que necesita el gol se adelanta y
        // el que va ganando sobre el final se repliega.
        let urgency = self.urgency(team);
        base.x += dir * urgency * 7.0;
        base.x += dir
            * if has_possession {
                attack_shift + line_shift * 0.5
            } else {
                line_shift * 0.8
            };
        base.x += dir
            * (press_shift + style_shift + trap_shift)
            * if has_possession { 0.35 } else { 1.0 };
        // Trampa del offside: el back line sube hasta el hombro del rival más
        // adelantado para dejarlo en offside. Si el rival rompe la línea, queda
        // mano a mano; por eso sólo se intenta si no acaba de fallar.
        if !has_possession
            && plan.offside_trap
            && self.trap_broken[team] <= 0.0
            && player.position.is_defender()
            && self.ball_to_own_goal(team) < 75.0
        {
            if let Some(striker) = self.most_advanced_opponent_x(team) {
                let line_target = striker + dir * 1.0;
                let step = (line_target - base.x) * dir;
                if step > 0.0 && step < 20.0 {
                    base.x += dir * step.min(9.0) * (0.4 + line_discipline * 0.6);
                }
            }
        }
        // Instrucción individual: quedarse atrás repliega el puesto; subir
        // siempre lo adelanta cuando el equipo ataca.
        match self.orders[team].duty(player.player_id) {
            PlayerDuty::StayBack => base.x -= dir * 6.0,
            // Subir siempre vale con el equipo en ataque: sin balón el bloque
            // manda y la transición devuelve al jugador a su puesto.
            PlayerDuty::AlwaysAttack if has_possession => base.x += dir * 6.0,
            _ => {}
        }
        // Forma por situación: el bloque se abre, se junta o se corre según la
        // jugada (ataque organizado, contra, saque de arco, balón parado,
        // defensa replegada, banda). En situaciones neutras no cambia nada.
        let situation = self.situation_for(team, has_possession);
        let shape = positioning::shape_for(situation, &plan);
        // La jugada sólo tiene contexto propio lejos del centro: en el círculo
        // central los dos equipos mantienen su formación (los selectores de
        // PES también deciden por zona, con `CheckInRect`).
        // En una simulación IA vs IA el partido completo se usa para métricas
        // agregadas: igual que el acomodo del córner, la forma contextual se
        // aplica en partidos jugables y en las reanudaciones, no en el ida y
        // vuelta abierto de una simulación automática.
        let playable = self.human_count() > 0;
        let zone = if !playable {
            0.0
        } else if situation.is_restart() {
            1.0
        } else {
            ((self.ball.pos.distance(self.pitch.center()) - 8.0) / 12.0).clamp(0.0, 1.0)
        };
        if zone > 0.0 && !shape.is_neutral() {
            base.x += dir * shape.depth * zone;
            let center_y = self.pitch.width / 2.0;
            base.y = center_y + (base.y - center_y) * (1.0 + (shape.width - 1.0) * zone);
            if (shape.line_stretch - 1.0).abs() > f32::EPSILON {
                // Estirar o juntar las líneas alrededor del centro del bloque.
                let mut sum = 0.0;
                let mut count = 0u32;
                for mate in self.teams[team]
                    .players
                    .iter()
                    .filter(|q| q.on_pitch && !q.sent_off && !q.is_goalkeeper())
                {
                    sum += self.teams[team].formation_base(mate).x;
                    count += 1;
                }
                if count > 0 {
                    let block_x = sum / count as f32;
                    base.x = block_x
                        + (base.x - block_x) * (1.0 + (shape.line_stretch - 1.0) * zone);
                }
            }
            base.y += (self.ball.pos.y - base.y) * shape.lateral_pull * zone;
            if shape.compact > 0.0 {
                base.x += (self.ball.pos.x - base.x) * shape.compact * zone;
            }
        }
        // Fluidez: con una formación fluida el equipo se corre a la zona del
        // balón y cada jugador cubre el hueco que deja el que se fue, en vez de
        // quedarse clavado en su puesto.
        let fluidity = plan.fluidity_factor();
        if fluidity > 0.0 {
            let mut sum = Vec2::ZERO;
            let mut count = 0u32;
            for mate in self.teams[team]
                .players
                .iter()
                .filter(|q| q.on_pitch && !q.sent_off && !q.is_goalkeeper())
            {
                sum += self.teams[team].formation_base(mate);
                count += 1;
            }
            if count > 0 {
                let centroid = sum / count as f32;
                let zone = self.ball.pos.lerp(centroid, 0.45);
                base = base.lerp(zone, fluidity * 0.40);
                base.y += (self.ball.pos.y - base.y) * fluidity * 0.15;
            }
        }
        self.pitch.clamp_to_pitch(base)
    }

    /// Situación de juego del equipo en este instante: reanudación en curso o,
    /// en juego abierto, ataque/contra/defensa según posesión, transición y
    /// zona del balón. Es la entrada del modelo de posicionamiento.
    pub fn situation_for(&self, team: usize, has_possession: bool) -> Situation {
        let team = team.min(1);
        let restart = match self.phase {
            MatchPhase::Kickoff { team } => Some((RestartKind::Kickoff, team)),
            MatchPhase::Restart { kind, team } => Some((kind, team)),
            MatchPhase::SetPiece { team, kind } => Some((kind, team)),
            MatchPhase::Penalty { team } => Some((RestartKind::Penalty, team)),
            _ => None,
        };
        let dir = self.teams[team].attacking_dir;
        positioning::classify(&SituationInput {
            restart,
            team,
            has_possession,
            counter_active: self.transition[team] > 0.0 || self.counter_timer[team] > 0.0,
            ball_advance: (self.ball.pos.x - self.pitch.center().x) * dir,
            ball_side: ((self.ball.pos.y - self.pitch.center().y)
                / (self.pitch.width / 2.0))
                .clamp(-1.0, 1.0),
        })
    }

    /// ¿Este jugador acompaña el ataque? Lo deciden el nivel de apoyo del
    /// equipo y su instrucción individual: los que se quedan atrás no suben y
    /// los que suben siempre no esperan turno. Si no hay instrucción especial,
    /// entran los primeros del equipo por rol ofensivo y cercanía al balón.
    fn is_attack_joiner(&self, team: usize, index: usize) -> bool {
        let p = &self.teams[team].players[index];
        if p.is_goalkeeper() {
            return false;
        }
        if self
            .ball
            .owner
            .map(|owner| owner.team == team && owner.player == index)
            .unwrap_or(false)
        {
            return false;
        }
        match self.orders[team].duty(p.player_id) {
            PlayerDuty::StayBack => return false,
            PlayerDuty::AlwaysAttack => return true,
            _ => {}
        }
        let limit = support_joiners(self.instructions(team).support_level());
        let mut teammates: Vec<(usize, u8, f32)> = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(i, q)| {
                q.on_pitch
                    && !q.sent_off
                    && !q.is_goalkeeper()
                    && !self
                        .ball
                        .owner
                        .map(|owner| owner.team == team && owner.player == *i)
                        .unwrap_or(false)
            })
            .map(|(i, q)| {
                let role_rank = match q.role {
                    crate::ai::AiRole::Attacker => 0,
                    crate::ai::AiRole::Midfielder => 1,
                    crate::ai::AiRole::Defender => 2,
                    crate::ai::AiRole::Goalkeeper => 3,
                };
                (i, role_rank, q.pos.distance(self.ball.pos))
            })
            .collect();
        teammates.sort_by(|a, b| {
            a.1.cmp(&b.1)
                .then(a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
                .then(a.0.cmp(&b.0))
        });
        teammates
            .iter()
            .take(limit)
            .any(|(i, _, _)| *i == index)
    }

    /// Cuántos jugadores del equipo se están sumando al ataque en este
    /// momento (sin contar al que lleva el balón ni al arquero).
    pub fn attack_joiners(&self, team: usize) -> usize {
        let team = team.min(1);
        (0..self.teams[team].players.len())
            .filter(|index| self.is_attack_joiner(team, *index))
            .count()
    }

    /// x del rival más adelantado (sin arqueros) en dirección a nuestro arco.
    fn most_advanced_opponent_x(&self, team: usize) -> Option<f32> {
        let dir = self.teams[team].attacking_dir;
        self.teams[1 - team]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|p| p.pos.x)
            .reduce(|a, b| if dir > 0.0 { a.min(b) } else { a.max(b) })
    }

    /// Distancia del balón al arco propio del equipo.
    fn ball_to_own_goal(&self, team: usize) -> f32 {
        self.ball
            .pos
            .distance(self.pitch.goal_center(self.defending_goal_side(team)))
    }

    /// Necesidad de gol del equipo (-1 va cómodo .. 1 urgido), según resultado
    /// y minuto del partido.
    pub fn urgency(&self, team: usize) -> f32 {
        let own = self.teams[team].score as f32;
        let rival = self.teams[1 - team].score as f32;
        let total = self.config.rules.match_minutes.max(10) as f32;
        let progress = (self.clock.minute() / total).clamp(0.0, 1.0);
        let diff = rival - own;
        (diff * (0.25 + progress * 0.6)).clamp(-1.0, 1.0)
    }

    fn pick_player(
        &self,
        team: usize,
        filter: impl Fn(&MatchPlayer) -> bool,
    ) -> Option<usize> {
        let mut best: Option<(usize, u8)> = None;
        for (i, p) in self.teams[team].players.iter().enumerate() {
            if !p.on_pitch || p.sent_off || !filter(p) {
                continue;
            }
            let ov = p.overall();
            if best.map(|(_, b)| ov > b).unwrap_or(true) {
                best = Some((i, ov));
            }
        }
        best.map(|(i, _)| i)
    }

    fn nearest_player(&self, team: usize, point: Vec2) -> Option<usize> {
        self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off)
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance_sq(point)
                    .partial_cmp(&b.pos.distance_sq(point))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
    }

    /// Los `n` jugadores en cancha más cercanos a un punto, con su distancia.
    fn closest_players(&self, team: usize, point: Vec2, n: usize) -> Vec<(usize, f32)> {
        let mut list: Vec<(usize, f32)> = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off)
            .map(|(i, p)| (i, p.pos.distance(point)))
            .collect();
        list.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        list.truncate(n);
        list
    }

    /// Controla cuánto retiene el arquero la pelota: tras un tiempo corto está
    /// obligado a sacar (pase, saque de arco o mano), lo controle la IA o el
    /// humano. Sin esto el arquero podía quedarse la pelota para siempre.
    fn update_keeper_hold(&mut self, dt: f32) {
        if self.set_piece.is_some() {
            // En una set piece el ejecutante espera el apuntado del humano.
            return;
        }
        let Some(owner) = self.ball.owner else {
            self.keeper_hold = [0.0; 2];
            return;
        };
        if !self.teams[owner.team].players[owner.player].is_goalkeeper() {
            self.keeper_hold[owner.team] = 0.0;
            return;
        }
        // Con los pies el arquero es un jugador más: no rige el límite de
        // retención con las manos ni la regla de los seis segundos.
        if !self.keeper_holding_hands[owner.team] {
            self.keeper_hold[owner.team] = 0.0;
            return;
        }
        let keeper_pos = self.teams[owner.team].players[owner.player].pos;
        // Al humano que controla al arquero se le da una ventana real para
        // elegir dirección y potencia: el saque no se ejecuta solo de inmediato.
        let human_controlled = self
            .humans
            .iter()
            .flatten()
            .any(|h| h.team == owner.team && h.controlled == Some(owner.player));
        // Fuera de su área el arquero no puede usar las manos: es mano.
        if !self.pitch.in_penalty_area(keeper_pos, self.defending_goal_side(owner.team)) {
            self.commit_handball(owner.team, owner.player, true);
            return;
        }
        // IA: si la carrera lo va a sacar del área con el balón en las manos,
        // lo suelta al piso y sigue jugando con los pies (la acción "soltar el
        // balón" que el humano también tiene). Salir con la pelota en la mano
        // sería mano; el humano conserva la decisión, la IA no comete la falta.
        if !human_controlled && self.keeper_should_release(owner.team, owner.player) {
            self.add_stoppage(self.keeper_hold[owner.team].min(KEEPER_HOLD_LIMIT_SECONDS));
            self.keeper_roll(owner.team, owner.player, Vec2::ZERO, 0.5);
            return;
        }
        // Métrica: cuánto retiene y cuántas veces toma el balón.
        if self.keeper_hold[owner.team] <= 0.0 {
            self.stats.keeper_holds[owner.team] += 1;
        }
        self.keeper_hold[owner.team] += dt;
        self.stats.keeper_hold_time[owner.team] += dt;
        self.stats.keeper_hold_max[owner.team] =
            self.stats.keeper_hold_max[owner.team].max(self.keeper_hold[owner.team]);
        // Ley 12.2: más de 8 s con las manos y el rival saca de esquina. Se
        // revisa antes del saque de la IA: el límite legal manda.
        if self.keeper_hold[owner.team] > KEEPER_HOLD_LIMIT_SECONDS {
            self.keeper_excess_hold(owner.team);
        } else if !human_controlled {
            // La IA decide cuánto esperar según la presión rival: sin nadie
            // encima conserva la pelota; con presión alta la saca ya. El
            // límite de 8 s sigue siendo el tope legal (Ley 12.2).
            let nearest = self.nearest_opponent_distance(owner.team, keeper_pos);
            if self.keeper_hold[owner.team] >= crate::rules::keeper_hold_target(nearest) {
                // La pelota en las manos también es tiempo perdido (Ley 7).
                self.add_stoppage(self.keeper_hold[owner.team].min(KEEPER_HOLD_LIMIT_SECONDS));
                self.keeper_distribute(owner.team, owner.player);
            }
        }
    }

    /// Retención excesiva del arquero: el rival saca de esquina (Ley 12.2,
    /// texto aprobado por la IFAB en 2025).
    fn keeper_excess_hold(&mut self, team: usize) {
        self.add_stoppage(KEEPER_HOLD_LIMIT_SECONDS);
        self.keeper_hold[team] = 0.0;
        self.keeper_holding_hands[team] = false;
        self.event(MatchEventKind::Corner {
            team: self.team_id(1 - team),
        });
        self.stats.corners[1 - team] += 1;
        let side = self.defending_goal_side(team);
        let corner = Vec2::new(
            self.pitch.goal_x(side),
            if self.ball.pos.y < self.pitch.width / 2.0 {
                0.0
            } else {
                self.pitch.width
            },
        );
        self.begin_restart(RestartKind::Corner, 1 - team, corner);
    }

    /// ¿El arquero de `team` puede jugar el balón con las manos ahora mismo?
    /// No puede si acaba de soltarlo (Ley 12) ni si un compañero se lo cedió
    /// con el pie.
    fn keeper_hands_allowed(&self, team: usize) -> bool {
        self.keeper_can_claim(team) && !self.keeper_backpass[team]
    }

    /// El arquero ante una cesión: juega el balón con el cuerpo que corresponde
    /// a su altura (pie, pecho o cabeza), nunca con las manos, y nunca lo deja
    /// pasar. Devuelve `true` si resolvió la jugada.
    ///
    /// Es la respuesta a "para no tocar con las manos pueden dejar pasar la
    /// pelota": con el balón a su alcance, el arquero lo amortigua con el cuerpo
    /// y se lo queda a los pies. Sólo si llega a altura de manos y demasiado
    /// rápido para otra parte del cuerpo reacciona con las manos: eso sí es la
    /// infracción de la Ley 12 (indirecto dentro del área, mano común fuera).
    fn keeper_body_play(&mut self) -> bool {
        let height = self.ball.height;
        let speed = self.ball.speed();
        for team in 0..2 {
            // Sólo la cesión de un compañero: un balón suelto lo resuelven las
            // reglas del arquero (atajada, salida, puños).
            if !self.keeper_backpass[team] {
                continue;
            }
            let Some(gk) = self.teams[team].goalkeeper_index() else {
                continue;
            };
            if self.teams[team].players[gk].kick_timer > 0.0 {
                continue;
            }
            let gk_pos = self.teams[team].players[gk].pos;
            let distance = gk_pos.distance(self.ball.pos);
            // Alcance del cuerpo: piernas abajo, pecho a media altura y cabeza
            // saltando: más que el radio de control del pie.
            let reach = 1.15 + height.clamp(0.0, 2.7) * 0.30;
            if distance > reach {
                continue;
            }
            // Si un compañero está más cerca, el arquero no se cruza.
            let closer_mate = self.teams[team].players.iter().enumerate().any(|(i, q)| {
                i != gk
                    && q.on_pitch
                    && !q.sent_off
                    && q.pos.distance(self.ball.pos) + 0.25 < distance
            });
            if closer_mate {
                continue;
            }
            // Y si un rival llega antes, tampoco: primero se disputa el balón.
            if self.nearest_opponent_distance(team, self.ball.pos) + 0.1 < distance {
                continue;
            }
            let control = (self.teams[team].players[gk].attributes.gk_handling as f32
                + self.teams[team].players[gk].attributes.ball_control as f32)
                * 0.5;
            let part = crate::decisions::keeper_body_control(height, speed, control);
            use crate::decisions::KeeperBodyControl;
            match part {
                KeeperBodyControl::Hands => {
                    let side = self.defending_goal_side(team);
                    if self.pitch.in_penalty_area(gk_pos, side) {
                        self.commit_keeper_backpass(team, gk);
                    } else {
                        self.commit_handball(team, gk, true);
                    }
                    return true;
                }
                KeeperBodyControl::Over => continue,
                KeeperBodyControl::Feet
                | KeeperBodyControl::Chest
                | KeeperBodyControl::Head => {
                    // El cuerpo amortigua el balón: queda muerto a sus pies y la
                    // posesión es legal (sin manos).
                    let owner = PlayerRef {
                        team,
                        player: gk,
                    };
                    let p = &mut self.teams[team].players[gk];
                    p.touches += 1;
                    // Un instante de bloqueo: el balón no le queda soldado al
                    // cuerpo y no lo retoma en el mismo cuadro.
                    p.kick_timer = 0.2;
                    p.facing = (self.ball.pos - gk_pos).normalized_or(p.facing);
                    self.ball.owner = Some(owner);
                    self.ball.last_touch = Some(owner);
                    self.ball.height = 0.0;
                    self.ball.vertical_velocity = 0.0;
                    self.ball.spin = 0.0;
                    self.ball.velocity = self.teams[team].players[gk].vel;
                    self.keeper_holding_hands[team] = false;
                    self.keeper_backpass = [false; 2];
                    match part {
                        KeeperBodyControl::Feet => self.stats.keeper_backpass_feet[team] += 1,
                        KeeperBodyControl::Chest => self.stats.keeper_backpass_chest[team] += 1,
                        _ => self.stats.keeper_backpass_head[team] += 1,
                    }
                    return true;
                }
            }
        }
        false
    }

    /// Cesión tomada con las manos: tiro libre indirecto para el rival en el
    /// lugar de la infracción (Ley 12).
    fn commit_keeper_backpass(&mut self, team: usize, _keeper: usize) {
        self.stats.keeper_backpass_offences[team] += 1;
        self.keeper_backpass[team] = false;
        self.keeper_holding_hands[team] = false;
        self.ball.owner = None;
        let player_id = self.player_id(team, _keeper);
        self.event(MatchEventKind::Handball {
            team: self.team_id(team),
            player: player_id,
        });
        let spot = self.ball.pos;
        self.begin_free_kick(1 - team, spot, true);
    }

    /// El arquero bloquea con el cuerpo un balón que vuelve hacia su arco y que
    /// no puede tomar con las manos (cesión o balón recién soltado). Evita el
    /// gol en contra por dejar pasar la pelota. Devuelve `true` si la despejó.
    fn keeper_body_block(&mut self) -> bool {
        if self.ball.owner.is_some() || self.ball.speed() < 2.0 {
            return false;
        }
        for team in 0..2 {
            if self.keeper_hands_allowed(team) || self.keeper_save_cooldown[team] > 0.0 {
                continue;
            }
            let Some(gk) = self.teams[team].goalkeeper_index() else {
                continue;
            };
            let gk_pos = self.teams[team].players[gk].pos;
            let side = self.defending_goal_side(team);
            let goal = self.pitch.goal_center(side);
            // Sólo un balón que amenaza el arco: el que se va a otra parte no se
            // toca (el arquero no se lo juega a lo loco).
            if (goal - self.ball.pos).dot(self.ball.velocity) <= 0.0 {
                continue;
            }
            let relative = self.ball.pos - gk_pos;
            let speed_sq = self.ball.velocity.length_sq().max(1e-4);
            let closest_t = (-relative.dot(self.ball.velocity) / speed_sq).clamp(0.0, 1.0);
            let closest = (relative + self.ball.velocity * closest_t).length();
            let reach = 1.2 + self.ball.height.clamp(0.0, 2.7) * 0.3;
            if closest > reach {
                continue;
            }
            self.keeper_save_cooldown[team] = 0.5;
            self.stats.keeper_body_blocks[team] += 1;
            // Bloqueo: el balón rebota lejos del arco y del cuerpo del arquero.
            let away = (self.ball.pos - goal)
                .normalized_or((self.pitch.center() - goal).normalized_or(Vec2::X));
            let lateral = if self.ball.pos.y < goal.y { -1.0 } else { 1.0 };
            let speed = self.ball.speed();
            self.ball.velocity = (away * 0.7 + Vec2::new(0.0, lateral * 0.6))
                .normalized_or(away)
                * (speed * 0.35).max(2.0);
            self.ball.vertical_velocity = 2.0;
            self.ball.height = self.ball.height.min(0.6);
            self.ball.spin = 0.0;
            self.ball.last_touch = Some(PlayerRef {
                team,
                player: gk,
            });
            self.teams[team].players[gk].kick_timer = 0.15;
            self.teams[team].players[gk].jump_timer = 0.25;
            self.commit_keeper_dive(team, gk, self.ball.pos);
            return true;
        }
        false
    }

    /// Saque rápido del arquero: pase seguro a un compañero o despeje largo.
    fn keeper_distribute(&mut self, team: usize, keeper: usize) {
        self.keeper_hold[team] = 0.0;
        // Variedad de saques con la mano (raso, al hueco, soltar al piso) según
        // la presión y las opciones. Si no aplica, sigue el saque de siempre.
        if self.keeper_hand_action(team, keeper) {
            self.teams[team].players[keeper].action_cooldown = 0.6;
            return;
        }
        let owner = PlayerRef { team, player: keeper };
        let pos = self.teams[team].players[keeper].pos;
        let dir = self.teams[team].attacking_dir;
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        // No se juega corto hacia atrás: un pase al propio arco termina en gol
        // en contra. El receptor tiene que estar más adelante que el arquero.
        let receiver = self
            .best_pass_option(team, keeper, true)
            .filter(|receiver| {
                let mate = &self.teams[team].players[*receiver];
                mate.pos.distance(own_goal) > pos.distance(own_goal) + 6.0
            });
        if let Some(receiver) = receiver {
            let (mate_pos, lane) = {
                let mate = &self.teams[team].players[receiver];
                (
                    self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.3),
                    self.pass_lane_clear(team, pos, mate.pos),
                )
            };
            let distance = pos.distance(mate_pos);
            if distance <= 24.0 && lane {
                // Salida corta al pie: el arquero juega raso al compañero libre.
                self.pass_to(owner, mate_pos, Some(receiver), true);
            } else {
                let apex = (2.4 + distance * 0.05).clamp(2.8, 6.5);
                self.arc_kick(owner, mate_pos, apex, true, Some(receiver));
            }
        } else {
            let target = Vec2::new(
                self.pitch.center().x + dir * 25.0,
                self.rng.range_f32(10.0, self.pitch.width - 10.0),
            );
            self.arc_kick(owner, target, 6.0, false, None);
        }
        self.teams[team].players[keeper].action_cooldown = 0.6;
    }

    fn owner_decision(&mut self, owner: PlayerRef, dt: f32) {
        let (pos, cooldown, is_gk, team, index) = {
            let p = &self.teams[owner.team].players[owner.player];
            (p.pos, p.action_cooldown, p.is_goalkeeper(), owner.team, owner.player)
        };
        if cooldown > 0.0 {
            return;
        }
        // Acciones de PES de la IA (pared, centro raso/anticipado, filigrana,
        // amague): cada una tiene su probabilidad y contexto.
        if self.ai_action(owner, dt) {
            return;
        }
        let goal = self.attacking_goal(team);
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        let distance = pos.distance(goal);
        let own_third = pos.distance(own_goal) < 35.0;
        let pressure = self.nearest_opponent_distance(team, pos);
        let dir = self.teams[team].attacking_dir;
        let params = self.difficulty_params(team);
        let plan = self.instructions(team);
        // Ventana de contragolpe: acaba de recuperar y busca ir directo.
        let countering = plan.style == PlayingStyle::Counter && self.counter_timer[team] > 0.0;

        if is_gk {
            // Con las manos, el saque lo decide la tenencia
            // (update_keeper_hold), no un reparto instantáneo al atraparlo.
            if self.keeper_holding_hands[team] {
                return;
            }
            // Con los pies (cesión): juega como un jugador más y saca rápido
            // para no quedar parado con la pelota en su área.
            if self.rng.chance(3.0 * dt) {
                if let Some(receiver) = self.best_pass_option(team, index, true) {
                    let mate_pos = {
                        let mate = &self.teams[team].players[receiver];
                        self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.3)
                    };
                    self.pass_to(owner, mate_pos, Some(receiver), true);
                } else {
                    let target = Vec2::new(
                        self.pitch.center().x + dir * 30.0,
                        self.rng.range_f32(8.0, self.pitch.width - 8.0),
                    );
                    self.arc_kick(owner, target, 6.5, false, None);
                }
                self.teams[team].players[index].action_cooldown = 0.6;
            }
            return;
        }

        // Encerrado en el propio tercio: primero se sale jugando corto; el
        // despeje largo queda como último recurso si no hay opción segura.
        if own_third && pressure < 2.5 {
            if let Some(receiver) = self.best_pass_option(team, index, true) {
                if self.rng.chance(2.2 * dt) {
                    let mate = &self.teams[team].players[receiver];
                    let mate_pos = self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.3);
                    self.pass_to(owner, mate_pos, Some(receiver), true);
                    return;
                }
            } else if self.rng.chance(0.8 * dt) {
                let target = Vec2::new(
                    self.pitch.center().x + dir * 30.0,
                    self.rng.range_f32(8.0, self.pitch.width - 8.0),
                );
                self.arc_kick(owner, target, 6.5, false, None);
                self.teams[team].players[index].action_cooldown = 0.5;
                return;
            }
        }

        // Remate: dentro del área se remata casi de inmediato; cerca del arco
        // con espacios también se intenta. Lejos, se prioriza jugar.
        let in_box = self.pitch.in_penalty_area(
            pos,
            geometry::attacking_goal(self.teams[team].attacking_dir),
        );
        if distance < 30.0 {
            let finishing = self.teams[team].players[index].attributes.finishing as f32;
            let attacking = self.teams[team].tactics.attacking as f32;
            let attack_factor = 0.8 + attacking / 100.0 * 0.4;
            // Desde ángulos malos conviene más centrar o pasar.
            let angle = self.shot_angle_quality(team, pos);
            let shoot_rate = (if in_box {
                2.0
            } else if distance < 24.0 && pressure > 0.8 {
                0.5 + (finishing / 99.0) * 0.8
            } else {
                0.1
            }) * attack_factor
                * (0.25 + angle * 0.9)
                * (1.0 + self.urgency(team).max(0.0) * 0.8)
                * (1.0 - params.mistake * 0.5);
            if self.rng.chance(shoot_rate * dt) {
                self.shoot_placed(owner, distance);
                return;
            }
        }

        // Centro desde la banda en el tercio ofensivo. Con gente atacando el
        // área se centra; sin nadie en el área es más un pelotazo que un centro.
        let in_final_third = (pos.x - self.pitch.center().x) * dir > 20.0;
        let wide = (pos.y - self.pitch.center().y).abs() > 16.0;
        if in_final_third && wide && distance < 38.0 {
            let side = geometry::attacking_goal(dir);
            let box_attackers = self.teams[team]
                .players
                .iter()
                .filter(|mate| {
                    mate.on_pitch
                        && !mate.sent_off
                        && !mate.is_goalkeeper()
                        && (self.pitch.in_penalty_area(mate.pos, side)
                            || self.pitch.in_penalty_area(mate.target, side))
                })
                .count();
            // Sin nadie atacando el área el centro es un pelotazo: mejor
            // seguir jugando.
            let rate = match box_attackers {
                0 => 0.0,
                1 => 1.0,
                _ => 1.5,
            };
            if self.rng.chance(rate * dt) {
                self.cross(owner);
                return;
            }
        }

        // Centro raso atrás desde la línea de fondo.
        let byline = if dir > 0.0 {
            pos.x > self.pitch.length - 12.0
        } else {
            pos.x < 12.0
        };
        if byline && wide && self.rng.chance(2.0 * dt) {
            self.cutback(owner);
            return;
        }

        // Pase.
        let tempo_factor = 0.75 + plan.tempo as f32 / 100.0 * 0.5;
        let style_factor = match plan.style {
            // Posesión: se toca más, sobre todo bajo presión.
            PlayingStyle::Possession => {
                if pressure < 2.5 {
                    1.25
                } else {
                    1.1
                }
            }
            // Contragolpe: directo en la ventana, pausado si no hay opción.
            PlayingStyle::Counter => {
                if countering {
                    1.3
                } else {
                    0.9
                }
            }
            PlayingStyle::Balanced => 1.0,
        };
        let pass_rate = if pressure < 2.0 {
            1.4 * tempo_factor
        } else {
            0.45 * tempo_factor
        } * style_factor
            * (1.0 + params.mistake * 0.4);
        if self.rng.chance(pass_rate * dt) {
            if let Some(receiver) = self.best_pass_option(team, index, false) {
                let mate = &self.teams[team].players[receiver];
                // Pase con ventaja: se apunta a donde va el compañero, no a
                // donde está.
                let mate_pos = self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.35);
                self.pass_to(owner, mate_pos, Some(receiver), true);
                return;
            }
        }

        // Cambio de banda si el otro sector queda libre.
        let switch_rate = if plan.style == PlayingStyle::Possession {
            0.18
        } else {
            0.10
        };
        if self.rng.chance(switch_rate * dt) && self.switch_play(owner) {
            return;
        }

        // Pase filtrado: más probable si un delantero está arrancando al espacio.
        let breaking = self.teams[team]
            .players
            .iter()
            .any(|mate| mate.break_timer > 0.0 && mate.on_pitch && !mate.sent_off);
        let direct = if countering { 2.2 } else { 1.0 };
        if self.rng.chance(if breaking { 1.2 } else { 0.15 } * direct * dt) {
            if countering {
                self.stats.counter_attacks[team] += 1;
            }
            self.through_pass(owner);
            return;
        }

        // Toque de gambeta ocasional para salir de la marca.
        if pressure < 2.2 && self.rng.chance(0.4 * dt) {
            self.knock_on(owner, Vec2::ZERO);
            return;
        }

        // Regate: avanzar hacia el arco esquivando la presión.
        let mut desired = (goal - pos).normalized_or(Vec2::new(dir, 0.0));
        if pressure < 2.5 {
            let avoid = (pos - self.nearest_opponent_pos(team, pos))
                .normalized_or(Vec2::Y);
            desired = (desired + avoid * 0.8).normalized_or(desired);
        }
        let target = self.pitch.clamp_to_pitch(pos + desired * 5.0);
        self.teams[team].players[index].target = target;
        // Sin cooldown: el portador re-evalúa cada paso. Si no, las
        // probabilidades por segundo (que se escalan con dt) quedan diluidas y
        // la IA casi nunca remata ni pasa.
    }

    fn nearest_opponent_pos(&self, team: usize, point: Vec2) -> Vec2 {
        self.nearest_opponent(team, point)
            .map(|p| p.pos)
            .unwrap_or(point + Vec2::X)
    }

    /// Receptor de un pase humano según el nivel de asistencia de pase.
    ///
    /// - Manual: nunca elige; el pase sale apuntado a mano.
    /// - Semi: el comportamiento clásico (dirección fuerte, receptor libre).
    /// - Automático: el mejor disponible, sin mirar la dirección.
    fn pass_choice(&self, team: usize, passer: usize, direction: Vec2) -> Option<PassChoice> {
        let aimed = direction.length_sq() > 0.01;
        match self.assist.pass {
            AssistLevel::Manual => Some(PassChoice::Manual),
            AssistLevel::Semi => {
                if aimed {
                    let receiver = self
                        .best_pass_option_towards(team, passer, direction, true)
                        .filter(|index| {
                            let delta = self.teams[team].players[*index].pos
                                - self.teams[team].players[passer].pos;
                            delta
                                .normalized_or(direction)
                                .dot(direction.normalized_or(Vec2::X))
                                > 0.2
                        });
                    Some(
                        receiver
                            .map(PassChoice::Assisted)
                            .unwrap_or(PassChoice::Manual),
                    )
                } else {
                    self.best_pass_option(team, passer, true)
                        .map(PassChoice::Assisted)
                }
            }
            AssistLevel::Automatico => self
                .best_pass_option(team, passer, true)
                .map(PassChoice::Assisted)
                .or(if aimed {
                    Some(PassChoice::Manual)
                } else {
                    None
                }),
        }
    }

    /// Compañero al que iría un pase apuntado a mano en `aim` (misma cuenta que
    /// usa [`MatchEngine::manual_pass`] para registrar al receptor).
    fn manual_pass_receiver(&self, team: usize, passer: usize, aim: Vec2) -> Option<usize> {
        let pos = self.teams[team].players[passer].pos;
        let aim = aim.normalized_or(Vec2::new(self.teams[team].attacking_dir, 0.0));
        self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(i, mate)| *i != passer && mate.on_pitch && !mate.sent_off)
            .map(|(i, mate)| {
                let alignment = (mate.pos - pos).normalized_or(aim).dot(aim);
                (i, alignment - mate.pos.distance(pos) * 0.004)
            })
            .filter(|(_, score)| *score > 0.55)
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
    }

    /// Receptor que elegiría el pase raso del jugador controlado, para la vista
    /// previa que dibuja la app.
    fn pass_preview_receiver(
        &self,
        team: usize,
        passer: usize,
        direction: Vec2,
    ) -> Option<usize> {
        match self.pass_choice(team, passer, direction)? {
            PassChoice::Assisted(index) => Some(index),
            PassChoice::Manual => {
                let aim = direction
                    .normalized_or(Vec2::new(self.teams[team].attacking_dir, 0.0));
                self.manual_pass_receiver(team, passer, aim)
            }
        }
    }

    fn best_pass_option(&self, team: usize, passer: usize, include_backward: bool) -> Option<usize> {
        let p = &self.teams[team].players[passer];
        let dir = self.teams[team].attacking_dir;
        let plan = self.instructions(team);
        // Presión sobre el que tiene el balón: apurado, el pase corto y seguro
        // vale más que el pelotazo.
        let passer_pressure = self.nearest_opponent_distance(team, p.pos);
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == passer || !mate.on_pitch || mate.sent_off || mate.must_leave() {
                continue;
            }
            let delta = mate.pos - p.pos;
            let dist = delta.length();
            if dist < 3.0 || dist > 48.0 {
                continue;
            }
            let forward = delta.x * dir;
            if !include_backward && forward < -10.0 {
                continue;
            }
            let openness = self.nearest_opponent_distance(team, mate.pos).min(14.0);
            let lane = self.pass_lane_clear(team, p.pos, mate.pos);
            let shadow = self.lane_shadow(team, p.pos, mate.pos);
            let progress = (mate.pos.x - p.pos.x) * dir;
            // El pase corto y limpio es la base del juego: se castiga la
            // distancia y, sobre todo, el pelotazo (más allá de 20 m el costo
            // por metro sube). Un compañero libre y adelantado igual gana.
            let mut score = forward * 0.35 + openness * 1.1 - dist * 0.18 + progress * 0.10
                - (dist - 18.0).max(0.0) * 0.55;
            // Sombra del carril: un pase tapado vale menos, salvo que el
            // bloqueador esté encima del pasador (el bombeado lo supera).
            score += (shadow - 0.55) * 5.0;
            if spatial::lead_pass_priority(shadow, mate.break_timer > 0.0) {
                score += 4.0;
            }
            // El estilo cambia qué pase se elige: la posesión cuida el balón
            // (corto y a un compañero libre); el contragolpe busca progresar.
            match plan.style {
                PlayingStyle::Possession => {
                    score -= dist * 0.08;
                    score += openness * 0.35;
                }
                PlayingStyle::Counter => score += forward * 0.15,
                PlayingStyle::Balanced => {}
            }
            // Apoyo corto: con el portador presionado, el compañero cerca y
            // libre es la salida natural (pared, apoyo, triangulación).
            if passer_pressure < 3.0 && dist <= 22.0 && lane {
                score += if dist <= 14.0 { 4.0 } else { 2.5 };
            }
            // Triangulación: el que corre después de pasar ofrece la devolución.
            if lane && dist <= 20.0 && mate.run_timer > 0.0 {
                score += 3.0;
            }
            // Un receptor muy marcado no sirve aunque esté adelantado.
            if openness < 2.0 {
                score -= 4.0;
            }
            // Visión de la IA: con poca, elige por cercanía más que por peligro.
            let vision = self.difficulty_params(team).vision;
            if vision < 1.0 {
                let naive = forward * 0.2 + openness * 0.3 - dist * 0.12;
                score = score * vision + naive * (1.0 - vision);
            }
            if mate.position.is_forward() {
                score += 1.5;
            }
            if !lane {
                score -= 12.0;
            }
            // Uno-dos: si el compañero acaba de pasar y sigue de largo, devolverle.
            if lane && forward > 2.0 && mate.run_timer > 0.0 {
                score += 6.0;
            }
            let offside = self.offside_margin(team, i);
            if offside > 0.0 {
                // Jugar a un adelantado regala un offside: el castigo crece con
                // los metros. Una corrida en marcha merece algo de confianza,
                // pero el receptor que ahora persigue el balón no debe
                // condenarse a un offside seguro.
                score -= if mate.break_timer > 0.0 {
                    9.0 + offside * 3.0
                } else {
                    18.0 + offside * 4.0
                };
            }
            if mate.break_timer > 0.0 {
                // El que arranca al espacio es una opción de pase real.
                score += 2.5;
            }
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        best.filter(|(_, s)| *s > 0.0).map(|(i, _)| i)
    }

    /// Como [`Self::best_pass_option`], pero prioriza compañeros en la
    /// dirección que está mirando el jugador.
    fn best_pass_option_towards(
        &self,
        team: usize,
        passer: usize,
        direction: Vec2,
        include_backward: bool,
    ) -> Option<usize> {
        let from = self.teams[team].players[passer].pos;
        let aim = direction.normalized_or(Vec2::X);
        let dir = self.teams[team].attacking_dir;
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == passer || !mate.on_pitch || mate.sent_off || mate.must_leave() {
                continue;
            }
            let delta = mate.pos - from;
            let dist = delta.length();
            if dist < 3.0 || dist > 48.0 {
                continue;
            }
            let alignment = delta.normalized_or(aim).dot(aim);
            if alignment < 0.25 {
                continue;
            }
            let forward = delta.x * dir;
            if !include_backward && forward < -10.0 {
                continue;
            }
            let openness = self.nearest_opponent_distance(team, mate.pos).min(14.0);
            let lane = self.pass_lane_clear(team, from, mate.pos);
            let shadow = self.lane_shadow(team, from, mate.pos);
            let mut score = alignment * 25.0 + openness * 0.8 - dist * 0.08 + forward * 0.2
                + (shadow - 0.55) * 4.0;
            if spatial::lead_pass_priority(shadow, mate.break_timer > 0.0) {
                score += 3.0;
            }
            if !lane {
                score -= 12.0;
            }
            if self.is_offside_position(team, i) {
                score -= 10.0;
            }
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        best.map(|(i, _)| i)
            .or_else(|| self.best_pass_option(team, passer, include_backward))
    }

    fn pass_lane_clear(&self, team: usize, from: Vec2, to: Vec2) -> bool {
        let other = 1 - team;
        for p in &self.teams[other].players {
            if !p.on_pitch || p.sent_off {
                continue;
            }
            if geometry::point_segment_distance(p.pos, from, to) < 1.4 {
                return false;
            }
        }
        true
    }

    /// Patea con un arco: el balón sube hasta `apex` metros y cae sobre
    /// `target`. La velocidad horizontal sale del tiempo de vuelo, así que el
    /// pase llega a destino en vez de quedar corto o largo.
    fn arc_kick(
        &mut self,
        owner: PlayerRef,
        target: Vec2,
        apex: f32,
        is_pass: bool,
        receiver: Option<usize>,
    ) {
        let from = self.teams[owner.team].players[owner.player].pos;
        let gravity = self.effective_physics().gravity;
        let lift = MatchBall::lift_for_apex(apex, gravity);
        let time = MatchBall::air_time(lift, gravity).max(0.25);
        let distance = from.distance(target);
        // 0.92 compensa la resistencia del aire: sin esto el balón queda corto.
        let power = (distance / (time * 0.92)).clamp(5.0, 33.0);
        self.kick_ball(owner, target, power, lift, is_pass, receiver);
    }

    /// Pase a un punto: raso y fuerte si el destino está cerca, elevado si es
    /// largo. La mayoría de los pases van por el piso; el balón sólo se levanta
    /// cuando la distancia lo justifica.
    fn pass_to(
        &mut self,
        owner: PlayerRef,
        target: Vec2,
        receiver: Option<usize>,
        is_pass: bool,
    ) {
        let from = self.teams[owner.team].players[owner.player].pos;
        let mut target = target;
        // Pase a la corrida (lead pass): se apunta a donde el receptor va a
        // estar cuando llegue el balón, priorizado si rompe la línea con el
        // carril abierto.
        if let Some(receiver) = receiver {
            let mate = &self.teams[owner.team].players[receiver];
            if mate.on_pitch && mate.break_timer > 0.0 {
                let speed = Self::pass_speed_for(from.distance(mate.pos));
                let shadow = self.lane_shadow(owner.team, from, mate.pos);
                if spatial::lead_pass_priority(shadow, true) {
                    let lead = spatial::lead_pass_target(from, mate.pos, mate.vel, speed);
                    target = self.pitch.clamp_to_pitch(lead.point);
                    self.stats.lead_passes[owner.team] += 1;
                }
            }
        }
        let distance = from.distance(target);
        // Sombra del carril final: decide si el pase sale raso o bombeado.
        let defenders = self.defender_shadows(owner.team);
        let speed = Self::pass_speed_for(distance);
        let shadow = spatial::pass_lane_openness(from, target, speed, &defenders);
        let blocker_u = spatial::closest_blocker_u(from, target, &defenders);
        let passing = self.teams[owner.team].players[owner.player].attributes.passing;
        match crate::decisions::pass_style(shadow, blocker_u, distance, passing) {
            crate::decisions::PassLift::Lob => {
                self.stats.lob_passes[owner.team] += 1;
                let apex =
                    (1.5 + distance * 0.04 + (1.0 - shadow) * 1.6).clamp(1.5, 3.8);
                self.arc_kick(owner, target, apex, is_pass, receiver);
            }
            crate::decisions::PassLift::Ground => {
                if distance > 30.0 {
                    let apex = (1.0 + distance * 0.05).clamp(1.5, 3.8);
                    self.arc_kick(owner, target, apex, is_pass, receiver);
                } else {
                    let power = (distance * 0.50 + 2.0).clamp(7.0, 24.0);
                    self.kick_ball(owner, target, power, 0.0, is_pass, receiver);
                }
            }
        }
    }

    /// Lateral con las manos (Ley 15): el balón sale de las manos por encima de
    /// la cabeza y cae en el campo como un lanzamiento, no como una patada.
    ///
    /// La balística se calcula desde la altura de las manos hasta el piso, así
    /// el balón cae en el objetivo en vez de quedar corto. Un gol directo de
    /// lateral no vale: lo resuelve [`MatchEngine::score_goal`].
    fn throw_ball_in(&mut self, owner: PlayerRef, target: Vec2, power: f32) {
        if self.register_touch(owner) {
            self.commit_double_touch(owner.team);
            return;
        }
        let team = owner.team;
        let from = self.teams[team].players[owner.player].pos;
        let gravity = self.effective_physics().gravity.max(0.1);
        let passing = self.teams[team].players[owner.player].attributes.passing as f32;
        let error = (1.0 - passing / 99.0)
            * 0.10
            * self.difficulty_params(team).pass_error
            * self.weather.pass_error_factor()
            * self.teams[team].players[owner.player].error_factor();
        let dir = (target - from)
            .normalized_or(Vec2::X)
            .rotate(self.rng.range_f32(-error, error));
        let distance = from.distance(target).max(1.0);
        // Más potencia = lanzamiento más tenso (menos tiempo de vuelo). La
        // velocidad horizontal sale de ese tiempo, así el balón cae en el
        // objetivo y no queda corto ni largo.
        let wanted_flight = ((0.55 + distance * 0.035)
            * (1.2 - power.clamp(0.1, 1.0) * 0.35))
            .clamp(0.4, 1.8);
        let speed = (distance / wanted_flight).clamp(4.0, 24.0);
        let flight = distance / speed;
        // Impulso vertical para caer en el objetivo desde la altura de las
        // manos: v = g·t/2 − h/t.
        let vertical = 0.5 * gravity * flight - THROW_IN_HOLD_HEIGHT / flight;
        self.ball.owner = None;
        self.ball.pos = from;
        self.ball.height = THROW_IN_HOLD_HEIGHT;
        self.ball.velocity = dir * speed;
        self.ball.vertical_velocity = vertical;
        self.ball.spin = 0.0;
        self.ball.last_touch = Some(owner);
        self.throw_hold = None;
        self.throw_in_taker = Some(owner);
        let p = &mut self.teams[team].players[owner.player];
        p.touches += 1;
        p.facing = dir;
        // Gesto de saque: brazos arriba (pose de salto) y bloqueo del primer
        // toque, que lo distingue de una patada.
        p.jump_timer = p.jump_timer.max(0.35);
        p.kick_timer = p.kick_timer.max(0.35);
        self.stats.throw_ins[team] += 1;
        // El lateral es excepción al offside (Ley 11) y a la cesión (Ley 12):
        // no deja foto de offside ni convierte al arquero en infractor.
        self.offside_exempt_kick = false;
        self.offside_pending = None;
        self.keeper_backpass = [false; 2];
    }

    fn kick_ball(
        &mut self,
        owner: PlayerRef,
        target: Vec2,
        power: f32,
        lift: f32,
        is_pass: bool,
        receiver: Option<usize>,
    ) {
        self.kick_ball_with_intent(owner, target, power, lift, is_pass, receiver, KickIntent::Normal);
    }

    /// [`MatchEngine::kick_ball`] con una intención explícita: el pase filtrado
    /// aprovecha `PlayerSkill::IncisivePass` y sufre menos error de puntería.
    fn kick_ball_with_intent(
        &mut self,
        owner: PlayerRef,
        target: Vec2,
        power: f32,
        lift: f32,
        is_pass: bool,
        // El receptor elegido por la IA ya no decide el offside: se juzga con
        // la foto de todos los compañeros adelantados al momento del toque.
        receiver: Option<usize>,
        intent: KickIntent,
    ) {
        // Un ejecutor de reinicio que vuelve a patear antes que otro jugador
        // comete doble toque (Leyes 13 a 17).
        if self.register_touch(owner) {
            self.commit_double_touch(owner.team);
            return;
        }
        let from = self.teams[owner.team].players[owner.player].pos;
        let dir = (target - from).normalized_or(Vec2::X);
        // Error de puntería según el atributo de pase.
        let passing = self.teams[owner.team].players[owner.player].attributes.passing as f32;
        // El cansancio (y la lesión) agrandan el error: el pase del fatigado se
        // va más largo.
        let kicker = &self.teams[owner.team].players[owner.player];
        let fatigue = kicker.error_factor();
        let skills = kicker.skills();
        let skill_error_scale = skills.pass_error_scale(intent == KickIntent::Through);
        let error = (1.0 - passing / 99.0)
            * 0.18
            * (1.2 - self.ai_skill(owner.team) * 0.5)
            * self.difficulty_params(owner.team).pass_error
            * self.weather.pass_error_factor()
            * (1.0 - self.momentum(owner.team) * 0.12)
            // La moral es otra señal (no repite el momentum): con buen ánimo el
            // pase sale más limpio.
            / self.emotion_factor(owner.team, EmotionAspect::PassPrecision)
            * fatigue
            * skill_error_scale;
        if skill_error_scale < 1.0 {
            self.stats.skill_usage[owner.team].record(PlayerSkill::IncisivePass);
        }
        let angle_error = self.rng.range_f32(-error, error);
        let velocity = dir.rotate(angle_error) * power;
        self.ball.kick(velocity, lift, owner);
        // Cesión (Ley 12): el último toque fue un pie de un compañero de campo.
        // El arquero no puede tomar ese balón con las manos; un cabezazo, un
        // pecho o un lateral sí lo habilitan.
        let is_keeper = self.teams[owner.team].players[owner.player].is_goalkeeper();
        self.keeper_backpass[owner.team] = !is_keeper;
        self.keeper_backpass[1 - owner.team] = false;
        self.throw_in_taker = None;
        {
            let kicker = &mut self.teams[owner.team].players[owner.player];
            kicker.touches += 1;
            kicker.kick_timer = 0.3;
            // El cuerpo acompaña el gesto técnico: se patea hacia donde va.
            kicker.facing = dir;
        }
        if is_pass {
            self.stats.passes[owner.team] += 1;
            // Todo pase es un intento: se completa sólo si llega a un compañero.
            self.begin_pass_attempt(owner);
            let pass_distance = from.distance(target);
            if pass_distance <= SHORT_PASS_DISTANCE {
                self.stats.passes_short[owner.team] += 1;
            }
            if pass_distance >= LONG_PASS_DISTANCE {
                self.stats.passes_long[owner.team] += 1;
            }
            if lift > 0.5 {
                self.stats.passes_lofted[owner.team] += 1;
            }
            // Juego abierto con el pie: sin reinicios ni saques del arquero.
            if self.phase == MatchPhase::Playing
                && !self.teams[owner.team].players[owner.player].is_goalkeeper()
            {
                self.stats.passes_open[owner.team] += 1;
                if pass_distance <= SHORT_PASS_DISTANCE {
                    self.stats.passes_short_open[owner.team] += 1;
                }
                if pass_distance >= LONG_PASS_DISTANCE {
                    self.stats.passes_long_open[owner.team] += 1;
                }
                if lift > 0.5 {
                    self.stats.passes_lofted_open[owner.team] += 1;
                }
            }
            self.teams[owner.team].players[owner.player].passes += 1;
            self.teams[owner.team].players[owner.player].run_timer = 1.2;
            self.last_passer = Some((owner, self.clock.elapsed));
            // El receptor elegido sigue el balón: queda registrado para que
            // ajuste su trayectoria al encuentro (no se desentiende).
            if let Some(receiver) = receiver {
                self.track_pass_flight(owner.team, receiver, target);
            }
        } else {
            self.last_passer = None;
        }
        // El receptor elegido por la IA no decide el offside (se juzga con la
        // foto de todos los compañeros adelantados al momento del toque), pero
        // sí sirve para medir cuántos pases se juegan a un adelantado.
        if is_pass {
            if let Some(receiver) = receiver {
                if self.is_offside_position(owner.team, receiver) {
                    self.stats.passes_to_offside[owner.team] += 1;
                }
            }
        }
        // La foto del offside se toma en el instante del toque, sea pase,
        // remate o despeje: el jugador que reciba después se juzga con las
        // posiciones de ahora. En un pase, la línea rival puede intentar la
        // trampa antes de la foto.
        if is_pass {
            self.attempt_offside_trap(owner.team);
        }
        self.record_offside_snapshot(owner);
    }

    /// Remate neutro hacia el centro del arco (lo usan los tests del motor y
    /// sirve de base); la IA usa [`Self::shoot_placed`].
    #[cfg_attr(not(test), allow(dead_code))]
    fn shoot(&mut self, owner: PlayerRef, distance: f32) {
        let shooting = self.teams[owner.team].players[owner.player].attributes.shooting as f32;
        let power = (0.55 + shooting / 400.0).clamp(0.4, 0.9);
        self.shoot_aimed(owner, distance, power, 0.0);
    }
    /// Remate elegido por la IA: apunta al palo libre del arco (el opuesto al
    /// arquero rival), con error según la dificultad.
    fn shoot_placed(&mut self, owner: PlayerRef, distance: f32) {
        let shooting = self.teams[owner.team].players[owner.player].attributes.shooting as f32;
        let power = (0.55 + shooting / 400.0).clamp(0.4, 0.9);
        let open = self.open_goal_offset(owner.team);
        // Más error de remate = menos puntería.
        let shot_error = self.difficulty_params(owner.team).shot_error;
        let offset = open * (0.7 / shot_error.max(0.5)).clamp(0.3, 1.0)
            + self.rng.range_f32(-0.15, 0.15) * shot_error;
        self.shoot_aimed(owner, distance, power, offset);
    }

    /// Corrimiento lateral (-1..1) hacia el palo libre del arco: el opuesto al
    /// arquero rival. Lo usan el remate de la IA y el nivel automático del
    /// jugador humano.
    fn open_goal_offset(&self, team: usize) -> f32 {
        let goal = self.attacking_goal(team);
        let keeper_y = self.teams[1 - team]
            .goalkeeper_index()
            .map(|i| self.teams[1 - team].players[i].pos.y)
            .unwrap_or(goal.y);
        ((goal.y - keeper_y) / (self.pitch.goal_width / 2.0)).clamp(-1.0, 1.0)
    }

    /// Remate con potencia (0..1) y dirección lateral (-1..1).
    fn shoot_aimed(&mut self, owner: PlayerRef, distance: f32, power: f32, aim_offset: f32) {
        self.shoot_aimed_kind(owner, distance, power, aim_offset, ShotKind::Normal, 1.0);
    }

    /// Elevación y velocidad de un remate según el tipo, la distancia y la
    /// potencia. Devuelve `(lift, speed)`.
    ///
    /// Un remate normal no va pegado al piso: se resuelve el impulso vertical
    /// balístico para que el balón llegue a la altura del arco a una altura
    /// jugable (media altura o arriba del arquero según potencia y distancia).
    /// El bombeado busca pasar por arriba y el remate bajo va a ras, como debe.
    fn shot_lift_and_speed(&self, distance: f32, power: f32, kind: ShotKind) -> (f32, f32) {
        let gravity = self.effective_physics().gravity.max(0.1);
        let power = power.clamp(0.1, 1.0);
        let distance = distance.max(0.5);
        match kind {
            ShotKind::Normal => {
                let speed = 16.0 + power * 18.0;
                // Tiempo de vuelo horizontal aproximado (la resistencia al aire
                // lo estira un poco): da la altura del arco en ese tiempo.
                let flight = (distance / speed).clamp(0.08, 2.2) * 1.08;
                // Altura al cruzar la línea: crece con la potencia y con la
                // distancia (de lejos se levanta más para colarse entre palos).
                let target_height = (0.30 + power * 1.05)
                    * (0.85 + (distance / 45.0).clamp(0.0, 0.55));
                let lift = target_height / flight + 0.5 * gravity * flight;
                (lift.clamp(0.5, 9.5), speed)
            }
            ShotKind::Low => ((0.05 + power * 0.08), (16.0 + power * 18.0) * 1.12),
            ShotKind::Chip => {
                let apex = (2.0 + distance * 0.05).clamp(2.4, 4.2);
                let lift = MatchBall::lift_for_apex(apex, gravity);
                let time = MatchBall::air_time(lift, gravity).max(0.3);
                (lift, (distance / (time * 0.85)).clamp(8.0, 26.0))
            }
        }
    }

    /// Remate completo. `spread_scale` achica el error de puntería: un penal es
    /// un gesto practicado y no debe repartir como un remate en carrera.
    fn shoot_aimed_kind(
        &mut self,
        owner: PlayerRef,
        distance: f32,
        power: f32,
        aim_offset: f32,
        kind: ShotKind,
        spread_scale: f32,
    ) {
        let team = owner.team;
        // Un remate corona la ventaja: ya no se vuelve a la falta.
        if self.advantage.as_ref().map(|a| a.team) == Some(team) {
            self.advantage = None;
        }
        let goal = self.attacking_goal(team);
        let shooter = &self.teams[team].players[owner.player];
        let finishing = shooter.attributes.finishing as f32;
        let shooting = shooter.attributes.shooting as f32;
        let skills = shooter.skills();
        let power = power.clamp(0.1, 1.0);
        let (lift, speed) = self.shot_lift_and_speed(distance, power, kind);
        let aim_scale = match kind {
            ShotKind::Normal => 1.0,
            ShotKind::Low => 0.8,
            ShotKind::Chip => 0.9,
        };
        let spread = ((1.0 - (finishing + shooting) / 198.0) * 7.0 + distance * 0.08)
            * (1.25 - power * 0.5)
            * (1.15 - self.ai_skill(team) * 0.3)
            * self.difficulty_params(team).shot_error
            * (1.0 - self.momentum(team) * 0.12)
            * self.teams[team].players[owner.player].error_factor()
            * spread_scale.clamp(0.1, 2.0)
            * skills.shot_spread_scale();
        if skills.shot_spread_scale() < 1.0 {
            self.stats.skill_usage[team].record(PlayerSkill::FinesseShot);
        }
        let aim_y = (goal.y
            + aim_offset.clamp(-1.0, 1.0) * (self.pitch.goal_width / 2.0 - 0.25) * aim_scale
            + self.rng.range_f32(-spread, spread))
            .clamp(goal.y - 14.0, goal.y + 14.0);
        let aim = Vec2::new(goal.x, aim_y);
        let trivela = skills.trivela_spin(aim_offset, power);
        if trivela != 0.0 {
            self.stats.skill_usage[team].record(PlayerSkill::Trivela);
        }
        let spin =
            -aim_offset * (4.0 + power * 6.0) + self.rng.range_f32(-1.0, 1.0) + trivela;
        let on_target = (aim_y - goal.y).abs() <= self.pitch.goal_width / 2.0;
        self.stats.shots[team] += 1;
        // Métrica: el remate tiene vuelo real si su pico supera medio metro.
        let gravity = self.effective_physics().gravity.max(0.1);
        if lift * lift / (2.0 * gravity) > 0.5 {
            self.stats.shots_lifted[team] += 1;
        }
        self.teams[team].players[owner.player].shots += 1;
        if on_target {
            self.stats.shots_on_target[team] += 1;
        }
        let player_id = self.player_id(team, owner.player);
        self.event(MatchEventKind::Shot {
            team: self.team_id(team),
            player: player_id,
            on_target,
        });
        self.kick_ball(owner, aim, speed, lift, false, None);
        self.ball.spin = spin;
    }

    /// Remate directo de tiro libre: mira al arco y la pegada del ejecutor
    /// decide la precisión (dispersión) y la comba.
    ///
    /// Es la acción que el panel ofrece siempre en un tiro libre, a cualquier
    /// distancia. En un tiro libre indirecto se ejecuta igual: el gol directo
    /// no vale hasta que otro jugador toque el balón (Ley 13).
    fn free_kick_shot(&mut self, owner: PlayerRef, distance: f32, power: f32, aim_offset: f32) {
        let team = owner.team;
        let attributes = self.teams[team].players[owner.player].attributes;
        let rating = SetPieceSkill::Shot.rating(&attributes, false);
        let power = power.clamp(0.1, 1.0);
        let aim_offset = aim_offset.clamp(-1.0, 1.0);
        // La habilidad achica el error de puntería y agranda la comba.
        let spread_scale = crate::setpiece::free_kick_spread_scale(rating);
        self.shoot_aimed_kind(
            owner,
            distance,
            power,
            aim_offset,
            ShotKind::Normal,
            spread_scale,
        );
        self.ball.spin += crate::setpiece::free_kick_curve(rating, aim_offset, power);
        self.stats.free_kick_shots[team] += 1;
    }

    /// Calidad del ángulo de remate al arco (0..1).
    fn shot_angle_quality(&self, team: usize, pos: Vec2) -> f32 {
        let goal = self.attacking_goal(team);
        let (min_y, max_y) = self.pitch.goal_mouth_y();
        let left = (Vec2::new(goal.x, min_y) - pos).normalized_or(Vec2::X);
        let right = (Vec2::new(goal.x, max_y) - pos).normalized_or(Vec2::X);
        let angle = left.dot(right).clamp(-1.0, 1.0).acos();
        (angle / 0.55).clamp(0.0, 1.0)
    }

    /// Pase raso al borde del área desde la línea de fondo.
    fn cutback(&mut self, owner: PlayerRef) {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        let target = Vec2::new(
            match side {
                GoalSide::Left => 15.0,
                GoalSide::Right => self.pitch.length - 15.0,
            },
            self.pitch.width / 2.0,
        );
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == owner.player || !mate.on_pitch || mate.sent_off || mate.is_goalkeeper() {
                continue;
            }
            let distance_to_target = mate.pos.distance(target);
            if distance_to_target < 12.0 {
                let score = -distance_to_target + mate.attributes.finishing as f32 * 0.1;
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((i, score));
                }
            }
        }
        let (aim, receiver) = match best {
            Some((i, _)) => (self.teams[team].players[i].pos, Some(i)),
            None => (target, None),
        };
        let distance = pos.distance(aim);
        self.kick_ball(
            owner,
            aim,
            (distance * 0.7).clamp(8.0, 18.0),
            0.5,
            true,
            receiver,
        );
    }

    /// Toque de gambeta: empuja la pelota al espacio y acelera al jugador.
    fn knock_on(&mut self, owner: PlayerRef, direction: Vec2) {
        let pos = self.teams[owner.team].players[owner.player].pos;
        let facing = self.teams[owner.team].players[owner.player].facing;
        let dir = if direction.length_sq() > 0.01 {
            direction.normalized_or(facing)
        } else {
            facing.normalized_or(Vec2::X)
        };
        let dribbling =
            self.teams[owner.team].players[owner.player].attributes.dribbling as f32;
        let power = 6.0 + dribbling / 16.0;
        self.ball.kick(dir * power, 0.0, owner);
        let player = &mut self.teams[owner.team].players[owner.player];
        player.burst_timer = 0.5;
        player.run_timer = 0.5;
        // El toque es del jugador, pero no puede retomar la pelota al instante:
        // tiene que perseguirla (si no, la gambeta no existe).
        player.kick_timer = 0.3;
        player.target = self.pitch.clamp_to_pitch(pos + dir * 7.0);
    }

    /// Centro al área buscando un compañero.
    fn cross(&mut self, owner: PlayerRef) {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        self.stats.crosses[team] += 1;

        // Mejor receptor dentro del área: cerca del punto penal y con buen remate.
        let box_center = Vec2::new(
            match side {
                GoalSide::Left => self.pitch.penalty_spot_distance,
                GoalSide::Right => self.pitch.length - self.pitch.penalty_spot_distance,
            },
            self.pitch.width / 2.0,
        );
        let mut best: Option<(usize, f32)> = None;
        let mut box_attackers = 0u32;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == owner.player || !mate.on_pitch || mate.sent_off || mate.is_goalkeeper() {
                continue;
            }
            // Vale el que ya está en el área y el que está entrando: el centro
            // busca a los que atacan el balón, no sólo a los que esperan.
            let in_box = self.pitch.in_penalty_area(mate.pos, side);
            let heading_to_box = self.pitch.in_penalty_area(mate.target, side);
            if !in_box && !heading_to_box {
                continue;
            }
            if in_box {
                box_attackers += 1;
            }
            let proximity = mate.pos.distance(box_center);
            if proximity > 30.0 {
                continue;
            }
            let aerial = mate.attributes.physical as f32 + mate.attributes.finishing as f32 * 0.5;
            let score = aerial - proximity * 0.8 + if in_box { 3.0 } else { 0.0 };
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        self.stats.cross_box_attackers[team] += box_attackers;

        let target = match best {
            Some((receiver, _)) => {
                let mate = &self.teams[team].players[receiver];
                mate.pos + mate.vel * 0.5
            }
            None => box_center,
        };
        let distance = pos.distance(target);
        let apex = (2.6 + distance * 0.08).clamp(3.2, 6.0);
        let receiver = best.map(|(i, _)| i);
        self.start_cross_flight(team, owner.player, target);
        self.arc_kick(owner, target, apex, true, receiver);
        // Centro con comba: el balón se cierra hacia el arco desde la banda.
        let side = if pos.y < target.y { 1.0 } else { -1.0 };
        let trivela = self.teams[team].players[owner.player]
            .skills()
            .trivela_spin(side, 0.6);
        if trivela != 0.0 {
            self.stats.skill_usage[team].record(PlayerSkill::Trivela);
        }
        self.ball.spin = side * 5.5 + trivela;
    }

    /// Duelo aéreo: cabezazo ofensivo o defensivo, o control orientado con el
    /// pecho.
    ///
    /// El alcance depende del salto (estatura + físico + explosividad), el duelo
    /// de la habilidad aérea de cada uno y de la cercanía al punto de caída, y
    /// la acción de la situación del balón, la presión rival y la técnica.
    fn try_header(&mut self) {
        if self.ball.height > 3.0 || self.ball.speed() > 30.0 {
            return;
        }
        let ball_pos = self.ball.pos;
        let ball_height = self.ball.height;
        // Dos listas por equipo: el mejor que puede cabecear (a ≤ 1,3 m) y el
        // mejor que disputa el balón (a ≤ 2,2 m, aunque no llegue a tocarlo).
        // No gana el más cercano: gana el que mejor combina poderío aéreo y
        // posición relativa al punto de caída (AER-01).
        // (índice, equipo, candidato aéreo)
        let mut header: [Option<(usize, usize, crate::tactics::AerialCandidate)>; 2] = [None, None];
        let mut best: [Option<(usize, usize, crate::tactics::AerialCandidate)>; 2] = [None, None];
        for t in 0..2 {
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if !p.on_pitch || p.sent_off || p.kick_timer > 0.0 {
                    continue;
                }
                // Un arquero que puede usar las manos en su área va a buscar el
                // balón con las manos, no de cabeza.
                if p.is_goalkeeper()
                    && self.keeper_hands_allowed(t)
                    && self.pitch.in_penalty_area(p.pos, self.defending_goal_side(t))
                {
                    continue;
                }
                let d = p.pos.distance(ball_pos);
                // Alcance vertical: el balón no puede estar por encima del salto.
                let reach = crate::tactics::aerial_reach(
                    p.height_cm,
                    p.attributes.physical,
                    p.attributes.acceleration,
                );
                if ball_height > reach {
                    continue;
                }
                // Radio de disputa: más lejos no se llega ni molestando.
                if d > 2.2 {
                    continue;
                }
                let skill = crate::tactics::aerial_skill(
                    p.height_cm,
                    p.attributes.physical,
                    p.attributes.acceleration,
                    p.attributes.finishing,
                    p.attributes.ball_control,
                ) + p.skills().aerial_skill_bonus();
                let arrival = d / p.effective_speed().max(1.0);
                let candidate = crate::tactics::AerialCandidate::new(skill, d, arrival);
                // Mejor del equipo: la habilidad manda y estar cerca suma.
                let score = skill + (2.2 - d).max(0.0) * 6.0;
                let better = |current: Option<(usize, usize, crate::tactics::AerialCandidate)>| {
                    current
                        .map(|(_, _, b)| score > b.skill + (2.2 - b.distance).max(0.0) * 6.0)
                        .unwrap_or(true)
                };
                if better(best[t]) {
                    best[t] = Some((i, t, candidate));
                }
                // Alcance horizontal para cabecear: hay que estar debajo.
                if d <= 1.3 && better(header[t]) {
                    header[t] = Some((i, t, candidate));
                }
            }
        }
        let Some(mut taker) = header[0].or(header[1]) else {
            return;
        };
        // Contienda aérea: se resuelve por diferencia de parámetro acotada,
        // tasas distintas para balón alto o normal, ajuste por posición y
        // margen de primer contacto. El que la gana cabecea si llega; si no
        // llega, le complica el cabezazo al que sí.
        let mut execution_scale = 1.0;
        if let (Some(first), Some(second)) = (best[0], best[1]) {
            let duel = crate::tactics::AerialDuel::resolve(first.2, second.2, ball_height);
            self.stats.aerial_duels[0] += 1;
            self.stats.aerial_duels[1] += 1;
            let first_wins = duel.winner(self.rng.next_f32()) == 0;
            let (winner, loser) = if first_wins {
                (first, second)
            } else {
                (second, first)
            };
            self.teams[loser.1].players[loser.0].jump_timer = 0.35;
            if winner.2.distance <= 1.3 {
                // Ganó la contienda y llega al balón: es su cabezazo.
                taker = winner;
            } else if winner.1 != taker.1 {
                // Ganó el salto desde lejos: molesta al que sí llega.
                execution_scale = 0.45;
            }
        }
        let (index, team, candidate) = taker;
        let skill = candidate.skill;
        // Rival más cercano del otro equipo: juego peligroso o choque de cabezas.
        let rival: Option<(usize, usize)> = self
            .closest_players(1 - team, ball_pos, 1)
            .first()
            .filter(|(_, distance)| *distance <= 2.2)
            .map(|(i, _)| (1 - team, *i));
        // Doble toque del ejecutor de un reinicio.
        if self.register_touch(PlayerRef { team, player: index }) {
            self.commit_double_touch(team);
            return;
        }
        // Un toque aéreo es un toque: si el que llega estaba adelantado en la
        // jugada, se cobra offside antes de que juegue el balón.
        if self.resolve_offside_touch(PlayerRef { team, player: index }) {
            return;
        }
        // Pie alto: los dos van al mismo balón y uno llega con la pierna
        // extendida. Juego peligroso: tiro libre indirecto.
        if let Some((other_team, other_index)) = rival {
            if ball_height > 1.5 {
                let other_d = self.teams[other_team].players[other_index]
                    .pos
                    .distance(ball_pos);
                let roll = self.rng.next_f32() * 4.0;
                if crate::rules::high_foot_dangerous(ball_height, other_d, roll) {
                    self.begin_free_kick(other_team, ball_pos, true);
                    return;
                }
            }
            // Choque de cabezas: lesión sin falta y balón a tierra.
            let clash_risk = 0.001 * self.match_kind.injury_risk_factor();
            let injured_team = if self.rng.chance(0.5) { team } else { other_team };
            let injured = if injured_team == team { index } else { other_index };
            let risk = {
                let p = &self.teams[injured_team].players[injured];
                clash_risk * injury::fatigue_injury_factor(p.stamina, p.attributes.stamina)
            };
            if self.rng.chance(risk) && self.injure_player(injured_team, injured, false) {
                self.drop_ball(ball_pos);
                return;
            }
        }
        // Ejecución: ganar la contienda no garantiza conectar bien el balón.
        let execution = (0.42 + skill / 180.0).clamp(0.42, 0.92)
            * execution_scale
            * (1.0 - (ball_height - 1.8).max(0.0) * 0.15).clamp(0.5, 1.0);
        if !self.rng.chance(execution) {
            return;
        }

        let dir = self.teams[team].attacking_dir;
        let goal = self.attacking_goal(team);
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        let attacking_half = (ball_pos.x - self.pitch.center().x) * dir > 0.0;
        let own_box = self.pitch.in_penalty_area(ball_pos, self.defending_goal_side(team));
        let rival_distance = self.nearest_opponent_distance(team, ball_pos);
        let action = crate::tactics::aerial_action(
            attacking_half,
            own_box,
            rival_distance,
            ball_height,
            skill,
        );

        self.stats.aerial_won[team] += 1;
        if let Some((other_team, _)) = rival {
            self.stats.aerial_lost[other_team] += 1;
        }

        // Control orientado: el pecho amortigua el balón y lo baja al piso.
        if action == crate::tactics::AerialAction::ChestControl {
            let owner = PlayerRef { team, player: index };
            let space = (ball_pos - own_goal).normalized_or(Vec2::new(dir, 0.0));
            self.keeper_backpass = [false; 2];
            let p = &mut self.teams[team].players[index];
            p.touches += 1;
            p.close_control_timer = p.close_control_timer.max(0.25);
            p.facing = space;
            self.ball.owner = Some(owner);
            self.ball.last_touch = Some(owner);
            self.ball.height = 0.0;
            self.ball.vertical_velocity = 0.0;
            self.ball.velocity = self.teams[team].players[index].vel;
            self.stats.chest_controls[team] += 1;
            return;
        }

        let physical = self.teams[team].players[index].attributes.physical as f32;
        let (target, power, lift, is_shot) =
            if action == crate::tactics::AerialAction::AttackingHeader {
                (
                    Vec2::new(
                        goal.x,
                        goal.y + self.rng.range_f32(
                            -self.pitch.goal_width / 2.0,
                            self.pitch.goal_width / 2.0,
                        ),
                    ),
                    16.0 + physical / 6.0,
                    0.5,
                    true,
                )
            } else {
                let away = (ball_pos - own_goal).normalized_or(Vec2::X);
                (
                    self.pitch.clamp_to_pitch(
                        ball_pos
                            + away * 30.0
                            + Vec2::new(0.0, self.rng.range_f32(-15.0, 15.0)),
                    ),
                    18.0 + physical / 8.0,
                    4.5,
                    false,
                )
            };

        let owner = PlayerRef { team, player: index };
        let direction = (target - ball_pos).normalized_or(Vec2::new(dir, 0.0));
        self.keeper_backpass = [false; 2];
        self.ball.kick(direction * power, lift, owner);
        self.ball.height = ball_height.max(1.4);
        if is_shot {
            // Cabezazo hacia abajo: baja rápido y entra bajo el travesaño.
            self.ball.vertical_velocity = -1.5;
        }
        self.stats.headers[team] += 1;
        self.teams[team].players[index].touches += 1;
        self.teams[team].players[index].jump_timer = 0.35;
        self.teams[team].players[index].kick_timer = 0.25;
        if self.teams[team].players[index].skills().aerial_skill_bonus() > 0.0 {
            self.stats.skill_usage[team].record(PlayerSkill::Heading);
        }
        self.record_offside_snapshot(owner);

        if is_shot {
            self.stats.shots[team] += 1;
            self.stats.shots_on_target[team] += 1;
            let player_id = self.player_id(team, index);
            self.event(MatchEventKind::Shot {
                team: self.team_id(team),
                player: player_id,
                on_target: true,
            });
        }
    }
    /// Cambia de banda con un pase largo si el compañero lejano está libre.
    fn switch_play(&mut self, owner: PlayerRef) -> bool {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        let dir = self.teams[team].attacking_dir;
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == owner.player || !mate.on_pitch || mate.sent_off || mate.is_goalkeeper() {
                continue;
            }
            let opposite_side =
                (mate.pos.y - self.pitch.center().y) * (pos.y - self.pitch.center().y) < 0.0;
            if !opposite_side {
                continue;
            }
            let openness = self.nearest_opponent_distance(team, mate.pos).min(20.0);
            if openness < 7.0 {
                continue;
            }
            let forward = (mate.pos.x - pos.x) * dir;
            if forward < -10.0 {
                continue;
            }
            let distance = pos.distance(mate.pos);
            if distance < 18.0 {
                continue;
            }
            let score = openness + forward * 0.3 - distance * 0.05;
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        let Some((receiver, _)) = best else {
            return false;
        };
        let mate_pos = self.teams[team].players[receiver].pos;
        let distance = pos.distance(mate_pos);
        let apex = (2.2 + distance * 0.06).clamp(2.6, 5.0);
        self.arc_kick(owner, mate_pos, apex, true, Some(receiver));
        true
    }

    fn through_pass(&mut self, owner: PlayerRef) {
        self.through_pass_aimed(owner, None);
    }

    /// Receptor de un pase filtrado según el nivel de asistencia.
    ///
    /// Semi reproduce la elección clásica: la dirección filtra y suma, y el
    /// resto del puntaje decide. Manual se queda sólo con la alineación al
    /// stick. Automático ignora la dirección y elige el mejor disponible.
    fn through_receiver(&self, team: usize, passer: usize, aim: Option<Vec2>) -> Option<usize> {
        let pos = self.teams[team].players[passer].pos;
        let dir = self.teams[team].attacking_dir;
        let level = self.assist.through_pass;
        let aim_dir = match level {
            AssistLevel::Manual => Some(
                aim.map(|direction| direction.normalized_or(Vec2::new(dir, 0.0)))
                    .unwrap_or(Vec2::new(dir, 0.0)),
            ),
            AssistLevel::Semi => {
                aim.map(|direction| direction.normalized_or(Vec2::new(dir, 0.0)))
            }
            AssistLevel::Automatico => None,
        };
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == passer || !mate.on_pitch || mate.sent_off {
                continue;
            }
            let ahead = (mate.pos.x - pos.x) * dir;
            if ahead < 2.0 {
                continue;
            }
            let dist = mate.pos.distance(pos);
            if dist > 52.0 {
                continue;
            }
            if level == AssistLevel::Manual {
                // Sólo la dirección: el compañero más alineado al stick.
                let aim_dir = aim_dir.unwrap_or(Vec2::X);
                let alignment = (mate.pos - pos).normalized_or(aim_dir).dot(aim_dir);
                if alignment < 0.2 {
                    continue;
                }
                let score = alignment * 100.0 - dist * 0.01;
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((i, score));
                }
                continue;
            }
            let openness = self.nearest_opponent_distance(team, mate.pos).min(15.0);
            let lane = self.pass_lane_clear(team, pos, mate.pos);
            let shadow = self.lane_shadow(team, pos, mate.pos);
            let mut score =
                ahead * 0.8 + openness * 0.9 - dist * 0.05 + (shadow - 0.55) * 4.0;
            if let Some(aim_dir) = aim_dir {
                let alignment = (mate.pos - pos).normalized_or(aim_dir).dot(aim_dir);
                if alignment < 0.1 {
                    continue;
                }
                score += alignment * 15.0;
            }
            if mate.role == crate::ai::AiRole::Attacker {
                score += 3.0;
            }
            if mate.break_timer > 0.0 {
                // El que arranca al espacio es el mejor destinatario del pase
                // filtrado, sobre todo cuando ya está a la altura de la línea
                // (aunque el timing lo haya dejado adelantado).
                // El pase filtrado busca al que arranca habilitado y cerca de
                // la línea (el balón también habilita).
                let line = self.offside_line(team);
                let relative = (mate.pos.x - line) * dir;
                score += if relative > 0.0 {
                    // Adelantado: el pase filtrado es un riesgo asumido.
                    -4.0
                } else if relative > -8.0 {
                    12.0
                } else {
                    4.0
                };
            }
            if !lane {
                score -= 15.0;
            }
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        best.map(|(i, _)| i)
    }

    fn through_pass_aimed(&mut self, owner: PlayerRef, aim: Option<Vec2>) {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        let dir = self.teams[team].attacking_dir;

        if let Some(receiver) = self.through_receiver(team, owner.player, aim) {
            // El que arrancó sigue la jugada hasta el balón.
            if self.teams[team].players[receiver].break_timer > 0.0 {
                self.teams[team].players[receiver].break_timer =
                    self.teams[team].players[receiver].break_timer.max(2.5);
            }
            let mate_break = self.teams[team].players[receiver].break_timer > 0.0;
            let mate_pos = self.teams[team].players[receiver].pos;
            let mate_vel = self.teams[team].players[receiver].vel;
            let mut target = self.pitch.clamp_to_pitch(
                mate_pos
                    + mate_vel * 0.5
                    + Vec2::new(dir * if mate_break { 4.0 } else { 6.0 }, 0.0),
            );
            // Si el receptor está marcado, el pase va al canal libre.
            if mate_break {
                if let Some(mark) = self.nearest_opponent(team, mate_pos) {
                    if mark.pos.distance(mate_pos) < 6.0 {
                        let side = if mate_pos.y >= mark.pos.y { 1.0 } else { -1.0 };
                        target.y =
                            (target.y + side * 5.0).clamp(2.0, self.pitch.width - 2.0);
                    }
                }
            }
            let lane = self.pass_lane_clear(team, pos, target);
            if mate_break {
                // Pase al pie del que arranca: la corrida ya lo dejó en el
                // espacio y el balón debe llegarle a él, no a la zona.
                let feet = self.pitch.clamp_to_pitch(mate_pos + mate_vel * 0.4);
                let distance = pos.distance(feet);
                let power = (12.0 + distance * 0.6).clamp(12.0, 28.0);
                self.kick_ball_with_intent(
                    owner,
                    feet,
                    power,
                    0.0,
                    true,
                    Some(receiver),
                    KickIntent::Through,
                );
            } else if lane {
                let distance = pos.distance(target);
                let power = (10.0 + distance * 0.55).clamp(10.0, 26.0);
                self.kick_ball_with_intent(
                    owner,
                    target,
                    power,
                    0.0,
                    true,
                    Some(receiver),
                    KickIntent::Through,
                );
            } else {
                self.arc_kick(owner, target, 3.2, true, Some(receiver));
            }
        } else if self.assist.through_pass == AssistLevel::Manual {
            // Manual sin compañero alineado: el balón va al espacio en la
            // dirección pedida, sin elegir a nadie.
            let aim = aim
                .unwrap_or(Vec2::new(dir, 0.0))
                .normalized_or(Vec2::new(dir, 0.0));
            let target = self.pitch.clamp_to_pitch(pos + aim * 22.0);
            let power = (8.0 + pos.distance(target) * 0.6).clamp(10.0, 26.0);
            self.kick_ball_with_intent(
                owner,
                target,
                power,
                0.0,
                true,
                None,
                KickIntent::Through,
            );
        } else if let Some(receiver) = self.best_pass_option(team, owner.player, true) {
            let mate_pos = self.teams[team].players[receiver].pos;
            self.pass_to(owner, mate_pos, Some(receiver), true);
        }
    }

    fn try_tackle_committed(
        &mut self,
        team: usize,
        tackler: usize,
        owner: PlayerRef,
        committed: bool,
    ) {
        // No se le quita la pelota a un compañero y un quite en frío no existe.
        if owner.team == team || self.teams[team].players[tackler].tackle_cooldown > 0.0 {
            return;
        }
        let tackler_pos = self.teams[team].players[tackler].pos;
        let owner_pos = self.teams[owner.team].players[owner.player].pos;
        let sliding = self.teams[team].players[tackler].slide_timer > 0.0;
        // Una barrida llega al balón aunque el portador esté más lejos: el
        // contacto se mide contra la pelota, no sólo contra su centro.
        let owner_distance = tackler_pos.distance(owner_pos);
        let distance = if sliding {
            owner_distance.min(tackler_pos.distance(self.ball.pos))
        } else {
            owner_distance
        };
        // Alcance real: no se roba a distancia. Una barrida llega más lejos.
        let reach = if sliding {
            SLIDE_REACH
        } else {
            TACKLE_REACH
        };
        if distance > reach {
            self.teams[team].players[tackler].tackle_cooldown = 0.35;
            return;
        }
        // Contacto corporal real: los cuerpos se tocan. Una barrida extiende
        // las piernas y llega más lejos que una carga de pie.
        let body_contact = owner_distance
            <= if sliding {
                crate::contact::SLIDE_CONTACT
            } else {
                crate::contact::STANDING_CONTACT
            };
        if body_contact {
            self.register_player_contact(
                team,
                tackler,
                owner.team,
                owner.player,
                if sliding {
                    ContactKind::Sliding
                } else {
                    ContactKind::Standing
                },
            );
        }
        // Toque del balón (sin tocar el cuerpo): una barrida puede jugar la
        // pelota antes de enganchar al rival.
        let ball_contact = sliding
            && tackler_pos.distance(self.ball.pos) <= SLIDE_REACH
            && self.ball.height < 1.0;
        // Cargar contra el arquero que tiene el balón en las manos no es un
        // quite: es falta del rival (Ley 12). Se cobra falta, tarjeta según
        // gravedad y el arquero conserva la pelota; un gol posterior del
        // infractor queda anulado por la infracción registrada.
        let keeper_in_box = self.pitch.in_penalty_area(
            self.teams[owner.team].players[owner.player].pos,
            self.defending_goal_side(owner.team),
        );
        if self.teams[owner.team].players[owner.player].is_goalkeeper()
            && self.keeper_holding_hands[owner.team]
            && keeper_in_box
        {
            self.teams[team].players[tackler].tackle_cooldown = 0.8;
            self.keeper_challenge_foul(team, tackler, owner.team, owner.player, sliding);
            return;
        }
        // Métrica de 1v1: cada intento de quite es un duelo; el ganado se
        // cuenta aparte cuando la entrada prospera.
        self.stats.duels[team] += 1;
        self.teams[team].players[tackler].tackle_cooldown = if committed { 1.1 } else { 1.5 };
        self.stats.tackle_attempts[team] += 1;

        // En el área propia se jockeya: entrar a robar regala penales.
        let owner_in_box =
            self.pitch.in_penalty_area(owner_pos, self.defending_goal_side(team));
        if owner_in_box && !self.rng.chance(if committed { 0.5 } else { 0.06 }) {
            // Se jockeyeó: el duelo se pierde (el portador conserva el balón).
            self.stats.duels_lost[team] += 1;
            return;
        }

        let tackler_def = self.teams[team].players[tackler].attributes.tackling as f32
            + self.teams[team].players[tackler].attributes.defending as f32 * 0.5;
        let dribbler = self.teams[owner.team].players[owner.player].attributes.dribbling as f32
            + self.teams[owner.team].players[owner.player].attributes.ball_control as f32 * 0.5;
        // Temporización: entrar de frente (del lado del arco) es mucho mejor que
        // perseguir por detrás.
        let own_goal = self.pitch.goal_center(self.defending_goal_side(team));
        let goal_side = (own_goal - owner_pos).normalized_or(Vec2::new(-1.0, 0.0));
        let well_timed = (tackler_pos - owner_pos).dot(goal_side) > -0.5;
        // Cobertura corporal: el balance y el radio físico del portador deciden
        // cuánto tapa el balón; si el defensor embiste de atrás sin jugar la
        // pelota, la carga es falta (ver `crate::spatial::shielding`).
        let shield = {
            let carrier = &self.teams[owner.team].players[owner.player];
            let carrier_skills = carrier.skills();
            let balance = (carrier.attributes.physical as f32 * 0.55
                + carrier.attributes.ball_control as f32 * 0.45)
                / 99.0
                + carrier_skills.shield_balance_bonus();
            let radius = 0.42
                + carrier.attributes.physical as f32 / 99.0 * 0.22
                + carrier_skills.shield_radius_bonus();
            crate::spatial::shielding(&crate::spatial::ShieldInput {
                carrier_pos: owner_pos,
                carrier_facing: carrier.facing,
                carrier_balance: balance.clamp(0.0, 1.0),
                carrier_radius: radius,
                defender_pos: tackler_pos,
                defender_vel: self.teams[team].players[tackler].vel,
                ball_pos: self.ball.pos,
            })
        };
        let shielding = shield.shielded;
        if shielding
            && self.teams[owner.team].players[owner.player]
                .skills()
                .shield_balance_bonus()
                > 0.0
        {
            self.stats.skill_usage[owner.team].record(PlayerSkill::Strength);
        }
        let approach = self.teams[team].players[tackler].vel
            .dot((owner_pos - tackler_pos).normalized_or(Vec2::X))
            .max(0.0);
        let carrier_speed = self.teams[owner.team].players[owner.player].vel.length();
        let tackler_speed = self.teams[team].players[tackler].vel.length();
        // Precisión de la barrida: vale si va encaminada al balón.
        let slide_alignment = if sliding {
            let slide_dir = self.teams[team].players[tackler]
                .slide_dir
                .normalized_or(Vec2::X);
            (self.ball.pos - tackler_pos)
                .normalized_or(slide_dir)
                .dot(slide_dir)
                .max(0.0)
        } else {
            0.0
        };

        let success_p = ((0.32 + (tackler_def - dribbler) / 240.0
            + if committed { 0.05 } else { 0.0 }
            + (self.ai_skill(team) - 0.5) * 0.08
            + if well_timed { 0.07 } else { -0.08 }
            - shield.quality * 0.12
            + (approach * 0.012).min(0.08)
            + if sliding { 0.05 + slide_alignment * 0.10 } else { 0.0 }
            + self.difficulty_params(team).tackle_skill * 0.8
            // La presión y la agresividad del Game Plan mejoran la entrada.
            + (self.instructions(team).pressing.factor() - 1.0) * 0.05
            + (self.instructions(team).aggression_factor() - 0.5) * 0.06)
            // El ánimo del equipo pesa en la agresividad, acotado y leve.
            * self.emotion_factor(team, EmotionAspect::Aggression))
            .clamp(0.04, 0.7);

        if self.rng.chance(success_p) {
            self.stats.tackles[team] += 1;
            self.stats.duels_won[team] += 1;
            self.teams[team].players[tackler].tackles += 1;
            let clean = distance <= CLEAN_TACKLE_DISTANCE
                && self.ball.height < 0.9
                && (!shielding || distance < 0.85);
            if clean {
                // Quite limpio: se queda con la pelota.
                self.ball.owner = Some(PlayerRef {
                    team,
                    player: tackler,
                });
                self.ball.last_touch = Some(PlayerRef {
                    team,
                    player: tackler,
                });
                self.offside_deliberate_play();
                self.teams[team].players[tackler].action_cooldown = 0.2;
            } else {
                // Pique: la pelota queda dividida y hay que ir a buscarla. El
                // que la llevaba queda desacomodado y no la retoma al instante.
                let dir = (tackler_pos - owner_pos)
                    .normalized_or(Vec2::X)
                    .rotate(self.rng.range_f32(-0.6, 0.6));
                let speed = self.rng.range_f32(3.0, 6.5);
                let toucher = PlayerRef {
                    team,
                    player: tackler,
                };
                self.ball.kick(dir * speed, 0.2, toucher);
                self.teams[owner.team].players[owner.player].kick_timer = 0.35;
                self.teams[team].players[tackler].action_cooldown = 0.25;
                // El defensor jugó el balón: el atacante adelantado queda habilitado.
                self.offside_deliberate_play();
            }
        } else {
            self.stats.duels_lost[team] += 1;
            if shielding {
                self.stats.shield_holds[owner.team] += 1;
            }
            // Sólo hay falta si hubo contacto real: la intención sola no se
            // sanciona. Una plancha que pasa cerca sin tocar es juego
            // peligroso (indirecto, sin tarjeta).
            if body_contact {
                let mut foul_p = if sliding { 0.85 } else { 0.12 };
                if !well_timed {
                    foul_p += if sliding { 0.15 } else { 0.10 };
                }
                if shielding {
                    if shield.from_behind && shield.foul_risk > 0.12 {
                        // Carga por la espalda sin tocar el balón: falta.
                        foul_p += shield.foul_risk;
                    } else {
                        foul_p *= 0.7;
                    }
                }
                if owner_in_box {
                    foul_p *= 0.45;
                }
                foul_p += ((tackler_speed - carrier_speed).max(0.0) * 0.01).min(0.08);
                if self.rng.chance(foul_p.clamp(0.0, 1.0)) {
                    if shielding && shield.from_behind {
                        self.stats.shield_fouls[team] += 1;
                    }
                    self.commit_foul(team, tackler);
                    self.stats.contact_fouls[team] += 1;
                    self.mark_contact_foul(team, tackler, owner.team, owner.player);
                }
            } else if sliding
                && !ball_contact
                && MatchEngine::dangerous_play(sliding, owner_distance, self.rng.next_f32())
            {
                // Barrida sin contacto pero con los tapones arriba: juego
                // peligroso, tiro libre indirecto (Ley 12).
                self.stats.dangerous_plays[team] += 1;
                self.begin_free_kick(1 - team, owner_pos, true);
            }
        }
    }

    /// Juego peligroso sin contacto: barrida cerca del rival (Ley 12).
    fn dangerous_play(sliding: bool, distance: f32, roll: f32) -> bool {
        sliding && distance < 1.4 && roll < 0.25
    }

    /// Ley de la ventaja: se deja seguir si el agredido conserva el balón
    /// fuera del área y el ritmo del equipo lo justifica.
    fn advantage_applies(&self, fouling_team: usize, in_box: bool, roll: f32) -> bool {
        if in_box {
            return false;
        }
        let victim_has_ball = self.ball.owner.map(|o| o.team != fouling_team).unwrap_or(false);
        victim_has_ball && roll < self.teams[1 - fouling_team].tactics.tempo as f32 / 250.0
    }

    /// Resuelve la ventaja en curso: si el agredido conserva la pelota, la
    /// ventaja se concreta; si la pierde antes de tiempo, se vuelve a la falta.
    fn update_advantage(&mut self, dt: f32) {
        let Some(mut advantage) = self.advantage.take() else {
            return;
        };
        advantage.timer -= dt;
        let possession = self
            .ball
            .owner
            .map(|o| o.team)
            .or_else(|| self.ball.last_touch.map(|t| t.team));
        if possession != Some(advantage.team) {
            // La ventaja no se concretó: se cobra la falta (y la tarjeta que
            // había quedado diferida se muestra en ese momento).
            self.begin_free_kick(advantage.team, advantage.spot, false);
            return;
        }
        if advantage.timer > 0.0 {
            self.advantage = Some(advantage);
        } else {
            // Ventaja concedida: la tarjeta queda en el bolsillo hasta la
            // próxima detención (como el árbitro real, que la muestra cuando
            // el juego se detiene) en vez de aparecer en plena jugada.
        }
    }

    /// Lesiona a un jugador y registra el evento. Devuelve true si la lesión
    /// fue nueva (no empeora una existente del mismo grado).
    fn injure_player(&mut self, team: usize, player: usize, severe: bool) -> bool {
        let injury = if severe { 2 } else { 1 };
        let current = self.teams[team].players[player].injury;
        if current >= injury {
            return false;
        }
        self.teams[team].players[player].injury = injury;
        self.stats.injuries[team] += 1;
        self.add_stoppage(if severe { 30.0 } else { 15.0 });
        let pid = self.player_id(team, player);
        // La lesión queda en el parte médico del partido para que la carrera
        // la guarde: leve = molestia, grave = varios partidos de baja.
        let kind = if severe {
            injury::InjuryKind::Serious
        } else {
            injury::InjuryKind::Minor
        };
        let matches_out = kind.matches_out(self.rng.next_f32());
        self.match_injuries.push(
            injury::InjuryRecord::new(pid, Some(self.team_id(team)), kind, matches_out)
                .with_minute(self.clock.minute()),
        );
        self.event(MatchEventKind::Injury {
            team: self.team_id(team),
            player: pid,
            severe,
        });
        if severe && self.ball.owner == Some(PlayerRef { team, player }) {
            self.ball.owner = None;
        }
        true
    }

    fn commit_foul(&mut self, team: usize, player: usize) {
        // Sin faltas no hay cobro, tarjeta ni reinicio: el contacto sigue
        // separando cuerpos pero no se sanciona.
        if !self.modifiers.fouls_enabled {
            return;
        }
        self.stats.fouls[team] += 1;
        let player_id = self.player_id(team, player);
        self.event(MatchEventKind::Foul {
            team: self.team_id(team),
            player: player_id,
        });
        // Quien la comete se enfría; quien la recibe se calienta.
        self.apply_emotion_event(team, EmotionEvent::FoulCommitted);
        if let Some(victim) = self.ball.owner {
            if victim.team != team {
                self.apply_emotion_event(victim.team, EmotionEvent::FoulReceived);
            }
        }

        // Lesión del rival que recibió la falta (no del que la cometió). El
        // riesgo crece con el cansancio del agredido y con su poca resistencia.
        if let Some(victim) = self.ball.owner {
            if victim.team != team {
                let risk = {
                    let p = &self.teams[victim.team].players[victim.player];
                    0.015
                        * self.match_kind.injury_risk_factor()
                        * injury::fatigue_injury_factor(p.stamina, p.attributes.stamina)
                };
                let roll = self.rng.next_f32();
                if roll < risk {
                    let severe = roll < risk * 0.35;
                    self.injure_player(victim.team, victim.player, severe);
                }
            }
        }

        // Tarjetas: se juzga la falta (juego brusco, DOGSO, disidencia).
        let in_box = self.pitch.in_penalty_area(self.ball.pos, self.defending_goal_side(team));
        let victim_pos = self
            .ball
            .owner
            .map(|o| self.teams[o.team].players[o.player].pos);
        let tackler_pos = self.teams[team].players[player].pos;
        let from_behind = victim_pos
            .map(|vp| {
                let goal = self.pitch.goal_center(self.defending_goal_side(team));
                (tackler_pos - vp).dot((goal - vp).normalized_or(Vec2::X)) < -0.2
            })
            .unwrap_or(false);
        let sliding = self.teams[team].players[player].slide_timer > 0.0;
        let tackler_speed = self.teams[team].players[player].vel.length();
        // Velocidad de impacto: de pie se mide contra el rival (un empujón en
        // carrera a la misma velocidad no es un choque); en la barrida manda la
        // velocidad propia de la plancha.
        let tackler_vel = self.teams[team].players[player].vel;
        let closing_speed = match self.ball.owner {
            Some(owner) if owner.team != team => {
                (tackler_vel - self.teams[owner.team].players[owner.player].vel).length()
            }
            _ => tackler_speed,
        };
        let challenge_speed = if sliding {
            tackler_speed.max(closing_speed)
        } else {
            closing_speed
        };
        // Ataque prometedor (SPA): la falta corta una jugada con espacio hacia
        // el arco, sin llegar a ser una ocasión manifiesta de gol (DOGSO).
        let promising = self.promising_attack_context(team);
        let mut context = FoulContext {
            sliding,
            from_behind,
            committed: true,
            in_box,
            dogso: promising.dogso,
            spa: promising.is_spa(),
            excessive_force: crate::rules::tackle_is_excessive_force(
                sliding,
                from_behind,
                true,
                tackler_speed,
            ),
            dissent: false,
            reckless: crate::rules::tackle_is_reckless(
                sliding,
                from_behind,
                true,
                challenge_speed,
            ),
            persistent: false,
        };
        let roll = self.rng.next_f32();
        let mut decision = MatchEngine::card_for(context, roll);
        // Persistencia (Ley 12): una falta leve aislada no da tarjeta, pero se
        // acumula. A la tercera del mismo jugador o la cuarta del equipo en el
        // período, el árbitro amonesta.
        if decision == CardDecision::None {
            self.stats.light_fouls[team] += 1;
            let player_fouls = self.teams[team].players[player]
                .fouls_since_card
                .saturating_add(1);
            self.teams[team].players[player].fouls_since_card = player_fouls;
            let team_fouls = self.team_fouls_since_card[team].saturating_add(1);
            self.team_fouls_since_card[team] = team_fouls;
            let persistence = crate::discipline::persistence_card(player_fouls, team_fouls);
            if persistence.is_card() {
                context.persistent = true;
                decision = MatchEngine::card_for(context, roll);
            }
        }
        // Segunda amarilla con criterio: al jugador que ya está amonestado no
        // se lo expulsa por una falta menor (temeraria común o persistencia).
        // El árbitro guarda la segunda amarilla para una infracción clara
        // (SPA, DOGSO, disidencia, plancha por detrás o juego brusco): así una
        // expulsión significa algo y no cae por acumulación de roces.
        if decision == CardDecision::Yellow
            && self.teams[team].players[player].yellow_cards > 0
            && MatchEngine::soft_second_yellow(&context)
        {
            decision = CardDecision::None;
        }
        // La métrica de persistencia cuenta tarjetas mostradas, no intenciones.
        if context.persistent && decision != CardDecision::None {
            self.stats.persistence_yellows[team] += 1;
        }
        // Protestar la decisión con el árbitro cerca puede costar otra amarilla.
        let dissent_roll = self.rng.next_f32();
        let dissent = decision != CardDecision::None
            && MatchEngine::dissent_card(tackler_pos.distance(self.referee), dissent_roll);
        let reason = MatchEngine::card_reason(&context, decision, dissent);

        // Ley de la ventaja: la tarjeta puede quedar diferida, pero una falta
        // que se sanciona con tarjeta detiene el juego (el cartel se ve en la
        // escena del tiro libre, como en PES).
        let advantage_roll = self.rng.next_f32();
        let carded = decision != CardDecision::None || dissent;
        if !carded && self.advantage_applies(team, in_box, advantage_roll) {
            // Se deja seguir, pero la falta queda en el bolsillo: si el
            // agredido pierde la pelota enseguida, se vuelve al tiro libre.
            self.advantage = Some(Advantage {
                team: 1 - team,
                spot: self.ball.pos,
                timer: ADVANTAGE_SECONDS,
            });
            let mut pending = decision;
            if dissent && pending == CardDecision::None {
                pending = CardDecision::Yellow;
            }
            if pending != CardDecision::None {
                self.pending_card = Some(PendingCard {
                    team,
                    player,
                    decision: pending,
                    reason: if pending == CardDecision::Yellow && decision == CardDecision::None {
                        CardReason::Dissent
                    } else {
                        reason
                    },
                });
            }
            // La falta queda registrada: si el mismo equipo convierte en la
            // misma jugada, el gol se anula.
            self.last_infraction = Some(Infraction {
                team,
                kind: InfractionKind::Foul,
                spot: self.ball.pos,
                at: self.clock.elapsed,
            });
            return;
        }
        self.show_card(team, player, decision, reason);
        if dissent && !self.teams[team].players[player].sent_off {
            self.show_card(team, player, CardDecision::Yellow, CardReason::Dissent);
        }

        // Penal o tiro libre.
        if in_box {
            self.stats.penalties_awarded[1 - team] += 1;
            self.add_stoppage(20.0);
            self.event(MatchEventKind::PenaltyAwarded {
                team: self.team_id(1 - team),
            });
            self.begin_restart(RestartKind::Penalty, 1 - team, self.ball.pos);
        } else {
            // La falta es tiro libre directo (Ley 13).
            self.begin_free_kick(1 - team, self.ball.pos, false);
        }
    }

    /// Carga ilegal contra el arquero que tiene el balón en las manos (Ley 12).
    ///
    /// No es un quite: el arquero conserva la pelota, el rival recibe tarjeta
    /// según la gravedad (amarilla mínimo; roja si la entrada es juego brusco
    /// grave) y el equipo agredido reanuda con tiro libre. La infracción queda
    /// registrada para anular un gol inmediato del mismo equipo.
    fn keeper_challenge_foul(
        &mut self,
        team: usize,
        challenger: usize,
        keeper_team: usize,
        keeper: usize,
        sliding: bool,
    ) {
        if !self.modifiers.fouls_enabled {
            return;
        }
        self.stats.fouls[team] += 1;
        self.stats.keeper_challenges[team] += 1;
        let challenger_id = self.player_id(team, challenger);
        self.event(MatchEventKind::Foul {
            team: self.team_id(team),
            player: challenger_id,
        });
        // Cargo contra el arquero: falta cometida (y recibida por el rival).
        self.apply_emotion_event(team, EmotionEvent::FoulCommitted);
        self.apply_emotion_event(keeper_team, EmotionEvent::FoulReceived);
        let keeper_pos = self.teams[keeper_team].players[keeper].pos;
        let challenger_pos = self.teams[team].players[challenger].pos;
        let own_goal = self.pitch.goal_center(self.defending_goal_side(keeper_team));
        let from_behind = (challenger_pos - keeper_pos)
            .dot((own_goal - keeper_pos).normalized_or(Vec2::X))
            < -0.2;
        let speed = self.teams[team].players[challenger].vel.length();
        let red = crate::rules::keeper_challenge_red(sliding, from_behind, speed);
        let decision = if red {
            CardDecision::Red
        } else {
            CardDecision::Yellow
        };
        let reason = if red {
            CardReason::SeriousFoulPlay
        } else {
            CardReason::Foul
        };
        self.show_card(team, challenger, decision, reason);
        // Igual que una falta con ventaja: si el infractor convierte enseguida,
        // el gol no vale (Leyes 10 y 12).
        self.last_infraction = Some(Infraction {
            team,
            kind: InfractionKind::Foul,
            spot: keeper_pos,
            at: self.clock.elapsed,
        });
        // El arquero no pierde la pelota: la repone su equipo.
        self.teams[keeper_team].players[keeper].action_cooldown = 0.4;
        self.begin_free_kick(keeper_team, keeper_pos, false);
    }

    /// Decide la tarjeta de una falta según la Ley 12.
    ///
    /// Criterio: la falta aislada sin gravedad no se amonesta. Hay tarjeta por
    /// juego brusco grave (roja), DOGSO, SPA, disidencia, plancha o entrada
    /// temeraria y, como último recurso, por persistencia de faltas leves.
    fn card_for(ctx: FoulContext, roll: f32) -> CardDecision {
        if ctx.excessive_force {
            // Juego brusco grave: fuerza excesiva, roja directa también en el
            // área (el intento genuino de jugar el balón no exime).
            return CardDecision::Red;
        }
        if ctx.dogso {
            // Ocasión manifiesta de gol: roja; dentro del área y con intento
            // genuino de jugar el balón, amarilla. Una toma, empujón o entrada
            // por detrás no es intento genuino: sigue siendo roja.
            let genuine_attempt = !ctx.from_behind && (ctx.committed || ctx.sliding);
            return if ctx.in_box && genuine_attempt {
                CardDecision::Yellow
            } else {
                CardDecision::Red
            };
        }
        if ctx.dissent {
            return CardDecision::Yellow;
        }
        if ctx.spa {
            // Cortar un ataque prometedor con falta: amarilla (Ley 12.3).
            return CardDecision::Yellow;
        }
        if ctx.sliding && ctx.from_behind {
            // Juego brusco grave: barrida por detrás sin opción de balón. La
            // roja no es automática: sólo la más temeraria lo es.
            return if roll < 0.25 {
                CardDecision::Red
            } else {
                CardDecision::Yellow
            };
        }
        if ctx.reckless && ctx.committed {
            // Entrada temeraria (plancha, por detrás o a velocidad): amarilla.
            return CardDecision::Yellow;
        }
        if ctx.persistent {
            // Reiteración de faltas leves: amarilla por persistencia.
            return CardDecision::Yellow;
        }
        CardDecision::None
    }

    /// ¿La amarilla es "blanda" (no justifica una segunda amarilla y expulsión)?
    ///
    /// Son las faltas menores: entrada temeraria común, ataque prometedor
    /// cortado o reiteración de faltas leves. Una infracción clara (DOGSO,
    /// disidencia, plancha por detrás o fuerza excesiva) sí puede ser segunda
    /// amarilla.
    fn soft_second_yellow(ctx: &FoulContext) -> bool {
        !ctx.dogso && !ctx.dissent && !ctx.excessive_force && !(ctx.sliding && ctx.from_behind)
    }

    /// Motivo visible de la tarjeta decidida para una falta.
    fn card_reason(
        ctx: &FoulContext,
        decision: CardDecision,
        dissent: bool,
    ) -> CardReason {
        if ctx.excessive_force {
            CardReason::SeriousFoulPlay
        } else if ctx.dogso {
            CardReason::Dogso
        } else if decision == CardDecision::Red {
            CardReason::SeriousFoulPlay
        } else if decision == CardDecision::Yellow && ctx.spa {
            CardReason::Spa
        } else if decision == CardDecision::Yellow {
            CardReason::Foul
        } else if dissent {
            // La amarilla nace de la protesta (se muestra aparte).
            CardReason::Dissent
        } else {
            CardReason::Foul
        }
    }

    /// Ataque prometedor en el instante de la falta (SPA, Ley 12.3).
    ///
    /// Mira al agredido: llevaba el balón, encara el arco rival, cuánto espacio
    /// tiene por delante y cuántos defensores le quedan entre él y el arco.
    fn promising_attack_context(&self, fouling_team: usize) -> crate::rules::PromisingAttack {
        let Some(victim) = self.ball.owner.filter(|o| o.team != fouling_team) else {
            return crate::rules::PromisingAttack::default();
        };
        let p = &self.teams[victim.team].players[victim.player];
        if !p.on_pitch || p.sent_off {
            return crate::rules::PromisingAttack::default();
        }
        let goal = self.pitch.goal_center(self.defending_goal_side(fouling_team));
        let aim = (goal - p.pos).normalized_or(Vec2::X);
        let heading = if p.vel.length() > 0.3 { p.vel } else { p.facing };
        let toward_goal = heading.normalized_or(aim).dot(aim) > 0.20;
        let mut defenders_ahead = 0usize;
        let mut space_ahead = f32::MAX;
        for rival in self.teams[fouling_team].players.iter() {
            if !rival.on_pitch || rival.sent_off || rival.is_goalkeeper() {
                continue;
            }
            let rel = rival.pos - p.pos;
            let ahead = rel.dot(aim);
            let lateral = (rel - aim * ahead).length();
            if ahead > 0.0 && lateral < 15.0 {
                defenders_ahead += 1;
                space_ahead = space_ahead.min(rel.length());
            }
        }
        if !space_ahead.is_finite() {
            space_ahead = 40.0;
        }
        crate::rules::PromisingAttack {
            has_control: true,
            toward_goal,
            in_attacking_half: (p.pos.x - self.pitch.center().x)
                * self.teams[victim.team].attacking_dir
                > 0.0,
            space_ahead,
            defenders_ahead,
            carrier_speed: p.vel.length(),
            dogso: self.dogso_victim(fouling_team),
        }
    }

    fn show_card(
        &mut self,
        team: usize,
        player: usize,
        decision: CardDecision,
        reason: CardReason,
    ) {
        // Con las tarjetas apagadas no se amonesta ni se expulsa: la falta se
        // cobra igual (tiro libre o penal) pero sin sanción disciplinaria.
        if !self.modifiers.cards_enabled {
            return;
        }
        match decision {
            CardDecision::None => {}
            CardDecision::Yellow => {
                // Amonestar descarga la persistencia: el jugador y su equipo
                // vuelven a empezar el conteo.
                self.teams[team].players[player].fouls_since_card = 0;
                self.team_fouls_since_card[team] = 0;
                // La tarjeta detiene el juego: el cartel se ve antes de reanudar.
                self.stats.card_stoppages[team] += 1;
                self.scene_hold = self.scene_hold.max(CARD_SCENE_SECONDS);
                self.extend_card_scene();
                self.teams[team].players[player].yellow_cards += 1;
                self.stats.yellow_cards[team] += 1;
                self.add_stoppage(15.0);
                let pid = self.player_id(team, player);
                // La segunda amarilla es una doble amarilla: el motivo que se
                // muestra es la secuencia, no la falta original.
                let second = self.teams[team].players[player].yellow_cards >= 2;
                let reason = if second {
                    CardReason::SecondYellow
                } else {
                    reason
                };
                self.event(MatchEventKind::YellowCard {
                    team: self.team_id(team),
                    player: pid,
                });
                self.record_card(team, player, CardKind::Yellow, reason, second);
                // La amarilla enfría el ánimo; en la doble amarilla manda la
                // roja que viene después: no se cuenta dos veces.
                if !second {
                    self.apply_emotion_event(team, EmotionEvent::YellowCard);
                }
                if second {
                    self.send_off(team, player, CardReason::SecondYellow, false);
                }
            }
            CardDecision::Red => {
                self.teams[team].players[player].fouls_since_card = 0;
                self.team_fouls_since_card[team] = 0;
                self.stats.card_stoppages[team] += 1;
                self.scene_hold = self.scene_hold.max(CARD_SCENE_SECONDS);
                self.extend_card_scene();
                self.send_off(team, player, reason, true)
            }
        }
    }

    /// La tarjeta extiende el cartel de la escena. Si el reinicio lo ejecuta el
    /// humano, el cartel se alarga pero la pausa no: la pelota parada ya se
    /// puede jugar mientras se ve.
    fn extend_card_scene(&mut self) {
        if matches!(
            self.phase,
            MatchPhase::Restart { .. } | MatchPhase::Penalty { .. }
        ) {
            self.restart_notice = self.restart_notice.max(CARD_SCENE_SECONDS);
            if !self.restart_goes_to_human_set_piece() {
                self.restart_hold = self.restart_hold.max(CARD_SCENE_SECONDS);
            }
        }
    }

    /// Registra la tarjeta en el log y emite el evento de detalle que acompaña
    /// al cartel clásico (`YellowCard`/`RedCard`).
    fn record_card(
        &mut self,
        team: usize,
        player: usize,
        card: CardKind,
        reason: CardReason,
        second_yellow: bool,
    ) {
        let record = CardRecord {
            minute: self.minute(),
            team: self.team_id(team),
            player: self.player_id(team, player),
            card,
            reason,
            second_yellow,
        };
        self.event(MatchEventKind::CardDetail {
            team: record.team,
            player: record.player,
            card,
            reason,
            second_yellow,
        });
        self.card_log.push(record);
    }

    /// Muestra la tarjeta que quedó en el bolsillo durante una ventaja.
    fn flush_pending_card(&mut self) {
        if let Some(card) = self.pending_card.take() {
            self.show_card(card.team, card.player, card.decision, card.reason);
        }
    }

    /// Ocasión manifiesta de gol: el portador encara el arco con ventaja clara.
    /// El score combina distancia, ángulo, dirección de la carrera, control,
    /// defensores que cubren y arquero (ver [`crate::rules::dogso_score`]).
    fn dogso_victim(&self, fouling_team: usize) -> bool {
        let Some(victim) = self.ball.owner else {
            return false;
        };
        if victim.team == fouling_team {
            return false;
        }
        let p = &self.teams[victim.team].players[victim.player];
        if !p.on_pitch || p.sent_off {
            return false;
        }
        let goal = self.pitch.goal_center(self.defending_goal_side(fouling_team));
        // Con el balón controlado, la dirección es la de la carrera; si está
        // parado, la de la mirada.
        let heading = if p.vel.length() > 0.3 { p.vel } else { p.facing };
        let keeper = self.teams[fouling_team]
            .goalkeeper_index()
            .map(|i| self.teams[fouling_team].players[i].pos);
        let defenders: Vec<Vec2> = self.teams[fouling_team]
            .players
            .iter()
            .filter(|q| q.on_pitch && !q.sent_off && !q.is_goalkeeper())
            .map(|q| q.pos)
            .collect();
        let score = crate::rules::dogso_score(p.pos, heading, goal, true, keeper, &defenders);
        crate::rules::is_dogso(score)
    }

    fn send_off(
        &mut self,
        team: usize,
        player: usize,
        reason: CardReason,
        direct: bool,
    ) {
        if self.teams[team].players[player].sent_off {
            return;
        }
        self.teams[team].players[player].sent_off = true;
        self.teams[team].players[player].on_pitch = false;
        self.stats.red_cards[team] += 1;
        let pid = self.player_id(team, player);
        self.event(MatchEventKind::RedCard {
            team: self.team_id(team),
            player: pid,
        });
        // Expulsión: golpe anímico para el que la sufre y empujón para el rival.
        self.apply_emotion_event(team, EmotionEvent::RedCard);
        self.apply_emotion_event(1 - team, EmotionEvent::RivalSentOff);
        self.record_card(team, player, CardKind::Red, reason, !direct);
        if self.ball.owner == Some(PlayerRef { team, player }) {
            self.ball.owner = None;
        }
        // Cubrir el hueco: el compañero más cercano toma el slot del expulsado.
        let slot = self.teams[team].players[player].formation_slot;
        let where_left = self.teams[team].players[player].pos;
        let was_keeper = self.teams[team].players[player].is_goalkeeper();
        if let Some(cover) = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(i, p)| *i != player && p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|(i, p)| (i, p.pos.distance_sq(where_left)))
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
        {
            self.teams[team].players[cover].formation_slot = slot;
            // Sin arquero no se puede jugar: el más cercano se pone los guantes.
            if was_keeper {
                self.teams[team].players[cover].position = rb_data::Position::Gk;
            }
        }
        // La expulsión puede dejar dos arqueros (si el arco ya estaba cubierto)
        // o ninguno: se normaliza a exactamente uno.
        self.teams[team].normalize_goalkeepers();
        // Ley 3: con menos de 7 jugadores en cancha no se puede seguir.
        if self.should_abandon_match() {
            self.abandon_match();
        }
    }

    /// Jugadores en cancha (ni expulsados ni fuera) de un equipo.
    pub fn active_players(&self, team: usize) -> usize {
        self.teams[team.min(1)]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
            .count()
    }

    /// Ley 3: un equipo con menos de 7 jugadores obliga a abandonar el partido.
    /// La tanda de penales no se abandona por cantidad (Ley 10).
    fn should_abandon_match(&self) -> bool {
        if self.finished || matches!(self.phase, MatchPhase::Shootout) {
            return false;
        }
        (0..2).any(|t| self.active_players(t) < 7)
    }

    /// Cierra el partido por abandono: queda el marcador que había.
    fn abandon_match(&mut self) {
        self.add_stoppage(30.0);
        self.finish_match();
    }

    // ---------------------------------------------------------------------
    // Mano, doble toque y reanudaciones especiales
    // ---------------------------------------------------------------------

    /// Registra un toque del balón. Devuelve true si es doble toque: el
    /// ejecutor de un reinicio volvió a tocar antes que cualquier otro.
    fn register_touch(&mut self, toucher: PlayerRef) -> bool {
        // Si el rival toca el balón, la mano anterior del atacante deja de
        // anular un gol futuro (Leyes 10 y 12).
        if let Some(hand) = self.hand_touch {
            if hand.team != toucher.team {
                self.hand_touch = None;
            }
        }
        // Un toque de otro jugador cierra el gol en propia directo del reinicio.
        if let Some((_, taker)) = self.restart_origin {
            if taker != toucher {
                self.restart_origin = None;
            }
        }
        let Some(taker) = self.restart_taker else {
            return false;
        };
        if taker == toucher {
            return true;
        }
        self.restart_taker = None;
        self.indirect_untouched = false;
        false
    }

    /// Doble toque del ejecutor: tiro libre indirecto para el rival.
    fn commit_double_touch(&mut self, team: usize) {
        self.restart_taker = None;
        self.indirect_untouched = false;
        self.event(MatchEventKind::DoubleTouch {
            team: self.team_id(team),
        });
        self.begin_free_kick(1 - team, self.ball.pos, true);
    }

    /// Observación de mano para un jugador de campo que llega a un balón aéreo:
    /// altura y velocidad del balón, distancia, gesto del cuerpo y del brazo.
    fn handball_situation(&self, team: usize, player: usize) -> crate::rules::HandballSituation {
        let p = &self.teams[team].players[player];
        let to_ball = self.ball.pos - p.pos;
        let distance = to_ball.length();
        let ball_dir = to_ball.normalized_or(Vec2::X);
        let facing = p.facing.normalized_or(Vec2::X);
        // El brazo se despega del cuerpo al correr, saltar, barrer o estirarse.
        let mut arm = 0.22;
        if p.sprint {
            arm += 0.18;
        }
        if p.jump_timer > 0.0 {
            arm += 0.55;
        }
        if p.slide_timer > 0.0 {
            arm += 0.45;
        }
        if p.dive_timer > 0.0 {
            arm += 0.5;
        }
        // Brazo que acompaña el movimiento hacia el balón.
        arm += (p.vel.dot(ball_dir) / 6.0).clamp(0.0, 0.35);
        let arm = arm.clamp(0.0, 1.0);
        let axilla = crate::rules::AXILLA_HEIGHT;
        crate::rules::HandballSituation {
            ball_height: self.ball.height,
            ball_distance: distance,
            ball_speed_towards: self.ball.velocity.dot(-ball_dir).max(0.0),
            player_speed_towards_ball: p.vel.dot(ball_dir).max(0.0),
            arm_extension: arm,
            approach_angle: facing.dot(ball_dir).clamp(-1.0, 1.0).acos(),
            jumping: p.jump_timer > 0.0,
            sliding: p.slide_timer > 0.0,
            diving: p.dive_timer > 0.0,
            shielding: p.shielding,
            axilla_height: axilla,
            // Para tocar un balón por encima de la axila con el brazo bien
            // despegado, el brazo está levantado por encima del hombro.
            arm_above_shoulder: arm > 0.6 && self.ball.height > axilla,
            // El balón viene del propio cuerpo/pie del jugador: puede ser un
            // desvío inevitable (Ley 12.1).
            deflected_off_self: self.ball.last_touch == Some(PlayerRef { team, player }),
        }
    }

    /// Mano: del jugador de campo o del arquero fuera de su área. Si es dentro
    /// del área propia, penal (salvo el arquero, que en su área comete un
    /// indirecto). `deliberate` distingue la mano sancionable del roce
    /// accidental, que no se cobra ni da tarjeta (Ley 12.1).
    fn commit_handball(&mut self, team: usize, player: usize, deliberate: bool) {
        // La secuencia queda marcada aunque el toque sea accidental: un gol
        // posterior del mismo equipo se anula (Leyes 10 y 12).
        self.hand_touch = Some(HandTouch {
            team,
            spot: self.ball.pos,
        });
        if !deliberate {
            return;
        }
        let spot = self.ball.pos;
        // El arquero que lleva el balón en las manos no "juega" un balón que
        // venía al arco: su infracción es sacarlo del área, no negar un gol.
        let carried = self.ball.owner == Some(PlayerRef { team, player });
        self.ball.owner = None;
        self.keeper_hold[team] = 0.0;
        self.event(MatchEventKind::Handball {
            team: self.team_id(team),
            player: self.player_id(team, player),
        });
        // Tarjeta por mano: amarilla para la mano deliberada; roja si el balón
        // iba al arco y la mano lo negó (Ley 12).
        let goal = self.pitch.goal_center(self.defending_goal_side(team));
        let gravity = self.effective_physics().gravity;
        let denies_goal = !carried
            && crate::rules::handball_denies_goal(
                spot,
                self.ball.velocity,
                self.ball.height,
                self.ball.vertical_velocity,
                gravity,
                goal,
            );
        let is_keeper = self.teams[team].players[player].is_goalkeeper();
        let in_own_box = self.pitch.in_penalty_area(spot, self.defending_goal_side(team));
        // DOGSO por mano: roja siempre, salvo el arquero dentro de su área
        // (Ley 12: el arquero está exento de la roja por mano en su área).
        let already_booked = self.teams[team].players[player].yellow_cards > 0;
        if denies_goal && !(is_keeper && in_own_box) {
            self.show_card(team, player, CardDecision::Red, CardReason::Handball);
        } else if !already_booked {
            // Mano ordinaria: amarilla. Si el jugador ya está amonestado no se
            // lo expulsa por una mano que no negó un gol: la segunda amarilla
            // queda para una infracción más grave.
            self.show_card(team, player, CardDecision::Yellow, CardReason::Handball);
        }
        self.last_infraction = Some(Infraction {
            team,
            kind: InfractionKind::Handball,
            spot,
            at: self.clock.elapsed,
        });
        if is_keeper && in_own_box {
            // El arquero no comete penal en su área: el uso ilegal de las
            // manos (cesión, doble toque) se sanciona con tiro libre indirecto.
            self.begin_free_kick(1 - team, spot, true);
        } else if in_own_box {
            self.stats.penalties_awarded[1 - team] += 1;
            self.add_stoppage(20.0);
            self.event(MatchEventKind::PenaltyAwarded {
                team: self.team_id(1 - team),
            });
            self.begin_restart(RestartKind::Penalty, 1 - team, spot);
        } else {
            self.begin_free_kick(1 - team, spot, false);
        }
    }

    /// Balón a tierra (Ley 8): el último equipo que tocó el balón lo reanuda,
    /// con los rivales a 4 m. Se usa cuando el juego se detiene sin infracción.
    fn drop_ball(&mut self, spot: Vec2) {
        let team = self
            .ball
            .last_touch
            .map(|t| t.team)
            .unwrap_or_else(|| self.rng.range_u32(0, 1) as usize);
        self.event(MatchEventKind::DroppedBall {
            team: self.team_id(team),
        });
        self.ball.pos = self.pitch.clamp_to_pitch(spot);
        self.ball.velocity = Vec2::ZERO;
        self.ball.height = 0.0;
        self.ball.vertical_velocity = 0.0;
        self.ball.owner = None;
        for i in 0..self.teams[1 - team].players.len() {
            let p = &mut self.teams[1 - team].players[i];
            if p.on_pitch && !p.sent_off {
                p.pos = MatchEngine::push_to_distance(
                    self.pitch,
                    p.pos,
                    self.ball.pos,
                    DROPPED_BALL_DISTANCE,
                    Vec2::X,
                );
                p.target = p.pos;
            }
        }
        if let Some(i) = self.nearest_player(team, self.ball.pos) {
            self.teams[team].players[i].pos = self.ball.pos;
            self.give_ball_to(team, i);
        }
        self.phase = MatchPhase::Playing;
    }

    /// Resultado de un penal según la Ley 14: invasión del área y
    /// adelantamiento del arquero.
    pub fn penalty_outcome(
        goal: bool,
        attacker_encroach: bool,
        defender_encroach: bool,
        keeper_off_line: bool,
    ) -> PenaltyOutcome {
        if goal {
            // El gol sólo se repite si invadió el equipo atacante.
            if attacker_encroach {
                PenaltyOutcome::Retake
            } else {
                PenaltyOutcome::Goal
            }
        } else if attacker_encroach {
            // Sin gol e invasión atacante: no hay retoma.
            PenaltyOutcome::Miss
        } else if defender_encroach || keeper_off_line {
            PenaltyOutcome::Retake
        } else {
            PenaltyOutcome::Miss
        }
    }

    /// Detecta invasión del área o adelantamiento del arquero en el penal que
    /// está por ejecutar `team`. Es pública para demos y tests.
    pub fn penalty_situation(&self, team: usize) -> PenaltySituation {
        // En una set piece el ejecutor es el elegido para el remate; si no, el
        // mejor jugador de campo (el mismo criterio con que la IA elige).
        let taker = self
            .set_piece
            .as_ref()
            .filter(|piece| piece.team == team && piece.kind == RestartKind::Penalty)
            .map(|piece| piece.taker)
            .or_else(|| self.pick_player(team, |p| !p.is_goalkeeper()));
        self.penalty_situation_for(team, taker)
    }

    fn penalty_situation_for(&self, team: usize, taker: Option<usize>) -> PenaltySituation {
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        let spot = self.pitch.penalty_spot(side);
        let keeper = self
            .teams
            .get(1 - team)
            .and_then(|t| t.goalkeeper_index())
            .unwrap_or(0);
        let keeper_off_line = self.teams[1 - team]
            .players
            .get(keeper)
            .map(|p| (p.pos.x - self.pitch.goal_x(side)).abs() > 0.35)
            .unwrap_or(false);
        let mut situation = PenaltySituation {
            keeper_off_line,
            ..PenaltySituation::default()
        };
        for t in 0..2 {
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if !p.on_pitch || p.sent_off || p.is_goalkeeper() {
                    continue;
                }
                if t == team && Some(i) == taker {
                    continue;
                }
                let inside = self.pitch.in_penalty_area(p.pos, side)
                    || p.pos.distance(spot) < self.pitch.center_circle_radius;
                if inside {
                    if t == team {
                        situation.attacker_encroach = true;
                    } else {
                        situation.defender_encroach = true;
                    }
                }
            }
        }
        situation
    }

    /// Aplica el resultado de un penal (gol, errado o retoma).
    pub fn resolve_penalty(&mut self, team: usize, scored: bool, outcome: PenaltyOutcome) {
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        let spot = self.pitch.penalty_spot(side);
        match outcome {
            PenaltyOutcome::Goal => {
                self.teams[team].score += 1;
                self.score.home_goals = self.teams[0].score;
                self.score.away_goals = self.teams[1].score;
                self.add_stoppage(12.0);
                self.event(MatchEventKind::PenaltyGoal {
                    team: self.team_id(team),
                });
                // Un penal convertido vale moral para el ejecutor y gol en
                // contra para el arquero/rival.
                self.apply_emotion_event(team, EmotionEvent::PenaltyScored);
                self.apply_emotion_event(1 - team, EmotionEvent::GoalAgainst);
                self.begin_restart(RestartKind::Kickoff, 1 - team, self.pitch.center());
            }
            PenaltyOutcome::Miss => {
                self.event(MatchEventKind::PenaltyMiss {
                    team: self.team_id(team),
                });
                self.apply_emotion_event(team, EmotionEvent::PenaltyMissed);
                let spot = Vec2::new(
                    self.pitch.goal_x(side) + if side == GoalSide::Left { self.pitch.goal_area_depth } else { -self.pitch.goal_area_depth },
                    self.pitch.width / 2.0,
                );
                self.begin_restart(RestartKind::GoalKick, 1 - team, spot);
            }
            PenaltyOutcome::Retake => {
                self.penalty_retakes += 1;
                self.event(MatchEventKind::PenaltyRetake {
                    team: self.team_id(team),
                });
                if self.penalty_retakes > MAX_PENALTY_RETAKES {
                    // Tope de seguridad: se acepta el resultado del intento.
                    let accepted = if scored {
                        PenaltyOutcome::Goal
                    } else {
                        PenaltyOutcome::Miss
                    };
                    self.resolve_penalty(team, scored, accepted);
                } else {
                    self.begin_restart(RestartKind::Penalty, team, spot);
                }
            }
        }
    }

    /// Resuelve el penal ejecutado en curso cuando ya se conoce el resultado del
    /// remate (`scored`): aplica la Ley 14 con la situación capturada al patear.
    /// Devuelve el resultado aplicado o `None` si no había un penal en curso.
    /// Es pública para demos y tests.
    pub fn resolve_penalty_kick(&mut self, scored: bool) -> Option<PenaltyOutcome> {
        let pending = self.pending_penalty.take()?;
        let outcome = pending.situation.outcome(scored);
        self.resolve_penalty(pending.team, scored, outcome);
        Some(outcome)
    }

    // ---------------------------------------------------------------------
    // Movimiento y posesión
    // ---------------------------------------------------------------------

    fn move_players(&mut self, dt: f32, game_dt: f32) {
        let weather_speed = self.weather.player_speed_factor();
        let momentum = [self.momentum(0), self.momentum(1)];
        let emotion_sprint = [
            self.emotion_factor(0, EmotionAspect::Sprint),
            self.emotion_factor(1, EmotionAspect::Sprint),
        ];
        for t in 0..2 {
            let len = self.teams[t].players.len();
            for i in 0..len {
                let p = &mut self.teams[t].players[i];
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                // Barrida: se desliza en la dirección inicial, frenando.
                if p.slide_timer > 0.0 {
                    let slide_speed = 12.0 * (p.slide_timer / 0.6).clamp(0.25, 1.0);
                    p.vel = p.slide_dir * slide_speed;
                    p.pos = self.pitch.clamp_to_pitch(p.pos + p.vel * dt);
                    p.facing = p.slide_dir;
                    // Una barrida es un esfuerzo máximo: gasta como un sprint.
                    let cost = crate::fitness::drain(
                        1.0,
                        true,
                        0.0,
                        p.attributes.stamina,
                        game_dt,
                    );
                    p.stamina = (p.stamina - cost).clamp(0.0, 1.0);
                    continue;
                }
                // Estirada del arquero: impulso corto y fuerte hacia el balón,
                // más rápido que correr (es un salto, no una carrera).
                if p.dive_timer > 0.0 && p.is_goalkeeper() {
                    let progress = (p.dive_timer / 0.45).clamp(0.0, 1.0);
                    let speed = p.effective_speed()
                        * DIVE_SPEED_FACTOR
                        * (0.45 + 0.35 * progress)
                        * weather_speed;
                    p.vel = p.dive_dir.normalized_or(p.facing) * speed;
                    p.pos = self.pitch.clamp_to_pitch(p.pos + p.vel * dt);
                    p.facing = p.vel.normalized_or(p.facing);
                    let cost = crate::fitness::drain(
                        0.9,
                        true,
                        0.0,
                        p.attributes.stamina,
                        game_dt,
                    );
                    p.stamina = (p.stamina - cost).clamp(0.0, 1.0);
                    continue;
                }
                let delta = p.target - p.pos;
                let dist = delta.length();
                let speed_cap = p.effective_speed()
                    * if p.sprint { SPRINT_SPEED_FACTOR } else { 1.0 }
                    * if p.burst_timer > 0.0 { BURST_SPEED_FACTOR } else { 1.0 }
                    * weather_speed
                    * (1.0 + momentum[t] * 0.02)
                    * emotion_sprint[t];
                // Al girar en contra de la inercia hay que frenar: nadie cambia
                // de dirección a velocidad máxima en un paso.
                let desired = if dist > 0.2 {
                    let direction = delta.normalized_or_zero();
                    let alignment = if p.vel.length() > 0.4 {
                        direction.dot(p.vel.normalized_or(direction)).clamp(-1.0, 1.0)
                    } else {
                        1.0
                    };
                    let turn_factor = (0.55 + 0.45 * (alignment + 1.0) * 0.5).clamp(0.55, 1.0);
                    direction * (speed_cap.min(dist * 5.0) * turn_factor)
                } else {
                    Vec2::ZERO
                };
                let accel = p.acceleration();
                let dv = desired - p.vel;
                // Frenar es más efectivo que acelerar.
                let accel_limit = if desired.length_sq() < p.vel.length_sq() * 0.5 {
                    accel * 1.55
                } else {
                    accel
                };
                let before = p.vel;
                p.vel += dv.clamp_length(accel_limit * dt);
                p.pos += p.vel * dt;
                p.pos = self.pitch.clamp_to_pitch(p.pos);
                // Giro suave del cuerpo hacia la dirección de carrera.
                if p.vel.length() > 0.15 {
                    let target_facing = p.vel.normalized_or(p.facing);
                    let max_turn = (11.0 - p.vel.length() * 0.7).clamp(4.0, 11.0) * dt;
                    p.facing = geometry::rotate_towards(p.facing, target_facing, max_turn);
                }
                // Cansancio: gasta según esfuerzo, sprint y cambio de ritmo
                // (acelerar o frenar); recupera al trotar suave, caminar o
                // pararse. La resistencia del jugador escala las dos cosas.
                let effort = (p.vel.length() / p.max_speed().max(0.1)).clamp(0.0, 1.0);
                let accel = (p.vel - before).length() / dt.max(1.0e-4);
                let endurance = p.attributes.stamina;
                let cost = crate::fitness::drain(effort, p.sprint, accel, endurance, game_dt);
                let regain = crate::fitness::recovery(effort, endurance, game_dt);
                p.stamina = (p.stamina - cost + regain).clamp(0.0, 1.0);
                p.minutes_played += game_dt / 60.0;
            }
        }

        // Colisiones simples entre jugadores en cancha.
        let mut positions: Vec<(usize, usize, Vec2)> = Vec::new();
        for t in 0..2 {
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if p.on_pitch && !p.sent_off {
                    positions.push((t, i, p.pos));
                }
            }
        }
        let mut pushes = vec![Vec2::ZERO; positions.len()];
        for a in 0..positions.len() {
            for b in (a + 1)..positions.len() {
                let delta = positions[a].2 - positions[b].2;
                let dist = delta.length();
                if dist < 1.05 && dist > 0.001 {
                    let push = delta.normalized_or(Vec2::X) * (1.05 - dist) * 0.5;
                    pushes[a] += push;
                    pushes[b] -= push;
                }
            }
        }
        for (k, (t, i, _)) in positions.iter().enumerate() {
            self.teams[*t].players[*i].pos =
                self.pitch.clamp_to_pitch(self.teams[*t].players[*i].pos + pushes[k]);
        }

        // El árbitro también ocupa espacio: los jugadores lo esquivan.
        let referee = self.referee;
        for t in 0..2 {
            for p in self.teams[t].players.iter_mut() {
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                let delta = p.pos - referee;
                let distance = delta.length();
                if distance > 0.001 && distance < 1.2 {
                    p.pos = self.pitch.clamp_to_pitch(
                        p.pos + delta.normalized_or(Vec2::Y) * (1.2 - distance),
                    );
                }
            }
        }
    }

    fn update_possession(&mut self) {
        if let Some(owner) = self.ball.owner {
            if !self.teams[owner.team].players[owner.player].on_pitch
                || self.teams[owner.team].players[owner.player].sent_off
            {
                self.ball.owner = None;
                return;
            }
            let owner_pos = self.teams[owner.team].players[owner.player].pos;
            let rival_pos = self.nearest_opponent_pos(owner.team, owner_pos);
            let rival_distance = rival_pos.distance(owner_pos);
            let defending_side = self.defending_goal_side(owner.team);

            // Lateral en espera: el ejecutor sostiene el balón con las manos a
            // la altura de la cabeza, no lo lleva al pie.
            if self.throw_hold == Some(owner) {
                let p = &self.teams[owner.team].players[owner.player];
                self.ball.pos = p.pos + p.facing.normalized_or(Vec2::X) * 0.25;
                self.ball.velocity = p.vel;
                self.ball.height = THROW_IN_HOLD_HEIGHT;
                self.ball.vertical_velocity = 0.0;
                self.pass_flight = None;
                return;
            }

            let dt = FIXED_DT;
            let p = &mut self.teams[owner.team].players[owner.player];
            // Ciclo de toques: la pelota se adelanta y se frena con cada paso en
            // vez de quedar soldada al pie.
            let cadence = 5.0 + p.vel.length() * 0.9;
            p.dribble_phase = (p.dribble_phase + dt * cadence) % std::f32::consts::TAU;
            let touch = p.dribble_phase.sin();
            let mut facing = p.facing.normalized_or(Vec2::X);
            // El arquero que tiene el balón en las manos mira a la cancha: si
            // el cuerpo giró hacia su arco, se corrige. Así el balón queda
            // delante del pecho y no entre el arquero y su arco.
            if p.is_goalkeeper() && self.keeper_holding_hands[owner.team] {
                let to_field = (owner_pos - self.pitch.goal_center(defending_side))
                    .normalized_or(Vec2::new(self.teams[owner.team].attacking_dir, 0.0));
                if facing.dot(to_field) < 0.0 {
                    facing = (facing + to_field * 1.5).normalized_or(to_field);
                    p.facing = facing;
                }
            }
            let mut offset =
                facing * (0.42 + touch * 0.10) + facing.perp() * (touch * 0.05);
            // Cubrir la pelota: con un rival encima, el balón va del lado
            // opuesto y el cuerpo queda entre los dos.
            let mut shielding = false;
            if rival_distance < 2.2 {
                let toward = (rival_pos - owner_pos).normalized_or(facing);
                let facing_rival = facing.dot(toward);
                if facing_rival > 0.15 {
                    // Encarando al rival: se gira el balón al otro lado.
                    shielding = true;
                    offset = -toward * 0.42 + facing.perp() * (touch * 0.04);
                } else if facing_rival < -0.3 && p.vel.length() > 0.8 {
                    // Huyendo con el cuerpo de por medio: ya está cubierta.
                    shielding = true;
                }
            }
            p.shielding = shielding;
            let mut ball_pos = p.pos + offset;
            let in_box = self.pitch.in_penalty_area(p.pos, defending_side);
            if p.is_goalkeeper() {
                // Con las manos la pelota va delante del pecho, a la altura de
                // los guantes: la posesión del arquero se ve tomada con las
                // manos, no arrastrada con los pies. Si juega con los pies
                // (cesión, saque de arco), el balón va al piso.
                if in_box && self.keeper_holding_hands[owner.team] {
                    ball_pos = p.pos + facing * 0.32;
                }
                // Un arquero con el balón en las manos no lo lleva fuera de la
                // cancha: su posesión nunca debe convertirse en gol en contra.
                ball_pos = self.pitch.clamp_to_pitch(ball_pos);
            }
            let velocity = p.vel;
            self.ball.pos = ball_pos;
            self.ball.velocity = velocity;
            self.ball.height = if p.is_goalkeeper()
                && in_box
                && self.keeper_holding_hands[owner.team]
            {
                KEEPER_HOLD_HEIGHT
            } else {
                0.0
            };
            self.ball.vertical_velocity = 0.0;
            // La posesión termina el vuelo del pase.
            self.pass_flight = None;
            return;
        }
        let height = self.ball.height;
        if height > 2.9 {
            return;
        }
        // Arquero ante una cesión: juega con el cuerpo (pie, pecho o cabeza),
        // nunca con las manos y sin dejar pasar el balón (Ley 12).
        if self.keeper_body_play() {
            return;
        }
        // A la altura de la cabeza se dispute de arriba: cabezazo, no control.
        if height > 1.1 {
            self.try_header();
            return;
        }
        if self.ball.speed() > 22.0 {
            return;
        }
        // Un balón a media altura se controla con el pecho: más difícil y sólo
        // si viene lento.
        let airborne = height > 0.35;
        if airborne && self.ball.speed() > 15.0 {
            return;
        }
        let mut best: Option<(usize, usize, f32)> = None;
        for t in 0..2 {
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                // El que acaba de patear no puede volver a capturar su propio
                // toque: si no, los saques del arquero y las gambetas se
                // anulaban al instante.
                if p.kick_timer > 0.0 {
                    continue;
                }
                // Un arquero que acaba de soltar la pelota no puede volver a
                // jugarla con las manos hasta que otro la toque; sí puede
                // jugarla con los pies una cesión de un compañero (Ley 12).
                if p.is_goalkeeper() && !self.keeper_can_claim(t) && !self.keeper_backpass[t] {
                    continue;
                }
                // Lectura del pase: el que anticipa llega antes al balón (PES:
                // ball winning + explosiveness escalan el alcance del corte).
                let intercepting = self.ball.owner.map(|o| o.team != t).unwrap_or(true)
                    || self.pass_flight.map(|pass| pass.team != t).unwrap_or(false);
                let reach = if intercepting {
                    AttributeEffects::from_attributes(&p.attributes).intercept_reach
                } else {
                    0.0
                };
                let radius = if airborne {
                    p.control_radius() * 0.7
                } else {
                    p.control_radius()
                } + reach;
                let d = p.pos.distance(self.ball.pos);
                if d <= radius && best.map(|(_, _, bd)| d < bd).unwrap_or(true) {
                    best = Some((t, i, d));
                }
            }
        }
        // Duelo por un balón suelto: si un rival llega casi igual, pesa el
        // control y la fuerza, no sólo quién está unos centímetros más cerca.
        let mut winner = best;
        if let Some((t, i, d)) = best {
            if let Some((oi, od)) = self
                .closest_players(1 - t, self.ball.pos, 1)
                .first()
                .copied()
            {
                if od < d + 0.6 && od < 1.6 {
                    let mine = self.teams[t].players[i].attributes.physical as f32 * 0.5
                        + self.teams[t].players[i].attributes.ball_control as f32;
                    let theirs = self.teams[1 - t].players[oi].attributes.physical as f32 * 0.5
                        + self.teams[1 - t].players[oi].attributes.ball_control as f32;
                    let share = (mine / (mine + theirs).max(1.0)).clamp(0.2, 0.8);
                    if !self.rng.chance(share) {
                        winner = Some((1 - t, oi, od));
                    }
                }
            }
        }
        if let Some((t, i, _)) = winner {
            // Doble toque: el ejecutor de un reinicio no puede volver a tocar
            // el balón antes que otro jugador.
            if self.register_touch(PlayerRef { team: t, player: i }) {
                self.commit_double_touch(t);
                return;
            }
            // Arquero: con una cesión de un compañero juega con los pies. Si el
            // balón llega a la altura de las manos lo toma por instinto y se
            // cobra tiro libre indirecto (Ley 12); si acaba de soltarlo, no
            // puede retomarlo con las manos.
            let is_keeper = self.teams[t].players[i].is_goalkeeper();
            let keeper_hands = is_keeper && self.keeper_hands_allowed(t);
            if is_keeper && !keeper_hands && airborne && self.ball.height > 0.9 {
                if self.keeper_backpass[t] {
                    // Cesión dentro del área: indirecto. Fuera del área es
                    // mano común (tiro libre directo, Ley 12).
                    let side = self.defending_goal_side(t);
                    if self.pitch.in_penalty_area(self.teams[t].players[i].pos, side) {
                        self.commit_keeper_backpass(t, i);
                    } else {
                        self.commit_handball(t, i, true);
                    }
                }
                return;
            }
            // Cualquier toque cambia la última jugada del balón: la cesión deja
            // de estar pendiente.
            self.keeper_backpass = [false; 2];
            // Mano: el modelo de brazo/cuerpo decide si el balón toca la mano
            // y si el toque es deliberado o en posición antinatural.
            if airborne && !is_keeper {
                let situation = self.handball_situation(t, i);
                let contact_roll = self.rng.next_f32();
                let intent_roll = self.rng.next_f32();
                match crate::rules::handball_decision(&situation, contact_roll, intent_roll) {
                    crate::rules::HandballDecision::Deliberate => {
                        self.commit_handball(t, i, true);
                        return;
                    }
                    crate::rules::HandballDecision::Incidental => {
                        // Roza el brazo sin infracción: el balón se desvía y
                        // queda vivo para cualquiera.
                        // Si el contacto fue con el brazo (y no con el hombro),
                        // queda registrado: un gol posterior del mismo equipo
                        // se anula igual (Leyes 10 y 12).
                        if !situation.is_shoulder_contact() {
                            self.hand_touch = Some(HandTouch {
                                team: t,
                                spot: self.ball.pos,
                            });
                        }
                        let away = self
                            .ball
                            .velocity
                            .normalized_or(Vec2::X)
                            .rotate(self.rng.range_f32(-0.9, 0.9));
                        self.ball.velocity = away * (self.ball.speed() * 0.35).max(1.0);
                        self.ball.last_touch = Some(PlayerRef { team: t, player: i });
                        return;
                    }
                    crate::rules::HandballDecision::None => {}
                }
            }
            // Primer toque: una pelota rápida puede rebotar.
            let speed = self.ball.speed();
            // Control cerrado: se recibe amortiguando y sin rebote. La técnica,
            // el aire del balón, el control cerrado, ir al encuentro y la
            // presión rival deciden si el primer toque queda dominado.
            let close_control = self.close_control_receiving(t, i);
            // Primer toque contextual: estático vs orientado en carrera, con
            // error por velocidad entrante, altura, ángulo al torso, atributos
            // y PlayerSkill (ver `crate::spatial::first_touch`).
            let receiver = &self.teams[t].players[i];
            let incoming = self.ball.velocity.normalized_or(receiver.facing);
            let torso = receiver.facing.normalized_or(incoming);
            let angle_to_torso = incoming.dot(torso).clamp(-1.0, 1.0).acos();
            let mode = crate::decisions::first_touch_mode(receiver.vel.length());
            let touch = crate::spatial::first_touch(&crate::spatial::FirstTouchInput {
                incoming_speed: speed,
                height: self.ball.height,
                angle_to_torso,
                control: receiver.attributes.ball_control as f32,
                technique: receiver.attributes.dribbling as f32,
                skill: crate::spatial::PlayerSkill::from_attributes(
                    receiver.attributes.ball_control,
                    receiver.attributes.dribbling,
                    receiver.attributes.physical,
                ),
                touch_skill: receiver.skills().first_touch_skill(),
                mode,
                pressure: self.nearest_opponent_distance(t, self.ball.pos),
            });
            if self.teams[t].players[i].skills().first_touch_skill() > 0.0 {
                self.stats.skill_usage[t].record(PlayerSkill::FirstTouch);
            }
            let keep = touch.keep;
            // El error desvía el toque hacia el lado del que vino el balón.
            let signed_error = if torso.cross(incoming) >= 0.0 {
                touch.error_angle
            } else {
                -touch.error_angle
            };
            if speed > 17.0 || airborne {
                if !self.rng.chance(keep) {
                    let away = self.ball.velocity.normalized_or(Vec2::X);
                    let rebound = if close_control { speed * 0.12 } else { speed * 0.3 };
                    self.ball.velocity = away * rebound
                        + Vec2::new(
                            self.rng.range_f32(-4.0, 4.0),
                            self.rng.range_f32(-4.0, 4.0),
                        );
                    self.ball.last_touch = Some(PlayerRef { team: t, player: i });
                    // Un toque defectuoso es un rebote, no un juego deliberado:
                    // no habilita al adelantado (Ley 11). El adelantado sí se
                    // cobra si él mismo tocó el balón.
                    self.resolve_offside_touch_kind(
                        PlayerRef { team: t, player: i },
                        OffsideTouchKind::Rebound,
                    );
                    return;
                }
            }
            self.ball.owner = Some(PlayerRef { team: t, player: i });
            self.ball.last_touch = Some(PlayerRef { team: t, player: i });
            if is_keeper {
                self.keeper_holding_hands[t] = keeper_hands;
                if !keeper_hands {
                    self.stats.keeper_backpass_feet[t] += 1;
                }
            }
            if self.resolve_offside_touch(PlayerRef { team: t, player: i }) {
                return;
            }
            // Métricas sin balón: intercepción si corta un pase rival y
            // desmarque útil si el que recibe venía de una corrida.
            let intercepting_pass =
                self.pass_flight.map(|pass| pass.team != t).unwrap_or(false);
            if intercepting_pass {
                self.stats.off_ball.interceptions[t] += 1;
            }
            let from_run = self.teams[t].players[i].run_timer > 0.0
                || self.teams[t].players[i].break_timer > 0.0;
            if from_run {
                self.stats.off_ball.useful_runs[t] += 1;
            }
            // ¿Este control cierra el pase que venía en vuelo hacia él?
            let from_pass = self
                .pass_flight
                .map(|pass| pass.team == t && pass.player == i)
                .unwrap_or(false);
            self.pass_flight = None;
            // Primer toque orientado y métrica de recepción.
            self.on_ball_received(t, i, from_pass, touch, signed_error);
        }
    }

    fn update_possession_stats(&mut self, game_dt: f32) {
        match self.ball.owner {
            Some(owner) => {
                self.stats.possession[owner.team] += game_dt;
                let dir = self.teams[owner.team].attacking_dir;
                let relative_x = if dir > 0.0 {
                    self.ball.pos.x
                } else {
                    self.pitch.length - self.ball.pos.x
                };
                let third = if relative_x < self.pitch.length / 3.0 {
                    0
                } else if relative_x < self.pitch.length * 2.0 / 3.0 {
                    1
                } else {
                    2
                };
                self.stats.third_time[owner.team][third] += game_dt;
            }
            None => {
                self.stats.possession[0] += game_dt * 0.5;
                self.stats.possession[1] += game_dt * 0.5;
            }
        }
    }

    fn is_offside_position(&self, team: usize, player: usize) -> bool {
        if self.modifiers.offside_disabled() {
            return false;
        }
        let p = &self.teams[team].players[player];
        let dir = self.teams[team].attacking_dir;
        // Solo en campo rival.
        if (p.pos.x - self.pitch.center().x) * dir <= 0.0 {
            return false;
        }
        let line = self.offside_line(team);
        // Se compara la parte corporal más adelantada que cuenta (sin brazos).
        let front = p.pos.x + dir * p.body_front();
        if dir > 0.0 {
            front > line + 0.2
        } else {
            front < line - 0.2
        }
    }

    /// Metros que un jugador está adelantado respecto de la línea de offside
    /// (0 si está habilitado). Sirve para ponderar el riesgo de un pase.
    fn offside_margin(&self, team: usize, player: usize) -> f32 {
        let p = &self.teams[team].players[player];
        let dir = self.teams[team].attacking_dir;
        if (p.pos.x - self.pitch.center().x) * dir <= 0.0 {
            return 0.0;
        }
        let front = p.pos.x + dir * p.body_front();
        ((front - self.offside_line(team)) * dir).max(0.0)
    }

    /// Línea de offside (x) para el equipo que ataca en `dir`: la que marca el
    /// segundo último defensor rival, el balón o la mitad de la cancha, la que
    /// esté más cerca del arco rival.
    fn offside_line(&self, team: usize) -> f32 {
        let dir = self.teams[team].attacking_dir;
        let second_last = self.opponent_offside_line(team);
        let line = if dir > 0.0 {
            second_last.max(self.ball.pos.x)
        } else {
            second_last.min(self.ball.pos.x)
        };
        if dir > 0.0 {
            line.max(self.pitch.center().x)
        } else {
            line.min(self.pitch.center().x)
        }
    }

    /// Foto del ataque en el instante del toque: guarda a todos los compañeros
    /// del que juega el balón que están en posición adelantada. El offside se
    /// juzga con esta foto, no con dónde están cuando llega el balón.
    fn record_offside_snapshot(&mut self, kicker: PlayerRef) {
        if self.modifiers.offside_disabled() {
            self.offside_pending = None;
            return;
        }
        if self.offside_exempt_kick {
            self.offside_pending = None;
            return;
        }
        let team = kicker.team;
        let mut players = Vec::new();
        for i in 0..self.teams[team].players.len() {
            if i == kicker.player {
                continue;
            }
            if !self.teams[team].players[i].on_pitch || self.teams[team].players[i].sent_off {
                continue;
            }
            if self.is_offside_position(team, i) {
                players.push(i);
            }
        }

        self.offside_pending = if players.is_empty() {
            None
        } else {
            self.stats.offside_positions_at_kick[team] += 1;
            // Ventana telemétrica: el vuelo estimado hasta el jugador más
            // adelantado ajusta el plazo de la sanción diferida.
            let farthest = players
                .iter()
                .map(|i| self.teams[team].players[*i].pos.distance(self.ball.pos))
                .fold(0.0f32, f32::max);
            Some(OffsidePending {
                team,
                // En tiempo real: el vuelo del balón no se acelera con el reloj.
                at: self.real_time,
                window: spatial::offside_sanction_window(self.ball.speed(), farthest)
                    .min(OFFSIDE_PHASE_SECONDS),
                players,
            })
        };
    }

    /// Un jugador controla el balón: cobra el offside si venía adelantado en la
    /// jugada. Devuelve true si se cobró (el juego ya se reinició).
    fn resolve_offside_touch(&mut self, toucher: PlayerRef) -> bool {
        self.resolve_offside_touch_kind(toucher, OffsideTouchKind::DeliberatePlay)
    }

    /// Un toque del balón en una jugada de offside, con su clasificación
    /// (Ley 11): el juego deliberado del rival habilita al atacante; la atajada
    /// deliberada y el rebote o desvío sin control no.
    fn resolve_offside_touch_kind(
        &mut self,
        toucher: PlayerRef,
        kind: OffsideTouchKind,
    ) -> bool {
        let Some(pending) = self.offside_pending.take() else {
            return false;
        };
        // Una jugada vieja ya no es offside: mejor no cobrar nada.
        if self.real_time - pending.at > pending.window {
            return false;
        }
        if toucher.team != pending.team {
            if kind == OffsideTouchKind::DeliberatePlay {
                // Un rival jugó el balón con control: la jugada terminó.
                return false;
            }
            // Atajada o rebote: el balón sigue vivo y la posición adelantada
            // se cobra si el atacante saca ventaja (Ley 11).
            self.offside_pending = Some(pending);
            return false;
        }
        if pending.players.contains(&toucher.player) {
            self.call_offside(toucher.team, toucher.player);
            return true;
        }
        false
    }

    /// La línea defensiva rival intenta el paso de la trampa justo cuando el
    /// atacante suelta el balón. Si coordina, deja adelantado al receptor; si
    /// no, queda rota y el atacante encara solo.
    fn attempt_offside_trap(&mut self, attacking_team: usize) {
        if self.modifiers.offside_disabled() {
            return;
        }
        let trap_team = 1 - attacking_team;
        let plan = self.instructions(trap_team);
        if !plan.offside_trap || self.trap_broken[trap_team] > 0.0 {
            return;
        }
        let attack_dir = self.teams[attacking_team].attacking_dir;
        // Sólo si el rival juega el balón hacia adelante y la jugada amenaza
        // nuestro arco: no se da el paso con el balón en el área rival.
        if self.ball.velocity.x * attack_dir <= 1.0
            || self.ball_to_own_goal(trap_team) >= 75.0
        {
            return;
        }
        // Coordinar el paso es más fácil con un equipo disciplinado: la
        // agresividad del plan empuja y la sincronía de la línea (trabajo en
        // equipo + concentración) decide si el paso sale juntos.
        let line_discipline = self.team_line_coordination(trap_team);
        let coordination = ((0.35 + plan.aggression_factor() * 0.45)
            * (0.55 + line_discipline * 0.45))
            .clamp(0.1, 0.95);
        let step = 1.5 + plan.aggression_factor() * 2.5;
        let coordinated = self.rng.chance(coordination);
        let dir = self.teams[trap_team].attacking_dir;
        if coordinated {
            // Paso coordinado: toda la línea sube junta.
            for player in self.teams[trap_team].players.iter_mut() {
                if !player.on_pitch
                    || player.sent_off
                    || player.is_goalkeeper()
                    || !player.position.is_defender()
                {
                    continue;
                }
                player.pos = self.pitch.clamp_to_pitch(player.pos + Vec2::new(dir * step, 0.0));
                player.target = player.pos;
            }
        } else {
            // Paso mal temporizado: la línea queda partida y el rival tiene
            // espacio a las espaldas.
            self.trap_broken[trap_team] = 1.5;
            self.stats.trap_breaks[trap_team] += 1;
        }
    }

    /// Un rival jugó el balón deliberadamente (quite, cabezazo, despeje): el
    /// atacante adelantado queda habilitado. No se llama en una atajada
    /// deliberada: de un rebote del arquero sí puede venir el offside.
    fn offside_deliberate_play(&mut self) {
        self.offside_pending = None;
    }

    /// Interferencia de un jugador adelantado sin tocar el balón (Ley 11):
    /// obstruir la línea de visión del arquero o ir al balón también es
    /// intervenir en la jugada. Devuelve true si se cobró el offside.
    ///
    /// Es deliberadamente estricta: sólo la interferencia clara (el jugador
    /// tapando al arquero de cerca o llegando al balón) se cobra. Un adelantado
    /// lejos de la jugada no interfiere, aunque esté en la línea imaginaria
    /// entre el balón y el arco.
    fn check_offside_interference(&mut self) -> bool {
        if self.modifiers.offside_disabled() {
            self.offside_pending = None;
            return false;
        }
        let Some(pending) = self.offside_pending.clone() else {
            return false;
        };
        if self.real_time - pending.at > pending.window {
            return false;
        }
        // Sólo una pelota en vuelo hacia el arco rival: un pase atrás o un
        // despeje no generan interferencia ofensiva.
        if self.ball.owner.is_some() || self.ball.speed() < 4.0 {
            return false;
        }
        let goal = self.attacking_goal(pending.team);
        if (goal - self.ball.pos).dot(self.ball.velocity) <= 0.0 {
            return false;
        }
        // Arquero rival: referencia de la línea de visión que se puede tapar.
        let keeper = self.teams[1 - pending.team]
            .goalkeeper_index()
            .map(|i| self.teams[1 - pending.team].players[i].pos);
        for index in pending.players {
            let p = &self.teams[pending.team].players[index];
            if !p.on_pitch || p.sent_off {
                continue;
            }
            // Va al balón: encima de la pelota y cerrándola (intenta jugarla).
            let to_ball = self.ball.pos - p.pos;
            let distance = to_ball.length();
            let going = p.vel.dot(to_ball.normalized_or(Vec2::X)) > 1.0;
            if distance < 2.0 && going {
                self.call_offside(pending.team, index);
                return true;
            }
            // Tapa la visión: está pegado al arquero, entre el balón y él.
            if let Some(keeper) = keeper {
                if p.pos.distance(keeper) > 4.0 {
                    continue;
                }
                let segment = keeper - self.ball.pos;
                let length_sq = segment.length_sq();
                if length_sq > 0.25 {
                    let t = (p.pos - self.ball.pos).dot(segment) / length_sq;
                    if (0.1..0.9).contains(&t) {
                        let closest = self.ball.pos + segment * t;
                        if closest.distance(p.pos) < 1.5 {
                            self.call_offside(pending.team, index);
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// Línea del segundo último defensor rival en la dirección de ataque.
    fn opponent_offside_line(&self, team: usize) -> f32 {
        let dir = self.teams[team].attacking_dir;
        let other = 1 - team;
        let mut xs: Vec<f32> = self.teams[other]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
            // La línea la marca la parte corporal más adelantada que cuenta:
            // cabeza, torso y piernas. Manos y brazos no habilitan (Ley 11).
            .map(|p| p.pos.x + dir * p.body_front())
            .collect();
        if xs.is_empty() {
            return self.pitch.center().x;
        }
        if xs.len() == 1 {
            // Un solo rival en cancha: la línea es su último jugador (nadie
            // puede quedar "detrás" del último sin estar dentro del arco).
            return xs[0];
        }
        xs.sort_by(|a, b| {
            let ord = a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal);
            if dir > 0.0 {
                ord.reverse()
            } else {
                ord
            }
        });
        xs[1]
    }

    fn call_offside(&mut self, team: usize, player: usize) {
        if self.modifiers.offside_disabled() {
            return;
        }
        self.stats.offsides[team] += 1;
        // Si el rival estaba tendiendo la trampa, este offside es suyo.
        if self.instructions(1 - team).offside_trap {
            self.stats.trap_offsides[1 - team] += 1;
            self.stats.off_ball.offsides_forced[1 - team] += 1;
        }
        let pid = self.player_id(team, player);
        self.event(MatchEventKind::Offside {
            team: self.team_id(team),
            player: pid,
        });
        let spot = self.ball.pos;
        // El offside se sanciona con tiro libre indirecto: un gol directo de
        // ese saque no vale.
        self.begin_free_kick(1 - team, spot, true);
        self.check_dissent(team);
    }

    /// Disidencia: protestar una decisión con el árbitro cerca puede costar
    /// amarilla. Devuelve true si el jugador merece la tarjeta.
    fn dissent_card(distance_to_referee: f32, roll: f32) -> bool {
        distance_to_referee < 6.0 && roll < 0.07
    }

    fn check_dissent(&mut self, team: usize) {
        let Some(index) = self.nearest_player(team, self.referee) else {
            return;
        };
        let distance = self.teams[team].players[index].pos.distance(self.referee);
        let roll = self.rng.next_f32();
        if MatchEngine::dissent_card(distance, roll) {
            self.show_card(team, index, CardDecision::Yellow, CardReason::Dissent);
        }
    }

    // ---------------------------------------------------------------------
    // Reglas del balón
    // ---------------------------------------------------------------------

    fn check_goalkeeper_save(&mut self, dt: f32) {
        // Un penal en ejecución tiene su propia atajada: una sola tirada, con
        // el palo elegido por el arquero pesando igual que en la tanda.
        if self.pending_penalty.is_some() {
            self.check_penalty_save();
            return;
        }
        // Si todo el balón ya cruzó la línea de fondo, la regla del gol manda:
        // el arquero no puede "devolver" una pelota que entró. Mientras una
        // parte siga sobre la línea, sigue en juego (Leyes 9 y 10).
        if self.ball.pos.x + BALL_RADIUS < 0.0
            || self.ball.pos.x - BALL_RADIUS > self.pitch.length
        {
            return;
        }
        // El arquero puede embolsar si un rival entra al área con la pelota.
        if let Some(owner) = self.ball.owner {
            let t = 1 - owner.team;
            if let Some(gk) = self.teams[t].goalkeeper_index() {
                let gk_pos = self.teams[t].players[gk].pos;
                let rival_pos = self.teams[owner.team].players[owner.player].pos;
                let in_box = self.pitch.in_penalty_area(rival_pos, self.defending_goal_side(t));
                let gk_in_box = self.pitch.in_penalty_area(gk_pos, self.defending_goal_side(t));
                let distance = gk_pos.distance(rival_pos);
                if in_box && gk_in_box && distance < 2.6 {
                    let keeper_skills = self.teams[t].players[gk].skills();
                    let reflexes = self.teams[t].players[gk].attributes.gk_reflexes as f32
                        + keeper_skills.keeper_reflex_bonus();
                    let keeper = self.difficulty_params(t).keeper;
                    // A un metro del arquero la pelota es suya (la tiene en las
                    // manos); más lejos achica el ángulo con menos certeza.
                    let claim_p = if distance < 1.2 {
                        1.0
                    } else {
                        let closeness = (1.0 - distance / 3.0).clamp(0.1, 1.0);
                        ((0.25 + reflexes / 250.0) * keeper * closeness * dt * 20.0)
                            .clamp(0.0, 0.7)
                    };
                    if self.rng.chance(claim_p) {
                        let dive = (rival_pos - gk_pos).normalized_or(Vec2::X);
                        self.claim_ball_with_hands(t, gk, dive);
                        return;
                    }
                }
            }
            return;
        }

        // -- Balón suelto: atajada con las manos -------------------------
        // Primero la salida a cortar un centro o un balón aéreo: si el arquero
        // llegó al punto de caída, lo toma con las manos (o lo despeja de
        // puños) en vez de esperar que le caiga en la línea.
        if self.keeper_claim_cross() {
            return;
        }
        // Cesión: el arquero no puede usar las manos, pero tampoco deja pasar
        // el balón hacia su arco: lo bloquea con el cuerpo.
        if self.keeper_body_block() {
            return;
        }
        // Las manos llegan hasta la cruz del arco; por arriba pasa el balón.
        if self.ball.height > KEEPER_HANDS_HEIGHT {
            return;
        }
        let speed = self.ball.speed();
        if speed < 6.0 {
            return;
        }
        for t in 0..2 {
            let Some(gk) = self.teams[t].goalkeeper_index() else {
                continue;
            };
            // Cesión o balón recién soltado: no hay atajada con las manos.
            if !self.keeper_hands_allowed(t) {
                continue;
            }
            // El arquero no ataja su propio saque: si el último toque es suyo,
            // el balón sale de sus manos/pies y no vuelve hacia él.
            if self.ball.last_touch == Some(PlayerRef { team: t, player: gk }) {
                continue;
            }
            let side = self.defending_goal_side(t);
            let gk_pos = self.teams[t].players[gk].pos;
            // Con las manos sólo dentro de su área (Ley 12).
            if !self.pitch.in_penalty_area(gk_pos, side) {
                continue;
            }
            let goal = self.pitch.goal_center(side);
            let toward_goal = (goal - self.ball.pos).dot(self.ball.velocity) > 0.0;
            let ball_in_box = self.pitch.in_penalty_area(self.ball.pos, side);
            // Sólo interesa una pelota que amenaza el arco o que ya está en el
            // área (un centro, un rebote).
            if !toward_goal && !ball_in_box {
                continue;
            }
            let distance = gk_pos.distance(self.ball.pos);
            let keeper_skills = self.teams[t].players[gk].skills();
            let reflexes = self.teams[t].players[gk].attributes.gk_reflexes as f32
                + keeper_skills.keeper_reflex_bonus();
            // Alcance con las manos: parado cubre buena parte del arco chico;
            // estirándose suma medio cuerpo hacia el palo. El rango de estirada
            // depende de los reflejos: la reacción siempre es una estirada.
            let base_reach = 1.7 + reflexes / 99.0 * 0.5;
            let dive_reach = (reflexes / 99.0).clamp(0.35, 1.0) * 1.15;
            let reach = base_reach + dive_reach + keeper_skills.keeper_reach_bonus();
            // Distancia mínima a la que el balón va a pasar del arquero en su
            // trayectoria actual: no se estira por una pelota que se va lejos.
            let relative = self.ball.pos - gk_pos;
            let speed_sq = self.ball.velocity.length_sq().max(1e-4);
            let closest_t = (-relative.dot(self.ball.velocity) / speed_sq).clamp(0.0, 1.0);
            let closest = (relative + self.ball.velocity * closest_t).length();
            if closest > reach {
                continue;
            }
            // Se ata recién cuando el balón está por pasar: tirarse antes es
            // quedarse a mitad de camino.
            if distance > closest + 0.5 && closest_t > 0.02 {
                continue;
            }
            // Una reacción por remate: el enfriamiento evita que el mismo balón
            // se tire a atajar en cada paso que pasa cerca.
            if self.keeper_save_cooldown[t] > 0.0 {
                continue;
            }
            self.keeper_save_cooldown[t] = 0.7;
            // El arquero se compromete: estirada hacia el punto de la
            // trayectoria más cercano (se ve en la pose y en el desplazamiento),
            // llegue o no a atajar.
            // La lectura balística (~48 pasos con gravedad, arrastre y Magnus)
            // corrige el punto de intercepción cuando el remate lleva efecto.
            let read = crate::spatial::read_shot(
                &self.ball,
                gk_pos,
                goal.x,
                goal.y,
                &self.effective_physics(),
            );
            if read.is_some() {
                self.stats.ballistic_reads[t] += 1;
            }
            let closest_point = read
                .map(|read| read.closest)
                .unwrap_or(self.ball.pos + self.ball.velocity * closest_t);
            self.commit_keeper_dive(t, gk, closest_point);
            if keeper_skills.keeper_reach_bonus() > 0.0 {
                self.stats.skill_usage[t].record(PlayerSkill::GkReflexes);
            }
            // Timing: un balón muy rápido llega antes de que reaccione.
            let keeper = self.difficulty_params(t).keeper;
            let time_factor = (1.0 - speed / 90.0).clamp(0.35, 1.0);
            // Cuanto más centrado pasa, más fácil es ponerle las manos.
            let closeness = (1.0 - closest / reach.max(0.1)).clamp(0.15, 1.0);
            // Una sola tirada por remate: reflejos, dificultad, velocidad y
            // cercanía deciden la atajada.
            let save_p = (0.62 + reflexes / 250.0)
                * keeper
                * time_factor
                * (0.60 + 0.80 * closeness);
            if !self.rng.chance(save_p.clamp(0.05, 0.95)) {
                continue;
            }
            self.stats.saves[t] += 1;
            self.teams[t].players[gk].saves += 1;
            let gk_id = self.player_id(t, gk);
            self.event(MatchEventKind::Save {
                team: self.team_id(t),
                goalkeeper: gk_id,
            });
            // La atajada levanta la moral del arquero y su equipo; si es clave
            // (penal o tramo final), pesa más.
            self.apply_emotion_event(t, EmotionEvent::KeeperSave);
            if self.pending_penalty.is_some() || self.clock.minute() >= 75.0 {
                self.apply_emotion_event(t, EmotionEvent::KeySave);
            }
            // Una atajada cierra el intento: se aplica la Ley 14 con el
            // resultado "no gol" (puede corresponder retoma).
            if self.resolve_penalty_kick(false).is_some() {
                return;
            }
            // ¿Manos firmes o despeje? Un misil se despeja; una pelota más
            // lenta y a buena altura se atrapa con las manos.
            let catch_p = (0.18 + reflexes / 300.0
                + (2.0 - self.ball.height).clamp(0.0, 1.0) * 0.18
                - speed / 55.0)
                .clamp(0.05, 0.8);
            if self.rng.chance(catch_p) {
                let dive = (self.ball.pos - gk_pos).normalized_or(Vec2::X);
                self.claim_ball_with_hands(t, gk, dive);
                return;
            }
            // Atajada con despeje: el balón sigue vivo (a diferencia de la
            // atajada que queda en las manos).
            self.stats.keeper_parries[t] += 1;
            // Desviar el balón lejos del arco y hacia la banda: un despeje al
            // centro del área le deja el rebote al rival.
            let away = (self.ball.pos - goal).normalized_or(Vec2::X);
            let lateral = if self.ball.pos.y < goal.y { -1.0 } else { 1.0 };
            let parry = (away * 0.75 + Vec2::new(0.0, lateral * 0.5)).normalized_or(away);
            self.ball.velocity = parry * speed * 0.5;
            self.ball.vertical_velocity = 3.0;
            self.ball.height = 0.4;
            self.ball.last_touch = Some(PlayerRef { team: t, player: gk });
            // El despeje no cambia de dueño: si el balón termina saliendo por la
            // línea de fondo, la regla del último toque lo resuelve sola
            // (`check_ball_rules`): córner sólo si fue del equipo que defiende.
            let facing =
                self.keeper_field_facing(t, gk, self.teams[t].players[gk].facing);
            self.teams[t].players[gk].facing = facing;
            // Atajada deliberada: NO habilita al atacante adelantado. Si el
            // rebote le queda al que estaba en offside, se cobra offside.
            if self
                .offside_pending
                .as_ref()
                .map(|pending| pending.team != t)
                .unwrap_or(false)
            {
                self.resolve_offside_touch_kind(
                    PlayerRef { team: t, player: gk },
                    OffsideTouchKind::DeliberateSave,
                );
            }
            return;
        }
    }

    /// El arquero se queda con el balón en las manos: posesión suya, pose de
    /// estirada/atajada y contador de atajadas con las manos.
    fn claim_ball_with_hands(&mut self, team: usize, gk: usize, dive: Vec2) {
        // Cesión: no puede tomarla con las manos; si lo hace, es indirecto.
        if !self.keeper_hands_allowed(team) {
            if self.keeper_backpass[team] {
                self.commit_keeper_backpass(team, gk);
            }
            return;
        }
        self.ball.owner = Some(PlayerRef { team, player: gk });
        self.ball.last_touch = Some(PlayerRef { team, player: gk });
        self.ball.vertical_velocity = 0.0;
        self.keeper_hold[team] = 0.0;
        self.keeper_holding_hands[team] = true;
        self.keeper_backpass[team] = false;
        let wanted = if dive.length_sq() > 0.01 {
            dive
        } else {
            self.teams[team].players[gk].facing
        };
        let facing = self.keeper_field_facing(team, gk, wanted);
        let p = &mut self.teams[team].players[gk];
        p.touches += 1;
        p.dive_timer = p.dive_timer.max(0.4);
        p.facing = facing;
        self.stats.keeper_hand_saves[team] += 1;
        // El arquero se queda con la pelota: la jugada terminó.
        self.offside_deliberate_play();
    }

    /// Atajada de un penal en ejecución.
    ///
    /// Se evalúa una sola vez, cuando el balón llega a la zona del arquero: se
    /// proyecta el remate sobre la línea del arco y se combinan la distancia al
    /// guante, la potencia, los reflejos y el palo elegido (misma fórmula de
    /// bonus que la tanda). Si no hay atajada, el remate sigue su curso hasta el
    /// gol o la salida.
    fn check_penalty_save(&mut self) {
        let Some(pending) = self.pending_penalty else {
            return;
        };
        if pending.save_checked {
            return;
        }
        let Some(keeper) = self.teams[1 - pending.team].goalkeeper_index() else {
            return;
        };
        let keeper_pos = self.teams[1 - pending.team].players[keeper].pos;
        let ball = self.ball.pos;
        let velocity = self.ball.velocity;
        let speed = velocity.length();
        if speed < 4.0 {
            return;
        }
        let side = geometry::attacking_goal(self.teams[pending.team].attacking_dir);
        let line_x = self.pitch.goal_x(side);
        let goal_y = self.pitch.center().y;
        let toward = match side {
            GoalSide::Left => velocity.x < -0.01,
            GoalSide::Right => velocity.x > 0.01,
        };
        if !toward {
            return;
        }
        let distance_to_line = (ball.x - line_x).abs();
        let near_keeper = keeper_pos.distance(ball) < 2.2;
        if distance_to_line > 2.5 && !near_keeper {
            return;
        }
        let time = distance_to_line / velocity.x.abs().max(0.1);
        let cross_y = ball.y + velocity.y * time;
        let gravity = self.effective_physics().gravity;
        let cross_height =
            (self.ball.height + self.ball.vertical_velocity * time - 0.5 * gravity * time * time)
                .max(0.0);
        let gap = (cross_y - keeper_pos.y).abs();
        let aim_norm = ((cross_y - goal_y) / (self.pitch.goal_width / 2.0)).clamp(-1.5, 1.5);
        // El palo ayuda, pero no tanto como para que la estirada pese más que la
        // potencia y la puntería del remate.
        let dive_bonus = shootout_dive_bonus(self.penalty_keeper_dive, Vec2::new(0.0, aim_norm)) * 0.5;
        let keeper_skills = self.teams[1 - pending.team].players[keeper].skills();
        let reflexes = self.teams[1 - pending.team].players[keeper].attributes.gk_reflexes as f32
            + keeper_skills.keeper_reflex_bonus();
        let power = (speed / 40.0).clamp(0.2, 1.0);
        let mut save_p = penalty_save_chance(gap, power, reflexes, dive_bonus);
        if keeper_skills.keeper_penalty_bonus() > 0.0 {
            save_p += keeper_skills.keeper_penalty_bonus();
            self.stats.skill_usage[1 - pending.team].record(PlayerSkill::GkReflexes);
        }
        if cross_height > 2.3 {
            // Por arriba del arquero: sólo un manotazo con suerte.
            save_p *= 0.25;
        }
        save_p = save_p.clamp(0.03, 0.9);
        // La tirada queda hecha: pase lo que pase no se repite en este remate.
        if let Some(pending) = self.pending_penalty.as_mut() {
            pending.save_checked = true;
        }
        if !self.rng.chance(save_p) {
            return;
        }
        let keeper_team = 1 - pending.team;
        self.stats.saves[keeper_team] += 1;
        self.teams[keeper_team].players[keeper].saves += 1;
        self.teams[keeper_team].players[keeper].dive_timer = 0.45;
        let gk_id = self.player_id(keeper_team, keeper);
        self.event(MatchEventKind::Save {
            team: self.team_id(keeper_team),
            goalkeeper: gk_id,
        });
        // Atajada de penal: siempre clave.
        self.apply_emotion_event(keeper_team, EmotionEvent::KeeperSave);
        self.apply_emotion_event(keeper_team, EmotionEvent::KeySave);
        self.resolve_penalty_kick(false);
    }

    /// Devuelve true si la jugada se resolvió en este paso: gol, salida o
    /// rebote en el marco del arco.
    fn check_ball_rules(&mut self) -> bool {
        // Primero el marco: un balón que toca palo o travesaño rebota y sigue
        // en juego (puede entrar después de tocarlo, Ley 10).
        if self.bounce_off_goal_frame() {
            return true;
        }
        let pos = self.ball.pos;
        let radius = BALL_RADIUS;

        // Gol o salida por la línea de fondo. Todo el balón debe haber cruzado
        // toda la línea (Leyes 9 y 10): un balón apoyado en la línea sigue en
        // juego.
        let past_left = pos.x + radius < 0.0;
        let past_right = pos.x - radius > self.pitch.length;
        if past_left || past_right {
            let side = if past_left {
                GoalSide::Left
            } else {
                GoalSide::Right
            };
            let defending = self.team_defending(side);
            let attacking = 1 - defending;
            // Cruzar la línea dentro del arco es gol, venga de un remate o de un
            // jugador que entra gambeteando. La atajada se evalúa antes de la
            // línea (check_goalkeeper_save): ya no hay atajada posible después.
            // Para que valga, TODO el balón pasó entre los postes y por debajo
            // del travesaño (Ley 10).
            let (mouth_min, mouth_max) = self.pitch.goal_mouth_y();
            let inside_goal = pos.y - radius > mouth_min
                && pos.y + radius < mouth_max
                && self.ball.height + radius <= self.pitch.goal_height;
            if inside_goal {
                // El arquero con el balón en su poder nunca convierte en propia:
                // si quedó atrapado sobre o detrás de la línea, se reanuda con
                // saque de arco en vez de acreditar un gol. Un gol en contra
                // sólo puede venir de un desvío real del balón (suelto).
                if let Some(owner) = self.ball.owner {
                    if owner.team == defending
                        && self.teams[owner.team].players[owner.player].is_goalkeeper()
                    {
                        self.event(MatchEventKind::GoalKick {
                            team: self.team_id(defending),
                        });
                        let spot = Vec2::new(
                            self.pitch.goal_x(side)
                                + if side == GoalSide::Left {
                                    self.pitch.goal_area_depth
                                } else {
                                    -self.pitch.goal_area_depth
                                },
                            self.pitch.width / 2.0,
                        );
                        self.begin_restart(RestartKind::GoalKick, defending, spot);
                        return true;
                    }
                }
                // Ley 14: un penal en curso no sigue el flujo normal del gol:
                // puede repetirse por invasión del atacante o arquero adelantado.
                let penalty_goal = self
                    .pending_penalty
                    .map(|pending| {
                        geometry::attacking_goal(self.teams[pending.team].attacking_dir) == side
                    })
                    .unwrap_or(false);
                if penalty_goal {
                    self.resolve_penalty_kick(true);
                    return true;
                }
                self.score_goal(side);
                return true;
            }
            // Salida por la línea de fondo: el penal en curso no convirtió.
            if self.pending_penalty.is_some() {
                self.resolve_penalty_kick(false);
                return true;
            }
            // Salida por la línea de fondo.
            let last = self
                .ball
                .owner
                .map(|o| o.team)
                .or(self.ball.last_touch.map(|t| t.team));
            if last == Some(attacking) || last.is_none() {
                self.event(MatchEventKind::GoalKick {
                    team: self.team_id(defending),
                });
                let spot = Vec2::new(
                    self.pitch.goal_x(side) + if side == GoalSide::Left { self.pitch.goal_area_depth } else { -self.pitch.goal_area_depth },
                    self.pitch.width / 2.0,
                );
                self.begin_restart(RestartKind::GoalKick, defending, spot);
            } else {
                self.stats.corners[attacking] += 1;
                self.event(MatchEventKind::Corner {
                    team: self.team_id(attacking),
                });
                let corner = Vec2::new(
                    self.pitch.goal_x(side),
                    if pos.y < self.pitch.width / 2.0 { 0.0 } else { self.pitch.width },
                );
                self.begin_restart(RestartKind::Corner, attacking, corner);
            }
            return true;
        }

        // Salida por la banda: también con todo el balón cruzando la línea.
        if pos.y + radius < 0.0 || pos.y - radius > self.pitch.width {
            // Un penal en curso que se va por la banda tampoco fue gol.
            if self.pending_penalty.is_some() {
                self.resolve_penalty_kick(false);
                return true;
            }
            let team = match self.ball.last_touch {
                Some(t) => 1 - t.team,
                None => self.rng.range_u32(0, 1) as usize,
            };
            let spot = Vec2::new(
                pos.x.clamp(1.0, self.pitch.length - 1.0),
                if pos.y < 0.0 { 0.0 } else { self.pitch.width },
            );
            if self.modifiers.throw_ins_enabled {
                self.event(MatchEventKind::ThrowIn {
                    team: self.team_id(team),
                });
                self.begin_restart(RestartKind::ThrowIn, team, spot);
            } else {
                // Sin laterales con las manos: la reposición de banda se hace a
                // pie ("kick-in") desde la línea, para el equipo que habría
                // sacado. No cuenta como lateral ejecutado.
                self.begin_free_kick(team, spot, false);
            }
            return true;
        }

        false
    }

    /// Rebote real del balón contra postes y travesaño (Ley 10).
    ///
    /// El marco son caños: postes verticales en los bordes del arco y travesaño
    /// horizontal a 2.44 m. Se mide con el radio del balón y el del caño, así un
    /// remate al palo vuelve al campo y uno que entra rozándolo es gol.
    fn bounce_off_goal_frame(&mut self) -> bool {
        if self.ball.owner.is_some() {
            return false;
        }
        let clearance = BALL_RADIUS + GOAL_FRAME_RADIUS;
        let (mouth_min, mouth_max) = self.pitch.goal_mouth_y();
        let team = self.ball.last_touch.map(|t| t.team).unwrap_or(0);
        for side in [GoalSide::Left, GoalSide::Right] {
            let line_x = self.pitch.goal_x(side);
            let outward = match side {
                GoalSide::Left => 1.0,
                GoalSide::Right => -1.0,
            };
            let dx = self.ball.pos.x - line_x;
            if dx.abs() > clearance + 1.0 {
                continue;
            }
            // Postes: caños verticales, del césped al travesaño.
            if self.ball.height - BALL_RADIUS < self.pitch.goal_height {
                for post_y in [mouth_min - GOAL_FRAME_RADIUS, mouth_max + GOAL_FRAME_RADIUS] {
                    let post = Vec2::new(line_x, post_y);
                    let delta = self.ball.pos - post;
                    if delta.length() >= clearance {
                        continue;
                    }
                    // La normal del impacto apunta al campo (el poste es un
                    // obstáculo): el desvío lateral lo da el punto de contacto.
                    let normal = Vec2::new(outward, delta.y * 0.8)
                        .normalized_or(Vec2::new(outward, 0.0));
                    self.ball.pos = post + normal * clearance;
                    let vn = self.ball.velocity.dot(normal);
                    if vn < 0.0 {
                        self.ball.velocity -= normal * (1.55 * vn);
                    }
                    self.ball.velocity = self.ball.velocity * 0.85;
                    self.event(MatchEventKind::Woodwork {
                        team: self.team_id(team),
                    });
                    // Un remate al palo deja la sensación de "casi": la moral
                    // sube un poco aunque no sea gol.
                    self.apply_emotion_event(team, EmotionEvent::Woodwork);
                    return true;
                }
            }
            // Travesaño: caño horizontal a la altura del arco, entre los postes.
            if self.ball.pos.y > mouth_min - clearance
                && self.ball.pos.y < mouth_max + clearance
            {
                let bar_height = self.pitch.goal_height + GOAL_FRAME_RADIUS;
                let dh = self.ball.height - bar_height;
                if dh < 0.0 && (dx * dx + dh * dh).sqrt() < clearance {
                    // Por debajo del travesaño: cae y vuelve al campo.
                    self.ball.height = bar_height - clearance;
                    self.ball.vertical_velocity =
                        -self.ball.vertical_velocity.abs() * 0.45 - 1.0;
                    self.ball.velocity.x = outward * self.ball.velocity.x.abs() * 0.4;
                    self.event(MatchEventKind::Woodwork {
                        team: self.team_id(team),
                    });
                    // Un remate al palo deja la sensación de "casi": la moral
                    // sube un poco aunque no sea gol.
                    self.apply_emotion_event(team, EmotionEvent::Woodwork);
                    return true;
                }
            }
        }
        false
    }

    fn team_defending(&self, side: GoalSide) -> usize {
        // El equipo que ataca hacia el lado opuesto defiende este arco.
        if geometry::attacking_goal(self.teams[0].attacking_dir) == side {
            1
        } else {
            0
        }
    }

    /// ¿Un gol en propia directo desde `kind` se convierte en córner?
    ///
    /// Matriz uniforme de las Leyes 8 y 13-17: saque inicial, tiro libre
    /// (directo o indirecto), lateral, saque de arco y córner dan córner al
    /// rival cuando el balón entra en la puerta del que lo puso en juego. El
    /// penal no entra: el ejecutor no puede jugar dos veces y sólo habría gol
    /// propio por un rebote.
    fn own_goal_from_restart(kind: RestartKind) -> bool {
        match kind {
            RestartKind::Kickoff
            | RestartKind::FreeKick
            | RestartKind::ThrowIn
            | RestartKind::GoalKick
            | RestartKind::Corner => true,
            RestartKind::Penalty => false,
        }
    }

    fn score_goal(&mut self, side: GoalSide) {
        let defending = self.team_defending(side);
        let scoring = 1 - defending;
        // Métrica: gol recibido con la transición defensiva todavía abierta
        // (contraataque tras pérdida).
        if self.transition_defence[defending].active {
            self.stats.defensive_transitions[defending].counter_goals_conceded += 1;
        }
        // El que lleva el balón es el último en tocarlo; si no hay dueño, vale
        // el último toque registrado.
        let scorer = self.ball.owner.or(self.ball.last_touch);
        let own_goal = scorer.map(|t| t.team == defending).unwrap_or(false);
        // Gol en propia desde un reinicio directo (Leyes 8 y 13-17): no vale
        // como gol, es córner para el rival. La matriz es una sola función para
        // todos los reinicios.
        if own_goal {
            if let Some((kind, taker)) = self.restart_origin {
                if taker.team == defending && MatchEngine::own_goal_from_restart(kind) {
                    self.stats.corners[scoring] += 1;
                    self.event(MatchEventKind::Corner {
                        team: self.team_id(scoring),
                    });
                    let corner = Vec2::new(
                        self.pitch.goal_x(side),
                        if self.ball.pos.y < self.pitch.width / 2.0 {
                            0.0
                        } else {
                            self.pitch.width
                        },
                    );
                    self.begin_restart(RestartKind::Corner, scoring, corner);
                    return;
                }
            }
        }
        // Un gol directo de lateral no vale (Ley 15): si el balón entró sin que
        // otro jugador lo tocara, se cobra saque de arco (arco rival) o córner
        // (arco propio).
        if let Some(taker) = self.throw_in_taker {
            if self.ball.last_touch == Some(taker) {
                self.throw_in_taker = None;
                if taker.team == scoring {
                    let spot = Vec2::new(
                        self.pitch.goal_x(side) + if side == GoalSide::Left { self.pitch.goal_area_depth } else { -self.pitch.goal_area_depth },
                        self.pitch.width / 2.0,
                    );
                    self.event(MatchEventKind::GoalKick {
                        team: self.team_id(defending),
                    });
                    self.begin_restart(RestartKind::GoalKick, defending, spot);
                } else {
                    self.stats.corners[1 - defending] += 1;
                    self.event(MatchEventKind::Corner {
                        team: self.team_id(1 - defending),
                    });
                    let corner = Vec2::new(
                        self.pitch.goal_x(side),
                        if self.ball.pos.y < self.pitch.width / 2.0 {
                            0.0
                        } else {
                            self.pitch.width
                        },
                    );
                    self.begin_restart(RestartKind::Corner, 1 - defending, corner);
                }
                return;
            }
        }
        // Gol con mano/brazo del atacante en la jugada: se anula siempre,
        // aunque el toque haya sido accidental y sin ventana de tiempo
        // (Leyes 10 y 12).
        if let Some(hand) = self.hand_touch {
            if hand.team == scoring {
                self.hand_touch = None;
                self.event(MatchEventKind::GoalDisallowed {
                    team: self.team_id(scoring),
                    reason: GoalDisallowedReason::Handball,
                });
                if self.pitch.in_penalty_area(hand.spot, self.defending_goal_side(hand.team)) {
                    // Mano del que convirtió en su propia área: penal al rival.
                    self.begin_restart(RestartKind::Penalty, 1 - hand.team, hand.spot);
                } else {
                    self.begin_free_kick(1 - hand.team, hand.spot, false);
                }
                return;
            }
        }
        // Un tiro libre indirecto no puede terminar en gol sin que otro
        // jugador toque el balón (Ley 13).
        if self.indirect_untouched {
            let taker_team = self.restart_taker.map(|t| t.team).unwrap_or(scoring);
            self.event(MatchEventKind::GoalDisallowed {
                team: self.team_id(taker_team),
                reason: GoalDisallowedReason::IndirectFreeKick,
            });
            if defending == taker_team {
                // Balón en propia puerta: córner para el rival.
                self.stats.corners[1 - defending] += 1;
                self.event(MatchEventKind::Corner {
                    team: self.team_id(1 - defending),
                });
                let corner = Vec2::new(
                    self.pitch.goal_x(side),
                    if self.ball.pos.y < self.pitch.width / 2.0 {
                        0.0
                    } else {
                        self.pitch.width
                    },
                );
                self.begin_restart(RestartKind::Corner, 1 - defending, corner);
            } else {
                let spot = Vec2::new(
                    self.pitch.goal_x(side) + if side == GoalSide::Left { self.pitch.goal_area_depth } else { -self.pitch.goal_area_depth },
                    self.pitch.width / 2.0,
                );
                self.begin_restart(RestartKind::GoalKick, defending, spot);
            }
            return;
        }
        // Mano o falta previa del mismo equipo: el gol no vale.
        if let Some(infraction) = self.last_infraction {
            if infraction.team == scoring
                && self.clock.elapsed - infraction.at <= GOAL_CANCEL_SECONDS
            {
                self.last_infraction = None;
                let reason = match infraction.kind {
                    InfractionKind::Handball => GoalDisallowedReason::Handball,
                    InfractionKind::Foul => GoalDisallowedReason::Foul,
                };
                self.event(MatchEventKind::GoalDisallowed {
                    team: self.team_id(scoring),
                    reason,
                });
                self.begin_free_kick(defending, infraction.spot, false);
                return;
            }
        }
        self.teams[scoring].score += 1;
        self.stats.off_ball.goals[scoring] += 1;
        self.bump_momentum(scoring, 0.35);
        // Moral: el que convierte sube, el que lo recibe baja. El momentum ya
        // movió la misma jugada, así que la emoción no lo vuelve a alimentar.
        self.apply_emotion_event(scoring, EmotionEvent::GoalFor);
        self.apply_emotion_event(defending, EmotionEvent::GoalAgainst);
        if own_goal {
            self.stats.own_goals[scoring] += 1;
        } else if let Some(scorer) = scorer {
            self.teams[scorer.team].players[scorer.player].goals += 1;
        }
        // Asistencia: último pase del mismo equipo, reciente y a otro jugador.
        if let Some((passer, when)) = self.last_passer.take() {
            let recent = self.clock.elapsed - when <= 12.0;
            let different = scorer.map(|s| s != passer).unwrap_or(false);
            if recent && different && !own_goal && passer.team == scoring {
                self.teams[passer.team].players[passer.player].assists += 1;
            }
        }
        self.score.home_goals = self.teams[0].score;
        self.score.away_goals = self.teams[1].score;
        let scorer_id = scorer.map(|s| self.player_id(s.team, s.player));
        self.event(MatchEventKind::Goal {
            team: self.team_id(scoring),
            scorer: scorer_id,
            own_goal,
        });
        // Condición de finalización especial: "primero a N" o gol de oro en el
        // alargue cierran el partido con este mismo gol (no hay saque de centro).
        if self.win_condition_decided() {
            self.finish_match();
            return;
        }
        self.add_stoppage(12.0);
        // La celebración se ve: el saque de centro arranca con una pausa.
        self.scene_hold = self.scene_hold.max(1.6);
        self.begin_restart(RestartKind::Kickoff, defending, self.pitch.center());
    }

    // ---------------------------------------------------------------------
    // Sustituciones
    // ---------------------------------------------------------------------

    pub fn referee_position(&self) -> (Vec2, Vec2) {
        (self.referee, self.referee_facing)
    }

    /// Los cuatro kits que se ven en cancha (local, visitante, arquero local y
    /// arquero visitante), en RGB y ya resueltos los choques de color como los
    /// resuelve la capa de UI ([`kits::match_kit_colors`]).
    pub fn on_pitch_kit_colors(&self) -> Vec<Rgb> {
        kits::match_kit_colors(&self.team_colors).to_vec()
    }

    /// Fija los cuatro kits que realmente se ven en cancha (por ejemplo, los
    /// que resolvió la app con `rb-ui`) y recalcula la camiseta del árbitro.
    ///
    /// Es la vía para que el render use el quinto color del motor cuando los
    /// kits del partido no son los titulares crudos: la app tiene los colores
    /// resueltos y el motor garantiza el contraste.
    pub fn set_on_pitch_kit_colors(&mut self, on_pitch: &[Rgb]) {
        if !on_pitch.is_empty() {
            self.referee_kit = kits::referee_kit(on_pitch);
        }
    }

    /// Colores declarados de un equipo (0 = local, 1 = visitante).
    pub fn team_colors(&self, team: usize) -> Option<&TeamColors> {
        self.team_colors.get(team)
    }

    /// Camiseta del árbitro para este partido: el color más separado posible
    /// (ΔE00) de los cuatro kits en cancha.
    ///
    /// La elige el motor, no el render: así el árbitro nunca se confunde con un
    /// jugador y la decisión se puede probar de forma determinista. `rb-render`
    /// puede dibujarla tal cual y usar [`MatchEngine::on_pitch_kit_colors`] como
    /// referencia de lo que hay en la cancha.
    pub fn referee_kit_color(&self) -> Rgb {
        self.referee_kit
    }

    /// Acciones del arquero que el HUD puede mostrar en este instante.
    ///
    /// Con el balón en las manos, "soltar el balón al piso" (`Roll`) siempre
    /// está disponible: es la salida legal antes de cruzar la línea del área.
    /// Los saques con la mano sólo dentro del área y si la Ley 12 lo permite
    /// (no acaba de soltarla, no es una cesión).
    pub fn keeper_action_options(&self) -> Vec<KeeperActionOption> {
        let Some(owner) = self.ball.owner else {
            return Vec::new();
        };
        if !self.teams[owner.team].players[owner.player].is_goalkeeper() {
            return Vec::new();
        }
        let pos = self.teams[owner.team].players[owner.player].pos;
        let in_box = self.pitch.in_penalty_area(pos, self.defending_goal_side(owner.team));
        let hands_allowed = in_box && self.keeper_hands_allowed(owner.team);
        [
            KeeperAction::Roll,
            KeeperAction::Punt,
            KeeperAction::ThrowShort,
            KeeperAction::ThrowThrough,
            KeeperAction::Rush,
        ]
        .into_iter()
        .map(|action| KeeperActionOption {
            action,
            label: action.label(),
            available: match action {
                KeeperAction::Roll | KeeperAction::Punt => true,
                KeeperAction::ThrowShort | KeeperAction::ThrowThrough => hands_allowed,
                // La salida al campo es sin balón.
                KeeperAction::Rush => false,
            },
        })
        .collect()
    }

    /// Confianza actual de un equipo (-1..1). Positiva si viene de convertir.
    pub fn momentum(&self, team: usize) -> f32 {
        self.momentum.get(team).copied().unwrap_or(0.0)
    }

    /// Ajusta el momentum tras un gol y lo decae con el tiempo.
    fn update_momentum(&mut self, dt: f32) {
        for value in self.momentum.iter_mut() {
            *value *= (1.0 - 0.08 * dt).clamp(0.0, 1.0);
            if value.abs() < 0.001 {
                *value = 0.0;
            }
        }
    }

    fn bump_momentum(&mut self, scoring: usize, amount: f32) {
        let conceding = 1 - scoring;
        self.momentum[scoring] = (self.momentum[scoring] + amount).clamp(-1.0, 1.0);
        self.momentum[conceding] = (self.momentum[conceding] - amount).clamp(-1.0, 1.0);
    }

    /// Charla técnica: ajusta el momentum del equipo (acotado a -1..1). Sirve
    /// para subirle la confianza al propio equipo o bajársela al rival.
    pub fn apply_team_talk(&mut self, team: usize, delta: f32) {
        if team > 1 || !delta.is_finite() {
            return;
        }
        self.momentum[team] = (self.momentum[team] + delta).clamp(-1.0, 1.0);
        // La charla mueve también la moral, en la misma dirección y con menos
        // peso: el momentum es confianza inmediata; la moral, el ánimo que
        // persiste unos minutos.
        if self.emotion_enabled {
            self.emotion[team].add(delta * TEAM_TALK_EMOTION_WEIGHT);
        }
    }

    /// Momentum actual del equipo (-1..1): confianza tras goles y charlas.
    pub fn team_momentum(&self, team: usize) -> f32 {
        self.momentum[team.min(1)]
    }

    // ------------------------------------------------------------------
    // Emoción y moral (ver [`crate::emotion`])
    // ------------------------------------------------------------------

    /// Moral actual del equipo (-1..1), con su último cambio y cantidad de
    /// eventos aplicados.
    pub fn emotion(&self, team: usize) -> TeamEmotion {
        self.emotion.get(team).copied().unwrap_or_default()
    }

    /// Cambio efectivo de moral del último evento del equipo (puede ser menor
    /// que la magnitud del evento si pegó en el tope).
    pub fn emotion_delta(&self, team: usize) -> f32 {
        self.emotion
            .get(team)
            .map(|e| e.last_delta())
            .unwrap_or(0.0)
    }

    /// Factor multiplicativo (`0.97..=1.03`) que la moral aporta a un aspecto
    /// de la decisión. Con la emoción apagada (o el equipo inválido) es 1.0.
    pub fn emotion_factor(&self, team: usize, aspect: EmotionAspect) -> f32 {
        if !self.emotion_enabled {
            return 1.0;
        }
        self.emotion
            .get(team)
            .map(|emotion| emotion.factor(aspect))
            .unwrap_or(1.0)
    }

    /// Aplica un evento a la moral del equipo y devuelve el cambio efectivo.
    ///
    /// Los eventos que ya mueven el `momentum` por otra vía (el gol) no lo
    /// vuelven a mover: la misma jugada no se cuenta dos veces.
    pub fn apply_emotion_event(&mut self, team: usize, event: EmotionEvent) -> f32 {
        if team > 1 || !self.emotion_enabled {
            return 0.0;
        }
        let delta = self.emotion[team].apply(event);
        let feed = event.momentum_feed();
        if feed != 0.0 {
            self.momentum[team] = (self.momentum[team] + feed).clamp(-1.0, 1.0);
        }
        delta
    }

    /// Enciende o apaga el efecto de la moral en la decisión. Apagada, el
    /// partido con la misma semilla juega igual que antes de la emoción: es la
    /// línea base para medir su efecto.
    pub fn set_emotion_enabled(&mut self, enabled: bool) {
        self.emotion_enabled = enabled;
    }

    pub fn emotion_enabled(&self) -> bool {
        self.emotion_enabled
    }

    /// Decae la moral hacia 0 con el tiempo de juego transcurrido.
    fn update_emotion(&mut self, game_dt: f32) {
        if !self.emotion_enabled {
            return;
        }
        let minutes = game_dt.max(0.0) / 60.0;
        for emotion in self.emotion.iter_mut() {
            emotion.decay(minutes);
        }
    }

    /// El árbitro acompaña la jugada: corre por detrás y a un costado del balón,
    /// sin meterse en la trayectoria.
    fn update_referee(&mut self, dt: f32) {
        let ball = self.ball.pos;
        let toward = self.teams[0].attacking_dir;
        // Anticipa la trayectoria del balón: si solo persigue el punto actual
        // queda siempre atrás de la jugada. Apura el paso cuando la jugada se
        // le escapa para no quedar descolgado.
        let gap = self.referee.distance(ball);
        // Si el balón se le escapa (un despeje, un contragolpe), el árbitro
        // apura el paso: nunca debe quedar descolgado de la jugada.
        let speed: f32 = (6.5
            + (gap - 10.0).max(0.0) * 0.6
            + self.ball.speed() * 0.4)
            .clamp(6.5, 20.0);
        let focus = self.intercept_point(self.referee, speed);
        // Lejos de la jugada va derecho; cerca se abre en diagonal para tener
        // ángulo de visión (como un árbitro de verdad).
        let chase = (gap / 18.0).clamp(0.0, 1.0);
        let diagonal = 1.0 - chase;
        let target = self.pitch.clamp_to_pitch(
            focus - Vec2::new(toward * 7.0 * diagonal, 0.0)
                + Vec2::new(
                    0.0,
                    if focus.y > self.pitch.center().y { -10.0 } else { 10.0 } * diagonal,
                ),
        );
        let delta = target - self.referee;
        let distance = delta.length();
        if distance > 0.5 {
            let step = delta.normalized_or_zero() * speed.min(distance * 2.0) * dt;
            self.referee = self.pitch.clamp_to_pitch(self.referee + step);
            self.referee_facing = delta.normalized_or(self.referee_facing);
        }
        // Nunca encima del balón: el margen cubre el movimiento del balón en el
        // resto del paso (puede venir a 30 m/s hacia el árbitro).
        if self.referee.distance(ball) < 3.2 {
            let away = (self.referee - ball).normalized_or(Vec2::Y);
            self.referee = self.pitch.clamp_to_pitch(ball + away * 3.2);
        }
    }

    fn update_substitutions(&mut self, game_dt: f32) {
        self.sub_check_timer -= game_dt;
        if self.sub_check_timer > 0.0 {
            return;
        }
        self.sub_check_timer = 20.0;

        for t in 0..2 {
            if self.teams[t].subs_used >= self.teams[t].max_subs {
                continue;
            }
            let bench = self.teams[t].bench_indices();
            if bench.is_empty() {
                continue;
            }
            // Un lesionado grave sale antes que cualquier cansado.
            let hurt = self.teams[t]
                .players
                .iter()
                .enumerate()
                .find(|(_, p)| p.on_pitch && !p.sent_off && p.must_leave())
                .map(|(i, p)| (i, p.stamina, p.overall()));
            // El equipo humano decide sus propios cambios: la IA no le toca el
            // banco por cansancio ni por rotación. La única excepción es la
            // sustitución forzada por lesión grave, que el jugador no puede
            // evitar y se avisa con su evento.
            if hurt.is_none() && self.team_is_human(t) {
                continue;
            }
            let tired = hurt.or_else(|| {
                self.teams[t]
                    .players
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        p.on_pitch && !p.sent_off && !p.is_goalkeeper() && !p.must_leave()
                    })
                    // La urgencia de rotación pesa el cansancio por la
                    // resistencia: el fatigado que no aguanta es el primero.
                    .max_by(|(_, a), (_, b)| {
                        a.rotation_urgency()
                            .partial_cmp(&b.rotation_urgency())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(i, p)| (i, p.stamina, p.overall()))
            });
            let Some((out, stamina, out_overall)) = tired else {
                continue;
            };
            let forced = self.teams[t].players[out].must_leave();
            let urgency = self.teams[t].players[out].rotation_urgency();
            let out_is_keeper = self.teams[t].players[out].is_goalkeeper();
            // Si sale un jugador de campo, no se trae otro arquero: quedarían
            // dos en cancha. Si sale el arquero, primero se busca un arquero.
            let best_bench = if out_is_keeper {
                bench
                    .iter()
                    .copied()
                    .filter(|i| self.teams[t].players[*i].is_goalkeeper())
                    .max_by_key(|i| self.teams[t].players[*i].overall())
                    .or_else(|| {
                        bench
                            .iter()
                            .copied()
                            .max_by_key(|i| self.teams[t].players[*i].overall())
                    })
            } else {
                bench
                    .iter()
                    .copied()
                    .filter(|i| !self.teams[t].players[*i].is_goalkeeper())
                    .max_by_key(|i| self.teams[t].players[*i].overall())
            };
            let Some(incoming) = best_bench else {
                continue;
            };
            let in_overall = self.teams[t].players[incoming].overall();
            if forced
                || urgency >= crate::fitness::ROTATION_THRESHOLD
                || stamina < 0.45
                || in_overall > out_overall + 2
            {
                self.do_substitution(t, out, incoming);
            }
        }
    }

    fn do_substitution(&mut self, team: usize, out: usize, incoming: usize) {
        if self.teams[team].subs_used >= self.teams[team].max_subs {
            return;
        }
        if !self.teams[team].players[out].on_pitch
            || self.teams[team].players[incoming].on_pitch
            || self.teams[team].players[incoming].sent_off
            || self.teams[team].players[incoming].has_played
        {
            return;
        }
        let pos = self.teams[team].players[out].pos;
        let slot = self.teams[team].players[out].formation_slot;
        let out_id = self.teams[team].players[out].player_id;
        let in_id = self.teams[team].players[incoming].player_id;
        self.teams[team].players[out].on_pitch = false;
        self.teams[team].players[out].has_played = true;
        self.teams[team].players[incoming].on_pitch = true;
        self.teams[team].players[incoming].has_played = true;
        self.teams[team].players[incoming].pos = pos;
        self.teams[team].players[incoming].target = pos;
        self.teams[team].players[incoming].formation_slot = slot;
        self.teams[team].players[incoming].vel = Vec2::ZERO;
        self.teams[team].subs_used += 1;
        // Un cambio puede romper la regla de un arquero por equipo (entra un
        // arquero por un jugador de campo, o sale el único arquero): se corrige.
        self.teams[team].normalize_goalkeepers();
        self.add_stoppage(15.0);
        self.event(MatchEventKind::Substitution {
            team: self.team_id(team),
            out: out_id,
            in_player: in_id,
        });
    }

    // ---------------------------------------------------------------------
    // Reloj y final
    // ---------------------------------------------------------------------

    fn check_clock(&mut self) {
        // Una condición de finalización especial ("primero a N", gol de oro en
        // el alargue) cierra el partido apenas se cumple, sin esperar al reloj.
        if self.win_condition_decided() {
            self.finish_match();
            return;
        }
        if matches!(
            self.phase,
            MatchPhase::Finished
                | MatchPhase::HalfTime
                | MatchPhase::ExtraTimeBreak
                | MatchPhase::Shootout
        ) {
            return;
        }
        let half = self.clock.half;
        let end = self.half_end(half) + self.added_time();
        if self.clock.elapsed < end {
            return;
        }
        // Un reinicio pendiente se ejecuta antes de terminar la mitad: un penal
        // otorgado sobre el final se patea sí o sí (Ley 7 / Ley 14), y un penal
        // ya ejecutado se completa antes de cerrar la mitad.
        if matches!(
            self.phase,
            MatchPhase::Kickoff { .. }
                | MatchPhase::Restart { .. }
                | MatchPhase::Penalty { .. }
                | MatchPhase::SetPiece { .. }
        ) || self.pending_penalty.is_some()
        {
            return;
        }

        // Se juega el tiempo añadido de la mitad: se anuncia la cifra (4º
        // árbitro) antes de cerrarla.
        let announced = self.added_time_seconds();
        if !self
            .events
            .last()
            .map(|ev| matches!(ev.kind, MatchEventKind::AddedTime { seconds } if seconds == announced))
            .unwrap_or(false)
        {
            self.event(MatchEventKind::AddedTime { seconds: announced });
        }

        match half {
            1 => {
                self.reset_discipline_period();
                self.clock.half = 2;
                self.phase = MatchPhase::HalfTime;
                self.half_time_timer = 1.2;
                self.event(MatchEventKind::HalfTime);
                // Entretiempo: la moral se resetea a medias (el vestuario
                // reordena el ánimo) y la charla técnica la vuelve a mover.
                for emotion in self.emotion.iter_mut() {
                    emotion.partial_reset();
                }
                for t in 0..2 {
                    self.teams[t].attacking_dir *= -1.0;
                    // Descanso: los jugadores recuperan parte de la energía.
                    // El resistente descansa mejor.
                    for player in self.teams[t].players.iter_mut() {
                        player.stamina = (player.stamina
                            + crate::fitness::half_time_recovery(player.attributes.stamina))
                        .min(1.0);
                    }
                }
            }
            2 => {
                self.reset_discipline_period();
                let tied = self.teams[0].score == self.teams[1].score;
                // El alargue sólo se juega si la competición lo tiene configurado;
                // si no, un empate en copa va directo a los penales. Un partido a
                // gol de oro juega el alargue igual: sin gol no se define.
                let golden = self.modifiers.win_condition == WinCondition::GoldenGoal;
                if tied && (self.config.rules.extra_time || golden) {
                    self.clock.half = 3;
                    self.phase = MatchPhase::ExtraTimeBreak;
                    self.extra_break_timer = 1.2;
                    self.event(MatchEventKind::ExtraTime);
                    for t in 0..2 {
                        self.teams[t].attacking_dir *= -1.0;
                    }
                } else if tied && self.config.rules.penalties {
                    self.start_shootout();
                } else {
                    self.finish_match();
                }
            }
            3 => {
                self.reset_discipline_period();
                self.clock.half = 4;
                self.phase = MatchPhase::ExtraTimeBreak;
                self.extra_break_timer = 1.2;
                for t in 0..2 {
                    self.teams[t].attacking_dir *= -1.0;
                }
            }
            _ => {
                let tied = self.teams[0].score == self.teams[1].score;
                if tied && self.config.rules.penalties {
                    self.start_shootout();
                } else {
                    self.finish_match();
                }
            }
        }
    }

    /// ¿El marcador actual ya decidió el partido según la condición de
    /// finalización? (ver [`WinCondition::decides`]).
    fn win_condition_decided(&self) -> bool {
        self.modifiers
            .win_condition
            .decides([self.teams[0].score, self.teams[1].score], self.clock.half)
    }

    /// Nuevo período (mitad o descanso del alargue): la persistencia de faltas
    /// vuelve a cero. Las amarillas del partido no se borran.
    fn reset_discipline_period(&mut self) {
        self.team_fouls_since_card = [0; 2];
        for team in self.teams.iter_mut() {
            for player in team.players.iter_mut() {
                player.fouls_since_card = 0;
            }
        }
    }

    fn finish_match(&mut self) {
        if self.finished {
            return;
        }
        self.score.home_goals = self.teams[0].score;
        self.score.away_goals = self.teams[1].score;
        self.score.home_penalties = self.teams[0].penalty_score;
        self.score.away_penalties = self.teams[1].penalty_score;
        self.finalize_coaches();
        self.phase = MatchPhase::Finished;
        self.finished = true;
        self.event(MatchEventKind::FullTime);
    }

    // ---------------------------------------------------------------------
    // Penales
    // ---------------------------------------------------------------------

    /// Inicia un penal para `team`: lo ejecuta el humano si controla ese equipo
    /// y, si no, la IA. Es pública para demos y tests.
    pub fn begin_penalty(&mut self, team: usize) {
        let team = team.min(1);
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        self.begin_restart(RestartKind::Penalty, team, self.pitch.penalty_spot(side));
    }

    fn take_penalty(&mut self, team: usize) {
        let situation = self.penalty_situation(team);
        let shooter = self
            .pick_player(team, |p| !p.is_goalkeeper())
            .unwrap_or(0);
        let keeper = self
            .teams
            .get(1 - team)
            .and_then(|t| t.goalkeeper_index())
            .unwrap_or(0);
        let finishing = self.teams[team].players[shooter].attributes.finishing as f32;
        let shooting = self.teams[team].players[shooter].attributes.shooting as f32;
        let reflexes = self.teams[1 - team].players[keeper].attributes.gk_reflexes as f32;
        let taker_skills = self.teams[team].players[shooter].skills();
        let keeper_skills = self.teams[1 - team].players[keeper].skills();
        let p_goal = penalty_goal_probability(
            finishing,
            shooting,
            reflexes,
            taker_skills,
            keeper_skills,
        );
        if taker_skills.penalty_goal_bonus() > 0.0 {
            self.stats.skill_usage[team].record(PlayerSkill::PenaltySpecialist);
        }
        if keeper_skills.keeper_penalty_bonus() > 0.0 {
            self.stats.skill_usage[1 - team].record(PlayerSkill::GkReflexes);
        }
        let scored = self.rng.chance(p_goal);
        let outcome = situation.outcome(scored);
        self.resolve_penalty(team, scored, outcome);
    }

    /// Arranca la tanda de penales (también se dispara sola al terminar un
    /// partido empatado de copa). Es pública para demos y tests.
    pub fn start_shootout(&mut self) {
        self.phase = MatchPhase::Shootout;
        self.shootout = Some(Shootout {
            team_turn: 0,
            attempts: [0; 2],
            goals: [0; 2],
            timer: 0.4,
            waiting_human: false,
            idle_timer: 0.0,
            aim: Vec2::ZERO,
            power: 0.0,
            result: None,
            result_timer: 0.0,
            dive: None,
        });
        self.ball.owner = None;
        self.ball.pos = self.pitch.center();
        self.ball.velocity = Vec2::ZERO;
        self.event(MatchEventKind::ExtraTime);
    }

    /// Datos de la tanda en curso, listos para dibujar.
    pub fn shootout_info(&self) -> Option<ShootoutInfo> {
        let s = self.shootout.as_ref()?;
        let turn = s.team_turn;
        let shooter_name = self
            .penalty_shooter(turn)
            .map(|i| self.teams[turn].players[i].name.clone())
            .unwrap_or_default();
        let goalkeeper_name = self.teams[1 - turn]
            .goalkeeper_index()
            .map(|i| self.teams[1 - turn].players[i].name.clone())
            .unwrap_or_default();
        let human_shooting = self.humans.iter().flatten().any(|h| h.team == turn);
        Some(ShootoutInfo {
            team_turn: turn,
            team: self.teams[turn].team_id,
            attempts: s.attempts,
            goals: s.goals,
            human_shooting,
            waiting_human: s.waiting_human,
            shooter_name,
            goalkeeper_name,
            aim: s.aim,
            power: s.power,
            result: s.result,
            round: s.attempts[0].max(s.attempts[1]).saturating_add(1),
        })
    }

    /// El humano elige el palo de la estirada del arquero. Devuelve true si
    /// aplica (patea la IA y el arquero es humano).
    pub fn set_shootout_dive(&mut self, dive: Vec2) -> bool {
        let Some(turn) = self.shootout.as_ref().map(|s| s.team_turn) else {
            return false;
        };
        let Some(slot) = self.human_slots_for_team(1 - turn).first().copied() else {
            return false;
        };
        self.set_shootout_dive_slot(slot, dive)
    }

    /// Igual que [`MatchEngine::set_shootout_dive`], pero para una ranura
    /// concreta: sólo vale si esa ranura es la que defiende en la tanda.
    pub fn set_shootout_dive_slot(&mut self, slot: usize, dive: Vec2) -> bool {
        let Some(team) = self.human_team_slot(slot) else {
            return false;
        };
        let Some(turn) = self.shootout.as_ref().map(|s| s.team_turn) else {
            return false;
        };
        if team != 1 - turn
            || self
                .shootout
                .as_ref()
                .map(|s| s.result.is_some())
                .unwrap_or(true)
        {
            return false;
        }
        // Si patea un humano, la estirada la resuelve el pateador.
        if !self.human_slots_for_team(turn).is_empty() {
            return false;
        }
        if let Some(s) = self.shootout.as_mut() {
            s.dive = Some(Vec2::new(dive.x.clamp(-1.0, 1.0), dive.y.clamp(-1.0, 1.0)));
            true
        } else {
            false
        }
    }

    /// El humano define su penal: apuntado (-1..1) y potencia (0..1).
    pub fn submit_shootout(&mut self, aim: Vec2, power: f32) -> bool {
        let Some(mut s) = self.shootout.take() else {
            return false;
        };
        if !s.waiting_human || s.result.is_some() {
            self.shootout = Some(s);
            return false;
        }
        self.resolve_shootout(&mut s, aim, power.clamp(0.1, 1.0));
        self.shootout = Some(s);
        true
    }

    /// Igual que [`MatchEngine::submit_shootout`], pero para una ranura
    /// concreta: sólo patea si esa ranura juega en el equipo del turno.
    pub fn submit_shootout_slot(&mut self, slot: usize, aim: Vec2, power: f32) -> bool {
        let Some(team) = self.human_team_slot(slot) else {
            return false;
        };
        let Some(turn) = self.shootout.as_ref().map(|s| s.team_turn) else {
            return false;
        };
        if team != turn {
            return false;
        }
        self.submit_shootout(aim, power)
    }

    fn step_shootout(&mut self, dt: f32) {
        let Some(mut s) = self.shootout.take() else {
            return;
        };

        if s.result.is_some() {
            s.result_timer -= dt;
            if s.result_timer > 0.0 {
                self.shootout = Some(s);
                return;
            }
            if shootout_winner(s.attempts, s.goals).is_some() {
                self.teams[0].penalty_score = Some(s.goals[0]);
                self.teams[1].penalty_score = Some(s.goals[1]);
                self.shootout = None;
                self.finish_match();
                return;
            }
            s.team_turn = 1 - s.team_turn;
            s.result = None;
            s.waiting_human = false;
            s.idle_timer = 0.0;
            s.aim = Vec2::ZERO;
            s.power = 0.0;
            s.dive = None;
            // Más tiempo para que el arquero humano elija el palo.
            let keeper_human = self
                .humans
                .iter()
                .flatten()
                .any(|h| h.team == 1 - s.team_turn);
            s.timer = if keeper_human { 1.8 } else { 0.7 };
            self.shootout = Some(s);
            return;
        }

        let human_turn = self.humans.iter().flatten().any(|h| h.team == s.team_turn);
        if human_turn {
            s.waiting_human = true;
            s.idle_timer += dt;
            if s.idle_timer > 12.0 {
                let aim =
                    Vec2::new(self.rng.range_f32(-0.5, 0.5), self.rng.range_f32(-0.5, 0.5));
                self.resolve_shootout(&mut s, aim, 0.6);
            }
            self.shootout = Some(s);
            return;
        }

        s.timer -= dt;
        if s.timer <= 0.0 {
            let aim = Vec2::new(self.rng.range_f32(-0.6, 0.6), self.rng.range_f32(-0.7, 0.7));
            let power = self.rng.range_f32(0.4, 0.9);
            self.resolve_shootout(&mut s, aim, power);
        }
        self.shootout = Some(s);
    }

    fn resolve_shootout(&mut self, s: &mut Shootout, aim: Vec2, power: f32) {
        let turn = s.team_turn;
        let shooter_skill = self.team_finishing(turn);
        let keeper_skill = self.team_goalkeeping(1 - turn);
        let shooter_skills = self
            .penalty_shooter(turn)
            .map(|i| self.teams[turn].players[i].skills())
            .unwrap_or_default();
        let keeper_skills = self.teams[1 - turn]
            .goalkeeper_index()
            .map(|i| self.teams[1 - turn].players[i].skills())
            .unwrap_or_default();
        let placement = aim.length().clamp(0.0, 1.5);
        let on_target_chance = (0.78
            + power * 0.12
            + (shooter_skill - 60.0) / 500.0
            + shooter_skills.penalty_on_target_bonus())
        .clamp(0.5, 0.97);
        let on_target = placement <= 1.05 && self.rng.chance(on_target_chance);
        let mut save_p = (0.30 + keeper_skill / 350.0
            - placement * 0.15
            - power * 0.08
            - (shooter_skill - 60.0) / 800.0
            - shooter_skills.penalty_goal_bonus() * 0.6
            + keeper_skills.keeper_penalty_bonus())
            .clamp(0.08, 0.7);
        if shooter_skills.penalty_on_target_bonus() > 0.0 {
            self.stats.skill_usage[turn].record(PlayerSkill::PenaltySpecialist);
        }
        if keeper_skills.keeper_penalty_bonus() > 0.0 {
            self.stats.skill_usage[1 - turn].record(PlayerSkill::GkReflexes);
        }
        if let Some(dive) = s.dive {
            save_p = (save_p + shootout_dive_bonus(dive, aim)).clamp(0.08, 0.9);
        }
        let result = if !on_target {
            ShootoutResult::Missed
        } else if self.rng.chance(save_p) {
            ShootoutResult::Saved
        } else {
            ShootoutResult::Goal
        };

        s.attempts[turn] += 1;
        if result == ShootoutResult::Goal {
            s.goals[turn] += 1;
            let team_id = self.team_id(turn);
            self.event(MatchEventKind::PenaltyGoal { team: team_id });
        } else {
            let team_id = self.team_id(turn);
            self.event(MatchEventKind::PenaltyMiss { team: team_id });
        }
        s.result = Some(result);
        s.result_timer = 1.1;
        s.aim = aim;
        s.power = power;
    }

    fn team_finishing(&self, team: usize) -> f32 {
        let mut vals: Vec<f32> = self.teams[team]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|p| (p.attributes.finishing as f32 + p.attributes.shooting as f32) / 2.0)
            .collect();
        vals.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        if vals.is_empty() {
            60.0
        } else {
            vals.iter().take(5).sum::<f32>() / vals.len().min(5) as f32
        }
    }

    /// Pateador designado de un penal: el mejor de campo en cancha por remate.
    /// Es el mismo criterio que usan el HUD de la tanda y las habilidades de
    /// penal, así el especialista que patea es el que se muestra.
    fn penalty_shooter(&self, team: usize) -> Option<usize> {
        self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .max_by_key(|(_, p)| p.attributes.finishing)
            .map(|(i, _)| i)
    }

    fn team_goalkeeping(&self, team: usize) -> f32 {
        self.teams[team]
            .goalkeeper_index()
            .map(|i| self.teams[team].players[i].attributes.gk_reflexes as f32)
            .unwrap_or(60.0)
    }
}

/// ¿La entrada trae una acción del humano sobre la pelota parada? Es lo que
/// cierra el cartel de la escena, que ya no bloquea la decisión.
fn set_piece_input_used(input: &PlayerInput) -> bool {
    input.move_dir.length_sq() > 0.01
        || input.shoot
        || input.pass
        || input.set_piece_action.is_some()
        || input.taker_next
        || input.taker_prev
}

/// Bonus de atajada según qué tan alineada está la estirada con el remate.
pub fn shootout_dive_bonus(dive: Vec2, aim: Vec2) -> f32 {
    let distance = (dive.y - aim.y).abs().min(2.0);
    (1.0 - distance / 2.0).clamp(0.0, 1.0) * 0.35
}

/// Probabilidad de atajada de un penal en ejecución.
///
/// `gap` es la distancia lateral (m) entre la proyección del remate sobre la
/// línea del arco y el arquero, `power` la potencia normalizada del remate,
/// `reflexes` el atributo del arquero y `dive_bonus` el premio por elegir bien
/// el palo ([`shootout_dive_bonus`]). Más lejos del guante, menos chance; más
/// potencia, menos chance; mejor arquero, más chance.
pub fn penalty_save_chance(gap: f32, power: f32, reflexes: f32, dive_bonus: f32) -> f32 {
    (0.30 - gap * 0.12 - power * 0.12 + reflexes / 500.0 + dive_bonus).clamp(0.03, 0.85)
}

/// Probabilidad de gol de un penal pateado por la IA.
///
/// Parte de la fórmula clásica (definición y remate del pateador contra los
/// reflejos del arquero) y le suma el efecto de las habilidades: el
/// especialista en penales convierte más y el arquero con reflejos ataja más.
/// Sin habilidades el resultado es exactamente el de siempre.
pub fn penalty_goal_probability(
    finishing: f32,
    shooting: f32,
    reflexes: f32,
    taker: PlayerSkills,
    keeper: PlayerSkills,
) -> f32 {
    (0.76 + (finishing + shooting - reflexes * 1.5) / 500.0
        + taker.penalty_goal_bonus()
        - keeper.keeper_penalty_bonus())
    .clamp(0.55, 0.93)
}

/// Ganador de una tanda de penales, si ya está definida.
///
/// En las cinco rondas reglamentarias gana el que saca una diferencia que el
/// rival ya no puede alcanzar con los remates que le quedan. En muerte súbita
/// no alcanza con ir adelante: la Ley 10 pide la misma cantidad de remates para
/// los dos, así que recién se define cuando ambos patearon igual.
pub fn shootout_winner(attempts: [u8; 2], goals: [u8; 2]) -> Option<usize> {
    let remaining = |t: usize| 5u8.saturating_sub(attempts[t]);
    // Mientras a alguno le queden remates de las cinco rondas, la diferencia se
    // mide contra esos remates pendientes.
    if attempts[0] < 5 || attempts[1] < 5 {
        if goals[0] > goals[1] + remaining(1) {
            return Some(0);
        }
        if goals[1] > goals[0] + remaining(0) {
            return Some(1);
        }
    }
    // Muerte súbita: sólo con la misma cantidad de remates de los dos lados.
    if attempts[0] >= 5 && attempts[1] >= 5 && attempts[0] == attempts[1] && goals[0] != goals[1] {
        return Some(if goals[0] > goals[1] { 0 } else { 1 });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::World;

    fn engine(rules: CompetitionRules, seed: u64) -> MatchEngine {
        let world = World::sample();
        let home = *world.teams.keys().next().unwrap();
        let away = *world.teams.keys().nth(1).unwrap();
        let config = MatchConfig {
            home,
            away,
            rules,
            physics: world.physics,
            seed,
        };
        let mut engine = MatchEngine::new(&world, config);
        engine.set_time_scale(120.0);
        engine
    }

    #[test]
    fn effective_half_durations_come_from_the_match_rules() {
        // 90' reglamentarios: 45' por mitad y 15' por parte del alargue.
        let mut e = engine(CompetitionRules::standard(), 3);
        assert_eq!(e.half_seconds(), 45.0 * 60.0);
        assert_eq!(e.extra_part_seconds(), 15.0 * 60.0);
        assert_eq!(e.half_start(1), 0.0);
        assert_eq!(e.half_start(2), 45.0 * 60.0);
        assert_eq!(e.half_end(2), 90.0 * 60.0);
        assert_eq!(e.half_end(3), 105.0 * 60.0);
        assert_eq!(e.half_end(4), 120.0 * 60.0);
        assert_eq!(e.half_clock(), rb_core::time::HalfClock::STANDARD);

        // Mitades cortas (5'): el reloj efectivo que consulta la presentación
        // sigue a las reglas, no a 45'.
        e.config.rules.match_minutes = 10;
        assert_eq!(e.half_seconds(), 5.0 * 60.0);
        assert_eq!(e.half_start(2), 5.0 * 60.0);
        assert_eq!(e.half_end(2), 10.0 * 60.0);
        assert_eq!(e.half_regulation_seconds(1), 5.0 * 60.0);
        assert_eq!(e.half_regulation_seconds(3), 15.0 * 60.0);

        // `seconds_into_half` descuenta las mitades anteriores y su descuento
        // anunciado: en el 2T de un partido corto arranca de cero.
        e.clock.half = 2;
        e.clock.elapsed = 5.0 * 60.0;
        assert!(e.seconds_into_half().abs() < 1.0);
        e.clock.elapsed = 5.0 * 60.0 + 2.0 * 60.0;
        assert!((e.seconds_into_half() - 120.0).abs() < 1.0);
    }

    #[test]
    fn friendly_match_finishes_with_valid_score() {
        let mut e = engine(CompetitionRules::standard(), 1);
        e.simulate_to_end();
        assert!(e.finished());
        let result = e.result().unwrap();
        assert!(result.home_goals <= 20 && result.away_goals <= 20);
        assert_eq!(result.home_goals, e.teams[0].score);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::FullTime)));
    }

    #[test]
    fn simulation_budget_scales_with_match_length_and_time_scale() {
        let mut rules = CompetitionRules::standard();
        rules.match_minutes = 120;
        let mut e = engine(rules, 2);
        e.set_time_scale(1.0);
        let long_match = e.simulation_step_budget();
        // Con el guard fijo de 400000 pasos este partido no terminaba a 1x.
        assert!(
            long_match > 400_000,
            "presupuesto para 120' a ritmo 1x: {long_match}"
        );
        e.set_time_scale(120.0);
        assert!(
            e.simulation_step_budget() < long_match,
            "más ritmo, menos pasos"
        );
        let mut short = engine(CompetitionRules::standard(), 2);
        short.set_time_scale(1.0);
        assert!(
            short.simulation_step_budget() < long_match,
            "90' necesita menos que 120'"
        );
    }

    #[test]
    fn simulate_to_end_reports_exhaustion_instead_of_going_silent() {
        let mut e = engine(CompetitionRules::standard(), 4);
        assert!(!e.simulate_steps(10));
        assert!(!e.finished());
        assert!(
            e.simulation_exhausted(),
            "agotar el presupuesto tiene que quedar avisado"
        );
        assert!(e.simulate_to_end());
        assert!(e.finished());
        assert!(!e.simulation_exhausted());
    }

    #[test]
    fn same_seed_same_result() {
        let mut a = engine(CompetitionRules::standard(), 99);
        let mut b = engine(CompetitionRules::standard(), 99);
        a.simulate_to_end();
        b.simulate_to_end();
        assert_eq!(a.result(), b.result());
        assert_eq!(a.events().len(), b.events().len());
    }

    #[test]
    fn substitution_limit_is_respected() {
        let mut rules = CompetitionRules::standard();
        rules.substitutions = 1;
        rules.bench_size = 7;
        let mut e = engine(rules, 5);
        e.simulate_to_end();
        assert!(e.teams[0].subs_used <= 1);
        assert!(e.teams[1].subs_used <= 1);
    }

    #[test]
    fn zero_substitutions_means_no_subs() {
        let mut rules = CompetitionRules::standard();
        rules.substitutions = 0;
        let mut e = engine(rules, 7);
        e.simulate_to_end();
        assert_eq!(e.teams[0].subs_used, 0);
        assert_eq!(e.teams[1].subs_used, 0);
    }

    #[test]
    fn knockout_draw_goes_to_penalties() {
        // Con alargue y penales, un empate debe terminar definido por penales.
        let mut rules = CompetitionRules::cup();
        rules.match_minutes = 90;
        let mut e = engine(rules, 3);
        e.simulate_to_end();
        let result = e.result().unwrap();
        assert!(e.finished());
        if result.home_goals == result.away_goals {
            assert!(result.home_penalties.is_some() && result.away_penalties.is_some());
            assert_ne!(result.home_penalties, result.away_penalties);
        }
    }

    #[test]
    fn offside_position_detection() {
        let world = World::sample();
        let home = *world.teams.keys().next().unwrap();
        let away = *world.teams.keys().nth(1).unwrap();
        let config = MatchConfig::friendly(&world, home, away, 1);
        let mut e = MatchEngine::new(&world, config);
        // Equipo 0 ataca +x: poner al arquero rival en x=100 y un defensor en x=60.
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(100.0, 34.0);
        e.teams[1].players[0].position = rb_data::Position::Gk;
        e.teams[1].players[1].on_pitch = true;
        e.teams[1].players[1].pos = Vec2::new(60.0, 34.0);
        e.teams[1].players[1].position = rb_data::Position::Cb;
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(70.0, 34.0);
        e.ball.pos = Vec2::new(50.0, 34.0);
        assert!(e.is_offside_position(0, 0));
        e.teams[0].players[0].pos = Vec2::new(55.0, 34.0);
        assert!(!e.is_offside_position(0, 0));
    }

    /// Escena mínima de offside: el equipo 0 ataca +x con un pasador en x=40 y
    /// dos atacantes; el rival tiene arquero en x=100 y dos defensores en x=80
    /// y x=70. El arquero cuenta para la línea: el segundo último defensor es
    /// el de x=80.
    fn offside_scene(seed: u64) -> MatchEngine {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].position = rb_data::Position::Gk;
        e.teams[1].players[0].pos = Vec2::new(100.0, 34.0);
        e.teams[1].players[1].on_pitch = true;
        e.teams[1].players[1].pos = Vec2::new(80.0, 34.0);
        e.teams[1].players[2].on_pitch = true;
        e.teams[1].players[2].pos = Vec2::new(70.0, 30.0);
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(40.0, 34.0);
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].pos = Vec2::new(75.0, 34.0);
        e.teams[0].players[2].on_pitch = true;
        e.teams[0].players[2].pos = Vec2::new(30.0, 20.0);
        e.ball.pos = Vec2::new(40.0, 34.0);
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e
    }

    #[test]
    fn offside_is_judged_at_the_moment_of_the_pass() {
        let passer = PlayerRef { team: 0, player: 0 };
        let runner = PlayerRef { team: 0, player: 1 };
        // Adelantado al momento del pase: aunque vuelva, se cobra.
        let mut e = offside_scene(90);
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        e.record_offside_snapshot(passer);
        assert!(e.offside_pending.is_some(), "debía registrarlo adelantado");
        e.teams[0].players[1].pos = Vec2::new(60.0, 34.0);
        assert!(e.resolve_offside_touch(runner));
        assert_eq!(e.stats.offsides[0], 1);
        assert!(matches!(
            e.phase,
            MatchPhase::Restart {
                kind: RestartKind::FreeKick,
                team: 1
            }
        ));
        // Habilitado al momento del pase: aunque se escape después, no hay offside.
        let mut e = offside_scene(91);
        e.teams[0].players[1].pos = Vec2::new(75.0, 34.0);
        e.record_offside_snapshot(passer);
        assert!(e.offside_pending.is_none());
        e.teams[0].players[1].pos = Vec2::new(95.0, 34.0);
        assert!(!e.resolve_offside_touch(runner));
        assert_eq!(e.stats.offsides[0], 0);
    }

    #[test]
    fn a_player_behind_the_ball_is_onside() {
        let mut e = offside_scene(92);
        // El balón va por delante del atacante: aunque pase la línea de los
        // defensores, viene de atrás del balón.
        e.ball.pos = Vec2::new(90.0, 34.0);
        e.teams[0].players[0].pos = Vec2::new(90.0, 34.0);
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        assert!(!e.is_offside_position(0, 1));
        e.record_offside_snapshot(PlayerRef { team: 0, player: 0 });
        assert!(e.offside_pending.is_none());
    }

    #[test]
    fn level_with_the_second_last_defender_is_onside() {
        let mut e = offside_scene(93);
        e.teams[0].players[1].pos = Vec2::new(80.0, 34.0);
        assert!(!e.is_offside_position(0, 1), "a la altura del defensor es onside");
        e.teams[0].players[1].pos = Vec2::new(80.5, 34.0);
        assert!(e.is_offside_position(0, 1));
    }

    #[test]
    fn the_goalkeeper_counts_for_the_offside_line() {
        let mut e = offside_scene(94);
        // El segundo último defensor es el de x=80 (el arquero está en 100).
        // Un atacante en 75 sigue habilitado; si el arquero no contara, la
        // línea sería x=70 y estaría adelantado.
        e.teams[0].players[1].pos = Vec2::new(75.0, 34.0);
        assert!(!e.is_offside_position(0, 1));
        assert!(
            (e.offside_line(0) - 80.0).abs() < 0.01,
            "línea de offside: {}",
            e.offside_line(0)
        );
    }

    #[test]
    fn a_player_in_his_own_half_is_onside() {
        let mut e = offside_scene(95);
        // Defensores muy atrás, pero el atacante está en su propia mitad.
        e.teams[1].players[1].pos = Vec2::new(20.0, 34.0);
        e.teams[1].players[2].pos = Vec2::new(10.0, 30.0);
        e.ball.pos = Vec2::new(15.0, 34.0);
        e.teams[0].players[1].pos = Vec2::new(40.0, 34.0);
        assert!(!e.is_offside_position(0, 1), "en campo propio no hay offside");
    }

    #[test]
    fn no_offside_directly_from_throw_in_goal_kick_or_corner() {
        for kind in [
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
        ] {
            let mut e = offside_scene(96);
            e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
            e.take_set_piece(kind, 0, 0, Vec2::new(100.0, 34.0), 0.6, false);
            assert!(e.offside_pending.is_none(), "{kind:?} no tiene offside");
        }
        // El tiro libre no está exento.
        let mut e = offside_scene(97);
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        e.take_set_piece(
            RestartKind::FreeKick,
            0,
            0,
            Vec2::new(100.0, 34.0),
            0.6,
            false,
        );
        assert!(e.offside_pending.is_some(), "el tiro libre sí tiene offside");
    }

    #[test]
    fn a_goalkeeper_parry_does_not_reset_offside() {
        // Atajada deliberada: el rebote NO habilita al atacante adelantado.
        let mut found = false;
        for seed in 0..40u64 {
            let mut e = offside_scene(seed);
            // El atacante adelantado espera el rebote más allá del balón.
            e.teams[0].players[1].pos = Vec2::new(99.6, 34.0);
            e.ball.owner = None;
            e.ball.pos = Vec2::new(99.0, 34.0);
            e.ball.velocity = Vec2::new(12.0, 0.0);
            e.ball.height = 0.5;
            e.ball.last_touch = Some(PlayerRef { team: 0, player: 2 });
            e.record_offside_snapshot(PlayerRef { team: 0, player: 2 });
            assert!(e.offside_pending.is_some());
            let before = e.stats.saves[1];
            // El balón viaja hacia el arquero: la atajada se resuelve en el
            // paso en que pasa cerca, como en un partido.
            let mut caught = false;
            for _ in 0..12 {
                e.check_goalkeeper_save(FIXED_DT);
                if e.ball.owner.is_some() {
                    caught = true;
                    break;
                }
                if e.stats.saves[1] > before {
                    break;
                }
                let physics = e.effective_physics();
                e.ball.step(FIXED_DT, &physics);
            }
            if caught {
                // El arquero la atrapó con las manos: es juego deliberado y
                // habilita al atacante (Ley 11). Eso se prueba aparte.
                continue;
            }
            if e.stats.saves[1] > before
                && !matches!(
                    e.phase,
                    MatchPhase::Restart {
                        kind: RestartKind::Corner,
                        ..
                    }
                )
            {
                assert!(
                    e.offside_pending.is_some(),
                    "semilla {seed}: el rebote de la atajada no habilita"
                );
                found = true;
                break;
            }
        }
        assert!(found, "alguna semilla debe dar una atajada con rebote en juego");
    }

    #[test]
    fn a_defenders_deliberate_play_enables_the_attacker() {
        // Despeje/error del rival: la jugada queda habilitada.
        let mut e = offside_scene(98);
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        e.record_offside_snapshot(PlayerRef { team: 0, player: 0 });
        assert!(e.offside_pending.is_some());
        e.offside_deliberate_play();
        assert!(!e.resolve_offside_touch(PlayerRef { team: 0, player: 1 }));
        assert_eq!(e.stats.offsides[0], 0);
    }

    #[test]
    fn a_rebound_or_a_save_does_not_enable_the_offside_attacker() {
        // Ley 11: sólo el juego deliberado del rival habilita. Un desvío sin
        // control (rebote) o una atajada deliberada mantienen viva la jugada.
        let mut e = offside_scene(94);
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        e.record_offside_snapshot(PlayerRef { team: 0, player: 0 });
        assert!(e.offside_pending.is_some());
        let defender = PlayerRef { team: 1, player: 1 };
        assert!(!e.resolve_offside_touch_kind(defender, OffsideTouchKind::Rebound));
        assert!(e.offside_pending.is_some(), "el rebote no habilita");
        let keeper = PlayerRef { team: 1, player: 0 };
        assert!(!e.resolve_offside_touch_kind(keeper, OffsideTouchKind::DeliberateSave));
        assert!(e.offside_pending.is_some(), "la atajada no habilita");
        // Control deliberado del defensor: sí habilita y termina la jugada.
        assert!(!e.resolve_offside_touch_kind(defender, OffsideTouchKind::DeliberatePlay));
        assert!(e.offside_pending.is_none());
    }

    #[test]
    fn a_sliding_defender_extends_the_offside_line_with_his_body() {
        // La línea se mide con la parte corporal que cuenta, no con el punto
        // central: una barrida adelanta el cuerpo (sin brazos, Ley 11).
        let mut e = offside_scene(95);
        e.teams[0].players[1].pos = Vec2::new(80.4, 34.0);
        assert!(e.is_offside_position(0, 1), "parado: el cuerpo está pasado");
        e.teams[1].players[1].slide_timer = 0.4;
        assert!(
            !e.is_offside_position(0, 1),
            "en barrida el defensor llega más adelante y habilita"
        );
    }

    #[test]
    fn opponent_control_ends_the_offside_phase() {
        let mut e = offside_scene(99);
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        e.record_offside_snapshot(PlayerRef { team: 0, player: 0 });
        assert!(!e.resolve_offside_touch(PlayerRef { team: 1, player: 1 }));
        assert!(e.offside_pending.is_none());
        assert_eq!(e.stats.offsides[0], 0);
    }

    #[test]
    fn an_offside_player_blocking_the_keeper_is_offside_without_touching_the_ball() {
        let mut e = offside_scene(105);
        // El 1 arranca adelantado cuando su compañero juega el balón, tapando
        // al arquero (que está en x=100).
        e.teams[0].players[1].pos = Vec2::new(97.0, 34.0);
        e.record_offside_snapshot(PlayerRef { team: 0, player: 0 });
        assert!(e.offside_pending.is_some());
        // Balón en vuelo hacia el arco: el 1 se cruza entre el balón y el
        // arquero, sin tocarlo.
        e.ball.owner = None;
        e.ball.pos = Vec2::new(80.0, 34.0);
        e.ball.velocity = Vec2::new(15.0, 0.0);
        e.ball.height = 0.2;
        assert!(e.check_offside_interference());
        assert_eq!(e.stats.offsides[0], 1);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Offside { .. })));
        // El mismo jugador quieto y lejos de la jugada no interfiere.
        let mut e = offside_scene(106);
        e.teams[0].players[1].pos = Vec2::new(85.0, 60.0);
        e.teams[0].players[1].vel = Vec2::ZERO;
        e.record_offside_snapshot(PlayerRef { team: 0, player: 0 });
        e.ball.owner = None;
        e.ball.pos = Vec2::new(80.0, 34.0);
        e.ball.velocity = Vec2::new(15.0, 0.0);
        e.ball.height = 0.2;
        assert!(!e.check_offside_interference());
        assert_eq!(e.stats.offsides[0], 0);
    }

    #[test]
    fn offside_does_not_cancel_a_goal_by_another_player() {
        let mut e = offside_scene(100);
        // El 1 está adelantado al pase, pero el que juega el balón es el 2.
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        e.record_offside_snapshot(PlayerRef { team: 0, player: 0 });
        assert!(e.offside_pending.is_some());
        assert!(!e.resolve_offside_touch(PlayerRef { team: 0, player: 2 }));
        e.ball.owner = Some(PlayerRef { team: 0, player: 2 });
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.2, 34.0);
        e.ball.height = 0.2;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 2 });
        assert!(e.check_ball_rules());
        assert_eq!(e.teams[0].score, 1, "el gol de otro jugador vale");
        assert_eq!(e.stats.offsides[0], 0);
    }

    #[test]
    fn an_offside_player_heading_the_ball_is_called_offside() {
        let mut e = offside_scene(101);
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        e.record_offside_snapshot(PlayerRef { team: 0, player: 0 });
        e.ball.owner = None;
        e.ball.pos = Vec2::new(85.0, 34.0);
        e.ball.height = 1.8;
        e.ball.velocity = Vec2::new(1.0, 0.0);
        for p in e.teams[1].players.iter_mut() {
            p.pos = Vec2::new(100.0, 60.0);
        }
        e.try_header();
        assert_eq!(e.stats.offsides[0], 1, "el cabezazo del adelantado es offside");
        assert!(
            !e.events()
                .iter()
                .any(|ev| matches!(ev.kind, MatchEventKind::Shot { .. })),
            "no debe registrarse remate"
        );
    }

    #[test]
    fn a_pass_to_an_offside_teammate_is_called() {
        let mut e = offside_scene(103);
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        e.kick_ball(
            PlayerRef { team: 0, player: 0 },
            Vec2::new(85.0, 34.0),
            8.0,
            0.0,
            true,
            Some(1),
        );
        assert!(e.offside_pending.is_some());
        // El balón llega al compañero adelantado y lo controla.
        e.ball.pos = e.teams[0].players[1].pos;
        e.ball.height = 0.0;
        e.update_possession();
        assert_eq!(e.stats.offsides[0], 1, "debía cobrarse offside");
        assert!(matches!(
            e.phase,
            MatchPhase::Restart {
                kind: RestartKind::FreeKick,
                ..
            }
        ));
    }

    #[test]
    fn a_breaking_forward_attacks_beyond_the_offside_line() {
        let mut e = offside_scene(104);
        // Un delantero de verdad: con un defensor la línea se coordina con el
        // balón en campo propio y el arranque no llega al espacio.
        let runner = (0..e.teams[0].players.len())
            .find(|&i| e.teams[0].players[i].position.is_forward())
            .expect("el plantel tiene delanteros");
        e.teams[0].players[runner].on_pitch = true;
        e.teams[0].players[runner].role = crate::ai::AiRole::Attacker;
        e.teams[0].players[runner].formation_slot = 9;
        e.teams[0].players[runner].pos = Vec2::new(70.0, 34.0);
        let line = e.offside_line(0);
        // Sin arranque, el delantero espera detrás de la línea.
        let behind = e.compute_target(0, runner, Some(0), Some(0));
        assert!(behind.x < line, "espera atrás: {} vs línea {}", behind.x, line);
        // Con arranque y timing pasado de largo, ataca el espacio.
        e.teams[0].players[runner].break_timer = 1.0;
        e.teams[0].players[runner].break_line = 3.0;
        e.teams[0].players[runner].run_timer = 1.0;
        let ahead = e.compute_target(0, runner, Some(0), Some(0));
        assert!(
            ahead.x > line,
            "arranca al espacio: {} vs línea {}",
            ahead.x,
            line
        );
    }

    #[test]
    fn a_through_pass_to_a_breaking_runner_is_judged_offside() {
        let mut e = offside_scene(105);
        let runner = 1;
        e.teams[0].players[runner].role = crate::ai::AiRole::Attacker;
        e.teams[0].players[runner].pos = Vec2::new(85.0, 34.0);
        e.teams[0].players[runner].break_timer = 1.0;
        e.teams[0].players[runner].break_line = 2.0;
        e.through_pass(PlayerRef { team: 0, player: 0 });
        assert!(
            e.offside_pending.is_some(),
            "el pase al que arranca se juzga con su posición"
        );
        assert!(e.resolve_offside_touch(PlayerRef { team: 0, player: runner }));
        assert_eq!(e.stats.offsides[0], 1);
    }

    #[test]
    fn break_run_timing_is_deterministic_and_bounded() {
        fn armed(seed: u64) -> (f32, f32) {
            let mut e = offside_scene(seed);
            let runner = 1;
            e.teams[0].players[runner].role = crate::ai::AiRole::Attacker;
            e.teams[0].players[runner].pos = Vec2::new(78.0, 34.0);
            e.ball.pos = Vec2::new(60.0, 34.0);
            e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
            for _ in 0..500 {
                e.arm_break_run(0, runner, Some(0), 0.23);
                if e.teams[0].players[runner].break_timer > 0.0 {
                    break;
                }
            }
            let p = &e.teams[0].players[runner];
            (p.break_timer, p.break_line)
        }
        let a = armed(106);
        let b = armed(106);
        assert!(a.0 > 0.0, "debía armar un arranque");
        assert_eq!(a, b, "misma semilla, mismo timing");
        assert!(a.0 >= 1.0 && a.0 <= 5.5, "ventana acotada: {}", a.0);
        assert!(
            a.1 >= -0.6 && a.1 <= 3.2,
            "margen de timing acotado: {}",
            a.1
        );
    }

    #[test]
    fn shootout_winner_rules() {
        assert_eq!(shootout_winner([5, 5], [4, 2]), Some(0));
        assert_eq!(shootout_winner([5, 5], [4, 5]), Some(1));
        assert_eq!(shootout_winner([1, 1], [1, 0]), None);
        // Muerte súbita.
        assert_eq!(shootout_winner([6, 6], [5, 4]), Some(0));
        assert_eq!(shootout_winner([6, 6], [5, 5]), None);
        // Tras 5 rondas 4-4 el local convierte el 6º: el visitante todavía tiene
        // derecho a su 6º penal (Ley 10: misma cantidad de remates).
        assert_eq!(shootout_winner([6, 5], [5, 4]), None);
        assert_eq!(shootout_winner([5, 6], [4, 4]), None);
        // Con diferencia de uno en muerte súbita tampoco está definida.
        assert_eq!(shootout_winner([7, 6], [6, 5]), None);
        // En las cinco rondas sí se define por diferencia inalcanzable.
        assert_eq!(shootout_winner([5, 4], [4, 1]), Some(0));
        assert_eq!(shootout_winner([4, 5], [1, 4]), Some(1));
        // Y en muerte súbita con la misma cantidad de remates.
        assert_eq!(shootout_winner([7, 7], [6, 5]), Some(0));
        assert_eq!(shootout_winner([7, 7], [5, 6]), Some(1));
    }

    #[test]
    fn human_can_move_controlled_player() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 21);
        assert!(e.set_human_team(Some(0)));
        // Deja pasar la escena del saque inicial: hasta que no se ejecuta, el
        // juego no está en marcha.
        for _ in 0..200 {
            e.step(1.0 / 60.0);
            if e.phase == MatchPhase::Playing {
                break;
            }
        }
        e.step(1.0 / 60.0);
        let ci = e.controlled_index().expect("hay jugador controlado");
        let before = e.teams[0].players[ci].pos;
        e.apply_input(PlayerInput::move_towards(Vec2::new(1.0, 0.0)));
        for _ in 0..20 {
            e.step(1.0 / 60.0);
        }
        let after = e.teams[0].players[ci].pos;
        assert!(after.distance(before) > 0.1, "no se movió: {before:?} -> {after:?}");
    }

    #[test]
    fn switch_changes_controlled_player_without_possession() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 22);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        let first = e.controlled_index();
        e.apply_input(PlayerInput {
            switch: true,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert_ne!(e.controlled_index(), first);
    }

    /// Deja una escena de pase limpia: el portador en el medio, un receptor
    /// libre adelante, el resto de los compañeros atrás y los rivales lejos.
    fn pass_scene(seed: u64) -> (MatchEngine, usize, usize) {
        let mut e = engine(CompetitionRules::standard(), seed);
        assert!(e.set_human_team(Some(0)));
        e.phase = MatchPhase::Playing;
        let passer = e.controlled_index().expect("hay controlado");
        let receiver = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| *i != passer && !e.teams[0].players[*i].is_goalkeeper())
            .expect("hay compañero de campo");
        let keeper = e.teams[0].goalkeeper_index().expect("hay arquero");
        e.teams[0].players[passer].pos = Vec2::new(40.0, 34.0);
        e.teams[0].players[passer].target = Vec2::new(40.0, 34.0);
        e.teams[0].players[receiver].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[receiver].target = Vec2::new(50.0, 34.0);
        e.teams[0].players[keeper].pos = Vec2::new(2.0, 34.0);
        let mut lateral = 20.0;
        for index in e.teams[0].on_pitch_indices() {
            if index == passer || index == receiver || index == keeper {
                continue;
            }
            e.teams[0].players[index].pos = Vec2::new(32.0, lateral);
            e.teams[0].players[index].target = Vec2::new(32.0, lateral);
            lateral += 3.0;
        }
        for index in e.teams[1].on_pitch_indices() {
            e.teams[1].players[index].pos = Vec2::new(100.0, 5.0);
            e.teams[1].players[index].target = Vec2::new(100.0, 5.0);
        }
        e.ball.pos = e.teams[0].players[passer].pos;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: passer,
        });
        (e, passer, receiver)
    }

    #[test]
    fn a_pass_switches_control_to_the_receiver() {
        use crate::input::PlayerInput;
        let (mut e, passer, receiver) = pass_scene(220);
        e.apply_input(PlayerInput {
            pass: true,
            ..Default::default()
        });
        e.apply_human(1.0 / 60.0);
        // El cambio se resuelve en la evaluación siguiente, ya con el pase en
        // vuelo registrado.
        e.apply_human(1.0 / 60.0);
        assert_eq!(
            e.pass_flight.map(|pass| pass.player),
            Some(receiver),
            "el pase va al receptor libre"
        );
        assert_eq!(
            e.controlled_index(),
            Some(receiver),
            "el control acompaña al receptor, no se queda en el pasador {passer}"
        );
    }

    #[test]
    fn without_a_receiver_control_chases_the_nearest_teammate() {
        let (mut e, passer, receiver) = pass_scene(221);
        // El pase ya salió pero sin destinatario registrado (pase apuntado a
        // mano sin compañero alineado): la ventana de seguimiento sigue viva.
        e.pass_flight = None;
        e.ball.owner = None;
        e.ball.pos = e.teams[0].players[receiver].pos;
        if let Some(human) = e.humans[0].as_mut() {
            human.auto_chase = AUTO_CHASE_SECONDS;
        }
        e.apply_human(0.0);
        assert_eq!(
            e.controlled_index(),
            Some(receiver),
            "con el balón suelto va al más cercano (no al pasador {passer})"
        );
    }

    #[test]
    fn a_manual_switch_cancels_the_automatic_pass_chase() {
        use crate::input::PlayerInput;
        let (mut e, _, receiver) = pass_scene(222);
        e.apply_input(PlayerInput {
            pass: true,
            ..Default::default()
        });
        e.apply_human(1.0 / 60.0);
        e.apply_human(1.0 / 60.0);
        assert_eq!(e.controlled_index(), Some(receiver));
        e.apply_input(PlayerInput {
            switch: true,
            ..Default::default()
        });
        e.apply_human(1.0 / 60.0);
        let switched = e.controlled_index();
        assert_ne!(switched, Some(receiver), "el cambio manual manda");
        e.apply_human(1.0 / 60.0);
        assert_eq!(
            e.controlled_index(),
            switched,
            "no vuelve al receptor: la ventana automática se canceló"
        );
    }

    #[test]
    fn human_shoot_registers_shot() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 23);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let ci = e.controlled_index().unwrap_or(0);
        e.teams[0].players[ci].pos = Vec2::new(80.0, 34.0);
        e.ball.pos = e.teams[0].players[ci].pos;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: ci,
        });
        let before = e.stats.shots[0];
        e.apply_input(PlayerInput {
            shoot: true,
            ..Default::default()
        });
        e.step(1.0 / 60.0);
        assert!(e.stats.shots[0] > before);
    }

    #[test]
    fn no_human_means_no_control() {
        let mut e = engine(CompetitionRules::standard(), 24);
        assert!(e.human_team().is_none());
        assert!(e.controlled_player(0).is_none());
        assert!(!e.set_human_team(Some(2)));
        assert!(e.set_human_team(Some(1)));
        assert_eq!(e.human_team(), Some(1));
        assert!(!e.set_human_team(None));
        assert!(e.human_team().is_none());
    }

    #[test]
    fn shot_power_changes_ball_speed() {
        let mut low = engine(CompetitionRules::standard(), 31);
        let mut high = engine(CompetitionRules::standard(), 31);
        for e in [&mut low, &mut high] {
            e.set_human_team(Some(0));
            e.phase = MatchPhase::Playing;
        }
        let ci = low.controlled_index().unwrap();
        for e in [&mut low, &mut high] {
            e.teams[0].players[ci].pos = Vec2::new(80.0, 34.0);
            e.ball.owner = Some(PlayerRef { team: 0, player: ci });
        }
        low.apply_input(PlayerInput { shoot: true, shot_power: 0.15, ..Default::default() });
        low.apply_human(0.0);
        high.apply_input(PlayerInput { shoot: true, shot_power: 1.0, ..Default::default() });
        high.apply_human(0.0);
        assert!(high.ball.velocity.length() > low.ball.velocity.length() + 3.0);
    }

    #[test]
    fn through_pass_sends_ball_forward() {
        let mut e = engine(CompetitionRules::standard(), 32);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let ci = e.controlled_index().unwrap();
        e.teams[0].players[ci].pos = Vec2::new(40.0, 34.0);
        e.ball.owner = Some(PlayerRef { team: 0, player: ci });
        // Asegurar un compañero adelantado.
        let mate = (0..e.teams[0].players.len())
            .find(|i| *i != ci)
            .unwrap();
        e.teams[0].players[mate].on_pitch = true;
        e.teams[0].players[mate].sent_off = false;
        e.teams[0].players[mate].pos = Vec2::new(62.0, 30.0);
        e.apply_input(PlayerInput { through: true, ..Default::default() });
        e.apply_human(0.0);
        assert!(e.ball.owner.is_none());
        assert!(e.ball.velocity.x > 0.0, "el pase filtrado debe ir adelante");
    }

    #[test]
    fn committed_tackle_can_win_the_ball() {
        let mut e = engine(CompetitionRules::standard(), 33);
        e.phase = MatchPhase::Playing;
        let tackler = e.teams[0].on_pitch_indices()[0];
        let rival = e.teams[1].on_pitch_indices()[0];
        e.teams[0].players[tackler].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[tackler].attributes.tackling = 99;
        e.teams[0].players[tackler].attributes.defending = 99;
        e.teams[1].players[rival].pos = Vec2::new(50.5, 34.0);
        e.teams[1].players[rival].attributes.dribbling = 1;
        e.teams[1].players[rival].attributes.ball_control = 1;
        e.ball.pos = e.teams[1].players[rival].pos;
        e.ball.owner = Some(PlayerRef { team: 1, player: rival });

        let mut wins = 0;
        for _ in 0..10 {
            e.teams[0].players[tackler].tackle_cooldown = 0.0;
            e.ball.owner = Some(PlayerRef { team: 1, player: rival });
            let owner = PlayerRef { team: 1, player: rival };
            e.try_tackle_committed(0, tackler, owner, true);
            if e.ball.owner.map(|o| o.team) == Some(0) {
                wins += 1;
            }
            // Reponer la posesión rival para el siguiente intento.
            e.ball.owner = Some(owner);
        }
        assert!(wins > 0, "con atributos 99 vs 1 debería ganar alguna vez");
    }

    #[test]
    fn tactics_shift_the_formation() {
        let mut defensive = engine(CompetitionRules::standard(), 34);
        let mut offensive = engine(CompetitionRules::standard(), 34);
        defensive.teams[0].tactics.attacking = 0;
        offensive.teams[0].tactics.attacking = 100;
        let player = &defensive.teams[0].players[0];
        let d = defensive.tactical_base(0, player, true).x;
        let player = &offensive.teams[0].players[0];
        let o = offensive.tactical_base(0, player, true).x;
        assert!(o > d + 3.0, "ataque 100 ({o}) debería estar más adelante que 0 ({d})");
    }

    #[test]
    fn difficulty_scales_ai_skill() {
        let mut e = engine(CompetitionRules::standard(), 35);
        e.set_human_team(Some(0));
        e.set_difficulty(Difficulty::Beginner);
        let beginner = e.ai_skill(1);
        e.set_difficulty(Difficulty::Superstar);
        let superstar = e.ai_skill(1);
        assert!(superstar > beginner);
        // El equipo humano no cambia con la dificultad.
        assert_eq!(e.ai_skill(0), 0.5);
    }

    #[test]
    fn auto_switches_on_possession_change() {        let mut e = engine(CompetitionRules::standard(), 36);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.apply_human(0.0);

        // Controlado forzado lejos del balón.
        let far = e.teams[0]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.is_goalkeeper())
            .max_by(|(_, a), (_, b)| {
                a.pos
                    .distance(e.ball.pos)
                    .partial_cmp(&b.pos.distance(e.ball.pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
            .unwrap();
        if let Some(human) = e.humans[0].as_mut() {
            human.controlled = Some(far);
        }

        // El rival toma la pelota en una zona lejana.
        let rival = e.teams[1].on_pitch_indices()[0];
        e.teams[1].players[rival].pos = Vec2::new(20.0, 34.0);
        e.ball.pos = Vec2::new(20.0, 34.0);
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: rival,
        });
        e.apply_human(0.0);

        let controlled = e.controlled_index().unwrap();
        let nearest = e.teams[0]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.is_goalkeeper())
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance(e.ball.pos)
                    .partial_cmp(&b.pos.distance(e.ball.pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
            .unwrap();
        assert_eq!(controlled, nearest);
    }

    #[test]
    fn quick_substitution_respects_the_limit() {
        let mut e = engine(CompetitionRules::standard(), 37);
        let limit = e.teams[0].max_subs;
        let mut count = 0;
        while e.quick_substitution(0).is_some() {
            count += 1;
        }
        assert_eq!(count, limit);
        assert_eq!(e.teams[0].subs_used, limit);
        assert!(e.quick_substitution(0).is_none());
        assert_eq!(e.remaining_substitutions(0), 0);
    }

    #[test]
    fn manual_substitution_swaps_players() {
        let mut e = engine(CompetitionRules::standard(), 38);
        let out = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        let incoming = e.teams[0].bench_indices()[0];
        let out_id = e.teams[0].players[out].player_id;
        let in_id = e.teams[0].players[incoming].player_id;
        e.substitute(0, out_id, in_id).unwrap();
        assert!(!e.teams[0].players[out].on_pitch);
        assert!(e.teams[0].players[incoming].on_pitch);
        assert_eq!(e.teams[0].subs_used, 1);
        // No se puede volver a meter a un jugador que ya salió en el mismo partido.
        assert!(e.substitute(0, out_id, in_id).is_err());
    }

    // ------------------------------------------------------------------
    // Reinicios del humano sin espera
    // ------------------------------------------------------------------

    #[test]
    fn a_rival_foul_opens_the_human_set_piece_without_waiting() {
        let mut e = engine(CompetitionRules::standard(), 520);
        e.set_human_team(Some(1));
        e.phase = MatchPhase::Playing;
        e.ball.pos = Vec2::new(50.0, 34.0);
        e.ball.owner = None;
        // Mano del rival fuera de su área: tiro libre para el humano.
        e.commit_handball(0, 4, true);
        assert!(matches!(
            e.phase,
            MatchPhase::Restart {
                kind: RestartKind::FreeKick,
                team: 1
            }
        ));
        assert!(e.restart_scene().is_some(), "el cartel de la mano se ve");
        // Un solo paso: la ventana de decisión ya está abierta, sin espera.
        e.step(FIXED_DT);
        assert!(matches!(
            e.phase,
            MatchPhase::SetPiece {
                kind: RestartKind::FreeKick,
                team: 1
            }
        ));
        assert!(e.set_piece_state().is_some(), "el tiro libre ya se puede jugar");
        assert_eq!(e.restart_hold, 0.0, "un reinicio humano no espera la escena");
        assert!(
            e.restart_scene().is_some_and(|(_, left)| left > 1.0),
            "el cartel sigue visible sin bloquear"
        );
    }

    #[test]
    fn the_restart_card_closes_on_the_first_input_without_cancelling_the_set_piece() {
        let mut e = engine(CompetitionRules::standard(), 521);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(60.0, 34.0));
        e.step(FIXED_DT);
        assert!(e.set_piece_state().is_some());
        assert!(e.restart_scene().is_some());
        e.apply_input(PlayerInput {
            move_dir: Vec2::new(0.0, 1.0),
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.restart_scene().is_none(), "el primer input cierra el cartel");
        assert!(
            e.set_piece_state().is_some(),
            "cerrar el cartel no cancela la pelota parada"
        );
    }

    #[test]
    fn a_card_banner_does_not_block_a_human_set_piece() {
        let mut e = engine(CompetitionRules::standard(), 522);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        e.show_card(1, 3, CardDecision::Yellow, CardReason::Foul);
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(60.0, 34.0));
        assert!(
            e.restart_scene()
                .is_some_and(|(_, left)| left >= CARD_SCENE_SECONDS),
            "el cartel de la tarjeta manda sobre la escena"
        );
        assert_eq!(e.restart_hold, 0.0, "pero no bloquea al humano");
        assert_eq!(e.scene_hold, 0.0, "la pausa de la tarjeta ya se consumió");
        e.fixed_update();
        assert!(matches!(e.phase, MatchPhase::SetPiece { .. }));
        assert!(
            e.restart_scene().is_some(),
            "el cartel sigue visible con la decisión abierta"
        );
    }

    #[test]
    fn the_ai_keeps_the_restart_pause_before_taking() {
        let mut e = engine(CompetitionRules::standard(), 523);
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(60.0, 34.0));
        assert!(e.restart_hold > 0.0, "la IA espera la escena");
        e.step(FIXED_DT);
        assert!(matches!(e.phase, MatchPhase::Restart { .. }));
        assert!(
            e.set_piece_state().is_none(),
            "la IA no abre ventana de decisión humana"
        );
    }

    #[test]
    fn the_clock_and_the_decision_timer_start_together() {
        let mut e = engine(CompetitionRules::standard(), 524);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(60.0, 34.0));
        e.fixed_update(); // abre la ventana de decisión
        let clock_before = e.clock.elapsed;
        let (_, _, timer_before) = e.set_piece_state().expect("ventana abierta");
        for _ in 0..60 {
            e.fixed_update();
        }
        let clock_after = e.clock.elapsed;
        let (_, _, timer_after) = e.set_piece_state().expect("sigue abierta");
        assert!(
            (clock_after - clock_before - 1.0).abs() < 1e-3,
            "el reloj avanza con la decisión: {clock_before} -> {clock_after}"
        );
        assert!(
            (timer_before - timer_after - 1.0).abs() < 1e-3,
            "el temporizador descuenta lo mismo: {timer_before} -> {timer_after}"
        );
    }

    #[test]
    fn human_free_kick_waits_for_input() {
        let mut e = engine(CompetitionRules::standard(), 41);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(60.0, 34.0));
        e.execute_restart();
        assert!(matches!(e.phase, MatchPhase::SetPiece { .. }));
        assert!(e.set_piece_state().is_some());
        assert_eq!(e.set_piece_kind(), Some(RestartKind::FreeKick));

        e.apply_input(PlayerInput {
            shoot: true,
            shot_power: 0.9,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.set_piece_state().is_none());
        assert_eq!(e.phase, MatchPhase::Playing);
        assert!(e.ball.owner.is_none());
    }

    #[test]
    fn ai_free_kick_is_taken_automatically() {
        let mut e = engine(CompetitionRules::standard(), 42);
        e.begin_restart(RestartKind::FreeKick, 1, Vec2::new(40.0, 34.0));
        e.execute_restart();
        assert_eq!(e.phase, MatchPhase::Playing);
        // La IA pateó el tiro libre: el balón viaja en vez de quedar al pie.
        assert!(e.ball.owner.is_none());
        assert!(e.ball.velocity.length() > 0.0);
        assert!(e.set_piece_state().is_none());
    }

    #[test]
    fn human_penalty_enters_set_piece() {
        let mut e = engine(CompetitionRules::standard(), 43);
        e.set_human_team(Some(0));
        e.begin_restart(
            RestartKind::Penalty,
            0,
            geometry::penalty_spot(GoalSide::Right),
        );
        e.execute_restart();
        assert!(matches!(
            e.phase,
            MatchPhase::SetPiece {
                kind: RestartKind::Penalty,
                ..
            }
        ));
        assert!(e.set_piece_state().is_some());
    }

    #[test]
    fn human_set_piece_taker_is_an_outfield_player() {
        let mut e = engine(CompetitionRules::standard(), 45);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(0.0, 0.0));
        e.execute_restart();
        let controlled = e.controlled_index().expect("hay jugador controlado");
        assert!(
            !e.teams[0].players[controlled].is_goalkeeper(),
            "el ejecutante no debe ser arquero"
        );
        assert!(
            e.teams[0].players[controlled].pos.distance(e.ball.pos) < 3.0,
            "el ejecutante debe estar junto al balón"
        );
    }

    #[test]
    fn shot_to_the_post_bounces_out() {        let mut e = engine(CompetitionRules::standard(), 51);
        e.phase = MatchPhase::Playing;
        let (mouth_min, _) = geometry::goal_mouth_y();
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.1, mouth_min + 0.05);
        e.ball.velocity = Vec2::new(15.0, 0.0);
        e.ball.height = 0.5;
        e.ball.last_touch = Some(PlayerRef {
            team: 0,
            player: 0,
        });
        let restarted = e.check_ball_rules();
        assert!(restarted);
        assert!(e.ball.velocity.x < 0.0, "el balón debe rebotar");
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Woodwork { .. })));
        assert_eq!(e.teams[0].score + e.teams[1].score, 0);
    }

    #[test]
    fn the_whole_ball_must_cross_the_line_to_go_out() {
        // Línea de fondo izquierda: con el centro 0.05 m adentro, el balón
        // todavía toca la línea y sigue en juego (Ley 9).
        let mut e = engine(CompetitionRules::standard(), 52);
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(BALL_RADIUS - 0.05, 34.0);
        e.ball.height = 0.2;
        assert!(
            !e.check_ball_rules(),
            "el centro a 0.05 dentro de la línea sigue en juego"
        );
        e.ball.pos = Vec2::new(-BALL_RADIUS - 0.01, 34.0);
        assert!(e.check_ball_rules(), "con todo el balón pasado, sale");
        // Línea de fondo derecha.
        let mut e = engine(CompetitionRules::standard(), 53);
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH - BALL_RADIUS + 0.05, 34.0);
        e.ball.height = 0.2;
        assert!(!e.check_ball_rules());
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + BALL_RADIUS + 0.01, 34.0);
        assert!(e.check_ball_rules());
        // Banda: la misma regla del balón entero.
        let mut e = engine(CompetitionRules::standard(), 54);
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(50.0, BALL_RADIUS - 0.05);
        e.ball.height = 0.2;
        assert!(!e.check_ball_rules());
        e.ball.pos = Vec2::new(50.0, -BALL_RADIUS - 0.01);
        assert!(e.check_ball_rules());
        assert_eq!(e.restart_kind, RestartKind::ThrowIn);
    }

    #[test]
    fn a_goal_needs_the_whole_ball_below_the_bar_and_between_the_posts() {
        let line = geometry::PITCH_LENGTH + BALL_RADIUS + 0.2;
        let shoot = |height: f32, y: f32| {
            let mut e = engine(CompetitionRules::standard(), 55);
            e.phase = MatchPhase::Playing;
            e.ball.owner = None;
            e.ball.pos = Vec2::new(line, y);
            e.ball.height = height;
            e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
            e.check_ball_rules();
            e
        };
        // 2.40 m + radio 0.11 = 2.51 > 2.44: no pasó entero bajo el travesaño.
        let high = shoot(2.40, 34.0);
        assert_eq!(high.teams[0].score + high.teams[1].score, 0);
        // 2.30 m + radio = 2.41 <= 2.44: sí es gol.
        let good = shoot(2.30, 34.0);
        assert_eq!(good.teams[0].score, 1);
        // Centro sobre el poste: no pasó todo el balón entre los postes.
        let (mouth_min, _) = geometry::goal_mouth_y();
        let wide = shoot(0.5, mouth_min + 0.05);
        assert_eq!(wide.teams[0].score + wide.teams[1].score, 0);
    }

    #[test]
    fn a_ball_on_the_post_or_crossbar_bounces_back_into_play() {
        // Palo: el balón vuelve al campo y no hay gol.
        let mut e = engine(CompetitionRules::standard(), 56);
        e.phase = MatchPhase::Playing;
        let (mouth_min, _) = geometry::goal_mouth_y();
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH - 0.05, mouth_min - 0.03);
        e.ball.velocity = Vec2::new(8.0, 0.0);
        e.ball.height = 0.5;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        assert!(e.check_ball_rules());
        assert!(
            e.ball.velocity.x < 0.0,
            "rebota al campo: {:?}",
            e.ball.velocity
        );
        assert_eq!(e.teams[0].score + e.teams[1].score, 0);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Woodwork { .. })));
        // Travesaño: cae y vuelve al campo.
        let mut e = engine(CompetitionRules::standard(), 57);
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH - 0.05, 34.0);
        e.ball.height = geometry::GOAL_HEIGHT;
        e.ball.vertical_velocity = 2.0;
        e.ball.velocity = Vec2::new(8.0, 0.0);
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        assert!(e.check_ball_rules());
        assert!(e.ball.height < geometry::GOAL_HEIGHT);
        assert!(e.ball.vertical_velocity < 0.0);
        assert!(e.ball.velocity.x < 0.0, "vuelve al campo: {:?}", e.ball.velocity);
        // Rozando el palo pero adentro: es gol.
        let mut e = engine(CompetitionRules::standard(), 58);
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.3, mouth_min + 0.2);
        e.ball.height = 0.5;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        assert!(e.check_ball_rules());
        let scoring = 1 - e.team_defending(GoalSide::Right);
        assert_eq!(e.teams[scoring].score, 1);
    }

    #[test]
    fn shot_kind_changes_trajectory() {
        use crate::input::{PlayerInput, ShotKind};
        let mut vertical = Vec::new();
        for kind in [ShotKind::Low, ShotKind::Normal, ShotKind::Chip] {
            let mut e = engine(CompetitionRules::standard(), 50);
            e.set_human_team(Some(0));
            e.phase = MatchPhase::Playing;
            let ci = e.controlled_index().unwrap();
            e.teams[0].players[ci].pos = Vec2::new(80.0, 34.0);
            e.ball.owner = Some(PlayerRef {
                team: 0,
                player: ci,
            });
            e.apply_input(PlayerInput {
                shoot: true,
                shot_power: 0.6,
                shot_kind: kind,
                ..Default::default()
            });
            e.apply_human(0.0);
            vertical.push(e.ball.vertical_velocity);
            assert!(e.ball.spin.abs() <= 24.0);
        }
        assert!(vertical[0] < vertical[1], "bajo < normal: {vertical:?}");
        assert!(vertical[1] < vertical[2], "normal < bombeado: {vertical:?}");
    }

    #[test]
    fn set_piece_auto_takes_after_timeout() {
        let mut e = engine(CompetitionRules::standard(), 44);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(0.0, 0.0));
        e.execute_restart();
        let (_, _, timer) = e.set_piece_state().expect("set piece armada");
        // La ventana de decisión es en segundos reales, no de juego.
        assert!(
            (timer - e.set_piece_decision_seconds()).abs() < 1e-3,
            "ventana de decisión inesperada: {timer}"
        );
        let steps = (timer * 60.0).ceil() as usize + 2;
        for _ in 0..steps {
            e.step(1.0 / 60.0);
        }
        assert!(e.set_piece_state().is_none());
        assert_eq!(e.phase, MatchPhase::Playing);
    }

    #[test]
    fn set_piece_decision_window_is_ten_seconds_and_configurable() {
        let mut e = engine(CompetitionRules::standard(), 45);
        e.set_human_team(Some(0));
        assert_eq!(e.set_piece_decision_seconds(), 10.0);
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(52.5, 34.0));
        e.execute_restart();
        let (_, _, timer) = e.set_piece_state().expect("set piece armada");
        assert!((timer - 10.0).abs() < 1e-3, "10 s por defecto: {timer}");
        // Configurable: el cambio recorta la ventana en curso.
        e.configure_set_piece_decision(3.0);
        let (_, _, timer) = e.set_piece_state().unwrap();
        assert!(timer <= 3.0, "se recorta al nuevo valor: {timer}");
        // Al vencer, la IA ejecuta sin entrada del humano.
        for _ in 0..(3.0 * 60.0) as usize + 3 {
            e.step(1.0 / 60.0);
        }
        assert!(e.set_piece_state().is_none(), "la IA ejecutó al vencer");
        assert_eq!(e.phase, MatchPhase::Playing);
        // El valor se acota a un rango razonable.
        e.configure_set_piece_decision(0.1);
        assert_eq!(e.set_piece_decision_seconds(), 2.0);
        e.configure_set_piece_decision(99.0);
        assert_eq!(e.set_piece_decision_seconds(), 30.0);
    }

    // ------------------------------------------------------------------
    // Pelota parada bajo control humano y penal jugable
    // ------------------------------------------------------------------

    fn human_engine(seed: u64, human_team: usize) -> MatchEngine {
        let mut e = engine(CompetitionRules::standard(), seed);
        assert!(e.set_human_team(Some(human_team)));
        e
    }

    /// Avanza hasta que la set piece pedida esté armada.
    fn wait_for_set_piece(e: &mut MatchEngine, kind: RestartKind) {
        for _ in 0..900 {
            if e.set_piece_kind() == Some(kind) {
                return;
            }
            e.step(1.0 / 60.0);
        }
        panic!("la set piece {kind:?} nunca se armó");
    }

    // ------------------------------------------------------------------
    // Cambio de ejecutor en pelotas paradas
    // ------------------------------------------------------------------

    /// Punto de saque típico de cada pelota parada para el equipo 0.
    fn set_piece_spot(kind: RestartKind) -> Vec2 {
        match kind {
            RestartKind::ThrowIn => Vec2::new(52.0, 0.0),
            RestartKind::GoalKick => Vec2::new(4.0, 34.0),
            RestartKind::Corner => Vec2::new(geometry::PITCH_LENGTH, 0.0),
            RestartKind::FreeKick => Vec2::new(60.0, 34.0),
            RestartKind::Penalty => geometry::penalty_spot(GoalSide::Right),
            RestartKind::Kickoff => geometry::CENTER,
        }
    }

    /// Arma la pelota parada `kind` para que la ejecute el humano del equipo 0.
    fn arm_human_set_piece(e: &mut MatchEngine, kind: RestartKind) {
        assert!(e.set_human_team(Some(0)));
        if kind == RestartKind::Penalty {
            e.begin_penalty(0);
        } else {
            e.begin_restart(kind, 0, set_piece_spot(kind));
        }
        e.execute_restart();
        assert_eq!(
            e.set_piece_kind(),
            Some(kind),
            "{kind:?} debe quedar en ventana de decisión"
        );
    }

    #[test]
    fn the_taker_can_be_changed_in_every_set_piece() {
        for kind in [
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            let mut e = engine(CompetitionRules::standard(), 400);
            arm_human_set_piece(&mut e, kind);
            let current = e.set_piece_taker().expect("hay ejecutor");
            assert_eq!(e.set_piece_skill(), SetPieceSkill::for_restart(kind));
            let other = e
                .set_piece_takers()
                .into_iter()
                .find(|taker| taker.index != current.index)
                .unwrap_or_else(|| panic!("{kind:?}: hace falta otro elegible"));
            assert!(
                e.select_set_piece_taker(other.index),
                "{kind:?}: el cambio debe aceptarse"
            );
            let now = e.set_piece_taker().unwrap();
            assert_eq!(now.index, other.index);
            assert_eq!(now.player, other.player);
            assert!(now.is_current);
            assert_eq!(
                e.ball.owner,
                Some(PlayerRef {
                    team: 0,
                    player: other.index
                }),
                "{kind:?}: el balón queda con el nuevo ejecutor"
            );
            assert!(
                e.teams[0].players[other.index]
                    .pos
                    .distance(e.ball.pos)
                    < 1.5,
                "{kind:?}: el nuevo ejecutor se para junto al balón"
            );
            assert!(
                e.events().iter().any(|ev| matches!(
                    &ev.kind,
                    MatchEventKind::SetPieceTakerChanged { kind: k, taker, .. }
                        if *k == kind && *taker == other.player
                )),
                "{kind:?}: debe emitirse el evento de cambio"
            );
            if kind == RestartKind::ThrowIn {
                assert_eq!(
                    e.throw_hold,
                    Some(PlayerRef {
                        team: 0,
                        player: other.index
                    }),
                    "el lateral lo sostiene el nuevo ejecutor"
                );
            }
        }
    }

    #[test]
    fn a_corner_plan_follows_the_chosen_taker() {
        let mut e = engine(CompetitionRules::standard(), 408);
        arm_human_set_piece(&mut e, RestartKind::Corner);
        let current = e.set_piece_taker().unwrap();
        let other = e
            .set_piece_takers()
            .into_iter()
            .find(|taker| taker.index != current.index)
            .unwrap();
        assert!(e.select_set_piece_taker(other.index));
        // El reparto vivo del córner (que mueve a los jugadores) pone al nuevo
        // como ejecutor, no al que dejó el puesto.
        let plan = e.corner_assignments(0);
        let takers: Vec<&SetPieceAssignment> = plan
            .iter()
            .filter(|assignment| assignment.role == SetPieceRole::Taker)
            .collect();
        assert_eq!(takers.len(), 1);
        assert_eq!(takers[0].player, other.index);
    }

    #[test]
    fn the_ball_leaves_from_the_new_taker() {
        let mut e = engine(CompetitionRules::standard(), 401);
        arm_human_set_piece(&mut e, RestartKind::FreeKick);
        let old = e.set_piece_taker().unwrap();
        let new = e
            .set_piece_takers()
            .into_iter()
            .find(|taker| taker.index != old.index)
            .unwrap();
        assert!(e.select_set_piece_taker(new.index));
        e.apply_input(PlayerInput {
            shoot: true,
            shot_power: 0.8,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.set_piece_kind().is_none(), "el saque se ejecutó");
        assert_eq!(
            e.restart_taker,
            Some(PlayerRef {
                team: 0,
                player: new.index
            }),
            "el ejecutor registrado es el nuevo"
        );
        assert!(e.ball.velocity.length() > 0.0, "el balón salió pateado");
    }

    #[test]
    fn eligible_takers_follow_the_restart_rules() {
        let e = engine(CompetitionRules::standard(), 402);
        let on_pitch = e.teams[0].on_pitch_indices();
        let keeper = e.teams[0].goalkeeper_index().unwrap();
        // Córner: sólo jugadores de campo en cancha.
        let corner = e.eligible_set_piece_takers(0, RestartKind::Corner);
        assert_eq!(corner.len(), on_pitch.len() - 1);
        assert!(corner.iter().all(|taker| !taker.is_goalkeeper));
        assert!(corner.iter().all(|taker| taker.skill == SetPieceSkill::Corner));
        // Saque de arco: el arquero es elegible.
        let goal_kick = e.eligible_set_piece_takers(0, RestartKind::GoalKick);
        assert!(goal_kick
            .iter()
            .any(|taker| taker.index == keeper && taker.is_goalkeeper));
        // Penal: el arquero no patea (ataja).
        let penalty = e.eligible_set_piece_takers(0, RestartKind::Penalty);
        assert!(penalty.iter().all(|taker| !taker.is_goalkeeper));
        // La lista va de mejor a peor habilidad y no repite jugadores.
        for list in [&corner, &goal_kick, &penalty] {
            assert!(list.windows(2).all(|pair| pair[0].rating >= pair[1].rating));
            let mut indices: Vec<usize> = list.iter().map(|taker| taker.index).collect();
            let len = indices.len();
            indices.sort_unstable();
            indices.dedup();
            assert_eq!(indices.len(), len);
        }
        // Un expulsado deja de ser elegible.
        let sent = on_pitch
            .iter()
            .copied()
            .find(|index| *index != keeper)
            .unwrap();
        let mut e = e;
        e.send_off(0, sent, CardReason::SeriousFoulPlay, true);
        assert!(!e
            .eligible_set_piece_takers(0, RestartKind::Corner)
            .iter()
            .any(|taker| taker.index == sent));
    }

    #[test]
    fn a_penalty_has_a_shooter_and_a_keeper_that_change_apart() {
        let mut e = engine(CompetitionRules::standard(), 403);
        assert!(e.set_human_slot(0, 0, None));
        assert!(e.set_human_slot(1, 1, None));
        e.begin_penalty(0);
        wait_for_set_piece(&mut e, RestartKind::Penalty);
        e.step(1.0 / 60.0);
        let keeper_slot = e.set_piece.as_ref().unwrap().keeper_slot.unwrap();
        let keeper = e.teams[1].goalkeeper_index().unwrap();
        assert_eq!(e.controlled_index_slot(keeper_slot), Some(keeper));
        assert_eq!(e.set_piece_keeper_slot(), Some(keeper_slot));
        let keeper_id = e.set_piece_keeper().expect("el penal tiene arquero");
        assert_eq!(keeper_id, e.teams[1].players[keeper].player_id);
        // El arquero humano elige su palo.
        e.apply_input_slot(keeper_slot, PlayerInput::move_towards(Vec2::new(0.0, 1.0)));
        e.apply_human(0.0);
        let dive = e.set_piece.as_ref().unwrap().keeper_dive;
        assert!(dive.y > 0.5);
        // El ejecutor es un pateador, nunca el arquero.
        let shooter = e.set_piece_taker().unwrap();
        assert!(!shooter.is_goalkeeper);
        let takers = e.set_piece_takers();
        assert!(takers.iter().all(|taker| !taker.is_goalkeeper));
        // Cambia el pateador: el arquero conserva palo y ranura.
        let next = takers
            .iter()
            .find(|taker| taker.index != shooter.index)
            .unwrap();
        assert!(e.select_set_piece_taker(next.index));
        let piece = e.set_piece.as_ref().unwrap();
        assert_eq!(piece.taker, next.index);
        assert_eq!(piece.keeper_slot, Some(keeper_slot));
        assert_eq!(piece.keeper_dive, dive);
        assert_eq!(e.set_piece_keeper(), Some(keeper_id), "el arquero no cambia");
        // El remate sale del nuevo pateador.
        e.apply_input(PlayerInput {
            shoot: true,
            shot_power: 0.8,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.pending_penalty.is_some());
        assert_eq!(
            e.restart_taker,
            Some(PlayerRef {
                team: 0,
                player: next.index
            })
        );
    }

    #[test]
    fn a_goal_kick_can_change_between_the_keeper_and_a_field_player() {
        let mut e = engine(CompetitionRules::standard(), 404);
        arm_human_set_piece(&mut e, RestartKind::GoalKick);
        let keeper = e.set_piece_taker().unwrap();
        assert!(keeper.is_goalkeeper, "el saque de arco lo saca el arquero");
        let field = e
            .set_piece_takers()
            .into_iter()
            .find(|taker| !taker.is_goalkeeper)
            .unwrap();
        assert!(e.select_set_piece_taker(field.index));
        assert_eq!(
            e.ball.owner,
            Some(PlayerRef {
                team: 0,
                player: field.index
            })
        );
        // El arquero volvió al arco, no se quedó en el punto del saque.
        let own_goal = geometry::goal_center(e.defending_goal_side(0));
        assert!(e.teams[0].players[keeper.index].pos.distance(own_goal) < 4.0);
        // Y puede volver a sacar.
        assert!(e.select_set_piece_taker(keeper.index));
        assert_eq!(
            e.ball.owner,
            Some(PlayerRef {
                team: 0,
                player: keeper.index
            })
        );
    }

    #[test]
    fn rotating_the_taker_walks_the_eligible_list_and_wraps() {
        let mut e = engine(CompetitionRules::standard(), 405);
        arm_human_set_piece(&mut e, RestartKind::ThrowIn);
        let len = e.set_piece_takers().len();
        assert!(len > 2);
        let start = e.set_piece_taker().unwrap().index;
        let mut seen = vec![start];
        for _ in 1..len {
            seen.push(e.rotate_set_piece_taker(1).unwrap().index);
        }
        let mut unique = seen.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), len, "recorre todos sin repetir");
        // Tras dar la vuelta vuelve al inicio y para atrás deshace el camino.
        assert_eq!(e.rotate_set_piece_taker(1).unwrap().index, start);
        assert_eq!(e.rotate_set_piece_taker(-1).unwrap().index, seen[len - 1]);
    }

    #[test]
    fn the_taker_rotates_with_the_input_button() {
        let mut e = engine(CompetitionRules::standard(), 406);
        arm_human_set_piece(&mut e, RestartKind::Corner);
        let before = e.set_piece_taker().unwrap();
        e.apply_input(PlayerInput {
            taker_next: true,
            ..Default::default()
        });
        e.apply_human(0.0);
        let after = e.set_piece_taker().unwrap();
        assert_ne!(after.index, before.index, "el botón cambia el ejecutor");
        assert_eq!(
            e.set_piece_kind(),
            Some(RestartKind::Corner),
            "rotar no ejecuta el saque"
        );
        assert_eq!(after.skill, SetPieceSkill::Corner);
    }

    #[test]
    fn ineligible_takers_are_rejected() {
        let mut e = engine(CompetitionRules::standard(), 407);
        arm_human_set_piece(&mut e, RestartKind::Corner);
        let before = e.set_piece_taker().unwrap();
        let keeper = e.teams[0].goalkeeper_index().unwrap();
        assert!(
            !e.select_set_piece_taker(keeper),
            "el arquero no saca un córner"
        );
        let bench = e.teams[0].bench_indices()[0];
        assert!(!e.select_set_piece_taker(bench), "un suplente no saca");
        assert_eq!(e.set_piece_taker().unwrap().index, before.index);
        // Elegir al mismo ejecutor no cambia nada ni emite evento.
        let events = e.events().len();
        assert!(!e.select_set_piece_taker(before.index));
        assert_eq!(e.events().len(), events);
        // Sin pelota parada en curso no hay nada que cambiar.
        e.auto_take_set_piece();
        assert!(e.set_piece_kind().is_none());
        assert!(!e.select_set_piece_taker(before.index));
        assert!(e.rotate_set_piece_taker(1).is_none());
    }

    #[test]
    fn set_piece_decision_window_is_in_real_seconds() {
        // El helper juega con time_scale 120: si la ventana usara tiempo de
        // juego, un segundo real la consumiría entera.
        let mut e = human_engine(70, 0);
        e.begin_restart(RestartKind::ThrowIn, 0, Vec2::new(52.0, 0.0));
        e.execute_restart();
        let (_, _, before) = e.set_piece_state().expect("lateral humano");
        for _ in 0..60 {
            e.step(1.0 / 60.0);
        }
        let (_, _, after) = e.set_piece_state().expect("sigue esperando");
        assert!(
            (before - after - 1.0).abs() < 0.05,
            "un segundo real descuenta un segundo: {before} -> {after}"
        );
        assert!(after > 3.0, "queda ventana de sobra: {after}");
    }

    #[test]
    fn set_piece_aim_and_power_follow_human_input() {
        let mut e = human_engine(71, 0);
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(0.0, 0.0));
        e.execute_restart();
        e.apply_input(PlayerInput {
            move_dir: Vec2::new(0.2, -1.0),
            ..Default::default()
        });
        e.apply_human(0.0);
        let (_, aim, _) = e.set_piece_state().unwrap();
        assert!(aim.y < -0.8, "apunta hacia arriba: {aim:?}");

        // La potencia elegida cambia el saque (más potencia, más velocidad).
        let speed = |power: f32| {
            let mut e = human_engine(72, 0);
            e.begin_restart(RestartKind::ThrowIn, 0, Vec2::new(52.0, 0.0));
            e.execute_restart();
            e.apply_input(PlayerInput {
                shoot: true,
                shot_power: power,
                move_dir: Vec2::new(0.0, 1.0),
                ..Default::default()
            });
            e.apply_human(0.0);
            e.ball.velocity.length()
        };
        assert!(speed(0.9) > speed(0.2), "más potencia, más velocidad");
    }

    #[test]
    fn human_penalty_is_not_resolved_until_it_is_taken() {
        let mut e = human_engine(73, 0);
        e.begin_penalty(0);
        assert_eq!((e.score().home_goals, e.score().away_goals), (0, 0));
        wait_for_set_piece(&mut e, RestartKind::Penalty);
        // Mientras se apunta no pasó nada: ni gol ni remate pendiente.
        assert!(e.pending_penalty.is_none());
        assert!(!has_event(&e, "goal") && !has_event(&e, "miss"));
        e.apply_input(PlayerInput {
            shoot: true,
            shot_power: 0.8,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.pending_penalty.is_some(), "el remate queda en ejecución");
        assert_eq!((e.score().home_goals, e.score().away_goals), (0, 0));
    }

    #[test]
    fn the_human_keeper_chooses_his_dive_in_a_penalty() {
        // El humano controla al equipo 1: penal para el 0.
        let mut e = human_engine(74, 1);
        e.begin_penalty(0);
        wait_for_set_piece(&mut e, RestartKind::Penalty);
        e.step(1.0 / 60.0);
        let keeper = e.teams[1].goalkeeper_index().unwrap();
        assert_eq!(
            e.controlled_index_slot(0),
            Some(keeper),
            "el humano controla al arquero"
        );
        e.apply_input(PlayerInput::move_towards(Vec2::new(0.0, 1.0)));
        e.apply_human(0.0);
        assert!(e.set_piece.as_ref().unwrap().keeper_dive.y > 0.5);
        // Al vencer la ventana la IA remata: el penal queda en ejecución.
        let (_, _, timer) = e.set_piece_state().unwrap();
        for _ in 0..((timer * 60.0) as usize + 2) {
            e.step(1.0 / 60.0);
        }
        assert!(e.set_piece_state().is_none());
        assert!(
            e.pending_penalty.is_some(),
            "se resuelve al ejecutarse, no al cobrarse"
        );
    }

    #[test]
    fn a_human_penalty_shot_resolves_in_play() {
        let mut e = human_engine(75, 0);
        e.begin_penalty(0);
        wait_for_set_piece(&mut e, RestartKind::Penalty);
        e.apply_input(PlayerInput {
            shoot: true,
            shot_power: 0.85,
            move_dir: Vec2::new(1.0, 0.6),
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.pending_penalty.is_some());
        let mut resolved = false;
        for _ in 0..1200 {
            e.step(1.0 / 60.0);
            if e.pending_penalty.is_none() {
                resolved = true;
                break;
            }
        }
        assert!(resolved, "el penal debe resolverse y no colgar el partido");
        assert!(has_event(&e, "goal") || has_event(&e, "miss") || has_event(&e, "retake"));
    }

    #[test]
    fn an_ai_penalty_against_the_human_keeper_resolves() {
        let mut e = human_engine(76, 1);
        e.begin_penalty(0);
        wait_for_set_piece(&mut e, RestartKind::Penalty);
        e.apply_input(PlayerInput::move_towards(Vec2::new(0.0, -1.0)));
        e.apply_human(0.0);
        let (_, _, timer) = e.set_piece_state().unwrap();
        for _ in 0..((timer * 60.0) as usize + 2) {
            e.step(1.0 / 60.0);
        }
        assert!(
            e.pending_penalty.is_some(),
            "la IA remató: el penal está en ejecución"
        );
        let mut resolved = false;
        for _ in 0..1200 {
            e.step(1.0 / 60.0);
            if e.pending_penalty.is_none() {
                resolved = true;
                break;
            }
        }
        assert!(resolved, "el penal contra el arquero humano debe cerrarse");
    }

    #[test]
    fn penalty_save_chance_rewards_the_right_dive() {
        let aim = Vec2::new(0.0, 0.8);
        let right = shootout_dive_bonus(Vec2::new(0.0, 0.8), aim);
        let wrong = shootout_dive_bonus(Vec2::new(0.0, -0.8), aim);
        assert!(right > wrong);
        let near = penalty_save_chance(0.2, 0.8, 70.0, right);
        let far = penalty_save_chance(3.0, 0.8, 70.0, right);
        assert!(
            near > far,
            "más cerca del guante, más chance: {near} vs {far}"
        );
        let weak = penalty_save_chance(1.5, 0.3, 70.0, 0.0);
        let strong = penalty_save_chance(1.5, 0.9, 70.0, 0.0);
        assert!(weak > strong, "más potencia, menos chance");
        let good_gk = penalty_save_chance(1.5, 0.7, 90.0, 0.0);
        let bad_gk = penalty_save_chance(1.5, 0.7, 40.0, 0.0);
        assert!(good_gk > bad_gk);
        for p in [near, far, weak, strong, good_gk, bad_gk] {
            assert!((0.03..=0.85).contains(&p), "probabilidad fuera de rango: {p}");
        }
    }

    // ------------------------------------------------------------------
    // Un solo arquero por equipo
    // ------------------------------------------------------------------

    #[test]
    fn substituting_a_bench_keeper_for_an_outfielder_is_rejected() {
        let mut e = engine(CompetitionRules::standard(), 80);
        let out = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        let bench_keeper = e.teams[0]
            .bench_indices()
            .into_iter()
            .find(|i| e.teams[0].players[*i].is_goalkeeper())
            .expect("el banco tiene un arquero");
        let out_id = e.teams[0].players[out].player_id;
        let keeper_id = e.teams[0].players[bench_keeper].player_id;
        assert!(e.substitute(0, out_id, keeper_id).is_err());
        assert_eq!(e.teams[0].goalkeepers_on_pitch(), 1);
    }

    #[test]
    fn a_red_card_to_the_keeper_leaves_exactly_one_keeper() {
        let mut e = engine(CompetitionRules::standard(), 81);
        let keeper = e.teams[0].goalkeeper_index().unwrap();
        e.send_off(0, keeper, CardReason::Dogso, true);
        assert_eq!(e.teams[0].goalkeepers_on_pitch(), 1);
        assert_ne!(e.teams[0].goalkeeper_index(), Some(keeper));
    }

    #[test]
    fn a_keeper_change_is_normalized_even_if_forced() {
        let mut e = engine(CompetitionRules::standard(), 83);
        let out = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        let bench_keeper = e.teams[0]
            .bench_indices()
            .into_iter()
            .find(|i| e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        e.do_substitution(0, out, bench_keeper);
        assert_eq!(e.teams[0].goalkeepers_on_pitch(), 1);
    }

    #[test]
    fn a_full_match_never_fields_two_keepers() {
        let mut rules = CompetitionRules::standard();
        rules.substitutions = 5;
        rules.bench_size = 9;
        let mut e = engine(rules, 82);
        let mut guard = 0;
        while !e.finished() && guard < 60_000 {
            e.fixed_update();
            guard += 1;
            if guard % 97 == 0 {
                assert_eq!(
                    e.teams[0].goalkeepers_on_pitch(),
                    1,
                    "local con dos arqueros en el paso {guard}"
                );
                assert_eq!(
                    e.teams[1].goalkeepers_on_pitch(),
                    1,
                    "visitante con dos arqueros en el paso {guard}"
                );
            }
        }
        assert!(e.finished());
    }

    // ------------------------------------------------------------------
    // Ritmo: sprint y acciones por minuto
    // ------------------------------------------------------------------

    #[test]
    fn sprint_beats_jog() {
        let mut e = engine(CompetitionRules::standard(), 84);
        e.phase = MatchPhase::Playing;
        let index = outfield_index(&e, 0);
        for t in 0..2 {
            for (i, p) in e.teams[t].players.iter_mut().enumerate() {
                if t == 0 && i == index {
                    continue;
                }
                p.pos = Vec2::new(4.0, 4.0 + i as f32);
                p.target = p.pos;
                p.vel = Vec2::ZERO;
            }
        }
        let run = |e: &mut MatchEngine, sprint: bool| {
            let p = &mut e.teams[0].players[index];
            p.pos = geometry::CENTER;
            p.vel = Vec2::ZERO;
            p.target = geometry::CENTER + Vec2::new(30.0, 0.0);
            p.sprint = sprint;
            for _ in 0..120 {
                e.move_players(1.0 / 60.0, 1.0 / 60.0);
            }
            e.teams[0].players[index].vel.length()
        };
        let jog = run(&mut e, false);
        let sprint = run(&mut e, true);
        assert!(
            sprint > jog * 1.05,
            "el sprint debe ser más rápido: {sprint} vs {jog}"
        );
    }

    #[test]
    fn cross_sends_ball_toward_the_box() {
        let mut e = engine(CompetitionRules::standard(), 46);
        e.phase = MatchPhase::Playing;
        let owner = PlayerRef { team: 0, player: 0 };
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].sent_off = false;
        e.teams[0].players[0].pos = Vec2::new(80.0, 10.0);
        let receiver = 1;
        e.teams[0].players[receiver].on_pitch = true;
        e.teams[0].players[receiver].sent_off = false;
        e.teams[0].players[receiver].pos = Vec2::new(95.0, 34.0);
        e.ball.pos = e.teams[0].players[0].pos;
        e.ball.owner = Some(owner);
        e.cross(owner);
        assert!(e.ball.owner.is_none());
        assert!(
            e.ball.velocity.x > 0.0,
            "el centro debe ir hacia el arco rival: {:?}",
            e.ball.velocity
        );
        assert!(e.ball.vertical_velocity > 0.0, "el centro debe ser aéreo");
    }

    #[test]
    fn aerial_ball_can_be_headed() {
        let mut e = engine(CompetitionRules::standard(), 47);
        e.phase = MatchPhase::Playing;
        let p = e.teams[0].on_pitch_indices()[0];
        e.teams[0].players[p].pos = Vec2::new(60.0, 34.0);
        let mut headed = false;
        for _ in 0..100 {
            e.ball.pos = Vec2::new(60.2, 34.0);
            e.ball.height = 1.8;
            e.ball.velocity = Vec2::new(1.0, 0.0);
            e.ball.last_touch = None;
            e.try_header();
            if e.ball.last_touch.is_some() && e.ball.speed() > 5.0 {
                headed = true;
                break;
            }
        }
        assert!(headed, "algún jugador debería cabecear");
    }

    /// Deja un solo jugador en cancha por equipo, en el punto indicado, con los
    /// atributos dados: escena mínima para probar el juego aéreo sin ruido.
    fn aerial_scene(
        seed: u64,
        ball: Vec2,
        home: (Vec2, u16, u8),
        away: Option<(Vec2, u16, u8)>,
    ) -> MatchEngine {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        let set = |hot: &mut crate::player::MatchPlayer, (pos, height, skill): (Vec2, u16, u8)| {
            hot.on_pitch = true;
            hot.sent_off = false;
            hot.pos = pos;
            hot.height_cm = height;
            hot.attributes.physical = skill;
            hot.attributes.acceleration = skill;
            hot.attributes.finishing = skill;
            hot.attributes.ball_control = skill;
            hot.kick_timer = 0.0;
        };
        set(&mut e.teams[0].players[0], home);
        if let Some(away) = away {
            set(&mut e.teams[1].players[0], away);
        }
        e.ball.pos = ball;
        e.ball.height = 1.9;
        e.ball.velocity = Vec2::new(0.4, 0.0);
        e.ball.vertical_velocity = 0.0;
        e.ball.last_touch = None;
        e
    }

    #[test]
    fn a_taller_stronger_player_wins_most_aerial_duels() {
        // Los dos llegan al mismo balón: el alto y fuerte gana la mayoría.
        let mut wins = 0u32;
        let mut losses = 0u32;
        for seed in 0..120u64 {
            let mut e = aerial_scene(
                seed,
                Vec2::new(52.5, 34.0),
                (Vec2::new(52.4, 34.0), 198, 95),
                Some((Vec2::new(52.6, 34.0), 162, 25)),
            );
            e.try_header();
            if e.stats.aerial_won[0] > 0 {
                wins += 1;
            }
            if e.stats.aerial_lost[0] > 0 {
                losses += 1;
            }
        }
        assert!(
            wins > losses * 2,
            "el alto debe ganar claramente: {wins} a {losses}"
        );
    }

    #[test]
    fn the_better_positioned_player_wins_the_aerial_duel() {
        let mut close_wins = 0;
        let mut far_wins = 0;
        let mut duels = 0;
        for seed in 0..200u64 {
            let mut e = aerial_scene(
                seed,
                Vec2::new(52.5, 34.0),
                // Los dos con la misma habilidad: manda la posición.
                (Vec2::new(52.45, 34.0), 182, 75),
                Some((Vec2::new(53.7, 34.0), 182, 75)),
            );
            e.try_header();
            close_wins += e.stats.aerial_won[0];
            far_wins += e.stats.aerial_won[1];
            duels += e.stats.aerial_duels[0];
        }
        assert_eq!(duels, 200, "cada escena es un duelo aéreo");
        assert!(
            close_wins > far_wins,
            "el mejor parado gana más: {close_wins} vs {far_wins}"
        );
    }

    #[test]
    fn a_free_mid_height_ball_is_chest_controlled() {
        let mut e = aerial_scene(
            7,
            Vec2::new(60.0, 34.0),
            (Vec2::new(60.1, 34.0), 182, 90),
            None,
        );
        e.ball.height = 1.4;
        e.try_header();
        assert_eq!(e.stats.chest_controls[0], 1, "baja el balón con el pecho");
        assert_eq!(e.ball.owner, Some(PlayerRef { team: 0, player: 0 }));
        assert_eq!(e.ball.height, 0.0, "el pecho lo deja en el piso");
        assert_eq!(e.stats.headers[0], 0, "no fue un cabezazo");
    }

    #[test]
    fn an_attacking_header_attacks_the_goal_and_counts_a_shot() {
        let mut e = aerial_scene(
            8,
            Vec2::new(80.0, 34.0),
            (Vec2::new(80.1, 34.0), 188, 92),
            None,
        );
        e.try_header();
        assert_eq!(e.stats.headers[0], 1);
        assert_eq!(e.stats.shots[0], 1, "cabezazo al arco = remate");
        assert!(
            e.ball.velocity.x > 0.0,
            "ataca el arco rival (+x): {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn a_defensive_header_clears_the_ball_away_from_own_goal() {
        let mut e = aerial_scene(
            9,
            Vec2::new(20.0, 34.0),
            (Vec2::new(20.1, 34.0), 188, 92),
            None,
        );
        e.try_header();
        assert_eq!(e.stats.headers[0], 1);
        assert_eq!(e.stats.shots[0], 0, "despeje, no remate");
        assert!(
            e.ball.velocity.x > 0.0,
            "despeja lejos del arco propio (x=0): {:?}",
            e.ball.velocity
        );
        assert!(e.ball.is_airborne(), "el despeje sale por arriba");
    }

    #[test]
    fn a_high_ball_over_the_jump_is_not_headed() {
        // Balón a 3 m: nadie llega de cabeza (el alcance máximo ronda 2,5 m).
        let mut e = aerial_scene(
            10,
            Vec2::new(52.5, 34.0),
            (Vec2::new(52.4, 34.0), 182, 80),
            Some((Vec2::new(52.6, 34.0), 182, 80)),
        );
        e.ball.height = 3.0;
        e.try_header();
        assert_eq!(e.stats.headers.iter().sum::<u32>(), 0);
        assert_eq!(e.stats.chest_controls.iter().sum::<u32>(), 0);
    }

    #[test]
    fn attacker_target_stays_onside() {
        let mut e = engine(CompetitionRules::standard(), 48);
        e.phase = MatchPhase::Playing;
        for p in e.teams[1].players.iter_mut() {
            if p.on_pitch {
                p.pos = Vec2::new(70.0, p.pos.y.clamp(5.0, 63.0));
            }
        }
        if let Some(gk) = e.teams[1].goalkeeper_index() {
            e.teams[1].players[gk].pos = Vec2::new(100.0, 34.0);
        }
        let attacker = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| p.on_pitch && p.role == crate::ai::AiRole::Attacker)
            .map(|(i, _)| i)
            .expect("hay atacante");
        let target = e.compute_target(0, attacker, None, Some(0));
        assert!(
            target.x <= 70.0 - 1.5 + 0.01,
            "el atacante quedaría offside: {target:?}"
        );
    }

    #[test]
    fn first_touch_can_be_kept_or_lost() {
        let mut e = engine(CompetitionRules::standard(), 49);
        e.phase = MatchPhase::Playing;
        let p = e.teams[0].on_pitch_indices()[0];
        e.teams[0].players[p].pos = Vec2::new(10.0, 10.0);
        let mut kept = false;
        let mut lost = false;
        for _ in 0..200 {
            e.ball.owner = None;
            e.ball.pos = e.teams[0].players[p].pos;
            e.ball.velocity = Vec2::new(20.0, 0.0);
            e.ball.height = 0.0;
            e.update_possession();
            if e.ball.owner.is_some() {
                kept = true;
            } else {
                lost = true;
            }
        }
        assert!(kept && lost, "kept={kept} lost={lost}");
    }

    #[test]
    fn one_two_return_is_preferred() {
        let mut e = engine(CompetitionRules::standard(), 52);
        e.phase = MatchPhase::Playing;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: 0,
        });
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
            p.sent_off = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
            p.sent_off = false;
        }
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(40.0, 34.0);
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].pos = Vec2::new(56.0, 34.0);
        e.teams[0].players[1].position = rb_data::Position::Cmf;
        e.teams[0].players[2].on_pitch = true;
        e.teams[0].players[2].pos = Vec2::new(60.0, 34.0);
        e.teams[0].players[2].position = rb_data::Position::Cmf;
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(90.0, 34.0);
        e.teams[1].players[0].position = rb_data::Position::Gk;
        e.teams[1].players[1].on_pitch = true;
        e.teams[1].players[1].pos = Vec2::new(95.0, 34.0);
        e.ball.pos = e.teams[0].players[0].pos;

        assert_eq!(e.best_pass_option(0, 0, false), Some(2));
        e.teams[0].players[1].run_timer = 1.0;
        assert_eq!(e.best_pass_option(0, 0, false), Some(1));
    }

    #[test]
    fn fullback_overlaps_when_attacking() {
        let mut e = engine(CompetitionRules::standard(), 53);
        e.phase = MatchPhase::Playing;
        let fullback = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| {
                matches!(
                    p.position,
                    rb_data::Position::Lb | rb_data::Position::Rb
                ) && p.on_pitch
            })
            .map(|(i, _)| i)
            .expect("hay lateral en cancha");
        e.ball.pos = Vec2::new(85.0, e.teams[0].players[fullback].pos.y);
        let attacking = e.compute_target(0, fullback, None, Some(0));
        let neutral = e.compute_target(0, fullback, None, None);
        assert!(
            attacking.x > neutral.x + 4.0,
            "attacking {attacking:?} neutral {neutral:?}"
        );
    }

    #[test]
    fn two_humans_control_different_teams() {
        let mut e = engine(CompetitionRules::standard(), 54);
        assert!(e.set_human_team_slot(0, Some(0)));
        assert!(e.set_human_team_slot(1, Some(1)));
        assert_eq!(e.human_count(), 2);
        assert_eq!(e.human_team_slot(0), Some(0));
        assert_eq!(e.human_team_slot(1), Some(1));
        // Ahora se permite repetir equipo: co-op / 2v2.
        assert!(e.set_human_team_slot(1, Some(0)));
        assert_eq!(e.human_team_slot(1), Some(0));
        assert_eq!(e.human_count(), 2);
        // Liberar la ranura 1.
        assert!(!e.set_human_team_slot(1, None));
        assert_eq!(e.human_count(), 1);
    }

    #[test]
    fn two_humans_move_independently() {
        let mut e = engine(CompetitionRules::standard(), 55);
        e.set_human_team_slot(0, Some(0));
        e.set_human_team_slot(1, Some(1));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(200.0, 200.0); // lejos: nadie toma la pelota
        let p0 = e.controlled_index_slot(0).unwrap();
        let p1 = e.controlled_index_slot(1).unwrap();
        let start0 = e.teams[0].players[p0].pos;
        let start1 = e.teams[1].players[p1].pos;
        e.apply_input_slot(0, PlayerInput::move_towards(Vec2::new(1.0, 0.0)));
        e.apply_input_slot(1, PlayerInput::move_towards(Vec2::new(-1.0, 0.0)));
        for _ in 0..10 {
            e.apply_human(1.0 / 60.0);
            e.move_players(1.0 / 60.0, 1.0 / 60.0);
        }
        let end0 = e.teams[0].players[p0].pos;
        let end1 = e.teams[1].players[p1].pos;
        assert!(end0.x > start0.x, "jugador 0: {start0:?} -> {end0:?}");
        assert!(end1.x < start1.x, "jugador 1: {start1:?} -> {end1:?}");
    }

    /// Ninguna ranura humana comparte jugador con otra del mismo equipo.
    fn assert_unique_controls(e: &MatchEngine) {
        let slots = e.human_slots();
        for (i, a) in slots.iter().enumerate() {
            for b in &slots[i + 1..] {
                if a.team != b.team {
                    continue;
                }
                if let (Some(pa), Some(pb)) = (a.controlled, b.controlled) {
                    assert_ne!(pa, pb, "dos ranuras controlan al mismo jugador: {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn local_multiplayer_modes_are_configurable() {
        let mut e = engine(CompetitionRules::standard(), 80);
        // 1v1: un humano.
        assert!(e.set_human_slot(0, 0, None));
        assert_eq!(e.human_count(), 1);
        // Co-op: dos humanos en el mismo equipo.
        assert!(e.set_human_slot(1, 0, None));
        assert_eq!(e.human_count(), 2);
        assert_eq!(e.human_slots_for_team(0), vec![0, 1]);
        // 2v1: dos contra uno.
        assert!(e.set_human_slot(2, 1, None));
        assert_eq!(e.human_count(), 3);
        // 2v2: cuatro ranuras.
        assert!(e.set_human_slot(3, 1, None));
        assert_eq!(e.human_count(), 4);
        assert_eq!(e.human_slots_for_team(1), vec![2, 3]);
        assert_unique_controls(&e);
        // Liberar ranuras.
        assert!(e.clear_human_slot(3));
        assert!(!e.clear_human_slot(3));
        assert_eq!(e.human_count(), 3);
        // Ranuras fuera de rango o equipos inválidos no hacen nada.
        assert!(!e.set_human_slot(MAX_HUMAN_SLOTS, 0, None));
        assert!(!e.set_human_slot(0, 2, None));
        assert_eq!(e.human_count(), 3);
    }

    #[test]
    fn coop_humans_control_distinct_players_and_move_them() {
        let mut e = engine(CompetitionRules::standard(), 81);
        assert!(e.set_human_slot(0, 0, None));
        assert!(e.set_human_slot(1, 0, None));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(200.0, 200.0);
        let p0 = e.controlled_index_slot(0).unwrap();
        let p1 = e.controlled_index_slot(1).unwrap();
        assert_ne!(p0, p1, "cada humano lleva un jugador distinto");
        // Separados a propósito para que la colisión no ensucie el movimiento.
        e.teams[0].players[p0].pos = Vec2::new(30.0, 20.0);
        e.teams[0].players[p1].pos = Vec2::new(70.0, 50.0);
        e.teams[0].players[p0].target = e.teams[0].players[p0].pos;
        e.teams[0].players[p1].target = e.teams[0].players[p1].pos;
        e.apply_input_slot(0, PlayerInput::move_towards(Vec2::X));
        e.apply_input_slot(1, PlayerInput::move_towards(-Vec2::X));
        for _ in 0..10 {
            e.apply_human(1.0 / 60.0);
            e.move_players(1.0 / 60.0, 1.0 / 60.0);
        }
        assert!(e.teams[0].players[p0].pos.x > 30.0, "el 0 se mueve");
        assert!(e.teams[0].players[p1].pos.x < 70.0, "el 1 se mueve aparte");
    }

    #[test]
    fn a_player_cannot_be_controlled_by_two_slots() {
        let mut e = engine(CompetitionRules::standard(), 82);
        assert!(e.set_human_slot(0, 0, None));
        let taken = e.controlled_player(0).unwrap();
        assert!(!e.set_human_slot(1, 0, Some(taken)));
        assert_eq!(e.human_team_slot(1), None);
        let other = e.teams[0]
            .players
            .iter()
            .find(|p| p.on_pitch && !p.sent_off && p.player_id != taken)
            .map(|p| p.player_id)
            .unwrap();
        assert!(e.set_human_slot(1, 0, Some(other)));
        assert_eq!(e.controlled_player(1), Some(other));
        assert_unique_controls(&e);
    }

    #[test]
    fn switch_never_takes_the_other_human_player() {
        let mut e = engine(CompetitionRules::standard(), 83);
        assert!(e.set_human_slot(0, 0, None));
        assert!(e.set_human_slot(1, 0, None));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(200.0, 200.0);
        for _ in 0..20 {
            e.apply_input_slot(
                0,
                PlayerInput {
                    switch: true,
                    ..Default::default()
                },
            );
            e.apply_human(0.0);
            assert_unique_controls(&e);
        }
    }

    #[test]
    fn sent_off_human_player_is_replaced_without_stealing() {
        let mut e = engine(CompetitionRules::standard(), 84);
        assert!(e.set_human_slot(0, 0, None));
        assert!(e.set_human_slot(1, 0, None));
        e.phase = MatchPhase::Playing;
        let out = e.controlled_index_slot(0).unwrap();
        e.send_off(0, out, CardReason::SeriousFoulPlay, true);
        e.apply_human(0.0);
        let new = e.controlled_index_slot(0).expect("hay reemplazo");
        assert_ne!(new, out, "no se controla al expulsado");
        assert!(e.teams[0].players[new].on_pitch && !e.teams[0].players[new].sent_off);
        assert_unique_controls(&e);
    }

    #[test]
    fn substituted_human_player_is_replaced() {
        let mut e = engine(CompetitionRules::standard(), 85);
        assert!(e.set_human_slot(0, 0, None));
        let out = e.controlled_player(0).unwrap();
        let incoming = e
            .bench_players(0)
            .into_iter()
            .find(|id| {
                e.teams[0]
                    .players
                    .iter()
                    .find(|p| p.player_id == *id)
                    .map(|p| !p.is_goalkeeper())
                    .unwrap_or(false)
            })
            .expect("hay suplente de campo");
        e.substitute(0, out, incoming).unwrap();
        e.phase = MatchPhase::Playing;
        e.apply_human(0.0);
        let now = e.controlled_player(0).expect("hay jugador controlado");
        assert_ne!(now, out, "el control sigue a un jugador en cancha");
    }

    #[test]
    fn only_one_human_slot_takes_a_set_piece() {
        let mut e = engine(CompetitionRules::standard(), 86);
        assert!(e.set_human_slot(0, 0, None));
        assert!(e.set_human_slot(1, 0, None));
        e.begin_restart(RestartKind::ThrowIn, 0, Vec2::new(52.0, 0.0));
        e.execute_restart();
        assert_eq!(e.set_piece_kind(), Some(RestartKind::ThrowIn));
        let taker_slot = e.set_piece.as_ref().unwrap().taker_slot.unwrap();
        let other = 1 - taker_slot;
        // La otra ranura no puede sacar.
        e.apply_input_slot(
            other,
            PlayerInput {
                shoot: true,
                ..Default::default()
            },
        );
        e.apply_human(0.0);
        assert!(e.set_piece_kind().is_some(), "la otra ranura no ejecuta");
        // La ranura designada sí.
        e.apply_input_slot(
            taker_slot,
            PlayerInput {
                shoot: true,
                shot_power: 0.7,
                ..Default::default()
            },
        );
        e.apply_human(0.0);
        assert!(e.set_piece_kind().is_none(), "la designada ejecuta");
    }

    #[test]
    fn only_one_human_slot_keeps_in_a_penalty() {
        let mut e = engine(CompetitionRules::standard(), 87);
        assert!(e.set_human_slot(0, 0, None));
        assert!(e.set_human_slot(1, 1, None));
        assert!(e.set_human_slot(2, 1, None));
        e.begin_penalty(0);
        wait_for_set_piece(&mut e, RestartKind::Penalty);
        let keeper_slot = e.set_piece.as_ref().unwrap().keeper_slot.unwrap();
        assert_eq!(keeper_slot, 1, "la primera ranura defensora ataja");
        let keeper = e.teams[1].goalkeeper_index().unwrap();
        assert_eq!(e.controlled_index_slot(keeper_slot), Some(keeper));
        let other = e
            .human_slots_for_team(1)
            .into_iter()
            .find(|slot| *slot != keeper_slot)
            .unwrap();
        assert_ne!(e.controlled_index_slot(other), Some(keeper));
        // Sólo la ranura designada mueve la estirada.
        let before = e.set_piece.as_ref().unwrap().keeper_dive;
        e.apply_input_slot(other, PlayerInput::move_towards(Vec2::Y));
        e.apply_human(0.0);
        assert_eq!(e.set_piece.as_ref().unwrap().keeper_dive, before);
        e.apply_input_slot(keeper_slot, PlayerInput::move_towards(Vec2::Y));
        e.apply_human(0.0);
        assert!(e.set_piece.as_ref().unwrap().keeper_dive.y > 0.5);
    }

    #[test]
    fn shootout_actions_are_routed_by_slot() {
        let mut e = engine(CompetitionRules::cup(), 88);
        assert!(e.set_human_slot(0, 0, None));
        assert!(e.set_human_slot(1, 1, None));
        e.start_shootout();
        e.step(1.0 / 60.0);
        let turn = e.shootout_info().unwrap().team_turn;
        let shooter = e.human_slots_for_team(turn)[0];
        let keeper = e.human_slots_for_team(1 - turn)[0];
        assert!(
            !e.submit_shootout_slot(keeper, Vec2::ZERO, 0.7),
            "el arquero no patea"
        );
        assert!(e.submit_shootout_slot(shooter, Vec2::new(0.2, 0.1), 0.8));
    }

    #[test]
    fn fixed_human_player_ignores_ball_owner() {
        let mut e = engine(CompetitionRules::standard(), 56);
        e.set_human_team(Some(0));
        let fixed = e.lock_human_player(0).expect("hay jugador para fijar");
        let other = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| p.player_id != fixed && p.on_pitch && !p.sent_off)
            .map(|(i, _)| i)
            .unwrap();
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: other,
        });
        e.apply_human(0.0);
        let controlled = e.controlled_index().unwrap();
        assert_eq!(e.teams[0].players[controlled].player_id, fixed);
    }

    #[test]
    fn fixed_player_is_released_after_leaving_the_pitch() {
        let mut e = engine(CompetitionRules::standard(), 57);
        e.set_human_team(Some(0));
        let fixed = e.lock_human_player(0).unwrap();
        let bench = e.teams[0].bench_indices()[0];
        let incoming = e.teams[0].players[bench].player_id;
        e.substitute(0, fixed, incoming).unwrap();
        e.apply_human(0.0);
        assert!(e.fixed_human_player(0).is_none());
        assert_ne!(
            e.teams[0].players[e.controlled_index().unwrap()].player_id,
            fixed
        );
    }

    #[test]
    fn unlock_restores_normal_switching() {
        let mut e = engine(CompetitionRules::standard(), 58);
        e.set_human_team(Some(0));
        e.lock_human_player(0).unwrap();
        assert!(e.fixed_human_player(0).is_some());
        e.unlock_human_player(0);
        assert!(e.fixed_human_player(0).is_none());
    }

    #[test]
    fn shot_angle_quality_is_higher_central() {
        let e = engine(CompetitionRules::standard(), 59);
        let central = e.shot_angle_quality(0, Vec2::new(80.0, 34.0));
        let wide = e.shot_angle_quality(0, Vec2::new(100.0, 8.0));
        assert!(central > wide, "central {central} vs wide {wide}");
        assert!((0.0..=1.0).contains(&central));
    }

    #[test]
    fn goalkeeper_positions_between_ball_and_goal() {
        let mut e = engine(CompetitionRules::standard(), 60);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.ball.pos = Vec2::new(80.0, 10.0);
        let target = e.compute_target(0, gk, None, Some(1));
        // Se adelanta para barrer la espalda de su línea, pero no sale del área.
        assert!(
            target.x < 12.0,
            "el arquero debe estar cerca de su arco: {target:?}"
        );
        assert!(
            target.y > 10.0 && target.y <= 34.0 + 0.01,
            "el arquero debe cubrir el ángulo: {target:?}"
        );
    }

    #[test]
    fn second_defender_covers_goal_side() {
        let mut e = engine(CompetitionRules::standard(), 61);
        e.ball.pos = Vec2::new(70.0, 34.0);
        let defenders: Vec<usize> = e.teams[0]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.position.is_defender())
            .map(|(i, _)| i)
            .take(3)
            .collect();
        assert_eq!(defenders.len(), 3);
        for (offset, index) in defenders.iter().enumerate() {
            e.teams[0].players[*index].pos = Vec2::new(50.0 + offset as f32 * 5.0, 34.0);
            e.teams[0].players[*index].on_pitch = true;
        }
        // El segundo más cercano está a 55 m del origen, a 15 del balón.
        let cover = defenders[1];
        let target = e.compute_target(0, cover, None, Some(1));
        assert!(target.x < 70.0, "debe cubrir del lado del arco: {target:?}");
        assert!(target.x > 0.0);
    }

    #[test]
    fn cutback_goes_back_toward_the_box() {        let mut e = engine(CompetitionRules::standard(), 62);
        e.phase = MatchPhase::Playing;
        let owner_index = e.teams[0].on_pitch_indices()[0];
        e.teams[0].players[owner_index].pos = Vec2::new(103.0, 10.0);
        e.ball.pos = e.teams[0].players[owner_index].pos;
        let owner = PlayerRef {
            team: 0,
            player: owner_index,
        };
        e.ball.owner = Some(owner);
        e.cutback(owner);
        assert!(e.ball.owner.is_none());
        assert!(
            e.ball.velocity.x < 0.0,
            "el centro atrás debe ir hacia el área: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn match_rating_rewards_contributions() {
        let world = World::sample();
        let data = world.players.values().next().unwrap();
        let mut player = MatchPlayer::from_data(data, 0);
        let base = player.match_rating(false, false);
        player.goals = 2;
        let with_goals = player.match_rating(false, false);
        assert!(with_goals > base + 1.5);
        player.yellow_cards = 1;
        assert!(player.match_rating(false, false) < with_goals);
        assert!(player.match_rating(true, false) > player.match_rating(false, true));
        assert!((3.0..=10.0).contains(&player.match_rating(false, false)));
    }

    #[test]
    fn full_match_has_ratings_and_mvp() {
        let mut e = engine(CompetitionRules::standard(), 64);
        e.simulate_to_end();
        let ratings = e.player_ratings();
        assert!(!ratings.is_empty());
        assert!(ratings.iter().all(|r| (3.0..=10.0).contains(&r.rating)));
        let mvp = e.man_of_the_match().unwrap();
        assert_eq!(mvp, ratings[0]);
        let goals: u32 = ratings.iter().map(|r| r.goals as u32).sum();
        let assists: u32 = ratings.iter().map(|r| r.assists as u32).sum();
        assert!(assists <= goals, "asistencias {assists} > goles {goals}");
    }

    #[test]
    fn shootout_waits_for_human_shot() {
        let mut e = engine(CompetitionRules::cup(), 65);
        e.set_human_team(Some(0));
        e.start_shootout();
        e.step(1.0 / 60.0);
        let info = e.shootout_info().expect("hay tanda");
        assert!(info.waiting_human);
        assert!(info.human_shooting);
        let attempts = info.attempts;
        assert!(e.submit_shootout(Vec2::new(0.2, 0.1), 0.8));
        let info = e.shootout_info().unwrap();
        assert!(info.result.is_some());
        assert_eq!(info.attempts[0], attempts[0] + 1);
    }

    #[test]
    fn shootout_ai_advances_alone() {
        let mut e = engine(CompetitionRules::cup(), 66);
        e.start_shootout();
        for _ in 0..600 {
            e.step(1.0 / 60.0);
        }
        if let Some(info) = e.shootout_info() {
            assert!(info.attempts[0] + info.attempts[1] > 0);
        } else {
            assert!(e.finished());
        }
    }

    #[test]
    fn shootout_ends_with_a_winner() {
        let mut e = engine(CompetitionRules::cup(), 67);
        e.start_shootout();
        e.simulate_to_end();
        assert!(e.finished());
        let result = e.result().unwrap();
        assert!(result.home_penalties.is_some() && result.away_penalties.is_some());
        assert_ne!(result.home_penalties, result.away_penalties);
    }

    #[test]
    fn shootout_does_not_deadlock_with_human() {
        let mut e = engine(CompetitionRules::cup(), 68);
        e.set_human_team(Some(0));
        e.start_shootout();
        e.simulate_to_end();
        assert!(e.finished());
    }

    #[test]
    fn dive_bonus_rewards_alignment() {
        let aim = Vec2::new(0.0, 0.8);
        let aligned = shootout_dive_bonus(Vec2::new(0.0, 0.8), aim);
        let opposite = shootout_dive_bonus(Vec2::new(0.0, -0.8), aim);
        let middle = shootout_dive_bonus(Vec2::new(0.0, 0.0), aim);
        assert!(aligned > middle && middle > opposite);
        assert!(aligned <= 0.35);
    }

    #[test]
    fn dive_only_applies_when_the_human_defends() {
        let mut e = engine(CompetitionRules::cup(), 69);
        e.set_human_team(Some(0));
        e.start_shootout();
        // Turno 0: patea el humano, no puede estirarse.
        assert!(!e.set_shootout_dive(Vec2::new(0.0, 1.0)));
        e.step(1.0 / 60.0);
        assert!(e.submit_shootout(Vec2::ZERO, 0.7));
        // Esperar a que pase el resultado y cambie el turno.
        for _ in 0..80 {
            e.step(1.0 / 60.0);
        }
        let info = e.shootout_info().unwrap();
        assert_eq!(info.team_turn, 1);
        assert!(e.set_shootout_dive(Vec2::new(0.0, 1.0)));
    }

    #[test]
    fn knock_on_pushes_ball_and_boosts() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 70);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let ci = e.controlled_index().unwrap();
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: ci,
        });
        e.ball.pos = e.teams[0].players[ci].pos;
        e.teams[0].players[ci].facing = Vec2::X;
        e.apply_input(PlayerInput {
            skill: true,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.ball.owner.is_none());
        assert!(e.ball.velocity.x > 5.0, "{:?}", e.ball.velocity);
        assert!(e.teams[0].players[ci].burst_timer > 0.0);
    }

    #[test]
    fn skill_without_ball_gives_burst_only() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 71);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(200.0, 200.0);
        let ci = e.controlled_index().unwrap();
        e.apply_input(PlayerInput {
            skill: true,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.teams[0].players[ci].burst_timer > 0.0);
        assert_eq!(e.ball.pos, Vec2::new(200.0, 200.0));
    }

    #[test]
    fn switch_play_finds_the_far_side() {
        let mut e = engine(CompetitionRules::standard(), 72);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(50.0, 10.0);
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].pos = Vec2::new(60.0, 55.0);
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(95.0, 34.0);
        e.ball.pos = e.teams[0].players[0].pos;
        let owner = PlayerRef {
            team: 0,
            player: 0,
        };
        e.ball.owner = Some(owner);
        assert!(e.switch_play(owner));
        assert!(e.ball.owner.is_none());
        assert!(
            e.ball.velocity.y > 0.0,
            "debe ir hacia la banda lejana: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn the_defending_block_follows_the_ball_and_stays_compact() {
        let mut e = engine(CompetitionRules::standard(), 73);
        e.phase = MatchPhase::Playing;
        let indices = e.teams[0].on_pitch_indices();
        // Avances (m desde el arco propio) de los jugadores de campo coordinados.
        let advances = |e: &MatchEngine| -> Vec<f32> {
            indices
                .iter()
                .filter(|i| !e.teams[0].players[**i].is_goalkeeper())
                .map(|i| {
                    let p = &e.teams[0].players[*i];
                    let base = e.tactical_base(0, p, false);
                    let coordinated = e.coordinate_defending_block(0, *i, base);
                    (coordinated.x - 0.0) * e.teams[0].attacking_dir
                })
                .collect()
        };
        let mut line_heights = Vec::new();
        for ball_x in [5.0f32, 20.0, 52.5, 80.0, 102.0] {
            e.ball.pos = Vec2::new(ball_x, 34.0);
            let values = advances(&e);
            let min = values.iter().cloned().fold(f32::INFINITY, f32::min);
            let max = values.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
            assert!(
                max - min <= 46.0,
                "equipo estirado con balón en {ball_x}: largo {}",
                max - min
            );
            line_heights.push(min);
        }
        // La línea sube a medida que la jugada se aleja del arco propio.
        for pair in line_heights.windows(2) {
            assert!(
                pair[1] >= pair[0] - 0.1,
                "la línea no puede retroceder cuando el balón se aleja: {line_heights:?}"
            );
        }
        assert!(
            *line_heights.last().unwrap() > line_heights[0] + 30.0,
            "la línea debe acompañar de verdad: {line_heights:?}"
        );
    }

    #[test]
    fn a_defending_forward_holds_the_rival_offside_line() {
        let mut e = engine(CompetitionRules::standard(), 74);
        e.phase = MatchPhase::Playing;
        let forward = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| p.on_pitch && p.role == crate::ai::AiRole::Attacker)
            .map(|(i, _)| i)
            .expect("hay delantero");
        for ball_x in [10.0f32, 40.0, 70.0, 95.0] {
            e.ball.pos = Vec2::new(ball_x, 34.0);
            let p = &e.teams[0].players[forward];
            let base = e.tactical_base(0, p, false);
            let coordinated = e.coordinate_defending_block(0, forward, base);
            let line = e.offside_line(0);
            let dir = e.teams[0].attacking_dir;
            assert!(
                (coordinated.x - line) * dir <= -0.2,
                "el delantero quedó adelantado con balón en {ball_x}: {coordinated:?} vs línea {line}"
            );
        }
    }

    #[test]
    fn the_attacking_back_line_does_not_go_past_the_ball_in_own_half() {
        let mut e = engine(CompetitionRules::standard(), 75);
        e.phase = MatchPhase::Playing;
        let defender = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| p.on_pitch && p.position.is_defender())
            .map(|(i, _)| i)
            .expect("hay defensor");
        e.ball.pos = Vec2::new(18.0, 34.0);
        let p = &e.teams[0].players[defender];
        let base = e.tactical_base(0, p, true);
        let coordinated = e.coordinate_attacking_line(0, defender, base);
        assert!(
            coordinated.x <= 18.0 + 6.0 + 0.01,
            "la línea no se adelanta a la pelota en campo propio: {coordinated:?}"
        );
        // Con el balón en campo rival no hay tope.
        e.ball.pos = Vec2::new(80.0, 34.0);
        let p = &e.teams[0].players[defender];
        let base = e.tactical_base(0, p, true);
        assert_eq!(e.coordinate_attacking_line(0, defender, base), base);
    }

    #[test]
    fn defensive_line_steps_up_when_opponent_is_deep() {
        let mut e = engine(CompetitionRules::standard(), 73);
        e.phase = MatchPhase::Playing;
        let midfielder = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| p.on_pitch && p.role == crate::ai::AiRole::Midfielder)
            .map(|(i, _)| i)
            .expect("hay volante");
        e.ball.pos = Vec2::new(20.0, 34.0);
        let deep = e.compute_target(0, midfielder, None, Some(1));
        e.ball.pos = Vec2::new(80.0, 34.0);
        let high = e.compute_target(0, midfielder, None, Some(1));
        assert!(
            high.x > deep.x + 1.5,
            "la línea debe adelantarse: deep {deep:?} high {high:?}"
        );
    }

    #[test]
    fn weather_changes_ball_friction() {
        let mut e = engine(CompetitionRules::standard(), 74);
        e.set_weather(rb_core::weather::Weather::Clear);
        let clear = e.effective_physics().ball_friction;
        e.set_weather(rb_core::weather::Weather::Rain);
        let rain = e.effective_physics().ball_friction;
        e.set_weather(rb_core::weather::Weather::Snow);
        let snow = e.effective_physics().ball_friction;
        assert!(rain < clear && clear < snow, "{rain} {clear} {snow}");
        assert_eq!(e.weather(), rb_core::weather::Weather::Snow);
    }

    #[test]
    fn every_weather_completes_a_match() {
        for (index, weather) in rb_core::weather::Weather::ALL.iter().enumerate() {
            let mut e = engine(CompetitionRules::standard(), 75 + index as u64);
            e.set_weather(*weather);
            e.simulate_to_end();
            assert!(e.finished(), "{weather:?} no terminó");
        }
    }

    #[test]
    fn aimed_pass_prefers_the_pointed_teammate() {
        let mut e = engine(CompetitionRules::standard(), 76);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(40.0, 34.0);
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].pos = Vec2::new(58.0, 34.0);
        e.teams[0].players[2].on_pitch = true;
        e.teams[0].players[2].pos = Vec2::new(46.0, 52.0);
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(90.0, 34.0);
        e.teams[1].players[0].position = rb_data::Position::Gk;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: 0,
        });
        e.ball.pos = e.teams[0].players[0].pos;

        let right = e.best_pass_option_towards(0, 0, Vec2::new(1.0, 0.0), true);
        let up = e.best_pass_option_towards(0, 0, Vec2::new(0.0, 1.0), true);
        assert_eq!(right, Some(1));
        assert_eq!(up, Some(2));
    }

    #[test]
    fn aimed_through_pass_follows_direction() {
        let mut e = engine(CompetitionRules::standard(), 77);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(40.0, 34.0);
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].pos = Vec2::new(60.0, 20.0);
        e.teams[0].players[2].on_pitch = true;
        e.teams[0].players[2].pos = Vec2::new(60.0, 48.0);
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(95.0, 34.0);
        e.teams[1].players[0].position = rb_data::Position::Gk;
        let owner = PlayerRef {
            team: 0,
            player: 0,
        };
        e.ball.owner = Some(owner);
        e.ball.pos = e.teams[0].players[0].pos;
        e.through_pass_aimed(owner, Some(Vec2::new(0.0, -1.0)));
        assert!(e.ball.owner.is_none());
        assert!(
            e.ball.velocity.y < 0.0,
            "debe ir hacia el compañero de arriba: {:?}",
            e.ball.velocity
        );
    }

    /// Escena de pase controlada: el jugador humano controla a `passer` con la
    /// pelota y sólo quedan en cancha los compañeros y rivales indicados.
    fn assist_scene(seed: u64) -> (MatchEngine, usize) {
        let mut e = engine(CompetitionRules::standard(), seed);
        assert!(e.set_human_team(Some(0)));
        e.phase = MatchPhase::Playing;
        // Portador fijo en un índice alto: los tests usan 1..3 como compañeros.
        let passer = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(index, p)| *index >= 4 && p.on_pitch && !p.is_goalkeeper())
            .map(|(index, _)| index)
            .expect("hay jugador de campo");
        if let Some(human) = e.humans[0].as_mut() {
            human.controlled = Some(passer);
        }
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
            p.sent_off = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
            p.sent_off = false;
        }
        e.teams[0].players[passer].on_pitch = true;
        e.teams[0].players[passer].pos = Vec2::new(40.0, 34.0);
        e.teams[0].players[passer].target = Vec2::new(40.0, 34.0);
        e.teams[0].players[passer].sent_off = false;
        e.ball.pos = e.teams[0].players[passer].pos;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: passer,
        });
        e.ball.velocity = Vec2::ZERO;
        (e, passer)
    }

    /// Deja a un compañero en cancha en `pos` y devuelve su índice.
    fn put_mate(e: &mut MatchEngine, index: usize, pos: Vec2) {
        let p = &mut e.teams[0].players[index];
        p.on_pitch = true;
        p.sent_off = false;
        p.pos = pos;
        p.target = pos;
        p.vel = Vec2::ZERO;
        p.break_timer = 0.0;
    }

    /// Deja a un rival en cancha en `pos`.
    fn put_rival(e: &mut MatchEngine, index: usize, pos: Vec2, keeper: bool) {
        let p = &mut e.teams[1].players[index];
        p.on_pitch = true;
        p.sent_off = false;
        p.pos = pos;
        p.target = pos;
        if keeper {
            p.position = rb_data::Position::Gk;
        }
    }

    #[test]
    fn assist_levels_pick_different_ground_receivers() {
        use crate::assist::{AssistConfig, AssistLevel, PassPreviewKind};

        let (mut e, _passer) = assist_scene(90);
        // Tres compañeros: uno alineado al stick pero marcado, otro alineado y
        // libre, y uno cercano y libre pero fuera de la dirección.
        let (near, far, diagonal) = (1, 2, 3);
        put_mate(&mut e, near, Vec2::new(40.0, 54.0));
        put_mate(&mut e, far, Vec2::new(40.0, 64.0));
        put_mate(&mut e, diagonal, Vec2::new(44.0, 36.0));
        put_rival(&mut e, 1, Vec2::new(44.0, 54.0), false);
        put_rival(&mut e, 0, Vec2::new(95.0, 34.0), true);
        e.apply_input(PlayerInput::move_towards(Vec2::Y));

        // Manual: sólo la dirección, el más alineado y cercano.
        e.set_assist(AssistConfig {
            pass: AssistLevel::Manual,
            ..AssistConfig::default()
        });
        let manual = e.pass_preview(0, PassPreviewKind::Ground).map(|p| p.player);
        // Semi: la dirección sesga fuerte, pero la calidad desempata.
        e.set_assist(AssistConfig {
            pass: AssistLevel::Semi,
            ..AssistConfig::default()
        });
        let semi = e.pass_preview(0, PassPreviewKind::Ground).map(|p| p.player);
        // Automático: el mejor disponible, sin mirar el stick.
        e.set_assist(AssistConfig {
            pass: AssistLevel::Automatico,
            ..AssistConfig::default()
        });
        let auto = e.pass_preview(0, PassPreviewKind::Ground).map(|p| p.player);

        assert_eq!(manual, Some(near), "Manual sigue al stick");
        assert_eq!(semi, Some(far), "Semi prefiere al libre alineado");
        assert_eq!(auto, Some(diagonal), "Automático elige al mejor");
        assert!(manual != semi && semi != auto && manual != auto);
    }

    #[test]
    fn exposed_pass_receiver_is_the_one_who_receives() {
        use crate::assist::{AssistConfig, AssistLevel, PassPreviewKind};

        for level in AssistLevel::ALL {
            let (mut e, passer) = assist_scene(91);
            put_mate(&mut e, 1, Vec2::new(40.0, 54.0));
            put_mate(&mut e, 2, Vec2::new(40.0, 64.0));
            put_mate(&mut e, 3, Vec2::new(44.0, 36.0));
            put_rival(&mut e, 1, Vec2::new(40.0, 56.0), false);
            put_rival(&mut e, 0, Vec2::new(95.0, 34.0), true);
            e.set_assist(AssistConfig {
                pass: level,
                ..AssistConfig::default()
            });
            e.apply_input(PlayerInput::move_towards(Vec2::Y));
            let exposed = e
                .pass_preview(0, PassPreviewKind::Ground)
                .map(|preview| preview.player);
            let owner = PlayerRef {
                team: 0,
                player: passer,
            };
            e.human_pass(owner, Vec2::Y, crate::input::PassKind::Auto, false);
            assert_eq!(
                e.pass_flight.map(|pass| pass.player),
                exposed,
                "nivel {level:?}: la vista previa debe coincidir con el receptor"
            );
        }
    }

    #[test]
    fn assist_levels_pick_different_through_receivers() {
        use crate::assist::{AssistConfig, AssistLevel};

        let (mut e, _passer) = assist_scene(92);
        // Arriba alineado pero tapado, diagonal libre, y un compañero del otro
        // lado que es la mejor opción por calidad.
        put_mate(&mut e, 1, Vec2::new(50.0, 48.0));
        put_mate(&mut e, 2, Vec2::new(50.0, 40.0));
        put_mate(&mut e, 3, Vec2::new(60.0, 30.0));
        put_rival(&mut e, 1, Vec2::new(50.0, 52.0), false);
        put_rival(&mut e, 0, Vec2::new(95.0, 34.0), true);
        e.teams[0].players[3].role = crate::ai::AiRole::Attacker;

        let aim = Some(Vec2::Y);
        e.set_assist(AssistConfig {
            through_pass: AssistLevel::Manual,
            ..AssistConfig::default()
        });
        let manual = e.through_receiver(0, e.controlled_index().unwrap(), aim);
        e.set_assist(AssistConfig {
            through_pass: AssistLevel::Semi,
            ..AssistConfig::default()
        });
        let semi = e.through_receiver(0, e.controlled_index().unwrap(), aim);
        e.set_assist(AssistConfig {
            through_pass: AssistLevel::Automatico,
            ..AssistConfig::default()
        });
        let auto = e.through_receiver(0, e.controlled_index().unwrap(), aim);

        assert_eq!(manual, Some(1), "Manual sigue la dirección del stick");
        assert_eq!(semi, Some(2), "Semi combina dirección y calidad");
        assert_eq!(auto, Some(3), "Automático ignora el stick");
        assert!(manual != semi && semi != auto && manual != auto);
    }

    #[test]
    fn assist_levels_pick_different_switch_targets() {
        use crate::assist::{AssistConfig, AssistLevel};

        for level in AssistLevel::ALL {
            let (mut e, current) = assist_scene(93);
            put_mate(&mut e, 1, Vec2::new(60.0, 34.0));
            put_mate(&mut e, 2, Vec2::new(49.0, 36.0));
            put_mate(&mut e, 3, Vec2::new(50.0, 42.0));
            e.ball.pos = Vec2::new(50.0, 39.0);
            e.set_assist(AssistConfig {
                switch_player: level,
                ..AssistConfig::default()
            });
            if let Some(human) = e.humans[0].as_mut() {
                human.controlled = Some(current);
            }
            assert!(e.switch_controlled_towards(0, Vec2::X));
            let chosen = e.controlled_index().unwrap();
            let expected = match level {
                // El más alineado al stick.
                AssistLevel::Manual => 1,
                // Alineado y cerca del balón.
                AssistLevel::Semi => 2,
                // El más cercano al balón, sin mirar la dirección.
                AssistLevel::Automatico => 3,
            };
            assert_eq!(chosen, expected, "nivel {level:?}");
        }
    }

    #[test]
    fn default_assist_keeps_the_classic_pass_choice() {
        use crate::assist::{AssistConfig, PassPreviewKind};

        let (mut e, passer) = assist_scene(94);
        put_mate(&mut e, 1, Vec2::new(40.0, 54.0));
        put_mate(&mut e, 2, Vec2::new(40.0, 64.0));
        put_mate(&mut e, 3, Vec2::new(44.0, 36.0));
        put_rival(&mut e, 1, Vec2::new(40.0, 56.0), false);
        put_rival(&mut e, 0, Vec2::new(95.0, 34.0), true);
        assert_eq!(e.assist(), AssistConfig::default());
        e.apply_input(PlayerInput::move_towards(Vec2::Y));
        let direction = Vec2::Y;
        let classic = e
            .best_pass_option_towards(0, passer, direction, true)
            .filter(|index| {
                let delta =
                    e.teams[0].players[*index].pos - e.teams[0].players[passer].pos;
                delta.normalized_or(direction).dot(direction.normalized_or(Vec2::X)) > 0.2
            });
        assert_eq!(
            e.pass_preview(0, PassPreviewKind::Ground)
                .map(|preview| preview.player),
            classic,
            "con la asistencia por defecto se elige igual que siempre"
        );
    }

    #[test]
    fn human_throw_in_enters_set_piece() {
        let mut e = engine(CompetitionRules::standard(), 78);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::ThrowIn, 0, Vec2::new(50.0, 0.0));
        e.execute_restart();
        assert!(matches!(
            e.phase,
            MatchPhase::SetPiece {
                kind: RestartKind::ThrowIn,
                ..
            }
        ));
        e.apply_input(PlayerInput {
            shoot: true,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert_eq!(e.phase, MatchPhase::Playing);
        assert!(e.ball.owner.is_none());
    }

    #[test]
    fn human_goal_kick_is_taken_by_the_goalkeeper() {
        let mut e = engine(CompetitionRules::standard(), 79);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::GoalKick, 0, Vec2::new(5.0, 34.0));
        e.execute_restart();
        let controlled = e.controlled_index().expect("hay jugador controlado");
        assert!(e.teams[0].players[controlled].is_goalkeeper());
    }

    #[test]
    fn ai_throw_in_is_a_real_throw() {
        let mut e = engine(CompetitionRules::standard(), 80);
        e.begin_restart(RestartKind::ThrowIn, 1, Vec2::new(50.0, 0.0));
        e.execute_restart();
        assert_eq!(e.phase, MatchPhase::Playing);
        // Lanzamiento real: el balón vuela hacia el campo, no lo recibe un pie.
        assert!(e.ball.owner.is_none());
        assert!(e.ball.vertical_velocity > 0.0, "el lateral va aéreo");
        assert!(
            e.ball.velocity.y > 0.0,
            "el lateral entra al campo: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn a_penalty_at_the_end_of_the_half_is_taken() {
        let mut e = engine(CompetitionRules::standard(), 120);
        e.set_time_scale(1.0);
        e.phase = MatchPhase::Playing;
        e.clock.half = 1;
        e.clock.elapsed = e.half_end(1) + e.added_time() + 1.0;
        e.begin_restart(RestartKind::Penalty, 0, geometry::penalty_spot(GoalSide::Right));
        // La mitad no termina hasta que se patea el penal.
        for _ in 0..40 {
            e.fixed_update();
            assert!(
                matches!(e.phase, MatchPhase::Penalty { .. }),
                "no debe terminar la mitad antes del penal: {:?}",
                e.phase
            );
        }
        let mut taken = false;
        // La escena del penal (pausa real) + el tiempo hasta el remate.
        for _ in 0..400 {
            e.fixed_update();
            if e.events().iter().any(|ev| {
                matches!(
                    ev.kind,
                    MatchEventKind::PenaltyGoal { .. } | MatchEventKind::PenaltyMiss { .. }
                )
            }) {
                taken = true;
                break;
            }
        }
        assert!(taken, "el penal se debe patear");
    }

    #[test]
    fn kickoff_respects_the_centre_circle_and_halves() {
        let mut e = engine(CompetitionRules::standard(), 110);
        e.begin_restart(RestartKind::Kickoff, 0, geometry::CENTER);
        let mut inside = 0;
        for t in 0..2 {
            for p in e.teams[t].players.iter().filter(|p| p.on_pitch && !p.sent_off) {
                if p.pos.distance(geometry::CENTER) < geometry::CENTER_CIRCLE_RADIUS - 0.01 {
                    inside += 1;
                }
                if t == 0 {
                    assert!(
                        p.pos.x <= geometry::CENTER.x,
                        "el local debe estar en su mitad: {:?}",
                        p.pos
                    );
                } else {
                    assert!(
                        p.pos.x >= geometry::CENTER.x,
                        "el visitante debe estar en su mitad: {:?}",
                        p.pos
                    );
                }
            }
        }
        assert_eq!(inside, 1, "sólo el que saca puede estar dentro del círculo");
    }

    #[test]
    fn restarts_keep_rivals_at_legal_distance() {
        // Tiro libre: 9.15 m.
        let mut e = engine(CompetitionRules::standard(), 111);
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(60.0, 34.0));
        for p in e.teams[1].players.iter().filter(|p| p.on_pitch && !p.sent_off) {
            assert!(
                p.pos.distance(e.ball.pos) >= geometry::CENTER_CIRCLE_RADIUS - 0.01,
                "tiro libre: rival a {:?}",
                p.pos
            );
        }
        // Córner: 9.15 m, incluso pegado a la esquina.
        let mut e = engine(CompetitionRules::standard(), 112);
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(0.0, 0.0));
        for p in e.teams[1].players.iter().filter(|p| p.on_pitch && !p.sent_off) {
            assert!(
                p.pos.distance(e.ball.pos) >= geometry::CENTER_CIRCLE_RADIUS - 0.01,
                "córner: rival a {:?}",
                p.pos
            );
        }
        // Lateral: 2 m.
        let mut e = engine(CompetitionRules::standard(), 113);
        e.begin_restart(RestartKind::ThrowIn, 0, Vec2::new(50.0, 0.0));
        for p in e.teams[1].players.iter().filter(|p| p.on_pitch && !p.sent_off) {
            assert!(p.pos.distance(e.ball.pos) >= 2.0, "lateral: rival a {:?}", p.pos);
        }
        // Saque de arco: rivales afuera del área.
        let mut e = engine(CompetitionRules::standard(), 114);
        e.begin_restart(RestartKind::GoalKick, 0, Vec2::new(5.5, 34.0));
        for p in e.teams[1].players.iter().filter(|p| p.on_pitch && !p.sent_off) {
            assert!(
                !geometry::in_penalty_area(p.pos, GoalSide::Left),
                "saque de arco: rival dentro del área en {:?}",
                p.pos
            );
        }
        // Penal: todos afuera del área y a más de 9.15 m del punto.
        let mut e = engine(CompetitionRules::standard(), 115);
        let spot = geometry::penalty_spot(GoalSide::Right);
        e.begin_restart(RestartKind::Penalty, 0, spot);
        let shooter = e.teams[0]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.is_goalkeeper())
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance(spot)
                    .partial_cmp(&b.pos.distance(spot))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
            .expect("hay ejecutor");
        for t in 0..2 {
            for (i, p) in e.teams[t].players.iter().enumerate() {
                if !p.on_pitch || p.sent_off || p.is_goalkeeper() || (t == 0 && i == shooter) {
                    continue;
                }
                assert!(
                    p.pos.distance(spot) >= geometry::CENTER_CIRCLE_RADIUS,
                    "penal: jugador a {:?}",
                    p.pos
                );
            }
        }
    }

    #[test]
    fn a_tie_goes_to_penalties_without_extra_time_when_not_configured() {
        let mut rules = CompetitionRules::cup();
        rules.match_minutes = 90;
        rules.extra_time = false;
        rules.penalties = true;
        let mut e = engine(rules, 116);
        e.phase = MatchPhase::Playing;
        e.teams[0].score = 1;
        e.teams[1].score = 1;
        e.clock.half = 2;
        e.clock.elapsed = e.half_end(2) + e.added_time() + 1.0;
        e.check_clock();
        assert!(
            matches!(e.phase, MatchPhase::Shootout),
            "sin alargue se va directo a penales: {:?}",
            e.phase
        );

        let mut rules = CompetitionRules::cup();
        rules.match_minutes = 90;
        rules.extra_time = true;
        let mut e = engine(rules, 116);
        e.phase = MatchPhase::Playing;
        e.teams[0].score = 1;
        e.teams[1].score = 1;
        e.clock.half = 2;
        e.clock.elapsed = e.half_end(2) + e.added_time() + 1.0;
        e.check_clock();
        assert!(
            matches!(e.phase, MatchPhase::ExtraTimeBreak),
            "con alargue configurado se juega: {:?}",
            e.phase
        );
    }

    #[test]
    fn a_sent_off_goalkeeper_is_replaced_by_a_teammate() {
        let mut e = engine(CompetitionRules::standard(), 117);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().expect("hay arquero");
        e.send_off(0, gk, CardReason::Dogso, true);
        assert!(!e.teams[0].players[gk].on_pitch);
        let new_gk = e
            .teams[0]
            .goalkeeper_index()
            .expect("el equipo no puede quedar sin arquero");
        assert_ne!(new_gk, gk);
        assert!(e.teams[0].players[new_gk].on_pitch);
        assert!(!e.teams[0].players[new_gk].sent_off);
    }

    #[test]
    fn advantage_is_pulled_back_when_the_victim_loses_the_ball() {
        let mut e = engine(CompetitionRules::standard(), 118);
        e.phase = MatchPhase::Playing;
        e.advantage = Some(Advantage {
            team: 1,
            spot: Vec2::new(50.0, 34.0),
            timer: ADVANTAGE_SECONDS,
        });
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        e.ball.last_touch = Some(PlayerRef { team: 1, player: 0 });
        e.update_advantage(0.1);
        assert!(e.advantage.is_some(), "mientras el agredido juega, hay ventaja");
        // Un rival se lleva la pelota: se vuelve a la falta.
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        e.update_advantage(0.1);
        assert!(e.advantage.is_none());
        assert!(
            matches!(
                e.phase,
                MatchPhase::Restart {
                    kind: RestartKind::FreeKick,
                    team: 1
                }
            ),
            "debe cobrarse el tiro libre del agredido: {:?}",
            e.phase
        );
    }

    #[test]
    fn advantage_expires_once_the_victim_keeps_the_ball() {
        let mut e = engine(CompetitionRules::standard(), 119);
        e.phase = MatchPhase::Playing;
        e.advantage = Some(Advantage {
            team: 1,
            spot: Vec2::new(50.0, 34.0),
            timer: 0.05,
        });
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        e.ball.last_touch = Some(PlayerRef { team: 1, player: 0 });
        e.update_advantage(0.1);
        assert!(e.advantage.is_none());
        assert!(
            !matches!(e.phase, MatchPhase::Restart { .. }),
            "con ventaja concretada no se vuelve a la falta: {:?}",
            e.phase
        );
    }

    #[test]
    fn injury_slows_the_player() {
        let world = World::sample();
        let data = world.players.values().next().unwrap();
        let mut player = MatchPlayer::from_data(data, 0);
        let healthy = player.effective_speed();
        player.injury = 1;
        let mild = player.effective_speed();
        player.injury = 2;
        let severe = player.effective_speed();
        assert!(mild < healthy && severe < mild, "{healthy} {mild} {severe}");
        assert!(player.must_leave());
        player.injury = 1;
        assert!(!player.must_leave() && player.is_injured());
    }

    #[test]
    fn severely_injured_player_is_substituted_first() {
        let mut e = engine(CompetitionRules::standard(), 81);
        e.phase = MatchPhase::Playing;
        let index = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        // Sano pero cansado: normalmente saldría este.
        for p in e.teams[0].players.iter_mut() {
            if p.on_pitch && !p.is_goalkeeper() {
                p.stamina = 0.95;
            }
        }
        e.teams[0].players[index].injury = 2;
        let subs_before = e.teams[0].subs_used;
        e.sub_check_timer = 0.0;
        e.update_substitutions(1.0);
        assert_eq!(e.teams[0].subs_used, subs_before + 1);
        assert!(!e.teams[0].players[index].on_pitch, "el lesionado debía salir");
    }

    #[test]
    fn referee_follows_play_and_stays_legal() {
        let mut e = engine(CompetitionRules::standard(), 82);
        for _ in 0..600 {
            e.step(1.0 / 60.0);
            let (position, _) = e.referee_position();
            assert!(position.x >= 0.0 && position.x <= geometry::PITCH_LENGTH);
            assert!(position.y >= 0.0 && position.y <= geometry::PITCH_WIDTH);
            assert!(
                position.distance(e.ball.pos) >= 2.4,
                "el árbitro no debe estar encima del balón: árbitro {position:?} balón {:?} fase {:?}",
                e.ball.pos,
                e.phase
            );
        }
        let (position, _) = e.referee_position();
        assert!(
            position.distance(e.ball.pos) < 25.0,
            "el árbitro debe acompañar la jugada: {:?} vs {:?}",
            position,
            e.ball.pos
        );
    }

    #[test]
    fn referee_moves_toward_the_ball_side() {
        let mut e = engine(CompetitionRules::standard(), 83);
        e.phase = MatchPhase::Playing;
        e.referee = Vec2::new(52.5, 34.0);
        e.ball.pos = Vec2::new(90.0, 60.0);
        let before = e.referee_position().0;
        e.update_referee(0.5);
        let after = e.referee_position().0;
        assert!(after.x > before.x, "{before:?} -> {after:?}");
    }

    #[test]
    fn referee_kit_contrasts_with_the_four_kits_on_pitch() {
        let e = engine(CompetitionRules::standard(), 86);
        let kits = e.on_pitch_kit_colors();
        assert_eq!(kits.len(), 4, "local, visitante y ambos arqueros");
        let shirt = e.referee_kit_color();
        assert!(
            !kits.contains(&shirt),
            "el árbitro no puede vestir como un jugador: {}",
            shirt.to_hex()
        );
        let contrast = kits::referee_contrast(shirt, &kits);
        assert!(
            contrast >= kits::MIN_REFEREE_CONTRAST,
            "contraste insuficiente ({contrast}) para {} contra {kits:?}",
            shirt.to_hex()
        );
    }

    #[test]
    fn momentum_rises_on_goal_and_decays() {
        let mut e = engine(CompetitionRules::standard(), 84);
        assert_eq!(e.momentum(0), 0.0);
        e.bump_momentum(0, 0.35);
        assert!((e.momentum(0) - 0.35).abs() < 1e-5);
        assert!((e.momentum(1) + 0.35).abs() < 1e-5);
        for _ in 0..600 {
            e.update_momentum(1.0 / 60.0);
        }
        assert!(e.momentum(0) < 0.35 && e.momentum(0) > 0.0);
    }

    #[test]
    fn momentum_is_clamped() {
        let mut e = engine(CompetitionRules::standard(), 85);
        for _ in 0..20 {
            e.bump_momentum(1, 0.5);
        }
        assert_eq!(e.momentum(1), 1.0);
        assert_eq!(e.momentum(0), -1.0);
    }

    #[test]
    fn momentum_tightens_shot_accuracy() {
        let shoot = |momentum: bool| {
            let mut e = engine(CompetitionRules::standard(), 86);
            e.phase = MatchPhase::Playing;
            if momentum {
                e.bump_momentum(0, 1.0);
            }
            let owner = PlayerRef {
                team: 0,
                player: 0,
            };
            e.teams[0].players[0].on_pitch = true;
            e.teams[0].players[0].pos = Vec2::new(80.0, 34.0);
            e.shoot(owner, 25.0);
            e.ball.velocity
        };
        let calm = shoot(false);
        let confident = shoot(true);
        assert_ne!(calm, confident, "el momentum debe cambiar el remate");
    }

    #[test]
    fn goal_updates_momentum_in_a_match() {
        let mut e = engine(CompetitionRules::standard(), 87);
        e.phase = MatchPhase::Playing;
        let side = GoalSide::Right;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.2, 34.0);
        e.ball.height = 0.5;
        e.ball.velocity = Vec2::new(10.0, 0.0);
        e.check_ball_rules();
        let defending = e.team_defending(side);
        let scoring = 1 - defending;
        assert!(e.momentum(scoring) > 0.0);
        assert!(e.momentum(defending) < 0.0);
    }

    #[test]
    fn urgency_grows_when_losing_late() {
        let mut e = engine(CompetitionRules::standard(), 88);
        e.teams[1].score = 1;
        e.clock.elapsed = 0.0;
        let early = e.urgency(0);
        e.clock.elapsed = 90.0 * 60.0;
        let late = e.urgency(0);
        assert!(early > 0.0, "perdiendo ya hay urgencia: {early}");
        assert!(late > early, "y crece con el tiempo: {late}");
        assert!(e.urgency(1) < 0.0, "el que gana va cómodo");
        assert!((-1.0..=1.0).contains(&late));
        let mut calm = engine(CompetitionRules::standard(), 88);
        calm.clock.elapsed = 90.0 * 60.0;
        assert_eq!(calm.urgency(0), 0.0, "empatado no hay urgencia");
    }

    /// Escena de la trampa: el equipo 0 ataca +x; el 1 defiende con su línea
    /// en x=80 (segundo último) y x=70, arquero en x=100. El pasador está en
    /// x=40 y un delantero rival espera en x=78, dos metros detrás de la línea.
    fn trap_scene(seed: u64, trap: bool) -> MatchEngine {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].position = rb_data::Position::Gk;
        e.teams[1].players[0].pos = Vec2::new(100.0, 34.0);
        e.teams[1].players[1].on_pitch = true;
        e.teams[1].players[1].position = rb_data::Position::Cb;
        e.teams[1].players[1].pos = Vec2::new(80.0, 34.0);
        e.teams[1].players[2].on_pitch = true;
        e.teams[1].players[2].position = rb_data::Position::Cb;
        e.teams[1].players[2].pos = Vec2::new(70.0, 30.0);
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(40.0, 34.0);
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].pos = Vec2::new(78.0, 34.0);
        e.ball.pos = Vec2::new(40.0, 34.0);
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        // Pase hacia adelante: la condición para que la trampa se intente.
        e.ball.velocity = Vec2::new(10.0, 0.0);
        e.set_instructions(
            1,
            TeamInstructions {
                offside_trap: trap,
                tackle_aggression: 90,
                pressing: PressingLevel::High,
                ..TacticalPreset::Balanced.instructions()
            },
        );
        e
    }

    #[test]
    fn offside_trap_steps_up_and_catches_the_runner() {
        let passer = PlayerRef { team: 0, player: 0 };
        let runner = PlayerRef { team: 0, player: 1 };
        let mut caught = 0;
        let mut broken = 0;
        for seed in 0..12u64 {
            let mut e = trap_scene(seed, true);
            let line_before = e.teams[1].players[1].pos.x;
            e.attempt_offside_trap(0);
            e.record_offside_snapshot(passer);
            let line_after = e.teams[1].players[1].pos.x;
            assert!(
                line_after <= line_before + 0.01,
                "semilla {seed}: la línea nunca retrocede"
            );
            let pending = e
                .offside_pending
                .as_ref()
                .map(|p| p.players.contains(&1))
                .unwrap_or(false);
            if pending {
                caught += 1;
                assert!(e.resolve_offside_touch(runner));
                assert_eq!(e.stats.offsides[0], 1);
                assert_eq!(e.stats.trap_offsides[1], 1, "el offside es obra de la trampa");
            } else {
                broken += 1;
                assert!(
                    e.trap_broken[1] > 0.0,
                    "semilla {seed}: sin paso coordinado la trampa queda rota"
                );
            }
        }
        assert!(caught > 0, "la trampa debe atrapar al corredor alguna vez");
        assert!(broken > 0, "y también fallar: el riesgo existe");
        // Sin trampa no hay paso ni offside: el corredor está habilitado.
        let mut e = trap_scene(0, false);
        let line = e.teams[1].players[1].pos.x;
        e.attempt_offside_trap(0);
        e.record_offside_snapshot(passer);
        assert_eq!(e.teams[1].players[1].pos.x, line);
        assert!(e.offside_pending.is_none());
        assert!(!e.resolve_offside_touch(runner));
        assert_eq!(e.stats.trap_offsides[1], 0);
    }

    #[test]
    fn defensive_line_instruction_raises_the_back_line() {
        let mut e = engine(CompetitionRules::standard(), 1001);
        let defenders: Vec<usize> = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .filter(|i| e.teams[0].players[*i].position.is_defender())
            .collect();
        assert!(!defenders.is_empty(), "hay defensores");
        // Posición media de la línea defensiva: promedio de x sobre los
        // defensores en cancha según la instrucción.
        let height = |e: &mut MatchEngine, line: u8| {
            e.set_instructions(
                0,
                TeamInstructions {
                    defensive_line: line,
                    ..TacticalPreset::Balanced.instructions()
                },
            );
            let total: f32 = defenders
                .iter()
                .map(|i| {
                    let player = &e.teams[0].players[*i];
                    e.tactical_base(0, player, false).x
                })
                .sum();
            total / defenders.len() as f32
        };
        let low = height(&mut e, 10);
        let medium = height(&mut e, 50);
        let high = height(&mut e, 90);
        assert!(
            low < medium && medium < high,
            "la línea debe subir con la instrucción: {low} {medium} {high}"
        );
        assert!(high - low > 6.0, "el rango debe notarse: {high} vs {low}");
    }

    #[test]
    fn width_instruction_spreads_the_block() {
        let mut e = engine(CompetitionRules::standard(), 1002);
        let spread = |e: &mut MatchEngine, width: u8| {
            e.set_instructions(
                0,
                TeamInstructions {
                    width,
                    ..TacticalPreset::Balanced.instructions()
                },
            );
            let indices = e.teams[0].on_pitch_indices();
            let total: f32 = indices
                .iter()
                .map(|i| {
                    let player = &e.teams[0].players[*i];
                    (e.tactical_base(0, player, true).y - geometry::PITCH_WIDTH / 2.0).abs()
                })
                .sum();
            total / indices.len() as f32
        };
        let narrow = spread(&mut e, 5);
        let wide = spread(&mut e, 95);
        assert!(
            wide > narrow + 1.5,
            "la amplitud debe separar las bandas: ancho {wide} vs estrecho {narrow}"
        );
    }

    #[test]
    fn man_marking_sticks_to_the_rival() {
        let mut e = engine(CompetitionRules::standard(), 1003);
        e.phase = MatchPhase::Playing;
        let defender = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .expect("hay jugadores");
        let rival = e.teams[1].on_pitch_indices()[1];
        e.teams[1].players[rival].pos = Vec2::new(60.0, 36.0);
        e.ball.pos = e.teams[1].players[rival].pos;
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: rival,
        });
        let distance_to_rival = |e: &mut MatchEngine, marking: MarkingScheme| {
            e.set_instructions(
                0,
                TeamInstructions {
                    marking,
                    ..TacticalPreset::Balanced.instructions()
                },
            );
            let target = e.compute_target(0, defender, None, Some(1));
            e.teams[1]
                .on_pitch()
                .map(|(_, p)| p.pos.distance(target))
                .fold(f32::MAX, f32::min)
        };
        let zonal = distance_to_rival(&mut e, MarkingScheme::Zonal);
        let man = distance_to_rival(&mut e, MarkingScheme::Man);
        assert!(
            man < zonal,
            "al hombre debe pegarse más al rival: hombre {man} vs zonal {zonal}"
        );
    }

    #[test]
    fn chasing_team_pushes_higher() {
        let mut e = engine(CompetitionRules::standard(), 89);
        let index = e.teams[0].on_pitch_indices()[0];
        e.teams[1].score = 1;
        e.clock.elapsed = 85.0 * 60.0;
        let chasing = {
            let player = &e.teams[0].players[index];
            e.tactical_base(0, player, true)
        };
        e.teams[1].score = 0;
        let level = {
            let player = &e.teams[0].players[index];
            e.tactical_base(0, player, true)
        };
        assert!(
            chasing.x > level.x + 2.0,
            "el que va perdiendo debe adelantarse: {chasing:?} vs {level:?}"
        );
    }

    #[test]
    fn slide_moves_the_player_and_ends() {
        let mut e = engine(CompetitionRules::standard(), 90);
        e.phase = MatchPhase::Playing;
        let index = e.teams[0].on_pitch_indices()[0];
        e.teams[0].players[index].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[index].slide_timer = 0.6;
        e.teams[0].players[index].slide_dir = Vec2::X;
        let start = e.teams[0].players[index].pos;
        for _ in 0..10 {
            e.move_players(1.0 / 60.0, 1.0 / 60.0);
        }
        let middle = e.teams[0].players[index].pos;
        assert!(middle.x > start.x, "la barrida avanza: {start:?} -> {middle:?}");
        // No puede cambiar de dirección mientras se desliza.
        e.teams[0].players[index].target = Vec2::new(50.0, 10.0);
        e.move_players(1.0 / 60.0, 1.0 / 60.0);
        assert!(e.teams[0].players[index].pos.y - middle.y < 0.5);
        // Al terminar la barrida vuelve a responder al objetivo.
        e.teams[0].players[index].slide_timer = 0.0;
        let before = e.teams[0].players[index].pos;
        for _ in 0..10 {
            e.move_players(1.0 / 60.0, 1.0 / 60.0);
        }
        assert!(
            e.teams[0].players[index].pos.y < before.y,
            "debe ir al objetivo"
        );
    }

    #[test]
    fn slide_timer_is_decremented_by_the_engine() {
        let mut e = engine(CompetitionRules::standard(), 92);
        e.phase = MatchPhase::Playing;
        let index = e.teams[0].on_pitch_indices()[0];
        e.teams[0].players[index].slide_timer = 0.3;
        e.step(1.0 / 60.0);
        assert!(e.teams[0].players[index].slide_timer < 0.3);
    }

    #[test]
    fn human_tackle_starts_a_slide() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 91);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        let ci = e.controlled_index().unwrap();
        e.apply_input(PlayerInput {
            tackle: true,
            move_dir: Vec2::new(1.0, 0.0),
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.teams[0].players[ci].slide_timer > 0.0);
        assert_eq!(e.teams[0].players[ci].slide_dir, Vec2::X);
    }

    // ------------------------------------------------------------------
    // Barridas con contacto real y faltas justificadas (Ley 12)
    // ------------------------------------------------------------------

    /// Escena de barrida: el equipo 0 barre al portador del equipo 1.
    /// Devuelve `(motor, índice del que barre, índice del portador)`.
    fn slide_contact_scene(seed: u64, from_behind: bool) -> (MatchEngine, usize, usize) {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.phase = MatchPhase::Playing;
        let slider = outfield_index(&e, 0);
        let carrier = outfield_index(&e, 1);
        // Nadie más cerca: los únicos cuerpos de la jugada son los dos.
        for t in 0..2 {
            for (i, p) in e.teams[t].players.iter_mut().enumerate() {
                if (t == 0 && i == slider) || (t == 1 && i == carrier) {
                    continue;
                }
                p.pos = Vec2::new(80.0 + i as f32, 4.0 + t as f32);
                p.vel = Vec2::ZERO;
            }
        }
        // El portador corre hacia el arco que defiende el equipo 0.
        let dir = e.teams[1].attacking_dir;
        e.teams[1].players[carrier].pos = geometry::CENTER;
        e.teams[1].players[carrier].vel = Vec2::new(dir * 4.0, 0.0);
        e.teams[1].players[carrier].facing = Vec2::new(dir, 0.0);
        e.teams[1].players[carrier].attributes.dribbling = 99;
        e.teams[1].players[carrier].attributes.ball_control = 99;
        // El que barre es débil: el quite falla y hay que juzgar la falta.
        let offset = if from_behind { -1.15 } else { 1.15 };
        e.teams[0].players[slider].pos = geometry::CENTER + Vec2::new(dir * offset, 0.0);
        e.teams[0].players[slider].vel = Vec2::new(dir * 9.0, 0.0);
        e.teams[0].players[slider].attributes.tackling = 5;
        e.teams[0].players[slider].attributes.defending = 5;
        let slide_dir = (e.teams[1].players[carrier].pos - e.teams[0].players[slider].pos)
            .normalized_or(Vec2::X);
        e.start_slide(0, slider, slide_dir, 0.5);
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: carrier,
        });
        e.ball.pos = e.teams[1].players[carrier].pos;
        (e, slider, carrier)
    }

    #[test]
    fn a_slide_that_reaches_the_rival_records_contact_and_a_foul() {
        let mut found = false;
        for seed in 0..20u64 {
            let (mut e, slider, carrier) = slide_contact_scene(seed, true);
            e.resolve_slide_body_contacts();
            if e.stats.contact_fouls[0] == 0 {
                continue;
            }
            found = true;
            // Métricas: barrida ejecutada, contacto y falta por contacto.
            assert_eq!(e.stats.slide_attempts[0], 1);
            assert!(e.stats.slide_contacts[0] >= 1);
            assert!(e.stats.contacts[0] >= 1);
            assert!(e.stats.fouls[0] >= 1);
            let contact = e.last_contact().expect("hay contacto registrado");
            assert!(contact.foul, "el contacto quedó marcado como falta");
            assert_eq!(contact.kind, crate::contact::ContactKind::Sliding);
            assert_eq!(contact.team, e.team_id(0));
            assert_eq!(contact.player, e.teams[0].players[slider].player_id);
            assert_eq!(contact.victim, e.teams[1].players[carrier].player_id);
            assert!(contact.intensity > 0.0);
            // El evento de contacto queda expuesto para la repetición.
            assert!(e.events().iter().any(|ev| matches!(
                ev.kind,
                MatchEventKind::PlayerContact { sliding: true, .. }
            )));
            assert!(e
                .contacts_near(contact.minute, 0.5)
                .iter()
                .any(|c| c.player == contact.player && c.victim == contact.victim));
            // Desde atrás y a toda velocidad: plancha temeraria, roja directa.
            assert!(
                e.card_log().iter().any(|c| c.card == CardKind::Red),
                "la plancha por detrás debe ser roja: {:?}",
                e.card_log()
            );
            break;
        }
        assert!(found, "ninguna barrida alcanzó y cobró falta en 20 semillas");
    }

    #[test]
    fn a_slide_contact_separates_the_bodies_instead_of_passing_through() {
        let (mut e, slider, carrier) = slide_contact_scene(11, false);
        // Rival sin balón justo delante de la barrida.
        e.ball.owner = None;
        e.ball.pos = Vec2::new(5.0, 5.0);
        e.teams[1].players[carrier].pos = Vec2::new(90.0, 10.0);
        let rival = e.teams[1]
            .on_pitch_indices()
            .into_iter()
            .find(|i| *i != carrier && !e.teams[1].players[*i].is_goalkeeper())
            .expect("hay otro rival");
        e.teams[1].players[rival].pos = e.teams[0].players[slider].pos + Vec2::new(0.4, 0.0);
        let before = e.teams[0].players[slider]
            .pos
            .distance(e.teams[1].players[rival].pos);
        assert!(before < crate::contact::SLIDE_CONTACT);
        e.resolve_slide_body_contacts();
        let after = e.teams[0].players[slider]
            .pos
            .distance(e.teams[1].players[rival].pos);
        assert!(
            after >= crate::contact::SLIDE_CONTACT - 0.01,
            "los cuerpos se atravesaron: {after}"
        );
        assert_eq!(e.stats.contacts[0], 1);
        assert_eq!(e.stats.slide_contacts[0], 1);
        assert_eq!(e.stats.fouls[0], 0, "sin balón no hay falta");
        assert!(e.last_contact().is_some());
    }

    #[test]
    fn a_slide_that_does_not_reach_calls_no_foul() {
        let (mut e, slider, carrier) = slide_contact_scene(9, true);
        // El portador se escapa: queda lejos del alcance del cuerpo.
        e.teams[1].players[carrier].pos =
            e.teams[0].players[slider].pos + Vec2::new(6.0, 0.0);
        e.ball.pos = e.teams[1].players[carrier].pos;
        let contacts = e.contacts().len();
        let fouls = e.stats.fouls[0];
        e.resolve_slide_body_contacts();
        assert_eq!(e.contacts().len(), contacts, "no hubo contacto");
        assert_eq!(e.stats.fouls[0], fouls, "sin contacto no hay falta");
        assert_eq!(e.stats.dangerous_plays[0], 0);
    }

    #[test]
    fn a_standing_tackle_without_contact_never_calls_a_foul() {
        let mut e = engine(CompetitionRules::standard(), 94);
        e.phase = MatchPhase::Playing;
        let carrier = outfield_index(&e, 0);
        let tackler = outfield_index(&e, 1);
        e.teams[0].players[carrier].pos = geometry::CENTER;
        // Dentro del alcance del quite (1.9 m) pero fuera del contacto (1.22 m).
        e.teams[1].players[tackler].pos = geometry::CENTER + Vec2::new(1.5, 0.0);
        for _ in 0..100 {
            e.teams[1].players[tackler].tackle_cooldown = 0.0;
            e.ball.owner = Some(PlayerRef {
                team: 0,
                player: carrier,
            });
            e.ball.pos = geometry::CENTER;
            e.try_tackle_committed(
                1,
                tackler,
                PlayerRef {
                    team: 0,
                    player: carrier,
                },
                true,
            );
        }
        assert_eq!(
            e.stats.fouls[1], 0,
            "sin contacto no se cobra falta: el árbitro no adivina"
        );
        assert_eq!(e.stats.contact_fouls[1], 0);
    }

    #[test]
    fn a_slide_stays_on_the_ground_while_it_runs() {
        let mut e = engine(CompetitionRules::standard(), 95);
        e.phase = MatchPhase::Playing;
        let index = outfield_index(&e, 0);
        // Sin rivales ni compañeros cerca: se mide la barrida sola.
        for t in 0..2 {
            for (i, p) in e.teams[t].players.iter_mut().enumerate() {
                if t == 0 && i == index {
                    continue;
                }
                p.pos = Vec2::new(5.0 + i as f32, 5.0 + t as f32);
                p.target = p.pos;
                p.vel = Vec2::ZERO;
            }
        }
        e.teams[0].players[index].pos = Vec2::new(40.0, 34.0);
        let start = e.teams[0].players[index].pos;
        e.start_slide(0, index, Vec2::X, 0.6);
        // Un segundo llamado no reinicia ni duplica la métrica.
        e.start_slide(0, index, Vec2::Y, 0.6);
        assert_eq!(e.stats.slide_attempts[0], 1);
        assert_eq!(
            e.teams[0].players[index].pose(),
            crate::player::PlayerPose::Slide
        );
        let dt = 1.0 / 60.0;
        let mut steps = 0;
        while e.teams[0].players[index].slide_timer > 0.0 && steps < 60 {
            e.teams[0].players[index].slide_timer =
                (e.teams[0].players[index].slide_timer - dt).max(0.0);
            e.move_players(dt, dt);
            steps += 1;
        }
        let end = e.teams[0].players[index].pos;
        assert!(steps >= 30, "la barrida dura lo que debe: {steps} pasos");
        assert!(
            end.x - start.x > 2.0,
            "se desplaza en el piso: {:.2} m",
            end.x - start.x
        );
        assert_eq!(e.teams[0].players[index].slide_timer, 0.0);
        assert_ne!(
            e.teams[0].players[index].pose(),
            crate::player::PlayerPose::Slide
        );
    }

    #[test]
    fn goalkeeper_rushes_out_for_a_loose_ball() {
        let mut e = engine(CompetitionRules::standard(), 93);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.ball.owner = None;
        e.ball.pos = Vec2::new(8.0, 34.0);
        e.ball.velocity = Vec2::ZERO;
        e.teams[0].players[gk].pos = Vec2::new(3.0, 34.0);
        for rival in e.teams[1].players.iter_mut() {
            rival.pos = Vec2::new(80.0, 34.0);
        }
        let target = e.compute_target(0, gk, None, None);
        assert!(
            target.distance(e.ball.pos) < 1.0,
            "el arquero debe salir al balón suelto: {target:?} vs {:?}",
            e.ball.pos
        );
    }

    #[test]
    fn goalkeeper_holds_position_when_a_rival_is_much_closer() {
        let mut e = engine(CompetitionRules::standard(), 94);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.ball.owner = None;
        e.ball.pos = Vec2::new(14.0, 34.0);
        e.ball.velocity = Vec2::ZERO;
        e.teams[0].players[gk].pos = Vec2::new(2.0, 34.0);
        // Un rival justo al lado del balón.
        e.teams[1].players[0].pos = Vec2::new(14.5, 34.0);
        let target = e.compute_target(0, gk, None, None);
        assert!(
            target.distance(e.ball.pos) > 2.0,
            "no debe regalar el arco: {target:?}"
        );
    }

    #[test]
    fn intercept_point_leads_a_moving_ball() {
        let mut e = engine(CompetitionRules::standard(), 95);
        e.phase = MatchPhase::Playing;
        e.ball.pos = Vec2::new(40.0, 34.0);
        e.ball.velocity = Vec2::new(15.0, 0.0);
        let chaser = Vec2::new(30.0, 34.0);
        let point = e.intercept_point(chaser, 7.0);
        assert!(
            point.x > e.ball.pos.x,
            "debe adelantarse al balón: {point:?} vs {:?}",
            e.ball.pos
        );
        // Un jugador rápido intercepta más cerca del balón que uno muy lento.
        let slow = e.intercept_point(chaser, 1.0);
        let fast = e.intercept_point(chaser, 9.0);
        assert!(
            fast.distance(e.ball.pos) <= slow.distance(e.ball.pos),
            "fast {fast:?} slow {slow:?}"
        );
    }

    #[test]
    fn intercept_point_with_still_ball_is_the_ball() {
        let mut e = engine(CompetitionRules::standard(), 96);
        e.ball.pos = Vec2::new(60.0, 20.0);
        e.ball.velocity = Vec2::ZERO;
        assert_eq!(e.intercept_point(Vec2::new(50.0, 20.0), 7.0), e.ball.pos);
    }

    #[test]
    fn substitution_keeps_the_tactical_slot() {
        let mut e = engine(CompetitionRules::standard(), 97);
        let out = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        let incoming = e.teams[0].bench_indices()[0];
        let expected_slot = e.teams[0].players[out].formation_slot;
        let out_id = e.teams[0].players[out].player_id;
        let in_id = e.teams[0].players[incoming].player_id;
        e.substitute(0, out_id, in_id).unwrap();
        assert_eq!(e.teams[0].players[incoming].formation_slot, expected_slot);
        // El que entró ocupa el mismo puesto en la cancha, no el del arquero.
        let base_in = {
            let player = &e.teams[0].players[incoming];
            e.teams[0].formation_base(player)
        };
        let base_out = Vec2::new(
            e.teams[0].formation.slots[expected_slot].x * geometry::PITCH_LENGTH,
            e.teams[0].formation.slots[expected_slot].y * geometry::PITCH_WIDTH,
        );
        assert!((base_in.x - base_out.x).abs() < 1e-3);
    }

    #[test]
    fn red_card_is_covered_by_a_teammate() {
        let mut e = engine(CompetitionRules::standard(), 98);
        e.phase = MatchPhase::Playing;
        let defender = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| e.teams[0].players[*i].position.is_defender())
            .expect("hay defensor en cancha");
        let slot = e.teams[0].players[defender].formation_slot;
        e.send_off(0, defender, CardReason::SeriousFoulPlay, true);
        assert!(e.teams[0].players[defender].sent_off);
        let covered = e.teams[0]
            .players
            .iter()
            .any(|p| p.on_pitch && !p.sent_off && p.formation_slot == slot);
        assert!(covered, "el slot del expulsado debe quedar cubierto");
    }

    #[test]
    fn half_time_recovers_stamina() {
        let mut e = engine(CompetitionRules::standard(), 100);
        e.set_time_scale(500.0);
        for player in e.teams[0].players.iter_mut() {
            player.stamina = 0.05;
        }
        // Avanzar hasta el entretiempo.
        let mut guard = 0;
        while e.clock.half == 1 && guard < 200_000 {
            e.step(1.0 / 60.0);
            guard += 1;
        }
        assert_eq!(e.clock.half, 2, "debe haber pasado el entretiempo");
        assert!(
            e.teams[0].players.iter().all(|p| p.stamina >= 0.15),
            "el descanso debe recuperar energía"
        );
    }
    #[test]
    fn free_kick_forms_a_wall() {
        let mut e = engine(CompetitionRules::standard(), 101);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(70.0, 34.0));
        e.execute_restart();
        let ball = e.ball.pos;
        let goal = geometry::goal_center(GoalSide::Right);
        let to_goal = (goal - ball).normalized_or(Vec2::X);
        let wall = e.teams[1]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .filter(|p| {
                let along = (p.pos - ball).dot(to_goal);
                along > 7.0 && along < 11.0
            })
            .count();
        assert!(wall >= 3, "la barrera debe tener al menos 3 jugadores, hay {wall}");
    }

    #[test]
    fn keeper_covers_the_far_post_on_a_free_kick() {
        let mut e = engine(CompetitionRules::standard(), 103);
        e.set_human_team(Some(0));
        let gk = e.teams[1].goalkeeper_index().unwrap();
        let goal = geometry::goal_center(GoalSide::Right);
        // Tiro libre del equipo 0 sobre el arco derecho, centrado.
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(70.0, 34.0));
        // La barrera cubre el palo cercano (arriba del centro) y el arquero se
        // para en el palo lejano, no en el centro del arco.
        assert!(
            e.teams[1].players[gk].pos.y < goal.y,
            "arquero al palo lejano: {:?}",
            e.teams[1].players[gk].pos
        );
        e.execute_restart();
        let target = e.keeper_target(1, gk);
        assert!(target.y < goal.y, "sostiene la cobertura: {target:?}");
    }

    #[test]
    fn advantage_keeps_play_for_the_fouled_team() {
        let mut e = engine(CompetitionRules::standard(), 102);
        e.teams[1].tactics.tempo = 100;
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        assert!(e.advantage_applies(0, false, 0.1));
        assert!(!e.advantage_applies(0, true, 0.1), "en el área no hay ventaja");
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        assert!(!e.advantage_applies(0, false, 0.1), "si el infractor tiene el balón no hay ventaja");
        e.teams[1].tactics.tempo = 0;
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        assert!(!e.advantage_applies(0, false, 0.1), "sin ritmo no se arriesga");
    }

    #[test]
    fn marking_prefers_a_runner() {
        let mut e = engine(CompetitionRules::standard(), 103);
        e.phase = MatchPhase::Playing;
        let base = Vec2::new(50.0, 34.0);
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(51.0, 34.0);
        e.teams[1].players[0].run_timer = 0.0;
        e.teams[1].players[1].on_pitch = true;
        e.teams[1].players[1].pos = Vec2::new(54.0, 34.0);
        e.teams[1].players[1].run_timer = 1.0;
        let runner_id = e.teams[1].players[1].player_id;
        let marker = e.teams[0].on_pitch_indices()[0];
        let target = e.marking_target(0, marker, base).expect("hay objetivo");
        assert_eq!(target.player_id, runner_id, "debe marcar al que se desmarca");
    }

    // ------------------------------------------------------------------
    // Goles y línea de fondo
    // ------------------------------------------------------------------

    fn outfield_index(e: &MatchEngine, team: usize) -> usize {
        e.teams[team]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[team].players[*i].is_goalkeeper())
            .expect("hay jugador de campo")
    }

    #[test]
    fn a_shot_into_the_goal_scores_even_with_the_keeper_far_away() {
        for seed in 0..10u64 {
            let mut e = engine(CompetitionRules::standard(), seed);
            e.phase = MatchPhase::Playing;
            // Arquero fuera de la jugada: no hay atajada posible.
            let gk = e.teams[1].goalkeeper_index().unwrap();
            e.teams[1].players[gk].pos = Vec2::new(60.0, 10.0);
            let shooter = outfield_index(&e, 0);
            let owner = PlayerRef {
                team: 0,
                player: shooter,
            };
            // Remate desde el área (x > 105 - 16.5).
            e.teams[0].players[shooter].pos = Vec2::new(100.0, 34.0);
            e.teams[0].players[shooter].facing = Vec2::X;
            e.ball.owner = Some(owner);
            e.ball.pos = Vec2::new(100.5, 34.0);
            e.shoot(owner, 5.0);
            for _ in 0..60 {
                e.fixed_update();
                if e.teams[0].score + e.teams[1].score > 0 {
                    break;
                }
            }
            assert_eq!(e.teams[0].score, 1, "semilla {seed}: el remate debe ser gol");
            assert_eq!(e.teams[1].score, 0, "semilla {seed}: no es gol en contra");
            assert!(
                !e.events()
                    .iter()
                    .any(|ev| matches!(ev.kind, MatchEventKind::Save { .. })),
                "semilla {seed}: no puede haber atajada después de la línea"
            );
            assert!(
                matches!(e.phase, MatchPhase::Kickoff { .. }),
                "semilla {seed}: el gol se reanuda con saque inicial"
            );
        }
    }

    #[test]
    fn carrying_the_ball_over_the_line_scores() {
        let mut e = engine(CompetitionRules::standard(), 42);
        e.phase = MatchPhase::Playing;
        e.set_human_team(Some(0));
        let ci = e.controlled_index().unwrap();
        e.teams[0].players[ci].pos = Vec2::new(geometry::PITCH_LENGTH - 0.3, 34.0);
        e.teams[0].players[ci].facing = Vec2::X;
        e.teams[0].players[ci].target = Vec2::new(geometry::PITCH_LENGTH, 34.0);
        e.teams[0].players[ci].vel = Vec2::ZERO;
        // El arquero rival lejos: la jugada es sobre la línea, no sobre él.
        let gk = e.teams[1].goalkeeper_index().unwrap();
        e.teams[1].players[gk].pos = Vec2::new(95.0, 10.0);
        e.give_ball_to(0, ci);
        e.fixed_update();
        assert_eq!(e.teams[0].score, 1, "entrar con la pelota al arco es gol");
        assert_eq!(e.teams[1].score, 0);
        assert!(
            matches!(e.phase, MatchPhase::Kickoff { .. }),
            "no debe devolverse el balón al arquero: {:?}",
            e.restart_kind
        );
    }

    #[test]
    fn the_goalkeeper_still_saves_a_shot_aimed_at_him() {
        for seed in 0..5u64 {
            let mut e = engine(CompetitionRules::standard(), seed);
            e.phase = MatchPhase::Playing;
            let shooter = outfield_index(&e, 0);
            let owner = PlayerRef {
                team: 0,
                player: shooter,
            };
            e.teams[0].players[shooter].pos = Vec2::new(95.0, 34.0);
            e.teams[0].players[shooter].facing = Vec2::X;
            e.ball.owner = Some(owner);
            e.ball.pos = Vec2::new(95.5, 34.0);
            e.shoot(owner, 10.0);
            for _ in 0..90 {
                e.fixed_update();
                if e.teams[0].score + e.teams[1].score > 0 {
                    break;
                }
            }
            assert_eq!(
                e.teams[0].score + e.teams[1].score,
                0,
                "semilla {seed}: un remate al centro debe atajarse"
            );
            assert!(
                e.stats.saves[1] >= 1,
                "semilla {seed}: debe registrarse la atajada"
            );
        }
    }

    #[test]
    fn a_ball_outside_the_mouth_is_not_a_goal() {
        // Último toque del que ataca: saque de arco.
        let mut e = engine(CompetitionRules::standard(), 60);
        e.phase = MatchPhase::Playing;
        let attacker = outfield_index(&e, 0);
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.2, 10.0);
        e.ball.height = 0.2;
        e.ball.last_touch = Some(PlayerRef {
            team: 0,
            player: attacker,
        });
        assert!(e.check_ball_rules());
        assert_eq!(e.teams[0].score + e.teams[1].score, 0);
        assert_eq!(e.restart_kind, RestartKind::GoalKick);

        // Último toque del que defiende: córner.
        let mut e = engine(CompetitionRules::standard(), 61);
        e.phase = MatchPhase::Playing;
        let defender = outfield_index(&e, 1);
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.2, 10.0);
        e.ball.height = 0.2;
        e.ball.last_touch = Some(PlayerRef {
            team: 1,
            player: defender,
        });
        assert!(e.check_ball_rules());
        assert_eq!(e.teams[0].score + e.teams[1].score, 0);
        assert_eq!(e.restart_kind, RestartKind::Corner);
    }

    #[test]
    fn a_keeper_last_touch_over_his_own_line_is_a_corner_for_the_rival() {
        let mut e = engine(CompetitionRules::standard(), 224);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.ball.owner = None;
        e.ball.pos = Vec2::new(-0.2, 10.0);
        e.ball.height = 0.2;
        e.ball.last_touch = Some(PlayerRef {
            team: 0,
            player: gk,
        });
        assert!(e.check_ball_rules());
        assert_eq!(e.restart_kind, RestartKind::Corner);
        assert_eq!(e.restart_team, 1, "el córner es del rival del arquero");
    }

    #[test]
    fn a_rival_touch_after_a_bad_keeper_kick_decides_the_restart() {
        let mut e = engine(CompetitionRules::standard(), 225);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        let rival = outfield_index(&e, 1);
        // El arquero saca mal: la pelota le queda al rival.
        e.teams[0].players[gk].pos = Vec2::new(5.0, 34.0);
        e.give_ball_to(0, gk);
        e.teams[1].players[rival].pos = Vec2::new(30.0, 20.0);
        e.ball.kick(
            Vec2::new(18.0, -6.0),
            0.0,
            PlayerRef {
                team: 0,
                player: gk,
            },
        );
        e.ball.pos = e.teams[1].players[rival].pos;
        e.ball.velocity = Vec2::ZERO;
        e.update_possession();
        assert_eq!(
            e.ball.last_touch.map(|touch| touch.team),
            Some(1),
            "el toque del rival reemplaza al del arquero"
        );
        // La pelota sale por la línea de fondo del arco que defiende el
        // arquero: el último toque fue del atacante, así que es saque de arco.
        e.ball.owner = None;
        e.ball.pos = Vec2::new(-0.2, 10.0);
        assert!(e.check_ball_rules());
        assert_eq!(
            e.restart_kind,
            RestartKind::GoalKick,
            "no es córner: el último toque no fue del arquero"
        );
        assert_eq!(e.restart_team, 0);
    }

    #[test]
    fn a_keeper_parry_is_not_a_corner_until_the_ball_goes_out() {
        let mut checked = false;
        for seed in 0..40u64 {
            let mut e = engine(CompetitionRules::standard(), seed);
            e.phase = MatchPhase::Playing;
            let shooter = outfield_index(&e, 0);
            let owner = PlayerRef {
                team: 0,
                player: shooter,
            };
            e.teams[0].players[shooter].pos = Vec2::new(95.0, 34.0);
            e.teams[0].players[shooter].facing = Vec2::X;
            e.ball.owner = Some(owner);
            e.ball.pos = Vec2::new(95.5, 34.0);
            e.shoot(owner, 10.0);
            for _ in 0..90 {
                let parries = e.stats.keeper_parries[1];
                let events = e.events().len();
                e.fixed_update();
                if e.stats.keeper_parries[1] > parries {
                    // El despeje acaba de ocurrir: el balón sigue en juego y el
                    // reinicio no puede ser un córner regalado.
                    assert!(
                        !e.events()[events..]
                            .iter()
                            .any(|ev| matches!(ev.kind, MatchEventKind::Corner { .. })),
                        "semilla {seed}: córner sin que el balón salga"
                    );
                    // El despeje tampoco lo deja de espaldas a la cancha.
                    let gk = e.teams[1].goalkeeper_index().unwrap();
                    let side = e.defending_goal_side(1);
                    let to_field = (e.teams[1].players[gk].pos - geometry::goal_center(side))
                        .normalized_or(Vec2::new(e.teams[1].attacking_dir, 0.0));
                    assert!(
                        e.teams[1].players[gk].facing.dot(to_field) >= 0.0,
                        "semilla {seed}: el arquero queda de espaldas"
                    );
                    checked = true;
                    break;
                }
            }
            if checked {
                break;
            }
        }
        assert!(checked, "alguna semilla debe producir un despeje del arquero");
    }

    #[test]
    fn the_goalkeeper_holding_the_ball_never_scores_an_own_goal() {
        let mut e = engine(CompetitionRules::standard(), 62);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[1].goalkeeper_index().unwrap();
        e.teams[1].players[gk].pos = Vec2::new(geometry::PITCH_LENGTH, 34.0);
        e.teams[1].players[gk].facing = Vec2::X; // mirando hacia afuera
        e.give_ball_to(1, gk);
        e.update_possession();
        assert!(
            e.ball.pos.x <= geometry::PITCH_LENGTH,
            "el balón en manos del arquero queda en cancha: {:?}",
            e.ball.pos
        );
        assert!(!e.check_ball_rules(), "no hay gol en contra del arquero");
        assert_eq!(e.teams[0].score + e.teams[1].score, 0);
    }

    // ------------------------------------------------------------------
    // IA, dificultad y jugabilidad
    // ------------------------------------------------------------------

    /// Pasos hasta que la IA del rival le saca la pelota a un portador quieto.
    fn dispossession_steps(difficulty: Difficulty, seed: u64) -> u32 {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.set_human_team(Some(0));
        e.set_difficulty(difficulty);
        e.phase = MatchPhase::Playing;
        let ci = e.controlled_index().unwrap();
        e.teams[0].players[ci].pos = geometry::CENTER;
        e.teams[0].players[ci].facing = Vec2::X;
        e.give_ball_to(0, ci);
        for step in 0..900 {
            e.step(1.0 / 60.0);
            if e.ball.owner.map(|o| o.team) == Some(1) {
                return step;
            }
        }
        900
    }

    #[test]
    fn difficulty_scales_defensive_pressure() {
        let average = |difficulty: Difficulty| {
            // La métrica es ruidosa (una posesión puede durar hasta el tope de
            // 900 pasos): con pocas semillas la media de Beginner y Regular se
            // cruza por azar. Cien semillas estabilizan la tendencia.
            let seeds = 100;
            let total: u32 = (0..seeds).map(|s| dispossession_steps(difficulty, s)).sum();
            total / seeds as u32
        };
        let beginner = average(Difficulty::Beginner);
        let regular = average(Difficulty::Regular);
        let superstar = average(Difficulty::Superstar);
        assert!(
            beginner > regular && regular > superstar,
            "la presión debe crecer con la dificultad: {beginner} / {regular} / {superstar}"
        );
        assert!(
            beginner as f32 > superstar as f32 * 1.3,
            "la diferencia debe notarse: {beginner} vs {superstar}"
        );
    }

    /// Desvío lateral medio de un pase largo (radianes): mide la precisión.
    fn pass_deviation(difficulty: Difficulty) -> f32 {
        let trials = 160;
        let mut total = 0.0;
        for seed in 0..trials {
            let mut e = engine(CompetitionRules::standard(), 300 + seed as u64);
            e.set_difficulty(difficulty);
            e.phase = MatchPhase::Playing;
            let passer = outfield_index(&e, 1);
            let from = Vec2::new(40.0, 34.0);
            e.teams[1].players[passer].pos = from;
            let target = Vec2::new(90.0, 34.0);
            let owner = PlayerRef {
                team: 1,
                player: passer,
            };
            e.kick_ball(owner, target, 18.0, 0.0, true, None);
            let ideal = (target - from).normalized_or(Vec2::X);
            let actual = e.ball.velocity.normalized_or(Vec2::X);
            total += (actual - ideal).length();
        }
        total / trials as f32
    }

    #[test]
    fn difficulty_scales_pass_accuracy() {
        let beginner = pass_deviation(Difficulty::Beginner);
        let professional = pass_deviation(Difficulty::Professional);
        let superstar = pass_deviation(Difficulty::Superstar);
        assert!(
            beginner > professional && professional > superstar,
            "el error de pase debe bajar con la dificultad: {beginner} / {professional} / {superstar}"
        );
        assert!(beginner > superstar * 1.8, "{beginner} vs {superstar}");
    }

    /// Porcentaje de atajadas/embolsadas de un remate que pasa cerca del arquero.
    fn keeper_claim_rate(difficulty: Difficulty) -> f32 {
        let trials = 80;
        let mut claimed = 0;
        for seed in 0..trials {
            let mut e = engine(CompetitionRules::standard(), 500 + seed as u64);
            e.set_difficulty(difficulty);
            e.phase = MatchPhase::Playing;
            let gk = e.teams[1].goalkeeper_index().unwrap();
            e.teams[1].players[gk].pos = Vec2::new(103.5, 34.0);
            let rival = outfield_index(&e, 0);
            e.teams[0].players[rival].pos = Vec2::new(102.0, 34.0);
            e.ball.owner = Some(PlayerRef {
                team: 0,
                player: rival,
            });
            e.ball.pos = e.teams[0].players[rival].pos;
            for _ in 0..6 {
                e.check_goalkeeper_save(1.0 / 60.0);
                if e.ball.owner.map(|o| o.team) == Some(1) {
                    claimed += 1;
                    break;
                }
            }
        }
        claimed as f32 / trials as f32
    }

    #[test]
    fn difficulty_scales_goalkeeper_ability() {
        let beginner = keeper_claim_rate(Difficulty::Beginner);
        let superstar = keeper_claim_rate(Difficulty::Superstar);
        assert!(
            superstar > beginner + 0.15,
            "el arquero debe achicar más en difícil: {beginner} vs {superstar}"
        );
    }

    #[test]
    fn goalkeeper_holds_briefly_then_releases_the_ball() {
        let mut e = engine(CompetitionRules::standard(), 120);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        let keeper = PlayerRef { team: 0, player: gk };
        e.give_ball_to(0, gk);
        let mut held = 0;
        for step in 0..600 {
            e.step(1.0 / 60.0);
            if e.ball.owner != Some(keeper) {
                held = step;
                break;
            }
        }
        // Retiene la pelota un instante (no la suelta al toque) pero la saca
        // antes del tope legal de 8 s (Ley 12.2): sin presión puede
        // conservarla más que antes.
        assert!(held >= 60, "el arquero debía retener: soltó a los {held} pasos");
        assert!(held < 480, "el arquero debía sacar: soltó a los {held} pasos");
        assert!(
            e.stats.keeper_hold_time[0] > 0.8,
            "la métrica de retención lo registra: {}",
            e.stats.keeper_hold_time[0]
        );
    }

    /// Escena de carga contra el arquero que tiene el balón en las manos.
    fn keeper_challenge_scene(seed: u64) -> (MatchEngine, usize, usize) {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.phase = MatchPhase::Playing;
        let keeper_team = 0;
        let rival_team = 1;
        let keeper = e.teams[keeper_team].goalkeeper_index().expect("arquero");
        let challenger = outfield_index(&e, rival_team);
        e.teams[keeper_team].players[keeper].pos = Vec2::new(5.5, 34.0);
        e.teams[rival_team].players[challenger].pos = Vec2::new(6.4, 34.0);
        e.teams[rival_team].players[challenger].vel = Vec2::new(-4.0, 0.0);
        e.teams[rival_team].players[challenger].tackle_cooldown = 0.0;
        e.ball.owner = Some(PlayerRef {
            team: keeper_team,
            player: keeper,
        });
        e.ball.pos = e.teams[keeper_team].players[keeper].pos;
        e.keeper_holding_hands[keeper_team] = true;
        (e, keeper_team, challenger)
    }

    #[test]
    fn challenging_the_keeper_holding_the_ball_is_a_foul_and_a_yellow() {
        let (mut e, keeper_team, challenger) = keeper_challenge_scene(1300);
        let rival_team = 1 - keeper_team;
        let owner = e.ball.owner.expect("el arquero tiene el balón");
        e.try_tackle_committed(rival_team, challenger, owner, true);

        assert_eq!(e.stats.keeper_challenges[rival_team], 1);
        assert_eq!(e.stats.fouls[rival_team], 1);
        assert_eq!(e.teams[rival_team].players[challenger].yellow_cards, 1);
        assert!(!e.teams[rival_team].players[challenger].sent_off);
        // El arquero no perdió la pelota: reanuda su equipo.
        assert!(
            matches!(
                e.phase,
                MatchPhase::Restart {
                    kind: RestartKind::FreeKick,
                    team,
                } if team == keeper_team
            ),
            "debía quedar tiro libre para el equipo del arquero: {:?}",
            e.phase
        );
        // Y la infracción queda registrada para anular un gol inmediato.
        assert!(e.last_infraction.is_some());
    }

    #[test]
    fn a_violent_slide_on_the_keeper_is_a_red_card() {
        let (mut e, keeper_team, challenger) = keeper_challenge_scene(1301);
        let rival_team = 1 - keeper_team;
        e.teams[rival_team].players[challenger].slide_timer = 0.5;
        e.teams[rival_team].players[challenger].vel = Vec2::new(-9.0, 0.0);
        let owner = e.ball.owner.expect("el arquero tiene el balón");
        e.try_tackle_committed(rival_team, challenger, owner, true);

        assert!(e.teams[rival_team].players[challenger].sent_off, "roja directa");
        assert_eq!(e.stats.red_cards[rival_team], 1);
        assert_eq!(e.stats.keeper_challenges[rival_team], 1);
    }

    #[test]
    fn a_goal_right_after_challenging_the_keeper_is_disallowed() {
        let (mut e, keeper_team, challenger) = keeper_challenge_scene(1302);
        let rival_team = 1 - keeper_team;
        let owner = e.ball.owner.expect("el arquero tiene el balón");
        e.try_tackle_committed(rival_team, challenger, owner, true);
        // Aun si el balón entrara en el arco rival tras la carga, el gol del
        // infractor no vale: la infracción previa lo anula (Leyes 10 y 12).
        e.ball.owner = Some(PlayerRef {
            team: rival_team,
            player: challenger,
        });
        e.ball.last_touch = Some(PlayerRef {
            team: rival_team,
            player: challenger,
        });
        let side = e.defending_goal_side(keeper_team);
        let before = e.teams[rival_team].score;
        e.score_goal(side);
        assert_eq!(
            e.teams[rival_team].score, before,
            "el gol tras la carga debe anularse"
        );
    }

    #[test]
    fn human_goalkeeper_has_a_real_decision_window_before_the_corner() {
        let mut e = engine(CompetitionRules::standard(), 121);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        if let Some(human) = e.humans[0].as_mut() {
            human.controlled = Some(gk);
        }
        e.give_ball_to(0, gk);
        // La ventana humana no se ejecuta sola de inmediato: a los 2.5 s sigue
        // en sus manos, a diferencia del saque automático de la IA (1.4 s).
        for _ in 0..150 {
            e.step(1.0 / 60.0);
        }
        assert_eq!(
            e.ball.owner,
            Some(PlayerRef { team: 0, player: gk }),
            "la ventana del arquero humano es más larga que la de la IA"
        );
        // A los 8 s sin soltarla, la Ley 12.2 da córner al rival.
        for _ in 0..400 {
            e.step(1.0 / 60.0);
            if e.ball.owner != Some(PlayerRef { team: 0, player: gk }) {
                break;
            }
        }
        assert_eq!(e.restart_kind, RestartKind::Corner);
        assert_eq!(e.restart_team, 1, "el córner es del rival del arquero");
    }

    #[test]
    fn a_keeper_holding_the_ball_more_than_eight_seconds_gives_a_corner() {
        let mut e = engine(CompetitionRules::standard(), 125);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        if let Some(human) = e.humans[0].as_mut() {
            human.controlled = Some(gk);
        }
        e.teams[0].players[gk].pos = Vec2::new(5.0, 34.0);
        e.give_ball_to(0, gk);
        e.keeper_hold[0] = 7.9;
        e.update_keeper_hold(0.05);
        assert_eq!(
            e.ball.owner,
            Some(PlayerRef { team: 0, player: gk }),
            "a los 7.95 s todavía puede retenerla"
        );
        e.update_keeper_hold(0.1);
        assert_eq!(e.restart_kind, RestartKind::Corner);
        assert_eq!(e.restart_team, 1);
        assert_eq!(e.stats.corners[1], 1);
        // Con los pies no hay límite de retención con las manos.
        let mut e = engine(CompetitionRules::standard(), 126);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.give_ball_to(0, gk);
        e.keeper_holding_hands[0] = false;
        e.keeper_hold[0] = 7.9;
        e.update_keeper_hold(0.2);
        assert_eq!(e.keeper_hold[0], 0.0, "con los pies no cuenta");
        // Si la suelta antes, no hay sanción.
        let mut e = engine(CompetitionRules::standard(), 127);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.give_ball_to(0, gk);
        e.keeper_hold[0] = 5.0;
        e.ball.owner = None;
        e.update_keeper_hold(0.2);
        assert_eq!(e.keeper_hold[0], 0.0);
    }

    #[test]
    fn keeper_with_the_ball_faces_the_field() {
        let mut e = engine(CompetitionRules::standard(), 320);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(1.0, 34.0);
        // Estirada hacia su propio arco: el caso raro que dejaba al arquero
        // de espaldas a la cancha.
        e.claim_ball_with_hands(0, gk, Vec2::new(-1.0, 0.0));
        let facing = e.teams[0].players[gk].facing;
        assert!(
            facing.x > 0.2,
            "tras atajar debe mirar a la cancha, no a su arco: {facing:?}"
        );
        // El objetivo de la IA tampoco lo manda hacia atrás: sale jugando.
        let target = e.keeper_target(0, gk);
        assert!(
            target.x > e.teams[0].players[gk].pos.x,
            "el arquero con el balón sale hacia el campo: {target:?}"
        );
        assert!(geometry::in_penalty_area(
            target,
            e.defending_goal_side(0)
        ));
        // Y el balón queda delante del pecho, no entre el arquero y su arco.
        e.update_possession();
        assert!(e.ball.pos.x > e.teams[0].players[gk].pos.x);
        // El cuerpo sigue mirando a la cancha paso a paso.
        for _ in 0..30 {
            e.fixed_update();
        }
        assert!(e.teams[0].players[gk].facing.x > 0.0);
    }

    #[test]
    fn keeper_ai_rolls_the_ball_before_leaving_the_area() {
        let mut e = engine(CompetitionRules::standard(), 321);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        // A un metro del borde del área y corriendo hacia el campo (y el borde).
        e.teams[0].players[gk].pos = Vec2::new(15.5, 34.0);
        e.teams[0].players[gk].vel = Vec2::new(5.0, 0.0);
        e.give_ball_to(0, gk);
        e.update_keeper_hold(0.1);
        assert!(
            e.ball.owner.is_none(),
            "la IA suelta el balón antes de salir del área"
        );
        assert!(e.keeper_release[0] > 0.0, "queda la ventana de Ley 12");
        assert!(
            !e.events()
                .iter()
                .any(|ev| matches!(ev.kind, MatchEventKind::Handball { .. })),
            "no debe cometer mano"
        );
    }

    #[test]
    fn a_keeper_carrying_the_ball_outside_the_area_is_a_handball() {
        let mut e = engine(CompetitionRules::standard(), 322);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        // Ya fuera del área con el balón en las manos: la regla se cobra.
        e.teams[0].players[gk].pos = Vec2::new(18.0, 34.0);
        e.give_ball_to(0, gk);
        e.update_keeper_hold(0.1);
        assert!(
            e.events()
                .iter()
                .any(|ev| matches!(ev.kind, MatchEventKind::Handball { .. })),
            "mano del arquero fuera del área"
        );
        assert!(matches!(
            e.phase,
            MatchPhase::Restart {
                kind: RestartKind::FreeKick,
                ..
            }
        ));
        assert!(
            e.card_log()
                .iter()
                .any(|card| card.reason == CardReason::Handball),
            "la mano se explica con su tarjeta"
        );
    }

    #[test]
    fn keeper_actions_expose_the_release_option() {
        let mut e = engine(CompetitionRules::standard(), 323);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.give_ball_to(0, gk);
        e.teams[0].players[gk].pos = Vec2::new(5.0, 34.0);
        let options = e.keeper_action_options();
        let roll = options
            .iter()
            .find(|option| option.action == KeeperAction::Roll)
            .expect("soltar el balón es una opción");
        assert!(roll.available);
        assert_eq!(roll.label, "Soltar el balón al piso");
        assert!(options
            .iter()
            .any(|option| option.action == KeeperAction::ThrowShort && option.available));
        // Fuera del área se puede soltar el balón, pero no sacar con la mano.
        e.teams[0].players[gk].pos = Vec2::new(18.0, 34.0);
        let options = e.keeper_action_options();
        assert!(options
            .iter()
            .any(|option| option.action == KeeperAction::Roll && option.available));
        assert!(!options
            .iter()
            .any(|option| option.action == KeeperAction::ThrowShort && option.available));
        // Sin arquero con el balón no hay opciones.
        e.ball.owner = None;
        assert!(e.keeper_action_options().is_empty());
    }

    #[test]
    fn human_keeper_keeps_the_decision_to_release() {
        let mut e = engine(CompetitionRules::standard(), 324);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        let id = e.player_id(0, gk);
        assert!(
            e.set_human_slot(0, 0, Some(id)),
            "el humano controla al arquero"
        );
        // Pegado a la línea y corriendo hacia afuera: la IA soltaría, el humano
        // conserva la decisión (tiene la acción "soltar el balón" a mano).
        e.teams[0].players[gk].pos = Vec2::new(15.5, 34.0);
        e.teams[0].players[gk].vel = Vec2::new(5.0, 0.0);
        e.give_ball_to(0, gk);
        e.update_keeper_hold(0.1);
        assert_eq!(
            e.ball.owner,
            Some(PlayerRef {
                team: 0,
                player: gk
            }),
            "la IA no decide por el humano"
        );
        assert!(e.keeper_release[0] <= 0.0);
    }

    #[test]
    fn keeper_ai_releases_even_without_speed_when_pinned_to_the_line() {
        let mut e = engine(CompetitionRules::standard(), 325);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        // Quieto a 60 cm del borde del área: la IA no espera a cruzarla.
        e.teams[0].players[gk].pos = Vec2::new(15.9, 34.0);
        e.teams[0].players[gk].vel = Vec2::ZERO;
        e.give_ball_to(0, gk);
        e.update_keeper_hold(0.1);
        assert!(e.ball.owner.is_none(), "suelta el balón antes de la línea");
        assert!(e.keeper_release[0] > 0.0);
    }

    #[test]
    fn keeper_releasing_prevents_the_handball_when_he_crosses_the_line() {
        let mut e = engine(CompetitionRules::standard(), 326);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(15.5, 34.0);
        e.teams[0].players[gk].vel = Vec2::new(5.0, 0.0);
        e.give_ball_to(0, gk);
        e.update_keeper_hold(0.1);
        assert!(e.ball.owner.is_none());
        // Con la pelota ya en el piso cruza la línea: no hay mano que cobrar.
        e.teams[0].players[gk].pos = Vec2::new(18.0, 34.0);
        for _ in 0..10 {
            e.fixed_update();
        }
        assert!(
            !e.events()
                .iter()
                .any(|ev| matches!(ev.kind, MatchEventKind::Handball { .. })),
            "soltar el balón antes de salir evita la mano"
        );
    }

    #[test]
    fn keeper_facing_is_corrected_toward_the_field() {
        let mut e = engine(CompetitionRules::standard(), 327);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        // Arco izquierdo: la cancha queda hacia +x.
        e.teams[0].players[gk].pos = Vec2::new(3.0, 34.0);
        let facing = e.keeper_field_facing(0, gk, Vec2::new(-1.0, 0.0));
        assert!(facing.x > 0.0, "nunca de espaldas: {facing:?}");
        // Un gesto que ya mira a la cancha no se cambia.
        assert_eq!(e.keeper_field_facing(0, gk, Vec2::X), Vec2::X);
        // Un gesto hacia atrás y al costado se abre hacia la cancha sin perder
        // el costado (no es un tirón de 180°).
        let mixed = e.keeper_field_facing(0, gk, Vec2::new(-0.3, 1.0));
        assert!(mixed.x > 0.0 && mixed.y > 0.0, "{mixed:?}");
    }

    #[test]
    fn a_keeper_dive_towards_his_goal_still_faces_the_field() {
        let mut e = engine(CompetitionRules::standard(), 328);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(2.0, 34.0);
        // El balón pasa por detrás de él, pegado a su arco.
        e.commit_keeper_dive(0, gk, Vec2::new(0.5, 34.5));
        let facing = e.teams[0].players[gk].facing;
        assert!(facing.x > 0.0, "la estirada no lo deja de espaldas: {facing:?}");
        assert!(e.teams[0].players[gk].dive_timer > 0.0);
    }

    #[test]
    fn human_goal_kick_enters_the_decision_window_and_does_not_fire_itself() {
        let mut e = engine(CompetitionRules::standard(), 122);
        e.set_human_team(Some(0));
        e.set_time_scale(1.0);
        e.begin_restart(RestartKind::GoalKick, 0, Vec2::new(5.5, 34.0));
        // El reinicio pasa por la fase de espera y entra a la ventana humana.
        let mut entered = false;
        for _ in 0..180 {
            e.fixed_update();
            if e.set_piece_state().is_some() {
                entered = true;
                break;
            }
        }
        assert!(entered, "el saque de arco humano debe abrir la ventana");
        let (_, _, timer) = e.set_piece_state().unwrap();
        assert!(
            timer > e.set_piece_decision_seconds() - 1.0,
            "la ventana arranca casi entera: {timer}"
        );
        // Sin entrada, la pelota no se juega: la ventana sigue abierta.
        for _ in 0..30 {
            e.fixed_update();
        }
        assert!(e.set_piece_state().is_some(), "no debe ejecutarse solo");
        // Dirección y potencia elegidas por el humano.
        e.apply_input(PlayerInput {
            move_dir: Vec2::Y,
            shot_power: 0.9,
            shoot: true,
            ..Default::default()
        });
        e.fixed_update();
        assert!(e.set_piece_state().is_none(), "el humano ejecutó el saque");
        assert_eq!(e.phase, MatchPhase::Playing);
        assert!(
            e.ball.vertical_velocity > 3.0,
            "el saque de arco sale elevado: {}",
            e.ball.vertical_velocity
        );
        assert!(
            e.ball.velocity.y > 0.0,
            "la dirección elegida manda: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn goalkeeper_hold_is_bounded_in_a_match() {
        let mut e = engine(CompetitionRules::standard(), 125);
        let mut hold = 0u32;
        let mut max_hold = 0u32;
        while !e.finished() {
            e.step(1.0 / 60.0);
            let gk_holds = e.ball.owner.is_some_and(|o| {
                e.teams[o.team]
                    .players
                    .get(o.player)
                    .is_some_and(|p| p.is_goalkeeper())
            });
            if gk_holds {
                hold += 1;
                max_hold = max_hold.max(hold);
            } else {
                hold = 0;
            }
        }
        // 180 pasos = 3 segundos reales.
        assert!(max_hold < 180, "el arquero retuvo {max_hold} pasos seguidos");
    }

    #[test]
    fn goalkeeper_does_not_claim_a_ball_that_already_crossed_the_line() {
        let mut e = engine(CompetitionRules::standard(), 124);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[1].goalkeeper_index().unwrap();
        e.teams[1].players[gk].pos = Vec2::new(geometry::PITCH_LENGTH - 0.2, 34.0);
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.2, 34.0);
        e.ball.height = 0.2;
        e.ball.velocity = Vec2::new(8.0, 0.0);
        e.ball.last_touch = Some(PlayerRef {
            team: 0,
            player: outfield_index(&e, 0),
        });
        e.check_goalkeeper_save(1.0 / 60.0);
        assert!(
            e.ball.owner.is_none(),
            "no debe embolsar una pelota que ya cruzó la línea"
        );
    }

    #[test]
    fn teammate_offers_a_short_option_when_the_carrier_is_pressed() {
        let setup = |pressured: bool| {
            let mut e = engine(CompetitionRules::standard(), 126);
            e.phase = MatchPhase::Playing;
            let carrier = outfield_index(&e, 0);
            e.teams[0].players[carrier].pos = geometry::CENTER;
            e.give_ball_to(0, carrier);
            let mate = e.teams[0]
                .on_pitch_indices()
                .into_iter()
                .find(|i| *i != carrier && !e.teams[0].players[*i].is_goalkeeper())
                .unwrap();
            e.teams[0].players[mate].pos = geometry::CENTER + Vec2::new(-10.0, 4.0);
            if pressured {
                let rival = outfield_index(&e, 1);
                e.teams[1].players[rival].pos = geometry::CENTER + Vec2::new(0.8, 0.0);
            }
            let target = e.compute_target(0, mate, None, Some(0));
            target.distance(geometry::CENTER)
        };
        let free = setup(false);
        let pressed = setup(true);
        assert!(
            pressed < free,
            "el compañero debe ofrecer una opción corta: {pressed} vs {free}"
        );
    }

    #[test]
    fn simulated_match_has_turnovers_and_goals() {
        let world = World::sample();
        let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
        ids.sort();
        let mut total_goals = 0;
        for seed in 0..8u64 {
            let config = MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed,
            };
            let mut e = MatchEngine::new(&world, config);
            // 30x mantiene el partido corto en tiempo de test pero deja
            // suficiente juego real para que haya disputas de verdad.
            e.set_time_scale(30.0);
            let mut prev_team: Option<usize> = None;
            let mut changes = 0;
            while !e.finished() {
                e.step(1.0 / 60.0);
                let team = e.ball.owner.map(|o| o.team);
                if let (Some(prev), Some(now)) = (prev_team, team) {
                    if prev != now {
                        changes += 1;
                    }
                }
                if team.is_some() {
                    prev_team = team;
                }
            }
            let result = e.result().unwrap();
            let goals = result.home_goals as u32 + result.away_goals as u32;
            total_goals += goals;
            assert!(goals <= 10, "semilla {seed}: {goals} goles es demasiado");
            assert!(
                changes > 10,
                "semilla {seed}: sólo {changes} cambios de posesión"
            );
            let possession = e.stats().possession[0] + e.stats().possession[1];
            assert!(possession > 0.0, "semilla {seed}: sin posesión");
        }
        assert!(total_goals >= 1, "8 partidos sin goles ({total_goals})");
    }

    // ------------------------------------------------------------------
    // Física aérea, posesión bajo presión y quites
    // ------------------------------------------------------------------

    #[test]
    fn chip_shot_lifts_the_ball_over_the_keeper() {
        use crate::input::{PlayerInput, ShotKind};
        let mut e = engine(CompetitionRules::standard(), 132);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let ci = e.controlled_index().unwrap();
        e.teams[0].players[ci].pos = Vec2::new(80.0, 34.0);
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: ci,
        });
        e.ball.pos = e.teams[0].players[ci].pos;
        e.apply_input(PlayerInput {
            shoot: true,
            shot_power: 0.8,
            shot_kind: ShotKind::Chip,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(
            e.ball.vertical_velocity > 5.0,
            "un bombeado debe subir de verdad: {}",
            e.ball.vertical_velocity
        );
        let physics = e.effective_physics();
        let mut max_height = 0f32;
        for _ in 0..180 {
            e.ball.step(1.0 / 60.0, &physics);
            max_height = max_height.max(e.ball.height);
        }
        assert!(
            max_height > 1.8,
            "debe pasar por arriba del arquero: {max_height}"
        );
    }

    #[test]
    fn lofted_pass_clears_the_lane_and_lands_near_the_target() {
        let mut e = engine(CompetitionRules::standard(), 131);
        e.phase = MatchPhase::Playing;
        let passer = outfield_index(&e, 0);
        let receiver = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| *i != passer && !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        e.teams[0].players[passer].pos = Vec2::new(30.0, 34.0);
        e.teams[0].players[receiver].pos = Vec2::new(85.0, 34.0);
        e.ball.pos = e.teams[0].players[passer].pos;
        let target = e.teams[0].players[receiver].pos;
        let owner = PlayerRef {
            team: 0,
            player: passer,
        };
        e.pass_to(owner, target, Some(receiver), true);
        let physics = e.effective_physics();
        let mut max_height = 0f32;
        let mut landing = Vec2::ZERO;
        let mut landed = false;
        for _ in 0..360 {
            e.ball.step(1.0 / 60.0, &physics);
            max_height = max_height.max(e.ball.height);
            if !landed && max_height > 1.0 && e.ball.height <= 0.01 {
                landing = e.ball.pos;
                landed = true;
            }
        }
        assert!(
            max_height > 1.5,
            "el pase largo debe pasar por arriba: {max_height}"
        );
        assert!(landed, "el pase debe caer");
        assert!(
            landing.distance(target) < 10.0,
            "debe caer cerca del receptor: {landing:?} vs {target:?}"
        );
    }

    #[test]
    fn proximity_alone_does_not_dispossess() {
        let mut e = engine(CompetitionRules::standard(), 133);
        e.phase = MatchPhase::Playing;
        let carrier = outfield_index(&e, 0);
        let rival = outfield_index(&e, 1);
        e.teams[0].players[carrier].pos = geometry::CENTER;
        e.teams[1].players[rival].pos = geometry::CENTER + Vec2::new(0.8, 0.0);
        e.give_ball_to(0, carrier);
        for _ in 0..120 {
            // Nadie intenta un quite: la mera cercanía no cambia el dueño.
            e.update_possession();
        }
        assert_eq!(
            e.ball.owner,
            Some(PlayerRef {
                team: 0,
                player: carrier
            })
        );
    }

    #[test]
    fn aerial_ball_is_not_magnetized() {
        let mut e = engine(CompetitionRules::standard(), 134);
        e.phase = MatchPhase::Playing;
        let p = outfield_index(&e, 0);
        e.teams[0].players[p].pos = geometry::CENTER;
        e.ball.owner = None;
        e.ball.pos = geometry::CENTER;
        e.ball.height = 0.85;
        e.ball.velocity = Vec2::new(18.0, 0.0);
        for _ in 0..20 {
            e.update_possession();
        }
        assert!(
            e.ball.owner.is_none(),
            "no se controla un balón alto y rápido con el pie"
        );
        // Bajo y lento sí se controla.
        e.ball.height = 0.05;
        e.ball.velocity = Vec2::new(2.0, 0.0);
        e.update_possession();
        assert!(e.ball.owner.is_some(), "un balón bajo y lento se domina");
    }

    #[test]
    fn tackles_out_of_reach_never_win_the_ball() {
        let mut e = engine(CompetitionRules::standard(), 135);
        e.phase = MatchPhase::Playing;
        let carrier = outfield_index(&e, 0);
        let tackler = outfield_index(&e, 1);
        e.teams[0].players[carrier].pos = Vec2::new(50.0, 34.0);
        e.teams[1].players[tackler].pos = Vec2::new(54.0, 34.0);
        e.give_ball_to(0, carrier);
        for _ in 0..50 {
            e.teams[1].players[tackler].tackle_cooldown = 0.0;
            e.ball.owner = Some(PlayerRef {
                team: 0,
                player: carrier,
            });
            e.try_tackle_committed(
                1,
                tackler,
                PlayerRef {
                    team: 0,
                    player: carrier,
                },
                true,
            );
        }
        assert_eq!(e.ball.owner.map(|o| o.team), Some(0));
        assert_eq!(e.stats.tackles[1], 0);
    }

    /// Cuenta cuántos quites gana el defensor en `trials` intentos con la misma
    /// geometría (la semilla fija hace el resultado reproducible).
    fn tackle_wins(e: &mut MatchEngine, front: bool, shielding: bool, trials: u32) -> u32 {
        let carrier = outfield_index(e, 0);
        let tackler = outfield_index(e, 1);
        let carrier_pos = geometry::CENTER;
        let side = if front { 1.0 } else { -1.0 };
        let mut wins = 0;
        for _ in 0..trials {
            e.phase = MatchPhase::Playing;
            e.teams[0].players[carrier].pos = carrier_pos;
            e.teams[0].players[carrier].facing = Vec2::X;
            e.teams[0].players[carrier].shielding = shielding;
            e.teams[1].players[tackler].pos = carrier_pos + Vec2::new(1.0 * side, 0.0);
            e.teams[1].players[tackler].tackle_cooldown = 0.0;
            e.teams[1].players[tackler].slide_timer = 0.0;
            e.ball.height = 0.0;
            e.ball.pos = carrier_pos;
            e.ball.owner = Some(PlayerRef {
                team: 0,
                player: carrier,
            });
            e.try_tackle_committed(
                1,
                tackler,
                PlayerRef {
                    team: 0,
                    player: carrier,
                },
                true,
            );
            if e.ball.owner.is_some_and(|o| o.team == 1) {
                wins += 1;
            }
        }
        wins
    }

    #[test]
    fn well_timed_tackle_beats_a_chase_from_behind() {
        let mut e = engine(CompetitionRules::standard(), 136);
        let front = tackle_wins(&mut e, true, false, 200);
        let behind = tackle_wins(&mut e, false, false, 200);
        assert!(
            front > behind,
            "entrar de frente debe ganar más que perseguir: {front} vs {behind}"
        );
        assert!(front > 0, "algún quite debe ganarse");
    }

    #[test]
    fn shielding_makes_the_tackle_harder() {
        let mut e = engine(CompetitionRules::standard(), 137);
        let free = tackle_wins(&mut e, true, false, 200);
        let shielded = tackle_wins(&mut e, true, true, 200);
        assert!(
            shielded < free,
            "cubrir la pelota debe dificultar el quite: {shielded} vs {free}"
        );
    }

    #[test]
    fn failed_tackles_are_not_always_fouls() {
        let mut e = engine(CompetitionRules::standard(), 138);
        let carrier = outfield_index(&e, 0);
        let tackler = outfield_index(&e, 1);
        let mut attempts = 0u32;
        for _ in 0..300 {
            e.phase = MatchPhase::Playing;
            e.teams[0].players[carrier].pos = geometry::CENTER;
            e.teams[0].players[carrier].facing = Vec2::X;
            e.teams[0].players[carrier].shielding = false;
            e.teams[1].players[tackler].pos = geometry::CENTER + Vec2::new(-1.0, 0.0);
            e.teams[1].players[tackler].tackle_cooldown = 0.0;
            e.ball.height = 0.0;
            e.ball.pos = geometry::CENTER;
            e.ball.owner = Some(PlayerRef {
                team: 0,
                player: carrier,
            });
            let before = e.stats.fouls[1];
            e.try_tackle_committed(
                1,
                tackler,
                PlayerRef {
                    team: 0,
                    player: carrier,
                },
                true,
            );
            attempts += 1;
            if e.stats.fouls[1] > before {
                // La falta reinicia el juego: se vuelve a armar la escena.
                e.phase = MatchPhase::Playing;
            }
        }
        let fouls = e.stats.fouls[1];
        assert!(fouls > 0, "alguna falta debe haber");
        assert!(
            fouls * 3 < attempts,
            "no todo intento es falta: {fouls} de {attempts}"
        );
    }

    #[test]
    fn movement_accelerates_and_turns_smoothly() {
        let mut e = engine(CompetitionRules::standard(), 139);
        e.phase = MatchPhase::Playing;
        let index = outfield_index(&e, 0);
        for t in 0..2 {
            for (i, p) in e.teams[t].players.iter_mut().enumerate() {
                if t == 0 && i == index {
                    continue;
                }
                p.pos = Vec2::new(4.0, 4.0 + i as f32);
                p.target = p.pos;
                p.vel = Vec2::ZERO;
            }
        }
        let dt = 1.0 / 60.0;
        {
            let p = &mut e.teams[0].players[index];
            p.pos = geometry::CENTER;
            p.facing = -Vec2::X;
            p.vel = Vec2::ZERO;
            p.target = geometry::CENTER + Vec2::new(25.0, 0.0);
            p.sprint = true;
        }
        e.move_players(dt, dt);
        let speed_first = e.teams[0].players[index].vel.length();
        let cap = e.teams[0].players[index].effective_speed() * SPRINT_SPEED_FACTOR;
        assert!(
            speed_first > 0.0 && speed_first < cap * 0.5,
            "no acelera de golpe: {speed_first} de {cap}"
        );
        let facing_first = e.teams[0].players[index].facing;
        assert!(
            facing_first.dot(-Vec2::X) > 0.85 && facing_first.dot(-Vec2::X) < 1.0,
            "el giro es gradual, no instantáneo: {facing_first:?}"
        );
        for _ in 0..40 {
            e.move_players(dt, dt);
        }
        assert!(e.teams[0].players[index].vel.length() > speed_first);
        assert!(
            e.teams[0].players[index].facing.x > 0.5,
            "ya encaró el objetivo: {:?}",
            e.teams[0].players[index].facing
        );
    }

    #[test]
    fn physics_metrics_over_twenty_seeds() {
        let world = World::sample();
        let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
        ids.sort();
        let mut max_height = 0f32;
        let mut fouls = 0u32;
        let mut tackles = 0u32;
        let mut changes = 0u32;
        let mut goals = 0u32;
        let seeds = 20u64;
        for seed in 0..seeds {
            let config = MatchConfig {
                home: ids[(seed as usize) % ids.len()],
                away: ids[(seed as usize + 1) % ids.len()],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed,
            };
            let mut e = MatchEngine::new(&world, config);
            e.set_time_scale(30.0);
            let mut prev_team: Option<usize> = None;
            let mut match_max = 0f32;
            while !e.finished() {
                e.step(1.0 / 60.0);
                match_max = match_max.max(e.ball.height);
                let team = e.ball.owner.map(|o| o.team);
                if let (Some(prev), Some(now)) = (prev_team, team) {
                    if prev != now {
                        changes += 1;
                    }
                }
                if team.is_some() {
                    prev_team = team;
                }
            }
            max_height += match_max;
            let stats = e.stats();
            fouls += stats.fouls[0] + stats.fouls[1];
            tackles += stats.tackles[0] + stats.tackles[1];
            let result = e.result().unwrap();
            goals += result.home_goals as u32 + result.away_goals as u32;
        }
        let n = seeds as f32;
        assert!(
            max_height / n > 2.5,
            "el balón debe levantarse: {:.2} m",
            max_height / n
        );
        assert!(
            changes as f32 / n > 20.0,
            "debe haber disputas y cambios de posesión: {:.1}",
            changes as f32 / n
        );
        assert!(
            tackles as f32 / n < 80.0,
            "los quites no deben ser una segadora: {:.1}",
            tackles as f32 / n
        );
        assert!(
            fouls as f32 / n < 25.0,
            "no todo contacto puede ser falta: {:.1}",
            fouls as f32 / n
        );
        assert!(goals > 0, "20 partidos sin goles");
    }

    // ------------------------------------------------------------------
    // Reglas completadas: tiros libres, tarjetas, tiempo añadido, mano,
    // reanudaciones y penal
    // ------------------------------------------------------------------

    #[test]
    fn offside_is_an_indirect_free_kick_and_a_foul_is_direct() {
        let mut e = engine(CompetitionRules::standard(), 200);
        e.call_offside(0, 0);
        assert_eq!(e.restart_kind, RestartKind::FreeKick);
        assert_eq!(e.restart_team, 1);
        assert!(
            e.free_kick_is_indirect(),
            "el offside se sanciona con tiro libre indirecto"
        );

        e.teams[1].tactics.tempo = 0;
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        e.commit_foul(0, 0);
        assert!(!e.free_kick_is_indirect(), "la falta es tiro libre directo");
    }

    #[test]
    fn a_goal_directly_from_an_indirect_free_kick_does_not_count() {
        let mut e = engine(CompetitionRules::standard(), 201);
        e.phase = MatchPhase::Playing;
        e.indirect_untouched = true;
        e.restart_taker = Some(PlayerRef { team: 0, player: 0 });
        e.ball.owner = None;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.2, geometry::PITCH_WIDTH / 2.0);
        e.ball.height = 0.5;
        assert!(e.check_ball_rules());
        assert_eq!(e.teams[0].score, 0);
        assert_eq!(e.teams[1].score, 0);
        assert!(e.events().iter().any(|ev| matches!(
            ev.kind,
            MatchEventKind::GoalDisallowed {
                reason: GoalDisallowedReason::IndirectFreeKick,
                ..
            }
        )));
        assert_eq!(e.restart_kind, RestartKind::GoalKick);
        assert_eq!(e.restart_team, 1);
    }

    #[test]
    fn ai_free_kick_forms_a_wall_too() {
        let mut e = engine(CompetitionRules::standard(), 202);
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(70.0, 34.0));
        let ball = e.ball.pos;
        let goal = geometry::goal_center(GoalSide::Right);
        let to_goal = (goal - ball).normalized_or(Vec2::X);
        let wall = e.teams[1]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .filter(|p| {
                let along = (p.pos - ball).dot(to_goal);
                along > 7.0 && along < 11.0
            })
            .count();
        assert!(
            wall >= 3,
            "la barrera debe armarse también para la IA: {wall}"
        );
    }

    // ------------------------------------------------------------------
    // Tiro libre: remate directo al arco como opción
    // ------------------------------------------------------------------

    /// Tiro libre humano a `distance` metros del arco rival.
    fn human_free_kick(distance: f32, seed: u64) -> MatchEngine {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.set_human_team(Some(0));
        let goal = e.attacking_goal(0);
        let dir = e.teams[0].attacking_dir;
        e.begin_restart(
            RestartKind::FreeKick,
            0,
            Vec2::new(goal.x - distance * dir, goal.y),
        );
        e.execute_restart();
        e
    }

    #[test]
    fn set_piece_options_expose_the_direct_shot_at_37_metres() {
        let e = human_free_kick(37.0, 700);
        let distance = e.set_piece_distance_to_goal().expect("hay tiro libre");
        assert!((distance - 37.0).abs() < 1.0, "distancia {distance}");
        let options = e.set_piece_options();
        assert!(
            options
                .iter()
                .any(|o| o.action == SetPieceAction::Shot && o.available && o.aims_at_goal),
            "el remate al arco debe estar siempre: {options:?}"
        );
    }

    #[test]
    fn a_free_kick_shot_action_fires_a_shot_at_any_distance() {
        let mut e = human_free_kick(37.0, 701);
        let shots = e.stats.shots[0];
        e.apply_input(PlayerInput {
            set_piece_action: Some(SetPieceAction::Shot),
            shot_power: 0.8,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.set_piece_state().is_none(), "la jugada se ejecutó");
        assert!(e.stats.shots[0] > shots, "el remate al arco cuenta como tiro");
        assert_eq!(e.stats.free_kick_shots[0], 1);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Shot { .. })));
        // Sale hacia el arco: la componente x va en el sentido de ataque.
        assert!(e.ball.velocity.x * e.teams[0].attacking_dir > 0.0);
    }

    #[test]
    fn free_kick_cross_and_pass_actions_keep_their_own_play() {
        // Centro: balón aéreo al área, no cuenta como remate.
        let mut cross = human_free_kick(37.0, 704);
        cross.apply_input(PlayerInput {
            set_piece_action: Some(SetPieceAction::Cross),
            ..Default::default()
        });
        cross.apply_human(0.0);
        assert_eq!(cross.stats.shots[0], 0, "el centro no es remate");
        assert!(cross.ball.vertical_velocity > 0.0, "el centro va aéreo");
        // Pase: lo juega un compañero del mismo equipo.
        let mut pass = human_free_kick(37.0, 704);
        pass.apply_input(PlayerInput {
            set_piece_action: Some(SetPieceAction::Pass),
            ..Default::default()
        });
        pass.apply_human(0.0);
        assert_eq!(pass.stats.shots[0], 0, "el pase no es remate");
        assert_eq!(pass.ball.last_touch.map(|t| t.team), Some(0));
    }

    #[test]
    fn an_indirect_free_kick_shot_exists_but_cannot_score_directly() {
        let mut e = engine(CompetitionRules::standard(), 702);
        e.set_human_team(Some(0));
        let goal = e.attacking_goal(0);
        let dir = e.teams[0].attacking_dir;
        e.begin_free_kick(0, Vec2::new(goal.x - 18.0 * dir, goal.y), true);
        e.execute_restart();
        let options = e.set_piece_options();
        assert!(options
            .iter()
            .any(|o| o.action == SetPieceAction::Shot && o.requires_touch));
        e.apply_input(PlayerInput {
            set_piece_action: Some(SetPieceAction::Shot),
            shot_power: 0.9,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.set_piece_state().is_none(), "la acción existe y se ejecuta");
        assert!(e.indirect_untouched, "el remate fue el primer toque");
        // El balón entra al arco: no vale gol.
        e.ball.owner = None;
        e.ball.last_touch = e.restart_taker;
        e.ball.pos = Vec2::new(goal.x + 0.3 * dir, goal.y);
        e.ball.height = 0.5;
        assert!(e.check_ball_rules());
        assert_eq!(e.teams[0].score, 0, "el indirecto no puede ser gol directo");
        assert!(e.events().iter().any(|ev| matches!(
            ev.kind,
            MatchEventKind::GoalDisallowed {
                reason: GoalDisallowedReason::IndirectFreeKick,
                ..
            }
        )));
    }

    #[test]
    fn free_kick_precision_depends_on_the_taker_skill() {
        // Misma semilla y misma escena: sólo cambia la pegada del ejecutor.
        let shot_lateral_error = |skill: u8| {
            let mut e = human_free_kick(25.0, 703);
            let taker = e.set_piece_taker().expect("hay ejecutor").index;
            e.teams[0].players[taker].attributes.shooting = skill;
            e.teams[0].players[taker].attributes.finishing = skill;
            e.teams[0].players[taker].attributes.vision = skill;
            e.apply_input(PlayerInput {
                set_piece_action: Some(SetPieceAction::Shot),
                shot_power: 0.8,
                ..Default::default()
            });
            e.apply_human(0.0);
            e.ball.velocity.y.abs()
        };
        let low = shot_lateral_error(20);
        let high = shot_lateral_error(95);
        assert!(low > 0.0, "el remate flojo reparte: {low}");
        assert!(high < low, "el especialista es más preciso: {high} vs {low}");
    }

    #[test]
    fn ai_corner_is_a_real_cross() {
        let mut e = engine(CompetitionRules::standard(), 203);
        e.begin_restart(
            RestartKind::Corner,
            0,
            Vec2::new(geometry::PITCH_LENGTH, 0.0),
        );
        e.execute_restart();
        assert_eq!(e.phase, MatchPhase::Playing);
        assert!(
            e.ball.owner.is_none(),
            "el córner es un centro, no un pase al pie"
        );
        assert!(e.ball.vertical_velocity > 0.0, "el centro va aéreo");
        assert!(
            e.ball.velocity.x < 0.0,
            "desde la esquina derecha el centro va al área: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn added_time_counts_each_half_and_is_announced() {
        let mut e = engine(CompetitionRules::standard(), 204);
        assert_eq!(e.added_time_seconds(), 30);
        e.add_stoppage(12.0); // gol
        e.add_stoppage(15.0); // tarjeta
        e.add_stoppage(15.0); // cambio
        e.add_stoppage(30.0); // lesión
        assert_eq!(e.added_time_seconds(), 102);
        // La segunda mitad arranca su propia cuenta.
        e.clock.half = 2;
        assert_eq!(e.added_time_seconds(), 30);
        e.add_stoppage(20.0); // penal
        assert_eq!(e.added_time_seconds(), 50);

        e.clock.elapsed = e.half_end(2) + e.added_time() + 1.0;
        e.phase = MatchPhase::Playing;
        e.check_clock();
        assert!(
            e.events()
                .iter()
                .any(|ev| matches!(ev.kind, MatchEventKind::AddedTime { seconds: 50 })),
            "la cifra debe quedar visible en el evento: {:?}",
            e.events()
        );
    }

    #[test]
    fn card_criteria_follow_law_12() {
        let base = FoulContext::default();
        // Juego brusco grave: barrida por detrás (roja si es temeraria).
        assert_eq!(
            MatchEngine::card_for(
                FoulContext {
                    sliding: true,
                    from_behind: true,
                    committed: true,
                    ..base
                },
                0.1
            ),
            CardDecision::Red
        );
        assert_eq!(
            MatchEngine::card_for(
                FoulContext {
                    sliding: true,
                    from_behind: true,
                    committed: true,
                    ..base
                },
                0.9
            ),
            CardDecision::Yellow
        );
        // DOGSO: roja; dentro del área con intento genuino: amarilla.
        assert_eq!(
            MatchEngine::card_for(
                FoulContext {
                    dogso: true,
                    committed: true,
                    ..base
                },
                0.9
            ),
            CardDecision::Red
        );
        assert_eq!(
            MatchEngine::card_for(
                FoulContext {
                    dogso: true,
                    in_box: true,
                    committed: true,
                    ..base
                },
                0.9
            ),
            CardDecision::Yellow
        );
        assert_eq!(
            MatchEngine::card_for(
                FoulContext {
                    dogso: true,
                    in_box: true,
                    from_behind: true,
                    ..base
                },
                0.9
            ),
            CardDecision::Red
        );
        // Disidencia.
        assert_eq!(
            MatchEngine::card_for(
                FoulContext {
                    dissent: true,
                    ..base
                },
                0.9
            ),
            CardDecision::Yellow
        );
        // Fuerza excesiva: roja directa aunque sea dentro del área.
        assert_eq!(
            MatchEngine::card_for(
                FoulContext {
                    excessive_force: true,
                    in_box: true,
                    committed: true,
                    ..base
                },
                0.9
            ),
            CardDecision::Red
        );
        // SPA: amarilla aunque la tirada de dados sea alta.
        assert_eq!(
            MatchEngine::card_for(
                FoulContext {
                    spa: true,
                    committed: true,
                    ..base
                },
                0.9
            ),
            CardDecision::Yellow
        );
        // Entrada normal: mayoría sin tarjeta.
        assert_eq!(
            MatchEngine::card_for(
                FoulContext {
                    committed: true,
                    ..base
                },
                0.9
            ),
            CardDecision::None
        );
    }

    /// Falta leve reproducible: sin balón en juego (sin DOGSO/SPA), de pie y
    /// sin velocidad, así el árbitro sólo puede decidir por persistencia.
    fn light_foul(e: &mut MatchEngine, team: usize, player: usize) {
        e.ball.owner = None;
        e.ball.pos = geometry::CENTER;
        e.teams[team].players[player].vel = Vec2::ZERO;
        e.teams[team].players[player].slide_timer = 0.0;
        e.commit_foul(team, player);
    }

    #[test]
    fn a_light_foul_is_not_a_card() {
        let mut e = engine(CompetitionRules::standard(), 401);
        light_foul(&mut e, 0, 5);
        assert!(
            e.card_log().is_empty(),
            "una falta leve aislada no se amonesta: {:?}",
            e.card_log()
        );
        assert_eq!(e.stats.yellow_cards[0], 0);
        assert_eq!(e.teams[0].players[5].fouls_since_card, 1);
        assert_eq!(e.stats.light_fouls[0], 1);
    }

    #[test]
    fn three_light_fouls_by_the_same_player_are_a_yellow_for_persistence() {
        let mut e = engine(CompetitionRules::standard(), 402);
        let player = 5;
        light_foul(&mut e, 0, player);
        light_foul(&mut e, 0, player);
        assert_eq!(e.stats.yellow_cards[0], 0, "dos faltas todavía no alcanzan");
        light_foul(&mut e, 0, player);
        let log = e.card_log();
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!(log[0].card, CardKind::Yellow);
        assert_eq!(log[0].reason, CardReason::Foul);
        assert_eq!(e.stats.persistence_yellows[0], 1);
        // La tarjeta descarga el conteo del jugador y del equipo.
        assert_eq!(e.teams[0].players[player].fouls_since_card, 0);
        assert_eq!(e.team_discipline(0).fouls_since_card, 0);
    }

    #[test]
    fn four_light_fouls_by_the_team_are_a_yellow_for_persistence() {
        let mut e = engine(CompetitionRules::standard(), 403);
        for player in 1..=3 {
            light_foul(&mut e, 0, player);
        }
        assert_eq!(e.stats.yellow_cards[0], 0);
        assert_eq!(e.team_discipline(0).fouls_since_card, 3);
        light_foul(&mut e, 0, 4);
        assert_eq!(e.stats.yellow_cards[0], 1);
        assert_eq!(e.stats.persistence_yellows[0], 1);
        assert_eq!(e.team_discipline(0).fouls_since_card, 0);
    }

    #[test]
    fn a_sliding_tackle_is_at_least_a_yellow() {
        let mut e = engine(CompetitionRules::standard(), 404);
        e.ball.owner = None;
        e.ball.pos = geometry::CENTER;
        e.teams[0].players[5].slide_timer = 0.4;
        e.teams[0].players[5].vel = Vec2::new(5.0, 0.0);
        e.commit_foul(0, 5);
        let card = e.card_log().last().expect("la plancha se amonesta");
        assert_eq!(card.card, CardKind::Yellow);
    }

    #[test]
    fn persistence_alone_does_not_expel_a_booked_player() {
        let mut e = engine(CompetitionRules::standard(), 405);
        let player = 5;
        for _ in 0..3 {
            light_foul(&mut e, 0, player);
        }
        assert_eq!(e.teams[0].players[player].yellow_cards, 1);
        // Otra tanda de faltas leves: al que ya tiene amarilla no se lo expulsa
        // por reiteración menor (la segunda amarilla queda para una infracción
        // clara), así que sigue en cancha.
        for _ in 0..6 {
            light_foul(&mut e, 0, player);
        }
        assert_eq!(e.teams[0].players[player].yellow_cards, 1);
        assert!(!e.teams[0].players[player].sent_off);
        assert_eq!(e.stats.red_cards[0], 0);
        assert_eq!(
            e.stats.persistence_yellows[0], 1,
            "la métrica cuenta la amarilla mostrada, no la intención"
        );
    }

    #[test]
    fn the_persistence_count_resets_at_half_time() {
        let mut e = engine(CompetitionRules::standard(), 406);
        for player in 1..=3 {
            light_foul(&mut e, 0, player);
        }
        assert_eq!(e.team_discipline(0).fouls_since_card, 3);
        e.phase = MatchPhase::Playing;
        e.clock.elapsed = e.half_end(1) + e.added_time() + 1.0;
        e.check_clock();
        assert_eq!(e.clock.half, 2);
        assert_eq!(e.team_discipline(0).fouls_since_card, 0);
        assert!(e.teams[0].players.iter().all(|p| p.fouls_since_card == 0));
    }

    #[test]
    fn the_disciplinary_state_is_exposed_to_the_hud() {
        let mut e = engine(CompetitionRules::standard(), 407);
        let player = 5;
        light_foul(&mut e, 0, player);
        light_foul(&mut e, 0, player);
        let entry = e.player_discipline(0, player).expect("el jugador existe");
        assert_eq!(entry.number, e.teams[0].players[player].number);
        assert_eq!(entry.yellow_cards, 0);
        assert_eq!(entry.fouls_since_card, 2);
        assert_eq!(entry.indicator(), "");
        assert!(!entry.on_a_yellow());
        light_foul(&mut e, 0, player);
        let entry = e.player_discipline(0, player).unwrap();
        assert_eq!(entry.yellow_cards, 1);
        assert_eq!(entry.indicator(), "A");
        assert!(entry.on_a_yellow());
        let board = e.discipline_board();
        assert_eq!(
            board.len(),
            e.teams[0].players.len() + e.teams[1].players.len()
        );
        assert!(e.player_discipline(0, 99_999).is_none());
    }

    /// Escena de contraataque: el equipo 1 lleva el balón hacia el arco del 0,
    /// con el equipo 0 reducido al que falta y al arquero.
    fn counter_scene(seed: u64) -> MatchEngine {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.phase = MatchPhase::Playing;
        let dir = e.teams[1].attacking_dir;
        let carrier = 0;
        let fouler = 0;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[0].players[fouler].on_pitch = true;
        e.teams[0].players[fouler].pos = geometry::CENTER + Vec2::new(-dir * 2.0, 0.0);
        e.teams[0].players[fouler].vel = Vec2::new(dir * 4.0, 0.0);
        e.teams[1].players[carrier].on_pitch = true;
        e.teams[1].players[carrier].pos = geometry::CENTER + Vec2::new(dir * 12.0, 0.0);
        e.teams[1].players[carrier].vel = Vec2::new(dir * 6.0, 0.0);
        e.teams[1].players[carrier].facing = Vec2::new(dir, 0.0);
        e.ball.pos = e.teams[1].players[carrier].pos;
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: carrier,
        });
        e
    }

    #[test]
    fn a_foul_on_a_counterattack_is_a_yellow_for_spa() {
        let mut e = counter_scene(311);
        let context = e.promising_attack_context(0);
        assert!(context.is_spa(), "contra con espacio: {}", context.score());
        e.commit_foul(0, 0);
        let card = e.card_log.last().expect("debía haber tarjeta");
        assert_eq!(card.card, CardKind::Yellow);
        assert_eq!(card.reason, CardReason::Spa);
    }

    #[test]
    fn a_spa_after_a_yellow_does_not_expel() {
        let mut e = counter_scene(311);
        let fouler = 0;
        e.teams[0].players[fouler].yellow_cards = 1;
        assert!(
            e.promising_attack_context(0).is_spa(),
            "la falta corta un ataque prometedor"
        );
        e.commit_foul(0, fouler);
        assert_eq!(
            e.teams[0].players[fouler].yellow_cards, 1,
            "no se expulsa por una segunda amarilla blanda"
        );
        assert!(!e.teams[0].players[fouler].sent_off);
    }

    #[test]
    fn a_rash_sliding_tackle_from_behind_is_a_red_card() {
        let mut e = counter_scene(312);
        let dir = e.teams[1].attacking_dir;
        // El que barre llega desde atrás, a toda velocidad.
        e.teams[0].players[0].pos = geometry::CENTER + Vec2::new(-dir * 1.0, 0.0);
        e.teams[0].players[0].vel = Vec2::new(dir * 9.0, 0.0);
        e.teams[0].players[0].slide_timer = 0.4;
        e.teams[0].players[0].slide_dir = Vec2::new(dir, 0.0);
        e.commit_foul(0, 0);
        let card = e.card_log.last().expect("debía haber tarjeta");
        assert_eq!(card.card, CardKind::Red);
        assert_eq!(card.reason, CardReason::SeriousFoulPlay);
        assert!(e.teams[0].players[0].sent_off);
    }

    #[test]
    fn dogso_requires_heading_to_goal_and_real_space() {
        let mut e = engine(CompetitionRules::standard(), 217);
        let keeper = e.teams[0].goalkeeper_index().unwrap();
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[0].players[keeper].on_pitch = true;
        e.teams[0].players[keeper].pos = Vec2::new(1.0, 34.0);
        let attacker = 0;
        e.teams[1].players[attacker].on_pitch = true;
        e.teams[1].players[attacker].pos = Vec2::new(20.0, 34.0);
        e.teams[1].players[attacker].facing = -Vec2::X;
        e.teams[1].players[attacker].vel = Vec2::new(-3.0, 0.0);
        e.ball.pos = Vec2::new(20.0, 34.0);
        e.ball.owner = Some(PlayerRef { team: 1, player: attacker });
        assert!(e.dogso_victim(0), "encarando el arco y sin rivales: DOGSO");
        // Corriendo hacia atrás, aunque no haya nadie por delante: no hay ocasión.
        e.teams[1].players[attacker].vel = Vec2::new(3.0, 0.0);
        assert!(!e.dogso_victim(0));
        // Un marcador encima (aunque esté detrás del atacante respecto del arco)
        // quita la claridad de la ocasión.
        e.teams[1].players[attacker].vel = Vec2::new(-3.0, 0.0);
        let marker = (0..e.teams[0].players.len())
            .find(|i| *i != keeper)
            .unwrap();
        e.teams[0].players[marker].on_pitch = true;
        e.teams[0].players[marker].pos = Vec2::new(22.0, 34.0);
        assert!(!e.dogso_victim(0), "con un marcador pegado ya no es manifiesta");
        // El marcador se va a la banda: vuelve a ser ocasión clara.
        e.teams[0].players[marker].pos = Vec2::new(22.0, 48.0);
        assert!(e.dogso_victim(0));
    }

    #[test]
    fn dogso_foul_is_a_red_card() {
        let mut e = engine(CompetitionRules::standard(), 205);
        e.teams[1].tactics.tempo = 0; // sin ventaja
        let keeper = e.teams[0].goalkeeper_index().unwrap();
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        // Último hombre: sólo el arquero queda por delante del atacante.
        e.teams[0].players[keeper].on_pitch = true;
        e.teams[0].players[keeper].pos = Vec2::new(0.0, 34.0);
        let fouler = (0..e.teams[0].players.len())
            .find(|i| *i != keeper)
            .unwrap();
        e.teams[0].players[fouler].pos = Vec2::new(18.0, 34.0);
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(20.0, 34.0);
        e.ball.pos = Vec2::new(20.0, 34.0);
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        assert!(e.dogso_victim(0));
        e.commit_foul(0, fouler);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::RedCard { .. })));
        assert_eq!(e.stats.red_cards[0], 1);
    }

    #[test]
    fn a_second_yellow_sends_the_player_off() {
        let mut e = engine(CompetitionRules::standard(), 206);
        let player = 5;
        e.teams[0].players[player].yellow_cards = 1;
        e.show_card(0, player, CardDecision::Yellow, CardReason::Foul);
        assert!(e.teams[0].players[player].sent_off);
        assert_eq!(e.stats.red_cards[0], 1);
    }

    #[test]
    fn a_second_yellow_shows_the_sequence_with_its_reason() {
        let mut e = engine(CompetitionRules::standard(), 219);
        let player = 5;
        e.teams[0].players[player].yellow_cards = 1;
        e.show_card(0, player, CardDecision::Yellow, CardReason::Foul);
        let log = e.card_log();
        assert_eq!(log.len(), 2, "amarilla + roja: {log:?}");
        // La segunda amarilla explica la expulsión y se marca como tal.
        assert_eq!(log[0].card, CardKind::Yellow);
        assert_eq!(log[0].reason, CardReason::SecondYellow);
        assert!(log[0].second_yellow);
        assert_eq!(log[1].card, CardKind::Red);
        assert_eq!(log[1].reason, CardReason::SecondYellow);
        assert!(log[1].second_yellow);
        assert!(e.teams[0].players[player].sent_off);
        assert_eq!(e.stats.red_cards[0], 1);
        // El detalle también sale como evento, junto a los carteles clásicos.
        let details: Vec<(CardKind, CardReason, bool)> = e
            .events()
            .iter()
            .filter_map(|ev| match ev.kind {
                MatchEventKind::CardDetail {
                    card,
                    reason,
                    second_yellow,
                    ..
                } => Some((card, reason, second_yellow)),
                _ => None,
            })
            .collect();
        assert_eq!(
            details,
            vec![
                (CardKind::Yellow, CardReason::SecondYellow, true),
                (CardKind::Red, CardReason::SecondYellow, true)
            ]
        );
    }

    #[test]
    fn a_first_yellow_keeps_its_original_reason() {
        let mut e = engine(CompetitionRules::standard(), 220);
        e.show_card(0, 5, CardDecision::Yellow, CardReason::Dissent);
        let log = e.card_log();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].card, CardKind::Yellow);
        assert_eq!(log[0].reason, CardReason::Dissent);
        assert!(!log[0].second_yellow);
    }

    #[test]
    fn a_direct_red_card_records_its_reason() {
        let mut e = engine(CompetitionRules::standard(), 329);
        e.show_card(0, 5, CardDecision::Red, CardReason::SeriousFoulPlay);
        let log = e.card_log();
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!(log[0].card, CardKind::Red);
        assert_eq!(log[0].reason, CardReason::SeriousFoulPlay);
        assert!(!log[0].second_yellow, "una roja directa no es doble amarilla");
        assert_eq!(e.stats.red_cards[0], 1);
    }

    #[test]
    fn card_detail_event_follows_the_classic_card_event() {
        let mut e = engine(CompetitionRules::standard(), 330);
        e.events.clear();
        e.show_card(0, 5, CardDecision::Yellow, CardReason::Foul);
        let events = e.events();
        assert_eq!(events.len(), 2, "amarilla + detalle: {events:?}");
        assert!(matches!(events[0].kind, MatchEventKind::YellowCard { .. }));
        assert!(matches!(
            events[1].kind,
            MatchEventKind::CardDetail {
                card: CardKind::Yellow,
                reason: CardReason::Foul,
                second_yellow: false,
                ..
            }
        ));
    }

    #[test]
    fn every_card_in_a_match_has_its_explained_detail() {
        let mut cards = 0;
        for seed in [331u64, 332, 333, 334] {
            let mut e = engine(CompetitionRules::standard(), seed);
            // Ritmo realista: con el reloj muy comprimido casi no hay faltas.
            e.set_time_scale(9.0);
            e.simulate_to_end();
            let classic = e
                .events()
                .iter()
                .filter(|ev| {
                    matches!(
                        ev.kind,
                        MatchEventKind::YellowCard { .. } | MatchEventKind::RedCard { .. }
                    )
                })
                .count();
            let details = e
                .events()
                .iter()
                .filter(|ev| matches!(ev.kind, MatchEventKind::CardDetail { .. }))
                .count();
            assert_eq!(classic, details, "semilla {seed}: tarjeta sin detalle");
            assert_eq!(
                e.card_log().len(),
                details,
                "semilla {seed}: el log coincide con los eventos"
            );
            cards += details;
        }
        assert!(cards > 0, "algún partido de la muestra debe mostrar tarjetas");
    }

    #[test]
    fn a_dogso_foul_reports_the_dogso_reason() {
        let mut e = engine(CompetitionRules::standard(), 221);
        e.teams[1].tactics.tempo = 0; // sin ventaja
        let keeper = e.teams[0].goalkeeper_index().unwrap();
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[0].players[keeper].on_pitch = true;
        e.teams[0].players[keeper].pos = Vec2::new(0.0, 34.0);
        let fouler = (0..e.teams[0].players.len())
            .find(|i| *i != keeper)
            .unwrap();
        e.teams[0].players[fouler].pos = Vec2::new(18.0, 34.0);
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(20.0, 34.0);
        e.ball.pos = Vec2::new(20.0, 34.0);
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        assert!(e.dogso_victim(0));
        e.commit_foul(0, fouler);
        assert!(e
            .card_log()
            .iter()
            .any(|card| card.card == CardKind::Red && card.reason == CardReason::Dogso));
    }

    #[test]
    fn a_deliberate_handball_is_a_yellow_with_its_reason() {
        let mut e = engine(CompetitionRules::standard(), 222);
        e.phase = MatchPhase::Playing;
        // Balón que se aleja del arco: mano común, no niega un gol.
        e.ball.pos = Vec2::new(50.0, 34.0);
        e.ball.velocity = Vec2::new(12.0, 0.0);
        e.ball.height = 1.0;
        e.commit_handball(0, 4, true);
        let log = e.card_log();
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!(log[0].card, CardKind::Yellow);
        assert_eq!(log[0].reason, CardReason::Handball);
    }

    #[test]
    fn a_handball_that_denies_a_goal_is_a_red() {
        let mut e = engine(CompetitionRules::standard(), 223);
        e.phase = MatchPhase::Playing;
        // El equipo 0 defiende el arco izquierdo: remate entrando al arco.
        e.ball.pos = Vec2::new(8.0, 34.0);
        e.ball.velocity = Vec2::new(-20.0, 0.0);
        e.ball.height = 0.4;
        e.commit_handball(0, 4, true);
        let log = e.card_log();
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!(log[0].card, CardKind::Red);
        assert_eq!(log[0].reason, CardReason::Handball);
    }

    #[test]
    fn dissent_close_to_the_referee_is_a_yellow() {
        assert!(MatchEngine::dissent_card(3.0, 0.05));
        assert!(!MatchEngine::dissent_card(12.0, 0.05));
        assert!(!MatchEngine::dissent_card(3.0, 0.5));
    }

    #[test]
    fn a_card_is_shown_at_the_next_stoppage_after_the_advantage() {
        let mut e = engine(CompetitionRules::standard(), 207);
        e.phase = MatchPhase::Playing;
        e.pending_card = Some(PendingCard {
            team: 0,
            player: 6,
            decision: CardDecision::Yellow,
            reason: CardReason::Foul,
        });
        e.advantage = Some(Advantage {
            team: 1,
            spot: Vec2::new(50.0, 34.0),
            timer: 0.01,
        });
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        e.update_advantage(0.02);
        // La ventaja se concede: la tarjeta espera la próxima detención.
        assert!(e.advantage.is_none());
        assert!(e.pending_card.is_some(), "no se muestra en plena jugada");
        assert_eq!(e.stats.yellow_cards[0], 0);
        e.begin_restart(RestartKind::FreeKick, 1, Vec2::new(50.0, 34.0));
        assert!(e.pending_card.is_none());
        assert_eq!(e.stats.yellow_cards[0], 1);
    }

    #[test]
    fn a_goal_after_an_attacking_foul_is_disallowed() {
        let mut e = engine(CompetitionRules::standard(), 208);
        e.phase = MatchPhase::Playing;
        e.last_infraction = Some(Infraction {
            team: 0,
            kind: InfractionKind::Foul,
            spot: Vec2::new(60.0, 34.0),
            at: 0.0,
        });
        e.ball.owner = None;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.2, geometry::PITCH_WIDTH / 2.0);
        e.ball.height = 0.3;
        assert!(e.check_ball_rules());
        assert_eq!(e.teams[0].score, 0);
        assert!(e.events().iter().any(|ev| matches!(
            ev.kind,
            MatchEventKind::GoalDisallowed {
                reason: GoalDisallowedReason::Foul,
                ..
            }
        )));
        assert_eq!(e.restart_kind, RestartKind::FreeKick);
        assert_eq!(e.restart_team, 1);
    }

    #[test]
    fn a_goal_after_an_attacking_handball_is_disallowed() {
        let mut e = engine(CompetitionRules::standard(), 209);
        e.phase = MatchPhase::Playing;
        e.last_infraction = Some(Infraction {
            team: 0,
            kind: InfractionKind::Handball,
            spot: Vec2::new(100.0, 34.0),
            at: 0.0,
        });
        e.ball.owner = None;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.2, geometry::PITCH_WIDTH / 2.0);
        e.ball.height = 0.3;
        assert!(e.check_ball_rules());
        assert_eq!(e.teams[0].score, 0);
        assert!(e.events().iter().any(|ev| matches!(
            ev.kind,
            MatchEventKind::GoalDisallowed {
                reason: GoalDisallowedReason::Handball,
                ..
            }
        )));
    }

    #[test]
    fn a_deliberate_handball_in_the_box_is_a_penalty() {
        let mut e = engine(CompetitionRules::standard(), 210);
        e.ball.pos = Vec2::new(10.0, 34.0); // área del arco que defiende el equipo 0
        e.commit_handball(0, 4, true);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Handball { .. })));
        assert_eq!(e.restart_kind, RestartKind::Penalty);
        assert_eq!(e.restart_team, 1);
    }

    #[test]
    fn a_handball_outside_the_box_is_a_direct_free_kick() {
        let mut e = engine(CompetitionRules::standard(), 211);
        e.ball.pos = Vec2::new(50.0, 34.0);
        e.commit_handball(0, 4, true);
        assert_eq!(e.restart_kind, RestartKind::FreeKick);
        assert_eq!(e.restart_team, 1);
        assert!(!e.free_kick_is_indirect());
    }

    #[test]
    fn an_attacking_handball_in_the_box_is_a_defending_free_kick() {
        let mut e = engine(CompetitionRules::standard(), 215);
        // El equipo 0 ataca +x: su mano en el área rival no puede ser penal.
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH - 10.0, 34.0);
        e.commit_handball(0, 4, true);
        assert_eq!(e.restart_kind, RestartKind::FreeKick);
        assert_eq!(e.restart_team, 1);
        assert_eq!(e.stats.penalties_awarded[0], 0);
        assert_eq!(e.stats.penalties_awarded[1], 0);
    }

    #[test]
    fn a_goal_after_an_accidental_handball_is_always_disallowed() {
        let goal_line = geometry::PITCH_LENGTH + BALL_RADIUS + 0.2;
        // Mano accidental del goleador: el gol no vale.
        let mut e = engine(CompetitionRules::standard(), 350);
        e.phase = MatchPhase::Playing;
        e.hand_touch = Some(HandTouch {
            team: 0,
            spot: Vec2::new(95.0, 34.0),
        });
        e.ball.owner = None;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = Vec2::new(goal_line, 34.0);
        e.ball.height = 0.3;
        assert!(e.check_ball_rules());
        assert_eq!(e.teams[0].score + e.teams[1].score, 0);
        assert!(e.events().iter().any(|ev| matches!(
            ev.kind,
            MatchEventKind::GoalDisallowed {
                reason: GoalDisallowedReason::Handball,
                ..
            }
        )));
        assert_eq!(e.restart_kind, RestartKind::FreeKick);
        assert_eq!(e.restart_team, 1);
        // Mano de un compañero antes del gol: también se anula.
        let mut e = engine(CompetitionRules::standard(), 351);
        e.phase = MatchPhase::Playing;
        e.hand_touch = Some(HandTouch {
            team: 0,
            spot: Vec2::new(90.0, 30.0),
        });
        e.ball.owner = None;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = Vec2::new(goal_line, 34.0);
        e.ball.height = 0.3;
        assert!(e.check_ball_rules());
        assert_eq!(e.teams[0].score + e.teams[1].score, 0);
        // Mano del defensor antes del gol: el gol vale.
        let mut e = engine(CompetitionRules::standard(), 352);
        e.phase = MatchPhase::Playing;
        e.hand_touch = Some(HandTouch {
            team: 1,
            spot: Vec2::new(95.0, 34.0),
        });
        e.ball.owner = None;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = Vec2::new(goal_line, 34.0);
        e.ball.height = 0.3;
        assert!(e.check_ball_rules());
        assert_eq!(e.teams[0].score, 1, "la mano del defensor no anula el gol");
    }

    #[test]
    fn a_handball_on_the_goal_line_is_a_penalty_and_a_red() {
        let mut e = engine(CompetitionRules::standard(), 353);
        e.phase = MatchPhase::Playing;
        let outfield = e.pick_player(0, |p| !p.is_goalkeeper()).unwrap();
        e.teams[0].players[outfield].pos = Vec2::new(1.0, 34.0);
        e.ball.pos = Vec2::new(1.0, 34.0);
        e.ball.velocity = Vec2::new(-20.0, 0.0);
        e.ball.height = 0.4;
        e.commit_handball(0, outfield, true);
        assert_eq!(e.restart_kind, RestartKind::Penalty);
        assert_eq!(e.restart_team, 1);
        assert!(
            e.card_log()
                .iter()
                .any(|card| card.card == CardKind::Red && card.reason == CardReason::Handball),
            "{:?}",
            e.card_log()
        );
    }

    #[test]
    fn a_keeper_handling_in_his_area_gets_no_red_and_no_penalty() {
        let mut e = engine(CompetitionRules::standard(), 354);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(5.0, 34.0);
        e.ball.pos = Vec2::new(5.0, 34.0);
        e.ball.velocity = Vec2::new(-20.0, 0.0);
        e.ball.height = 0.4;
        e.commit_handball(0, gk, true);
        assert!(
            e.card_log().iter().all(|card| card.card != CardKind::Red),
            "{:?}",
            e.card_log()
        );
        assert_eq!(e.stats.penalties_awarded[1], 0, "el arquero no da penal");
        assert_eq!(e.restart_kind, RestartKind::FreeKick);
        assert!(e.free_kick_is_indirect(), "en su área es indirecto");
    }

    #[test]
    fn an_accidental_handball_does_not_give_a_card() {
        let mut e = engine(CompetitionRules::standard(), 355);
        e.phase = MatchPhase::Playing;
        e.ball.pos = Vec2::new(50.0, 34.0);
        e.commit_handball(0, 4, false);
        assert!(e.card_log().is_empty(), "{:?}", e.card_log());
        assert_eq!(e.phase, MatchPhase::Playing, "el roce no detiene el juego");
    }

    #[test]
    fn handball_situation_tells_a_deliberate_arm_from_a_natural_one() {
        let mut e = engine(CompetitionRules::standard(), 216);
        let player = e.pick_player(0, |p| !p.is_goalkeeper()).unwrap();
        e.teams[0].players[player].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[player].facing = Vec2::X;
        e.ball.pos = Vec2::new(50.6, 34.0);
        e.ball.height = 0.9;
        e.ball.velocity = Vec2::new(-6.0, 0.0);
        // Brazo pegado, sin gesto: toque natural.
        e.teams[0].players[player].sprint = false;
        e.teams[0].players[player].jump_timer = 0.0;
        e.teams[0].players[player].vel = Vec2::ZERO;
        e.teams[0].players[player].shielding = true;
        let natural = e.handball_situation(0, player);
        let natural_assessment = crate::rules::assess_handball(&natural);
        // Brazo despegado por el salto y el movimiento hacia el balón.
        e.teams[0].players[player].jump_timer = 0.3;
        e.teams[0].players[player].sprint = true;
        e.teams[0].players[player].vel = Vec2::new(5.0, 0.0);
        e.teams[0].players[player].shielding = false;
        let deliberate = e.handball_situation(0, player);
        let deliberate_assessment = crate::rules::assess_handball(&deliberate);
        assert!(
            deliberate_assessment.offense > natural_assessment.offense,
            "mano deliberada {} vs natural {}",
            deliberate_assessment.offense,
            natural_assessment.offense
        );
        // Con las mismas tiradas, el gesto antinatural se cobra y el natural no.
        assert_eq!(
            crate::rules::handball_decision(&deliberate, 0.0, 0.5),
            crate::rules::HandballDecision::Deliberate
        );
        assert_ne!(
            crate::rules::handball_decision(&natural, 0.0, 0.5),
            crate::rules::HandballDecision::Deliberate
        );
    }

    #[test]
    fn a_goalkeeper_handling_outside_his_area_is_a_handball() {
        let mut e = engine(CompetitionRules::standard(), 212);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(40.0, 34.0); // lejos de su área
        e.give_ball_to(0, gk);
        e.ball.pos = e.teams[0].players[gk].pos;
        e.update_keeper_hold(0.1);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Handball { .. })));
        assert_eq!(e.restart_kind, RestartKind::FreeKick);
        assert_eq!(e.restart_team, 1);
    }

    #[test]
    fn penalty_retake_rules_follow_law_14() {
        // Gol con invasión atacante: se repite.
        assert_eq!(
            MatchEngine::penalty_outcome(true, true, false, false),
            PenaltyOutcome::Retake
        );
        // Gol con arquero adelantado o invasión defensiva: vale.
        assert_eq!(
            MatchEngine::penalty_outcome(true, false, true, true),
            PenaltyOutcome::Goal
        );
        // Errado con arquero adelantado o invasión defensiva: se repite.
        assert_eq!(
            MatchEngine::penalty_outcome(false, false, true, false),
            PenaltyOutcome::Retake
        );
        assert_eq!(
            MatchEngine::penalty_outcome(false, false, false, true),
            PenaltyOutcome::Retake
        );
        // Errado con invasión atacante o limpio: no se repite.
        assert_eq!(
            MatchEngine::penalty_outcome(false, true, false, false),
            PenaltyOutcome::Miss
        );
        assert_eq!(
            MatchEngine::penalty_outcome(false, false, false, false),
            PenaltyOutcome::Miss
        );
    }

    #[test]
    fn a_penalty_is_retaken_when_the_keeper_is_off_his_line() {
        let mut e = engine(CompetitionRules::standard(), 213);
        e.phase = MatchPhase::Penalty { team: 0 };
        e.resolve_penalty(0, false, PenaltyOutcome::Retake);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::PenaltyRetake { .. })));
        assert_eq!(e.penalty_retakes, 1);
        assert!(matches!(e.phase, MatchPhase::Penalty { .. }));
    }

    #[test]
    fn penalty_situation_detects_encroachment_and_keeper_off_line() {
        let mut e = engine(CompetitionRules::standard(), 214);
        let spot = geometry::penalty_spot(GoalSide::Right);
        e.begin_restart(RestartKind::Penalty, 0, spot);
        let situation = e.penalty_situation(0);
        assert_eq!(
            situation,
            PenaltySituation::default(),
            "bien ubicados: {situation:?}"
        );
        // Un atacante invade el área.
        let shooter = e.pick_player(0, |p| !p.is_goalkeeper()).unwrap();
        let invader = (0..e.teams[0].players.len())
            .find(|i| {
                *i != shooter
                    && e.teams[0].players[*i].on_pitch
                    && !e.teams[0].players[*i].is_goalkeeper()
            })
            .unwrap();
        e.teams[0].players[invader].pos = spot + Vec2::new(-2.0, 1.0);
        let situation = e.penalty_situation(0);
        assert!(
            situation.attacker_encroach,
            "debe detectar la invasión atacante"
        );
        // El arquero se adelanta.
        let gk = e.teams[1].goalkeeper_index().unwrap();
        e.teams[1].players[gk].pos.x -= 1.5;
        let situation = e.penalty_situation(0);
        assert!(
            situation.keeper_off_line,
            "debe detectar al arquero adelantado"
        );
    }

    // ------------------------------------------------------------------
    // Ley 14 en el penal ejecutado por el humano (set piece)
    // ------------------------------------------------------------------

    /// Deja un penal listo para ejecutar por el humano, en fase de set piece.
    fn human_penalty(seed: u64) -> MatchEngine {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.set_human_team(Some(0));
        e.begin_penalty(0);
        e.execute_restart();
        assert!(matches!(
            e.phase,
            MatchPhase::SetPiece {
                kind: RestartKind::Penalty,
                ..
            }
        ));
        e
    }

    /// El humano remata el penal: la situación de Ley 14 queda congelada.
    fn take_human_penalty(e: &mut MatchEngine) {
        e.apply_input(PlayerInput {
            shoot: true,
            shot_power: 0.8,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(
            e.pending_penalty.is_some(),
            "el remate debe quedar pendiente de resolución"
        );
        assert_eq!(e.phase, MatchPhase::Playing);
    }

    /// Fuerza el resultado del remate pendiente: cruzó la línea dentro del arco.
    fn force_penalty_goal(e: &mut MatchEngine) {
        e.ball.owner = None;
        e.ball.velocity = Vec2::ZERO;
        e.ball.vertical_velocity = 0.0;
        e.ball.height = 0.3;
        e.ball.pos = Vec2::new(
            geometry::PITCH_LENGTH + 0.2,
            geometry::PITCH_WIDTH / 2.0,
        );
        assert!(e.check_ball_rules());
    }

    /// Fuerza el resultado del remate pendiente: se fue afuera.
    fn force_penalty_miss(e: &mut MatchEngine) {
        e.ball.owner = None;
        e.ball.velocity = Vec2::ZERO;
        e.ball.vertical_velocity = 0.0;
        e.ball.height = 0.3;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.2, 2.0);
        assert!(e.check_ball_rules());
    }

    fn put_attacker_in_the_area(e: &mut MatchEngine) {
        let taker = e.set_piece.as_ref().map(|piece| piece.taker).unwrap_or(0);
        let spot = geometry::penalty_spot(GoalSide::Right);
        let invader = (0..e.teams[0].players.len())
            .find(|i| {
                *i != taker
                    && e.teams[0].players[*i].on_pitch
                    && !e.teams[0].players[*i].is_goalkeeper()
            })
            .unwrap();
        e.teams[0].players[invader].pos = spot + Vec2::new(-2.0, 1.0);
    }

    fn put_defender_in_the_area(e: &mut MatchEngine) {
        let spot = geometry::penalty_spot(GoalSide::Right);
        let invader = (0..e.teams[1].players.len())
            .find(|i| e.teams[1].players[*i].on_pitch && !e.teams[1].players[*i].is_goalkeeper())
            .unwrap();
        e.teams[1].players[invader].pos = spot + Vec2::new(-2.0, 1.0);
    }

    fn has_event(e: &MatchEngine, kind: &str) -> bool {
        e.events().iter().any(|ev| match &ev.kind {
            MatchEventKind::PenaltyGoal { .. } => kind == "goal",
            MatchEventKind::PenaltyMiss { .. } => kind == "miss",
            MatchEventKind::PenaltyRetake { .. } => kind == "retake",
            _ => false,
        })
    }

    #[test]
    fn a_human_penalty_goal_counts() {
        let mut e = human_penalty(300);
        take_human_penalty(&mut e);
        force_penalty_goal(&mut e);
        assert!(has_event(&e, "goal"), "debe emitirse PenaltyGoal");
        assert_eq!(e.teams[0].score, 1);
        assert_eq!(e.restart_kind, RestartKind::Kickoff);
    }

    #[test]
    fn a_defender_invading_the_area_does_not_cancel_the_goal() {
        let mut e = human_penalty(301);
        put_defender_in_the_area(&mut e);
        take_human_penalty(&mut e);
        force_penalty_goal(&mut e);
        assert!(has_event(&e, "goal"), "el gol vale con invasión defensiva");
        assert!(!has_event(&e, "retake"));
        assert_eq!(e.teams[0].score, 1);
    }

    #[test]
    fn an_attacker_invading_the_area_retakes_a_scored_penalty() {
        let mut e = human_penalty(302);
        put_attacker_in_the_area(&mut e);
        take_human_penalty(&mut e);
        force_penalty_goal(&mut e);
        assert!(has_event(&e, "retake"), "invasión atacante: se repite");
        assert!(!has_event(&e, "goal"));
        assert_eq!(e.teams[0].score, 0);
        assert_eq!(e.penalty_retakes, 1);
        assert!(matches!(e.phase, MatchPhase::Penalty { .. }));
    }

    #[test]
    fn an_attacker_invasion_does_not_retake_a_missed_penalty() {
        let mut e = human_penalty(303);
        put_attacker_in_the_area(&mut e);
        take_human_penalty(&mut e);
        force_penalty_miss(&mut e);
        assert!(has_event(&e, "miss"), "sin gol e invasión atacante: no se repite");
        assert!(!has_event(&e, "retake"));
    }

    #[test]
    fn a_keeper_off_his_line_retakes_a_missed_penalty() {
        let mut e = human_penalty(304);
        let gk = e.teams[1].goalkeeper_index().unwrap();
        e.teams[1].players[gk].pos.x -= 1.5;
        take_human_penalty(&mut e);
        force_penalty_miss(&mut e);
        assert!(has_event(&e, "retake"), "arquero adelantado: se repite");
        assert!(matches!(e.phase, MatchPhase::Penalty { .. }));
    }

    #[test]
    fn a_clean_miss_is_a_penalty_miss_with_goal_kick() {
        let mut e = human_penalty(305);
        take_human_penalty(&mut e);
        force_penalty_miss(&mut e);
        assert!(has_event(&e, "miss"));
        assert_eq!(e.restart_kind, RestartKind::GoalKick);
        assert_eq!(e.restart_team, 1);
    }

    #[test]
    fn a_retaken_penalty_is_taken_again_and_can_be_scored() {
        let mut e = human_penalty(306);
        put_attacker_in_the_area(&mut e);
        take_human_penalty(&mut e);
        force_penalty_goal(&mut e);
        assert!(matches!(e.phase, MatchPhase::Penalty { .. }));
        // Se vuelve a ejecutar: el invasor queda reubicado y el segundo remate vale.
        e.execute_restart();
        assert!(matches!(
            e.phase,
            MatchPhase::SetPiece {
                kind: RestartKind::Penalty,
                ..
            }
        ));
        let situation = e.penalty_situation(0);
        assert_eq!(
            situation,
            PenaltySituation::default(),
            "la retoma reubica a todos: {situation:?}"
        );
        take_human_penalty(&mut e);
        force_penalty_goal(&mut e);
        assert_eq!(e.teams[0].score, 1);
    }

    #[test]
    fn an_expired_penalty_set_piece_takes_the_penalty() {
        let mut e = human_penalty(307);
        let (_, _, timer) = e.set_piece_state().expect("penal en set piece");
        let steps = (timer * 60.0).ceil() as usize + 2;
        for _ in 0..steps {
            e.step(1.0 / 60.0);
        }
        assert!(e.set_piece_state().is_none());
        assert!(e.pending_penalty.is_some(), "el saque automático remata");
    }

    #[test]
    fn a_human_penalty_at_the_end_of_the_half_is_completed() {
        let mut e = human_penalty(310);
        e.clock.half = 1;
        e.clock.elapsed = e.half_end(1) + e.added_time() + 1.0;
        take_human_penalty(&mut e);
        // La mitad no termina mientras el penal está en el aire (Ley 7/14).
        e.fixed_update();
        assert!(
            matches!(e.phase, MatchPhase::Playing),
            "no debe cerrarse la mitad: {:?}",
            e.phase
        );
        assert_eq!(e.clock.half, 1);
        force_penalty_goal(&mut e);
        assert!(matches!(e.phase, MatchPhase::Kickoff { .. }));
    }

    #[test]
    fn a_saved_penalty_closes_the_attempt() {
        let mut e = human_penalty(308);
        take_human_penalty(&mut e);
        let gk = e.teams[1].goalkeeper_index().unwrap();
        e.teams[1].players[gk].pos = Vec2::new(
            geometry::PITCH_LENGTH - 11.5,
            geometry::PITCH_WIDTH / 2.0,
        );
        let mut saved = false;
        for _ in 0..200 {
            e.ball.owner = None;
            e.ball.pos = Vec2::new(
                geometry::PITCH_LENGTH - 12.0,
                geometry::PITCH_WIDTH / 2.0,
            );
            e.ball.velocity = Vec2::new(12.0, 0.0);
            e.ball.height = 0.3;
            // Cada intento del test es un remate nuevo: se vuelve a tirar.
            if let Some(pending) = e.pending_penalty.as_mut() {
                pending.save_checked = false;
            }
            e.check_goalkeeper_save(FIXED_DT);
            if e.pending_penalty.is_none() {
                saved = true;
                break;
            }
        }
        assert!(saved, "alguna tirada debe terminar en atajada");
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Save { .. })));
        assert!(
            has_event(&e, "miss") || has_event(&e, "retake"),
            "la atajada se resuelve con la Ley 14"
        );
    }

    #[test]
    fn a_penalty_claimed_by_the_rival_is_resolved() {
        let mut e = human_penalty(309);
        take_human_penalty(&mut e);
        let defender = (0..e.teams[1].players.len())
            .find(|i| e.teams[1].players[*i].on_pitch && !e.teams[1].players[*i].is_goalkeeper())
            .unwrap();
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: defender,
        });
        e.fixed_update();
        assert!(e.pending_penalty.is_none(), "el rival se quedó con la pelota");
        assert!(has_event(&e, "miss") || has_event(&e, "retake"));
    }

    #[test]
    fn a_double_touch_by_the_restart_taker_is_an_indirect_free_kick() {
        let mut e = engine(CompetitionRules::standard(), 215);
        let taker = PlayerRef { team: 0, player: 3 };
        e.restart_taker = Some(taker);
        // Otro jugador toca: se libera la marca.
        assert!(!e.register_touch(PlayerRef { team: 1, player: 0 }));
        assert!(e.restart_taker.is_none());
        // El ejecutor vuelve a tocar sin que nadie más lo haga: doble toque.
        e.restart_taker = Some(taker);
        assert!(e.register_touch(taker));
        e.commit_double_touch(0);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::DoubleTouch { .. })));
        assert_eq!(e.restart_team, 1);
        assert!(e.free_kick_is_indirect());
    }

    #[test]
    fn a_dropped_ball_restarts_with_the_last_team_and_keeps_rivals_away() {
        let mut e = engine(CompetitionRules::standard(), 216);
        e.phase = MatchPhase::Playing;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        e.drop_ball(Vec2::new(50.0, 34.0));
        assert_eq!(e.ball.owner.map(|o| o.team), Some(0));
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::DroppedBall { .. })));
        for p in e
            .teams[1]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
        {
            assert!(
                p.pos.distance(e.ball.pos) >= DROPPED_BALL_DISTANCE - 0.01,
                "rival a {:?}",
                p.pos
            );
        }
    }

    #[test]
    fn dangerous_play_is_indirect() {
        assert!(MatchEngine::dangerous_play(true, 1.0, 0.1));
        assert!(!MatchEngine::dangerous_play(true, 3.0, 0.1));
        assert!(!MatchEngine::dangerous_play(false, 1.0, 0.1));
        assert!(!MatchEngine::dangerous_play(true, 1.0, 0.9));
    }

    #[test]
    fn an_attacker_foul_gives_the_free_kick_to_the_defender() {
        let mut e = engine(CompetitionRules::standard(), 217);
        e.teams[1].tactics.tempo = 0;
        e.ball.pos = Vec2::new(60.0, 34.0);
        e.ball.owner = Some(PlayerRef { team: 1, player: 5 });
        e.commit_foul(0, 5);
        assert_eq!(e.restart_kind, RestartKind::FreeKick);
        assert_eq!(e.restart_team, 1);
        assert!(!e.free_kick_is_indirect());
    }

    #[test]
    fn a_full_match_announces_added_time() {
        let mut e = engine(CompetitionRules::standard(), 218);
        e.simulate_to_end();
        assert!(e.finished());
        let announcements: Vec<u16> = e
            .events()
            .iter()
            .filter_map(|ev| match ev.kind {
                MatchEventKind::AddedTime { seconds } => Some(seconds),
                _ => None,
            })
            .collect();
        assert!(
            announcements.len() >= 2,
            "debe anunciarse en cada mitad: {announcements:?}"
        );
        assert!(announcements.iter().all(|s| *s >= 30));
    }

    // ------------------------------------------------------------------
    // Remates con altura, arquero con manos, saque de arco y córner
    // ------------------------------------------------------------------

    /// Pico de altura (m) de un impulso vertical.
    fn apex_of(lift: f32, gravity: f32) -> f32 {
        lift * lift / (2.0 * gravity.max(0.1))
    }

    #[test]
    fn a_normal_shot_flies_above_the_ground() {
        let mut e = engine(CompetitionRules::standard(), 900);
        e.phase = MatchPhase::Playing;
        let shooter = outfield_index(&e, 0);
        let owner = PlayerRef {
            team: 0,
            player: shooter,
        };
        e.teams[0].players[shooter].pos = Vec2::new(60.0, 34.0);
        e.ball.owner = Some(owner);
        e.ball.pos = e.teams[0].players[shooter].pos;
        e.shoot(owner, 40.0);
        let physics = e.effective_physics();
        let mut max_height = 0.0f32;
        for _ in 0..150 {
            e.ball.step(FIXED_DT, &physics);
            max_height = max_height.max(e.ball.height);
        }
        assert!(
            max_height > 0.5,
            "un remate normal debe levantarse: {max_height}"
        );
        assert_eq!(e.stats.shots_lifted[0], 1, "la métrica cuenta el remate elevado");
        assert!(e.stats.lifted_shot_percent()[0] > 50.0);
    }

    #[test]
    fn shot_height_depends_on_distance_power_and_kind() {
        let e = engine(CompetitionRules::standard(), 901);
        let gravity = e.effective_physics().gravity;
        let near = apex_of(e.shot_lift_and_speed(10.0, 0.6, ShotKind::Normal).0, gravity);
        let far = apex_of(e.shot_lift_and_speed(35.0, 0.6, ShotKind::Normal).0, gravity);
        assert!(near > 0.5, "hasta un remate corto se levanta algo: {near}");
        assert!(far > near, "de lejos se levanta más: {near} vs {far}");
        let weak = e.shot_lift_and_speed(25.0, 0.2, ShotKind::Normal);
        let strong = e.shot_lift_and_speed(25.0, 1.0, ShotKind::Normal);
        assert!(
            apex_of(weak.0, gravity) > 0.5 && apex_of(strong.0, gravity) > 0.5,
            "con cualquier potencia el remate se levanta: {} / {}",
            apex_of(weak.0, gravity),
            apex_of(strong.0, gravity)
        );
        assert!(
            strong.1 > weak.1,
            "más potencia, más velocidad: {} vs {}",
            weak.1,
            strong.1
        );
        let low = apex_of(e.shot_lift_and_speed(30.0, 0.9, ShotKind::Low).0, gravity);
        let chip = apex_of(e.shot_lift_and_speed(30.0, 0.9, ShotKind::Chip).0, gravity);
        assert!(low < 0.1, "el remate bajo va a ras: {low}");
        assert!(chip > 2.0, "el bombeado pasa por arriba: {chip}");
    }

    #[test]
    fn most_normal_shots_are_lifted() {
        let e = engine(CompetitionRules::standard(), 902);
        let gravity = e.effective_physics().gravity;
        let mut total = 0;
        let mut lifted = 0;
        for distance in [8.0, 14.0, 20.0, 26.0, 32.0, 40.0] {
            for power in [0.3, 0.5, 0.7, 0.9] {
                total += 1;
                let apex = apex_of(
                    e.shot_lift_and_speed(distance, power, ShotKind::Normal).0,
                    gravity,
                );
                if apex > 0.5 {
                    lifted += 1;
                }
            }
        }
        assert!(
            lifted * 100 / total >= 70,
            "al menos el 70% de los remates normales tienen vuelo real: {lifted}/{total}"
        );
    }

    #[test]
    fn a_keeper_catches_a_shot_with_his_hands() {
        let mut caught = false;
        let mut hand_saves = 0;
        for seed in 0..40u64 {
            let mut e = engine(CompetitionRules::standard(), seed);
            e.phase = MatchPhase::Playing;
            let gk = e.teams[1].goalkeeper_index().unwrap();
            e.teams[1].players[gk].pos = Vec2::new(103.0, 34.0);
            e.ball.owner = None;
            e.ball.pos = Vec2::new(98.5, 34.0);
            e.ball.velocity = Vec2::new(10.0, 0.0);
            e.ball.height = 0.5;
            e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
            for _ in 0..80 {
                e.check_goalkeeper_save(FIXED_DT);
                if e.ball.owner == Some(PlayerRef { team: 1, player: gk }) {
                    caught = true;
                    break;
                }
                if e.ball.owner.is_some() {
                    break;
                }
                let physics = e.effective_physics();
                e.ball.step(FIXED_DT, &physics);
            }
            hand_saves += e.stats.keeper_hand_saves[1];
            if caught {
                e.update_possession();
                assert!(
                    e.ball.height > 0.8,
                    "el arquero la tiene en las manos, no en los pies: {}",
                    e.ball.height
                );
                assert!(
                    e.teams[1].players[gk].dive_timer > 0.0,
                    "la atajada deja la pose de estirada/manos"
                );
                break;
            }
        }
        assert!(caught, "el arquero debe atrapar algún remate con las manos");
        assert!(hand_saves > 0, "la métrica de atajadas con manos lo cuenta");
    }

    #[test]
    fn keeper_possession_is_at_hand_height() {
        let mut e = engine(CompetitionRules::standard(), 904);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(6.0, 34.0);
        e.teams[0].players[gk].facing = Vec2::X;
        e.give_ball_to(0, gk);
        e.update_possession();
        assert!(
            e.ball.height > 0.8,
            "con las manos el balón va a la altura de los guantes: {}",
            e.ball.height
        );
        assert!(
            (e.ball.pos - e.teams[0].players[gk].pos).length() < 1.0,
            "el balón va delante del pecho: {:?}",
            e.ball.pos
        );
        // Fuera del área no puede usar las manos: el balón vuelve al pie.
        e.teams[0].players[gk].pos = Vec2::new(40.0, 34.0);
        e.update_possession();
        assert_eq!(e.ball.height, 0.0);
    }

    #[test]
    fn a_keeper_does_not_claim_a_ball_out_of_his_reach() {
        let mut e = engine(CompetitionRules::standard(), 905);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[1].goalkeeper_index().unwrap();
        e.teams[1].players[gk].pos = Vec2::new(103.0, 34.0);
        e.ball.owner = None;
        e.ball.pos = Vec2::new(95.0, 34.0);
        e.ball.velocity = Vec2::new(0.5, 0.0);
        e.ball.height = 0.5;
        for _ in 0..120 {
            e.check_goalkeeper_save(FIXED_DT);
        }
        assert!(e.ball.owner.is_none(), "no llega a 8 m: no puede embolsarla");
    }

    #[test]
    fn an_ai_goal_kick_is_a_real_lofted_clearance() {
        let mut e = engine(CompetitionRules::standard(), 906);
        e.begin_restart(
            RestartKind::GoalKick,
            1,
            Vec2::new(geometry::PITCH_LENGTH - 5.5, 34.0),
        );
        e.execute_restart();
        assert!(e.ball.owner.is_none(), "el saque de arco sale del pie");
        assert!(
            e.ball.vertical_velocity > 5.0,
            "la IA saca de arco con trayectoria elevada real: {}",
            e.ball.vertical_velocity
        );
    }

    #[test]
    fn a_corner_plan_populates_both_teams_in_the_box() {
        let mut e = engine(CompetitionRules::standard(), 907);
        e.set_human_team(Some(0));
        e.set_time_scale(1.0);
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(geometry::PITCH_LENGTH, 0.0));
        let side = geometry::attacking_goal(e.teams[0].attacking_dir);
        let in_box = |e: &MatchEngine, team: usize| {
            e.teams[team]
                .players
                .iter()
                .filter(|p| p.on_pitch && !p.sent_off && geometry::in_penalty_area(p.pos, side))
                .count()
        };
        assert_eq!(
            in_box(&e, 0),
            5,
            "un córner jugable mete cinco atacantes al área"
        );
        // Los defensores van a marcar: al menos tres apuntan al área y con el
        // correr de la jugada entran.
        let marking = e.teams[1]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && geometry::in_penalty_area(p.target, side))
            .count();
        assert!(marking >= 3, "defensores marcando en el área: {marking}");
        // Pausa de escena + espera del córner (2.5 s de juego) + entrada al área.
        for _ in 0..400 {
            e.fixed_update();
        }
        assert!(
            in_box(&e, 1) >= 2,
            "con la jugada en marcha hay defensores en el área: {}",
            in_box(&e, 1)
        );
    }

    #[test]
    fn corner_runners_creep_toward_the_goal_before_the_cross() {
        let mut e = engine(CompetitionRules::standard(), 908);
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(geometry::PITCH_LENGTH, 0.0));
        let goal = geometry::goal_center(geometry::attacking_goal(e.teams[0].attacking_dir));
        let early = e.corner_plan(0, 0.0);
        let late = e.corner_plan(0, 1.0);
        let attacker = |plan: &[(usize, usize, Vec2)]| {
            plan.iter()
                .find(|(team, _, _)| *team == 0)
                .map(|(_, _, spot)| *spot)
                .unwrap()
        };
        let before = attacker(&early);
        let after = attacker(&late);
        assert!(
            after.distance(goal) < before.distance(goal),
            "el atacante ataca el centro: {before:?} -> {after:?}"
        );
    }

    #[test]
    fn corner_auto_selection_picks_the_best_headers() {
        let mut e = engine(CompetitionRules::standard(), 1201);
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(geometry::PITCH_LENGTH, 0.0));
        let plan = e.corner_assignments(0);
        let box_players: Vec<usize> = plan
            .iter()
            .filter(|assignment| assignment.role.is_box())
            .map(|assignment| assignment.player)
            .collect();
        assert_eq!(box_players.len(), 5, "nivel 2 puebla el área con cinco");
        let assigned: Vec<usize> = plan.iter().map(|assignment| assignment.player).collect();
        let worst_selected = box_players
            .iter()
            .map(|index| e.teams[0].players[*index].header_rating())
            .fold(f32::MAX, f32::min);
        for (index, p) in e.teams[0].players.iter().enumerate() {
            if p.on_pitch && !p.sent_off && !p.is_goalkeeper() && !assigned.contains(&index) {
                assert!(
                    p.header_rating() <= worst_selected + 1e-3,
                    "quedó afuera un mejor cabeceador que los elegidos: {index}"
                );
            }
        }
        let best = e.teams[0]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .max_by(|a, b| {
                a.1.header_rating()
                    .partial_cmp(&b.1.header_rating())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(index, _)| index)
            .unwrap();
        assert!(
            box_players.contains(&best),
            "el mejor cabeceador ataca el área"
        );
        let mut unique = assigned.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), assigned.len(), "nadie cumple dos roles");
    }

    #[test]
    fn manual_corner_roles_win_over_automatic_selection() {
        let mut e = engine(CompetitionRules::standard(), 1202);
        let outfield: Vec<usize> = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .filter(|index| !e.teams[0].players[*index].is_goalkeeper())
            .collect();
        let header = |index: usize| e.teams[0].players[index].header_rating();
        let worst = *outfield
            .iter()
            .min_by(|a, b| header(**a).partial_cmp(&header(**b)).unwrap())
            .unwrap();
        let crosser = *outfield
            .iter()
            .filter(|index| **index != worst)
            .max_by_key(|index| e.teams[0].players[**index].attributes.passing)
            .unwrap();
        e.set_corner_role(0, worst, Some(SetPieceRole::NearPost));
        e.set_corner_role(0, crosser, Some(SetPieceRole::Taker));
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(geometry::PITCH_LENGTH, 0.0));
        let plan = e.corner_assignments(0);
        assert_eq!(
            plan.iter()
                .find(|assignment| assignment.role == SetPieceRole::NearPost)
                .map(|assignment| assignment.player),
            Some(worst),
            "la asignación manual al primer palo manda"
        );
        assert_eq!(
            plan.iter()
                .find(|assignment| assignment.role == SetPieceRole::Taker)
                .map(|assignment| assignment.player),
            Some(crosser),
            "el ejecutor elegido a mano manda"
        );
    }

    #[test]
    fn corner_runners_follow_the_attack_support_level() {
        let mut e = engine(CompetitionRules::standard(), 1203);
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(geometry::PITCH_LENGTH, 0.0));
        let runners = |e: &MatchEngine| {
            e.corner_assignments(0)
                .iter()
                .filter(|assignment| assignment.role.is_box())
                .count()
        };
        let mut instructions = e.base_instructions(0);
        instructions.attack_support = 1;
        e.set_instructions(0, instructions);
        assert_eq!(runners(&e), 3);
        instructions.attack_support = 2;
        e.set_instructions(0, instructions);
        assert_eq!(runners(&e), 5);
        instructions.attack_support = 3;
        e.set_instructions(0, instructions);
        assert_eq!(runners(&e), 6);
    }

    #[test]
    fn free_kick_attack_fills_the_box_and_scales_with_support() {
        let box_count = |level: u8| {
            let mut e = engine(CompetitionRules::standard(), 1204);
            let mut instructions = e.base_instructions(0);
            instructions.attack_support = level;
            e.set_instructions(0, instructions);
            e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(80.0, 34.0));
            let side = geometry::attacking_goal(e.teams[0].attacking_dir);
            e.teams[0]
                .players
                .iter()
                .filter(|p| {
                    p.on_pitch
                        && !p.sent_off
                        && !p.is_goalkeeper()
                        && geometry::in_penalty_area(p.target, side)
                })
                .count()
        };
        assert_eq!(box_count(1), 3, "nivel 1 manda tres al área");
        assert_eq!(box_count(2), 5, "nivel 2 manda cinco al área");
        assert_eq!(box_count(3), 6, "nivel 3 suma la segunda ola");
    }

    #[test]
    fn man_marking_follows_the_assigned_opponent() {
        let mut e = engine(CompetitionRules::standard(), 1205);
        let defender = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|index| e.teams[0].players[*index].position.is_defender())
            .unwrap();
        let marked = e.teams[1]
            .on_pitch_indices()
            .into_iter()
            .find(|index| !e.teams[1].players[*index].is_goalkeeper())
            .unwrap();
        let marked_id = e.teams[1].players[marked].player_id;
        e.set_player_duty(0, defender, PlayerDuty::ManMark(marked_id));
        e.teams[1].players[marked].pos = Vec2::new(70.0, 18.0);
        e.ball.pos = e.teams[1].players[marked].pos;
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: marked,
        });
        let target = e.compute_target(0, defender, None, Some(1));
        let opponent = e.teams[1].players[marked].pos;
        assert!(
            target.distance(opponent) < 3.0,
            "sigue al marcado: {target:?} vs {opponent:?}"
        );
        // Del lado del arco propio, no encima del rival.
        let own_goal = geometry::goal_center(geometry::defending_goal(e.teams[0].attacking_dir));
        assert!(
            target.distance(own_goal) < opponent.distance(own_goal),
            "marca por delante del rival"
        );
    }

    #[test]
    fn individual_duties_shift_the_formation_base() {
        let mut e = engine(CompetitionRules::standard(), 1206);
        let index = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|index| !e.teams[0].players[*index].is_goalkeeper())
            .unwrap();
        let base = |e: &MatchEngine| {
            let p = &e.teams[0].players[index];
            e.tactical_base(0, p, true)
        };
        let neutral = base(&e);
        e.set_player_duty(0, index, PlayerDuty::AlwaysAttack);
        let attacking = base(&e);
        assert!(
            attacking.x > neutral.x,
            "subir siempre adelanta: {attacking:?} vs {neutral:?}"
        );
        e.set_player_duty(0, index, PlayerDuty::StayBack);
        let staying = base(&e);
        assert!(
            staying.x < neutral.x,
            "quedarse atrás repliega: {staying:?} vs {neutral:?}"
        );
    }

    #[test]
    fn contextual_formations_change_the_lineup_during_a_match() {
        use rb_data::FormationContext as DataContext;
        let mut e = engine(CompetitionRules::standard(), 90210);
        // Variantes bien distintas en el puesto 10 del equipo 0: con pelota baja
        // a recibir, sin pelota se queda arriba.
        let mut formation = e.teams[0].formation.clone();
        let mut with_ball = formation.slots.clone();
        with_ball[10].x = (with_ball[10].x - 0.25).clamp(0.05, 0.95);
        with_ball[10].y = (with_ball[10].y - 0.2).clamp(0.05, 0.95);
        assert!(formation.set_context_slots(DataContext::WithBall, with_ball));
        let mut without_ball = formation.slots.clone();
        without_ball[10].x = (without_ball[10].x + 0.2).clamp(0.05, 0.95);
        assert!(formation.set_context_slots(DataContext::WithoutBall, without_ball));
        e.teams[0].formation = formation;
        let index = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| e.teams[0].players[*i].formation_slot == 10)
            .expect("titular en el puesto 10");
        let mut attacking: Option<Vec2> = None;
        let mut defending: Option<Vec2> = None;
        while !e.finished() && (attacking.is_none() || defending.is_none()) {
            e.step(1.0 / 60.0);
            let base = e.teams[0].formation_base(&e.teams[0].players[index]);
            match e.formation_context_data(0) {
                DataContext::WithBall => {
                    if attacking.is_none() {
                        attacking = Some(base);
                    }
                }
                DataContext::WithoutBall => {
                    if defending.is_none() {
                        defending = Some(base);
                    }
                }
                DataContext::Kickoff => {}
            }
        }
        let attacking = attacking.expect("el equipo atacó en algún momento");
        let defending = defending.expect("el equipo defendió en algún momento");
        assert!(
            attacking.distance(defending) > 5.0,
            "la alineación cambia: con pelota {attacking:?}, sin pelota {defending:?}"
        );
    }

    #[test]
    fn restarts_line_up_with_the_base_formation() {
        use rb_data::FormationContext as DataContext;
        let mut e = engine(CompetitionRules::standard(), 90211);
        e.phase = MatchPhase::Playing;
        e.offball_context[0].force(offball::ShapeContext::Attack);
        e.sync_formation_contexts(false);
        assert_eq!(e.formation_context_data(0), DataContext::WithBall);
        assert_eq!(e.formation_context_data(1), DataContext::Kickoff);
        e.begin_restart(RestartKind::ThrowIn, 0, Vec2::new(50.0, 0.0));
        assert_eq!(e.formation_context_data(0), DataContext::Kickoff);
        assert_eq!(e.formation_context_data(1), DataContext::Kickoff);
    }

    #[test]
    fn fluid_formation_covers_toward_the_ball() {
        let mut e = engine(CompetitionRules::standard(), 1207);
        e.ball.pos = Vec2::new(80.0, 10.0);
        let index = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|index| e.teams[0].players[*index].position.is_defender())
            .unwrap();
        let base = |e: &MatchEngine| {
            let p = &e.teams[0].players[index];
            e.tactical_base(0, p, true)
        };
        let rigid = base(&e);
        let mut instructions = e.base_instructions(0);
        instructions.fluidity = 100;
        e.set_instructions(0, instructions);
        let fluid = base(&e);
        assert!(
            fluid.distance(e.ball.pos) < rigid.distance(e.ball.pos),
            "la formación fluida cubre hacia el balón: {fluid:?} vs {rigid:?}"
        );
    }

    #[test]
    fn attack_support_changes_how_many_targets_advance() {
        let mut e = engine(CompetitionRules::standard(), 1208);
        let carrier = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|index| !e.teams[0].players[*index].is_goalkeeper())
            .unwrap();
        e.teams[0].players[carrier].pos = Vec2::new(70.0, 34.0);
        e.ball.pos = Vec2::new(70.0, 34.0);
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: carrier,
        });
        let sum = |e: &MatchEngine| -> f32 {
            e.teams[0]
                .players
                .iter()
                .enumerate()
                .filter(|(index, p)| {
                    p.on_pitch && !p.sent_off && !p.is_goalkeeper() && *index != carrier
                })
                .map(|(index, _)| e.compute_target(0, index, None, Some(0)).x)
                .sum()
        };
        let mut instructions = e.base_instructions(0);
        instructions.attack_support = 1;
        e.set_instructions(0, instructions);
        let low = sum(&e);
        instructions.attack_support = 3;
        e.set_instructions(0, instructions);
        let high = sum(&e);
        assert!(
            high > low + 10.0,
            "el nivel 3 adelanta más objetivos que el 1: {high} vs {low}"
        );
        assert_eq!(e.attack_joiners(0), 6);
    }

    // -- Jugabilidad fina: pases, centros, arquero y offside -----------------

    /// Escena de pase: el equipo 0 ataca +x con el pasador en x=40. Un rival
    /// profundo marca la línea y el resto del espacio queda libre.
    fn passing_scene(seed: u64) -> MatchEngine {
        let mut e = offside_scene(seed);
        e.teams[1].players[1].pos = Vec2::new(85.0, 20.0);
        e.teams[1].players[2].pos = Vec2::new(85.0, 50.0);
        e.teams[0].players[1].pos = Vec2::new(52.0, 34.0);
        e.teams[0].players[2].pos = Vec2::new(70.0, 34.0);
        e
    }

    #[test]
    fn the_short_open_teammate_is_the_preferred_pass() {
        let e = passing_scene(150);
        let passer = 0;
        let short = 1;
        let long = 2;
        // Ambos habilitados y con el mismo carril: gana el corto.
        let chosen = e.best_pass_option(0, passer, true).expect("hay opciones");
        assert_eq!(
            chosen, short,
            "el pase corto es la primera opción (largo en {:?})",
            e.teams[0].players[long].pos
        );
    }

    #[test]
    fn a_two_vs_one_prefers_the_pass_into_free_space() {
        let mut e = passing_scene(155);
        let passer = 0;
        // Dos opciones simétricas en distancia: una tapada por un rival y la
        // otra con el carril limpio.
        e.teams[0].players[1].pos = Vec2::new(54.0, 44.0);
        e.teams[0].players[2].pos = Vec2::new(54.0, 24.0);
        e.teams[1].players[1].pos = Vec2::new(47.0, 39.0);
        let from = e.teams[0].players[passer].pos;
        let blocked = e.lane_shadow(0, from, e.teams[0].players[1].pos);
        let free = e.lane_shadow(0, from, e.teams[0].players[2].pos);
        assert!(blocked < 0.2, "el carril uno está tapado: {blocked}");
        assert!(free > 0.8, "el carril dos está libre: {free}");
        let chosen = e.best_pass_option(0, passer, true).expect("hay opciones");
        assert_eq!(chosen, 2, "el 2vs1 juega al espacio libre, no al bloqueado");
    }

    #[test]
    fn a_teammate_well_offside_is_not_the_preferred_pass() {
        let mut e = passing_scene(151);
        // El compañero lejano se pasa de la línea por 10 m.
        e.teams[0].players[2].pos = Vec2::new(95.0, 34.0);
        assert!(e.is_offside_position(0, 2));
        let chosen = e.best_pass_option(0, 0, true).expect("hay opciones");
        assert_ne!(chosen, 2, "no se juega al que está claramente adelantado");
    }

    #[test]
    fn offside_phase_is_measured_in_real_time() {
        let passer = PlayerRef { team: 0, player: 0 };
        let runner = PlayerRef { team: 0, player: 1 };
        let mut e = offside_scene(152);
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        e.record_offside_snapshot(passer);
        assert!(e.offside_pending.is_some());
        // El reloj de juego corre acelerado (time_scale): pasan 20 s de juego
        // de un saque, pero apenas 1 s real de vuelo del balón.
        e.clock.elapsed += 20.0;
        e.real_time += 1.0;
        assert!(
            e.resolve_offside_touch(runner),
            "la jugada sigue viva en tiempo real"
        );
        assert_eq!(e.stats.offsides[0], 1);
    }

    #[test]
    fn an_old_offside_phase_expires() {
        let passer = PlayerRef { team: 0, player: 0 };
        let runner = PlayerRef { team: 0, player: 1 };
        let mut e = offside_scene(153);
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        e.record_offside_snapshot(passer);
        e.real_time += OFFSIDE_PHASE_SECONDS + 1.0;
        assert!(!e.resolve_offside_touch(runner), "una jugada vieja no se cobra");
        assert_eq!(e.stats.offsides[0], 0);
    }

    #[test]
    fn a_cross_sends_attackers_to_the_box() {
        let mut e = offside_scene(154);
        e.teams[0].players[3].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(90.0, 8.0);
        e.teams[0].players[0].role = crate::ai::AiRole::Midfielder;
        e.teams[0].players[1].pos = Vec2::new(95.0, 30.0);
        e.teams[0].players[1].role = crate::ai::AiRole::Attacker;
        e.teams[0].players[2].pos = Vec2::new(95.0, 40.0);
        e.teams[0].players[2].role = crate::ai::AiRole::Attacker;
        e.teams[0].players[3].pos = Vec2::new(92.0, 34.0);
        e.teams[0].players[3].role = crate::ai::AiRole::Midfielder;
        e.ball.pos = e.teams[0].players[0].pos;
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e.cross(PlayerRef { team: 0, player: 0 });
        assert!(e.cross_flight.is_some(), "el centro queda en vuelo");
        let side = GoalSide::Right;
        let in_box = (1..=3)
            .filter(|i| geometry::in_penalty_area(e.compute_target(0, *i, None, None), side))
            .count();
        assert!(in_box >= 2, "los atacantes van al área: {in_box}");
    }

    #[test]
    fn the_goalkeeper_does_not_save_his_own_distribution() {
        let mut e = engine(CompetitionRules::standard(), 155);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.give_ball_to(0, gk);
        let keeper = PlayerRef { team: 0, player: gk };
        e.ball.pos = e.teams[0].players[gk].pos;
        // El saque sale de sus pies: no puede "atajarlo" de inmediato.
        e.ball.kick(Vec2::new(12.0, 0.0), 0.0, keeper);
        e.check_goalkeeper_save(1.0 / 60.0);
        assert_ne!(e.ball.owner, Some(keeper), "el arquero no ataja su propio saque");
    }

    // -----------------------------------------------------------------
    // Reglamento: detención del juego, lateral con la mano y cesión
    // -----------------------------------------------------------------

    #[test]
    fn a_restart_is_held_so_the_rules_scene_is_visible() {
        let mut e = engine(CompetitionRules::standard(), 301);
        e.begin_restart(RestartKind::FreeKick, 1, Vec2::new(60.0, 34.0));
        assert!(e.restart_hold > 0.0, "un reinicio tiene pausa de escena");
        // Un puñado de pasos reales no alcanza: la escena sigue en pantalla.
        for _ in 0..30 {
            e.fixed_update();
        }
        assert!(
            matches!(e.phase, MatchPhase::Restart { .. }),
            "no debe reanudar antes de que se vea la escena: {:?}",
            e.phase
        );
        // Pasada la pausa (más el tiempo del reinicio) se ejecuta.
        for _ in 0..400 {
            e.fixed_update();
            if e.phase == MatchPhase::Playing {
                break;
            }
        }
        assert_eq!(e.phase, MatchPhase::Playing);
        assert!(e.stats.dead_ball_time > 0.0, "se registra el tiempo detenido");
    }

    #[test]
    fn a_card_stops_the_game_and_extends_the_scene() {
        let mut e = engine(CompetitionRules::standard(), 302);
        e.phase = MatchPhase::Playing;
        let before = e.stats.yellow_cards[0];
        e.show_card(0, 5, CardDecision::Yellow, CardReason::Foul);
        assert_eq!(e.stats.yellow_cards[0], before + 1);
        assert_eq!(e.stats.card_stoppages[0], 1, "la tarjeta detiene el juego");
        assert!(e.scene_hold >= CARD_SCENE_SECONDS);
        // El próximo reinicio consume la pausa de la tarjeta.
        e.begin_restart(RestartKind::FreeKick, 1, Vec2::new(50.0, 34.0));
        assert!(e.restart_hold >= CARD_SCENE_SECONDS);
    }

    #[test]
    fn a_handball_stops_the_game_for_the_free_kick() {
        let mut e = engine(CompetitionRules::standard(), 303);
        e.phase = MatchPhase::Playing;
        e.ball.pos = Vec2::new(50.0, 34.0);
        e.commit_handball(0, 4, true);
        assert!(matches!(
            e.phase,
            MatchPhase::Restart {
                kind: RestartKind::FreeKick,
                team: 1
            }
        ));
        assert!(e.restart_hold > 0.0, "la mano detiene el juego");
    }

    #[test]
    fn a_throw_in_leaves_the_hands_and_not_the_foot() {
        let mut e = engine(CompetitionRules::standard(), 304);
        e.begin_restart(RestartKind::ThrowIn, 0, Vec2::new(52.0, 0.0));
        assert!(
            (e.ball.height - THROW_IN_HOLD_HEIGHT).abs() < 0.01,
            "el balón espera en las manos: {}",
            e.ball.height
        );
        for _ in 0..200 {
            e.fixed_update();
            if e.phase == MatchPhase::Playing {
                break;
            }
        }
        assert_eq!(e.phase, MatchPhase::Playing);
        assert_eq!(e.stats.throw_ins[0], 1);
        assert!(
            e.ball.height > 1.0,
            "el balón sale de las manos, arriba: {}",
            e.ball.height
        );
        let taker = e.throw_in_taker.expect("queda registrado el ejecutor");
        let p = &e.teams[taker.team].players[taker.player];
        assert!(p.jump_timer > 0.0, "gesto de saque con los brazos");
        // La trayectoria entra al campo.
        assert!(e.ball.velocity.y > 0.0, "entra al campo: {:?}", e.ball.velocity);
    }

    #[test]
    fn a_throw_in_is_not_a_backpass_nor_an_offside_kick() {
        let mut e = engine(CompetitionRules::standard(), 305);
        e.keeper_backpass = [true, true];
        e.take_set_piece(
            RestartKind::ThrowIn,
            0,
            0,
            Vec2::new(-1.0, 1.0),
            0.6,
            true,
        );
        assert_eq!(
            e.keeper_backpass,
            [false, false],
            "un lateral desde un compañero sí se puede tomar con las manos"
        );
        assert!(e.offside_pending.is_none(), "no hay offside de un lateral");
    }

    #[test]
    fn a_keeper_plays_a_foot_backpass_with_his_feet() {
        let mut e = engine(CompetitionRules::standard(), 306);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(8.0, 34.0);
        let mate = e
            .teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(i, p)| *i != gk && p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|(i, _)| i)
            .unwrap();
        e.give_ball_to(0, mate);
        e.teams[0].players[mate].pos = Vec2::new(4.0, 34.0);
        // Cesión con el pie: el arquero no puede tomarla con las manos.
        e.kick_ball(
            PlayerRef {
                team: 0,
                player: mate,
            },
            Vec2::new(9.0, 34.0),
            6.0,
            0.0,
            false,
            None,
        );
        assert!(e.keeper_backpass[0], "el pie de un compañero lo marca");
        e.ball.pos = Vec2::new(8.3, 34.0);
        e.ball.height = 0.0;
        e.ball.velocity = Vec2::new(1.0, 0.0);
        e.update_possession();
        assert!(e.ball.owner.is_some());
        assert!(
            !e.keeper_holding_hands[0],
            "la juega con los pies, no la toma con las manos"
        );
        assert_eq!(e.stats.keeper_backpass_feet[0], 1);
    }

    #[test]
    fn a_fast_foot_backpass_at_hand_height_is_an_indirect_free_kick() {
        let mut e = engine(CompetitionRules::standard(), 307);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(8.0, 34.0);
        // Arquero de reflejos flojos: un balón rápido a la altura del pecho le
        // gana la reacción y lo toma con las manos.
        e.teams[0].players[gk].attributes.gk_handling = 1;
        e.teams[0].players[gk].attributes.ball_control = 1;
        let mate = e
            .teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(i, p)| *i != gk && p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|(i, _)| i)
            .unwrap();
        e.give_ball_to(0, mate);
        e.teams[0].players[mate].pos = Vec2::new(4.0, 34.0);
        e.kick_ball(
            PlayerRef {
                team: 0,
                player: mate,
            },
            Vec2::new(9.0, 34.0),
            6.0,
            3.0,
            false,
            None,
        );
        // El balón llega fuerte a la altura del pecho: las manos salen solas.
        e.ball.pos = Vec2::new(8.3, 34.0);
        e.ball.height = 1.0;
        e.ball.velocity = Vec2::new(18.0, 0.0);
        e.update_possession();
        assert_eq!(e.stats.keeper_backpass_offences[0], 1);
        assert!(matches!(
            e.phase,
            MatchPhase::Restart {
                kind: RestartKind::FreeKick,
                team: 1
            }
        ));
        assert!(e.free_kick_is_indirect(), "la cesión es indirecta");
    }

    /// Escena de cesión aérea: el compañero juega el balón al arquero con el
    /// pie y el balón llega a `height` con `speed`.
    fn backpass_scene(seed: u64, height: f32, speed: f32) -> MatchEngine {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(8.0, 34.0);
        let mate = e
            .teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(i, p)| *i != gk && p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|(i, _)| i)
            .unwrap();
        e.give_ball_to(0, mate);
        e.teams[0].players[mate].pos = Vec2::new(4.0, 34.0);
        e.kick_ball(
            PlayerRef {
                team: 0,
                player: mate,
            },
            Vec2::new(9.0, 34.0),
            6.0,
            3.0,
            false,
            None,
        );
        assert!(e.keeper_backpass[0], "la cesión quedó marcada");
        e.ball.pos = Vec2::new(8.3, 34.0);
        e.ball.height = height;
        e.ball.velocity = Vec2::new(speed, 0.0);
        e
    }

    #[test]
    fn a_slow_aerial_backpass_is_chest_controlled_not_handled() {
        let mut e = backpass_scene(310, 1.3, 5.0);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.update_possession();
        assert_eq!(e.stats.keeper_backpass_offences[0], 0, "no hay infracción");
        assert_eq!(e.ball.owner, Some(PlayerRef { team: 0, player: gk }));
        assert!(!e.keeper_holding_hands[0], "nunca con las manos");
        assert_eq!(e.stats.keeper_backpass_chest[0], 1);
        assert_eq!(e.ball.height, 0.0, "el pecho baja el balón al piso");
    }

    #[test]
    fn a_high_slow_backpass_is_headed_down_by_the_keeper() {
        let mut e = backpass_scene(311, 2.1, 4.0);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.update_possession();
        assert_eq!(e.stats.keeper_backpass_offences[0], 0);
        assert_eq!(e.ball.owner, Some(PlayerRef { team: 0, player: gk }));
        assert!(!e.keeper_holding_hands[0]);
        assert_eq!(e.stats.keeper_backpass_head[0], 1);
    }

    #[test]
    fn a_backpass_is_never_let_through_the_keeper() {
        // Balón raso de cesión que entra al área: el arquero lo controla con el
        // pie en vez de dejarlo pasar hacia su arco.
        let mut e = backpass_scene(312, 0.1, 9.0);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.update_possession();
        assert_eq!(e.ball.owner, Some(PlayerRef { team: 0, player: gk }));
        assert!(!e.keeper_holding_hands[0]);
        assert_eq!(e.stats.keeper_backpass_feet[0], 1);
    }

    #[test]
    fn a_fast_backpass_is_blocked_with_the_body_instead_of_going_in() {
        // Cesión fuerte hacia el arco: no llega a controlarla, pero la bloquea.
        let mut e = backpass_scene(313, 0.2, 26.0);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(6.0, 34.0);
        e.ball.pos = Vec2::new(9.0, 34.0);
        e.ball.velocity = Vec2::new(-26.0, 0.0);
        let before = e.ball.velocity.x;
        e.check_goalkeeper_save(1.0 / 60.0);
        assert_eq!(e.stats.keeper_body_blocks[0], 1);
        assert!(
            e.ball.velocity.x > before,
            "el balón rebota hacia afuera: {:?}",
            e.ball.velocity
        );
        assert!(
            e.ball.velocity.x >= 0.0,
            "nunca sigue hacia el arco propio: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn the_keeper_ai_plays_the_ball_after_a_backpass_control() {
        // Después de controlar la cesión con el cuerpo, la IA del arquero la
        // juega: no se queda parado con la pelota en el área.
        let mut e = backpass_scene(314, 1.2, 5.0);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.update_possession();
        assert_eq!(e.ball.owner, Some(PlayerRef { team: 0, player: gk }));
        let mut played = false;
        for _ in 0..240 {
            e.owner_decision(PlayerRef { team: 0, player: gk }, 1.0 / 60.0);
            if e.ball.owner != Some(PlayerRef { team: 0, player: gk }) {
                played = true;
                break;
            }
        }
        assert!(played, "el arquero debe jugarla con los pies");
    }

    #[test]
    fn a_header_from_a_teammate_allows_the_keeper_to_use_his_hands() {
        let mut e = engine(CompetitionRules::standard(), 308);
        e.phase = MatchPhase::Playing;
        e.keeper_backpass = [true, true];
        // Un cabezazo en el área: el arquero puede tomarla con las manos.
        let player = e.pick_player(0, |p| !p.is_goalkeeper()).unwrap();
        // La ejecución del cabezazo es probabilística: se insiste (acotado)
        // hasta que conecte, que es lo que la prueba mira. Un intento fallido
        // no toca el balón y no cambia nada.
        let mut headed = false;
        for _ in 0..64 {
            e.teams[0].players[player].pos = Vec2::new(50.0, 34.0);
            e.ball.pos = Vec2::new(50.2, 34.0);
            e.ball.height = 1.8;
            e.ball.velocity = Vec2::new(2.0, 0.0);
            e.try_header();
            if e.stats.headers[0] > 0 {
                headed = true;
                break;
            }
        }
        assert!(headed, "algún intento debe conectar el cabezazo");
        assert_eq!(e.keeper_backpass, [false, false]);
    }

    #[test]
    fn a_forward_who_stayed_behind_the_line_is_caught_offside() {
        // "Salgo jugando": mi línea defensiva sube y su delantero queda atrás,
        // entre mi línea y mi arquero. Cuando su equipo juega el balón hacia
        // él, el offside se cobra: no puede aprovecharse de quedarse atrás.
        let mut e = offside_scene(315);
        e.phase = MatchPhase::Playing;
        // Mi línea (equipo 0) alta, con el arquero en su arco.
        e.teams[0].players[0].pos = Vec2::new(2.0, 34.0);
        e.teams[0].players[1].pos = Vec2::new(60.0, 34.0);
        e.teams[0].players[2].pos = Vec2::new(60.0, 30.0);
        // Su delantero se quedó atrás; su pasador está en la mitad.
        e.teams[1].players[1].pos = Vec2::new(30.0, 34.0);
        e.teams[1].players[2].pos = Vec2::new(70.0, 20.0);
        e.teams[1].players[0].pos = Vec2::new(100.0, 34.0);
        e.ball.pos = Vec2::new(70.0, 20.0);
        e.give_ball_to(1, 2);
        e.kick_ball(
            PlayerRef { team: 1, player: 2 },
            Vec2::new(30.0, 34.0),
            12.0,
            0.0,
            true,
            Some(1),
        );
        assert!(
            e.offside_pending
                .as_ref()
                .map(|pending| pending.players.contains(&1))
                .unwrap_or(false),
            "la foto del toque lo marca adelantado"
        );
        // El delantero toca el balón: se cobra offside contra su equipo.
        e.ball.pos = Vec2::new(30.3, 34.0);
        e.ball.height = 0.0;
        e.ball.velocity = Vec2::new(-1.0, 0.0);
        e.update_possession();
        assert_eq!(e.stats.offsides[1], 1);
        assert!(matches!(
            e.phase,
            MatchPhase::Restart {
                kind: RestartKind::FreeKick,
                team: 0
            }
        ));
        assert!(e.free_kick_is_indirect());
    }

    #[test]
    fn an_offside_offence_is_called_and_stops_the_game() {
        let mut e = offside_scene(309);
        e.phase = MatchPhase::Playing;
        e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
        // El pasador juega el balón: la foto deja al 1 adelantado.
        e.kick_ball(
            PlayerRef { team: 0, player: 0 },
            Vec2::new(90.0, 34.0),
            10.0,
            0.0,
            true,
            Some(1),
        );
        assert!(e.offside_pending.is_some());
        // El adelantado toca el balón: se cobra offside.
        e.ball.pos = Vec2::new(85.3, 34.0);
        e.ball.height = 0.0;
        e.ball.velocity = Vec2::new(1.0, 0.0);
        e.update_possession();
        assert_eq!(e.stats.offsides[0], 1);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Offside { .. })));
        assert!(matches!(
            e.phase,
            MatchPhase::Restart {
                kind: RestartKind::FreeKick,
                team: 1
            }
        ));
        assert!(e.free_kick_is_indirect());
        assert!(e.restart_hold > 0.0, "el offside detiene el juego");
    }

    #[test]
    fn an_own_goal_from_any_restart_is_a_corner() {
        for (seed, kind) in [
            RestartKind::Kickoff,
            RestartKind::FreeKick,
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
        ]
        .into_iter()
        .enumerate()
        {
            assert!(MatchEngine::own_goal_from_restart(kind), "{kind:?}");
            let mut e = engine(CompetitionRules::standard(), 400 + seed as u64);
            e.phase = MatchPhase::Playing;
            // El equipo 0 saca el reinicio y la manda a su propio arco (el
            // izquierdo): gol en propia.
            let taker = PlayerRef { team: 0, player: 0 };
            e.restart_origin = Some((kind, taker));
            e.ball.owner = None;
            e.ball.last_touch = Some(taker);
            e.ball.pos = Vec2::new(-BALL_RADIUS - 0.2, 34.0);
            e.ball.height = 0.3;
            assert!(e.check_ball_rules(), "{kind:?}");
            assert_eq!(
                e.teams[0].score + e.teams[1].score,
                0,
                "{kind:?}: un gol en propia desde el reinicio no vale"
            );
            assert_eq!(e.restart_kind, RestartKind::Corner, "{kind:?}");
            assert_eq!(e.restart_team, 1, "{kind:?}: córner para el rival");
        }
        assert!(!MatchEngine::own_goal_from_restart(RestartKind::Penalty));
    }

    #[test]
    fn a_direct_throw_in_goal_does_not_count() {
        let mut e = engine(CompetitionRules::standard(), 310);
        e.phase = MatchPhase::Playing;
        let taker = PlayerRef { team: 0, player: 0 };
        e.throw_in_taker = Some(taker);
        e.ball.owner = None;
        e.ball.last_touch = Some(taker);
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.2, 34.0);
        e.ball.height = 0.3;
        let before = e.score.home_goals;
        assert!(e.check_ball_rules());
        assert_eq!(e.score.home_goals, before, "un lateral no puede ser gol");
        assert_eq!(e.restart_kind, RestartKind::GoalKick);
        assert_eq!(e.restart_team, 1);
    }

    #[test]
    fn a_keeper_outside_his_area_with_the_ball_at_his_feet_is_not_a_handball() {
        let mut e = engine(CompetitionRules::standard(), 311);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(40.0, 34.0); // lejos de su área
        e.give_ball_to(0, gk);
        // La juega con los pies: no es mano.
        e.keeper_holding_hands[0] = false;
        e.update_keeper_hold(0.1);
        assert!(!e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Handball { .. })));
        // En cambio, tomándola con las manos fuera del área sí es mano.
        e.keeper_holding_hands[0] = true;
        e.update_keeper_hold(0.1);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Handball { .. })));
    }

    // ------------------------------------------------------------------
    // Posicionamiento por situación (ver docs/PES_POSICIONAMIENTO.md)
    // ------------------------------------------------------------------

    #[test]
    fn situations_are_named_from_the_match_state() {
        let mut e = engine(CompetitionRules::standard(), 1300);
        assert_eq!(e.situation_for(0, false), Situation::Kickoff);
        e.phase = MatchPhase::Playing;
        assert_eq!(e.situation_for(0, true), Situation::OrganisedAttack);
        assert_eq!(e.situation_for(0, false), Situation::OrganisedDefence);
        e.transition[0] = 2.0;
        assert_eq!(e.situation_for(0, true), Situation::CounterAttack);
        e.transition[0] = 0.0;
        e.ball.pos = Vec2::new(8.0, 34.0);
        assert_eq!(e.situation_for(0, false), Situation::DeepDefence);
        e.begin_restart(RestartKind::GoalKick, 1, Vec2::new(99.5, 34.0));
        assert_eq!(e.situation_for(0, false), Situation::RivalGoalKick);
        assert_eq!(e.situation_for(1, false), Situation::OwnGoalKick);
    }

    #[test]
    fn own_goal_kick_opens_the_build_out() {
        let mut e = engine(CompetitionRules::standard(), 1301);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::GoalKick, 0, Vec2::new(5.5, 34.0));
        let metrics = positioning::team_line_metrics(&e.teams[0]);
        assert!(
            metrics.defensive_line < metrics.midfield_line,
            "la defensa sale detrás de los medios: {metrics:?}"
        );
        assert!(
            metrics.midfield_line < metrics.attacking_line,
            "los delanteros esperan más adelante: {metrics:?}"
        );
        assert!(
            metrics.team_width > 30.0,
            "la salida se abre a lo ancho: {metrics:?}"
        );
        let gk = e.teams[0].goalkeeper_index().expect("hay arquero");
        let options = positioning::pass_options(&e.teams[0], &e.teams[1], gk, 45.0);
        assert!(
            options >= 4,
            "el arquero debe tener opciones de pase claras, tiene {options}"
        );
    }

    #[test]
    fn rival_goal_kick_presses_high_and_stays_out_of_the_box() {
        let mut e = engine(CompetitionRules::standard(), 1302);
        e.set_human_team(Some(1));
        e.begin_restart(RestartKind::GoalKick, 1, Vec2::new(99.5, 34.0));
        let side = geometry::defending_goal(e.teams[1].attacking_dir);
        for p in e.teams[0]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
        {
            assert!(
                !geometry::in_penalty_area(p.pos, side),
                "Ley 16: el rival espera afuera del área ({:?})",
                p.pos
            );
        }
        let metrics = positioning::team_line_metrics(&e.teams[0]);
        assert!(
            metrics.attacking_line > 25.0,
            "la presión sube sobre la salida: {metrics:?}"
        );
        assert!(
            metrics.defence_to_midfield < 20.0 && metrics.midfield_to_attack < 20.0,
            "el bloque que presiona queda junto: {metrics:?}"
        );
    }

    #[test]
    fn free_kick_defence_covers_the_box_attackers() {
        let mut e = engine(CompetitionRules::standard(), 1303);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(80.0, 34.0));
        let side = geometry::attacking_goal(e.teams[0].attacking_dir);
        let targets: Vec<Vec2> = e.teams[0]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .filter(|p| geometry::in_penalty_area(p.target, side))
            .map(|p| p.target)
            .collect();
        assert!(!targets.is_empty(), "el tiro libre puebla el área");
        for target in targets {
            let nearest = e.teams[1]
                .players
                .iter()
                .filter(|p| p.on_pitch && !p.sent_off)
                .map(|p| p.pos.distance(target))
                .fold(f32::MAX, f32::min);
            assert!(
                nearest < 4.0,
                "el atacante en {target:?} queda marcado a {nearest} m"
            );
        }
    }

    #[test]
    fn counter_attack_stretches_the_block_forward() {
        let mut e = engine(CompetitionRules::standard(), 1304);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        // La contra se juega lejos del círculo central, donde el contexto pesa.
        e.ball.pos = Vec2::new(75.0, 34.0);
        let attacker = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| e.teams[0].players[*i].position.line() == PositionLine::Attack)
            .expect("hay delantero");
        let defender = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| e.teams[0].players[*i].position.is_defender())
            .expect("hay defensor");
        let organised = {
            let p = &e.teams[0].players[attacker];
            e.tactical_base(0, p, true)
        };
        let organised_defender = {
            let p = &e.teams[0].players[defender];
            e.tactical_base(0, p, true)
        };
        e.transition[0] = 2.0;
        let counter = {
            let p = &e.teams[0].players[attacker];
            e.tactical_base(0, p, true)
        };
        let counter_defender = {
            let p = &e.teams[0].players[defender];
            e.tactical_base(0, p, true)
        };
        assert!(
            counter.x > organised.x + 2.0,
            "la contra lanza al delantero: {counter:?} vs {organised:?}"
        );
        assert!(
            counter_defender.x < organised_defender.x,
            "la defensa no sube en la contra: {counter_defender:?} vs {organised_defender:?}"
        );
    }

    #[test]
    fn deep_defence_drops_and_compacts_the_block() {
        let mut e = engine(CompetitionRules::standard(), 1305);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let player = e.teams[0].on_pitch_indices()[1];
        e.ball.pos = geometry::CENTER;
        let normal = {
            let p = &e.teams[0].players[player];
            e.tactical_base(0, p, false)
        };
        e.ball.pos = Vec2::new(10.0, 34.0);
        let deep = {
            let p = &e.teams[0].players[player];
            e.tactical_base(0, p, false)
        };
        assert!(
            deep.x < normal.x - 1.0,
            "con el balón cerca del arco propio el bloque se repliega: {deep:?} vs {normal:?}"
        );
        assert!(
            (deep.y - e.ball.pos.y).abs() <= (normal.y - e.ball.pos.y).abs() + 1.0,
            "y se cierra hacia el balón: {deep:?} vs {normal:?}"
        );
    }

    #[test]
    fn wide_ball_pulls_the_block_to_that_side() {
        let mut e = engine(CompetitionRules::standard(), 1306);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let player = e.teams[0].on_pitch_indices()[1];
        e.ball.pos = geometry::CENTER;
        let centered = {
            let p = &e.teams[0].players[player];
            e.tactical_base(0, p, false)
        };
        let wide_ball = Vec2::new(geometry::CENTER.x, 6.0);
        e.ball.pos = wide_ball;
        let pulled = {
            let p = &e.teams[0].players[player];
            e.tactical_base(0, p, false)
        };
        assert!(
            pulled.distance(wide_ball) < centered.distance(wide_ball),
            "el bloque se corre al lado del balón: {pulled:?} vs {centered:?}"
        );
    }

    // -- Procedimiento de reinicios (Leyes 13-17) ---------------------------

    #[test]
    fn a_rival_invading_the_corner_retakes_it() {
        let mut e = engine(CompetitionRules::standard(), 401);
        e.phase = MatchPhase::Playing;
        let corner = Vec2::new(geometry::PITCH_LENGTH, 0.0);
        e.begin_restart(RestartKind::Corner, 0, corner);
        assert!(
            e.encroaching_rival(0, geometry::CENTER_CIRCLE_RADIUS - 0.2)
                .is_none(),
            "el acomodo normal del córner respeta los 9.15 m"
        );
        e.teams[1].players[0].pos = corner + Vec2::new(-5.0, 5.0);
        let taken = e.take_set_piece(
            RestartKind::Corner,
            0,
            0,
            Vec2::new(-1.0, 0.5),
            0.6,
            false,
        );
        assert!(!taken, "con invasión no se ejecuta el córner");
        assert_eq!(e.restart_kind, RestartKind::Corner);
        assert_eq!(e.restart_team, 0);
        assert_eq!(e.restart_retakes, 1);
    }

    #[test]
    fn a_rival_inside_the_box_retakes_the_goal_kick() {
        let mut e = engine(CompetitionRules::standard(), 402);
        e.phase = MatchPhase::Playing;
        e.begin_restart(RestartKind::GoalKick, 0, Vec2::new(5.5, 34.0));
        assert!(
            !geometry::in_penalty_area(
                e.teams[1].players[5].pos,
                e.defending_goal_side(0)
            ),
            "el rival espera afuera del área"
        );
        e.teams[1].players[5].pos = Vec2::new(12.0, 34.0);
        let keeper = e.teams[0].goalkeeper_index().unwrap();
        let taken = e.take_set_piece(
            RestartKind::GoalKick,
            0,
            keeper,
            Vec2::new(1.0, 0.0),
            0.6,
            true,
        );
        assert!(!taken);
        assert_eq!(e.restart_kind, RestartKind::GoalKick);
        assert_eq!(e.restart_retakes, 1);
    }

    #[test]
    fn a_foul_throw_gives_the_throw_in_to_the_rival() {
        let mut e = engine(CompetitionRules::standard(), 403);
        e.phase = MatchPhase::Playing;
        e.begin_restart(RestartKind::ThrowIn, 0, Vec2::new(52.0, 0.0));
        // El ejecutor mete los pies en el campo: foul throw (Ley 15).
        e.teams[0].players[0].pos = Vec2::new(52.0, 1.0);
        let taken =
            e.take_set_piece(RestartKind::ThrowIn, 0, 0, Vec2::new(0.0, 1.0), 0.6, false);
        assert!(!taken);
        assert_eq!(e.restart_kind, RestartKind::ThrowIn);
        assert_eq!(e.restart_team, 1, "el lateral pasa al rival");
    }

    #[test]
    fn a_rival_too_close_to_a_throw_in_is_cautioned_and_the_throw_repeats() {
        let mut e = engine(CompetitionRules::standard(), 404);
        e.phase = MatchPhase::Playing;
        e.begin_restart(RestartKind::ThrowIn, 0, Vec2::new(52.0, 0.0));
        e.teams[0].players[0].pos = Vec2::new(52.0, 0.0);
        e.teams[1].players[3].pos = Vec2::new(52.0, 1.0);
        let cards = e.card_log.len();
        let taken =
            e.take_set_piece(RestartKind::ThrowIn, 0, 0, Vec2::new(0.0, 1.0), 0.6, false);
        assert!(!taken);
        assert_eq!(e.restart_kind, RestartKind::ThrowIn);
        assert_eq!(e.restart_team, 0);
        assert_eq!(e.card_log.len(), cards + 1);
        assert_eq!(e.card_log.last().unwrap().card, CardKind::Yellow);
    }

    #[test]
    fn a_quick_free_kick_is_allowed_when_a_rival_is_close() {
        let mut e = engine(CompetitionRules::standard(), 405);
        e.phase = MatchPhase::Playing;
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(60.0, 34.0));
        e.teams[1].players[2].pos = Vec2::new(61.5, 34.0);
        let taken = e.take_set_piece(
            RestartKind::FreeKick,
            0,
            0,
            Vec2::new(1.0, 0.0),
            0.6,
            false,
        );
        assert!(taken, "el tiro libre se puede jugar rápido (Ley 13)");
        assert!(e.ball.velocity.length() > 0.0, "el balón se puso en juego");
        // El rival que se paró encima del balón demora el reinicio: amarilla.
        assert_eq!(e.card_log.last().unwrap().card, CardKind::Yellow);
    }

    #[test]
    fn attackers_stay_a_metre_away_from_the_wall() {
        let mut e = engine(CompetitionRules::standard(), 406);
        e.phase = MatchPhase::Playing;
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(70.0, 34.0));
        let wall_def = e.teams[1]
            .players
            .iter()
            .position(|p| p.on_pitch && p.pos.distance(e.ball.pos) < 10.5)
            .expect("debía formarse barrera");
        let attacker = e.teams[0]
            .players
            .iter()
            .position(|p| p.on_pitch && !p.is_goalkeeper())
            .unwrap();
        e.teams[0].players[attacker].pos =
            e.teams[1].players[wall_def].pos + Vec2::new(0.2, 0.0);
        e.keep_attackers_off_wall(0, 1.0);
        assert!(
            e.teams[0].players[attacker].pos.distance(e.teams[1].players[wall_def].pos) >= 1.0,
            "el atacante no puede pegarse a la barrera"
        );
    }

    // -- Retención del arquero IA (Ley 12.2) --------------------------------

    /// Deja al arquero del equipo 0 con el balón en las manos y a un rival a
    /// `nearest` metros. Devuelve cuánto retuvo antes de sacar.
    fn keeper_hold_seconds_with_rival_at(nearest: f32) -> f32 {
        let mut e = engine(CompetitionRules::standard(), 407);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(10.0, 34.0);
        e.ball.pos = e.teams[0].players[gk].pos;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: gk,
        });
        e.keeper_holding_hands[0] = true;
        for (i, p) in e.teams[1].players.iter_mut().enumerate() {
            p.pos = Vec2::new(60.0 + i as f32, 60.0);
        }
        e.teams[1].players[1].pos = Vec2::new(10.0 + nearest, 34.0);
        let mut held = 0.0;
        for _ in 0..120 {
            e.update_keeper_hold(0.1);
            if e.ball.owner.map(|o| o.player) != Some(gk) {
                break;
            }
            held += 0.1;
        }
        held
    }

    #[test]
    fn an_unpressured_ai_keeper_holds_longer_than_a_pressed_one() {
        let alone = keeper_hold_seconds_with_rival_at(30.0);
        let pressed = keeper_hold_seconds_with_rival_at(1.0);
        assert!(
            alone > pressed + 1.0,
            "sin presión retiene más: {alone} vs {pressed}"
        );
        assert!(alone < 8.0, "nunca supera el límite legal: {alone}");
    }

    #[test]
    fn keeper_hold_time_is_added_to_stoppage_time() {
        let mut e = engine(CompetitionRules::standard(), 408);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.teams[0].players[gk].pos = Vec2::new(10.0, 34.0);
        e.ball.pos = e.teams[0].players[gk].pos;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: gk,
        });
        e.keeper_holding_hands[0] = true;
        e.keeper_hold[0] = 3.0;
        e.teams[1].players[1].pos = Vec2::new(11.0, 34.0);
        let index = (e.clock.half.max(1) - 1) as usize;
        let before = e.stoppage[index];
        e.update_keeper_hold(0.1);
        assert!(
            e.stoppage[index] >= before + 3.0,
            "la retención suma descuento (Ley 7)"
        );
    }

    // -- Abandono por cantidad de jugadores (Ley 3) -------------------------

    #[test]
    fn a_fifth_red_card_abandons_the_match() {
        let mut e = engine(CompetitionRules::standard(), 409);
        e.phase = MatchPhase::Playing;
        for _ in 0..4 {
            let i = e.teams[0]
                .players
                .iter()
                .position(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
                .unwrap();
            e.send_off(0, i, CardReason::SeriousFoulPlay, true);
        }
        assert!(!e.finished(), "con 7 en cancha se sigue jugando");
        assert_eq!(e.active_players(0), 7);
        let i = e.teams[0]
            .players
            .iter()
            .position(|p| p.on_pitch && !p.sent_off)
            .unwrap();
        e.send_off(0, i, CardReason::SeriousFoulPlay, true);
        assert!(e.finished(), "con 6 en cancha se abandona");
    }

    #[test]
    fn a_shootout_is_not_abandoned_for_being_short() {
        let mut e = engine(CompetitionRules::cup(), 410);
        e.start_shootout();
        for _ in 0..5 {
            let i = e.teams[0]
                .players
                .iter()
                .position(|p| p.on_pitch && !p.sent_off)
                .unwrap();
            e.send_off(0, i, CardReason::SeriousFoulPlay, true);
        }
        assert!(!e.finished(), "la tanda no se abandona (Ley 10)");
    }

    #[test]
    fn a_rival_inside_the_centre_circle_retakes_the_kickoff() {
        let mut e = engine(CompetitionRules::standard(), 411);
        e.begin_restart(RestartKind::Kickoff, 0, geometry::CENTER);
        e.teams[1].players[4].pos = geometry::CENTER + Vec2::new(3.0, 0.0);
        e.execute_restart();
        assert_eq!(e.restart_kind, RestartKind::Kickoff);
        assert_eq!(e.restart_retakes, 1, "el saque inicial se repite (Ley 8)");
    }

    #[test]
    fn the_fouled_team_keeps_attacking_during_the_advantage() {
        let mut e = engine(CompetitionRules::standard(), 412);
        e.phase = MatchPhase::Playing;
        let mut plan = e.base_instructions(0);
        plan.attack_support = 1;
        e.instructions[0] = plan;
        assert_eq!(e.instructions(0).attack_support, 1);
        e.advantage = Some(Advantage {
            team: 0,
            spot: geometry::CENTER,
            timer: 2.0,
        });
        assert_eq!(
            e.instructions(0).attack_support,
            2,
            "con ventaja el agredido acompaña el ataque"
        );
        assert_eq!(
            e.instructions(1).attack_support,
            e.base_instructions(1).attack_support,
            "el otro equipo no cambia"
        );
        // Si la ventaja no se concreta, vuelve el plan normal.
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        e.update_advantage(3.0);
        assert!(e.advantage.is_none());
        assert_eq!(e.instructions(0).attack_support, 1);
    }

    #[test]
    fn a_pending_penalty_is_completed_before_the_half_ends() {
        let mut e = engine(CompetitionRules::standard(), 413);
        e.clock.elapsed = e.half_end(1) + e.added_time() + 1.0;
        e.phase = MatchPhase::Penalty { team: 0 };
        e.check_clock();
        assert_eq!(e.clock.half, 1, "la mitad espera a que se ejecute el penal");
    }

    // -----------------------------------------------------------------
    // IA sin balón: habilidades, instrucciones y métricas
    // -----------------------------------------------------------------

    /// Deja los atributos de un jugador exactamente en `value` (1..99).
    fn set_skill(attributes: &mut rb_data::Attributes, value: u8) {
        *attributes = rb_data::Attributes::default();
        attributes.adjust(value as i32 - 60);
    }

    /// Escena de marcaje: un defensor del equipo 0 persigue a un único rival
    /// con balón (el resto fuera de la cancha, salvo el arquero rival lejos).
    fn marking_scene(seed: u64) -> (MatchEngine, usize, usize) {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        let defender = 1;
        let rival = 1;
        e.teams[0].players[defender].on_pitch = true;
        // A más de [`ENGAGE_RADIUS`] del portador: la escena mide marcaje, no
        // el cierre 1v1 (que tiene sus propias pruebas).
        e.teams[0].players[defender].pos = Vec2::new(45.0, 34.0);
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].position = rb_data::Position::Gk;
        e.teams[1].players[0].pos = Vec2::new(100.0, 34.0);
        e.teams[1].players[rival].on_pitch = true;
        e.teams[1].players[rival].pos = Vec2::new(60.0, 36.0);
        e.ball.pos = e.teams[1].players[rival].pos;
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: rival,
        });
        (e, defender, rival)
    }

    #[test]
    fn marking_skill_changes_how_tight_the_mark_is() {
        let (mut e, defender, _) = marking_scene(1301);
        e.set_instructions(
            0,
            TeamInstructions {
                marking: MarkingScheme::Man,
                ..TacticalPreset::Balanced.instructions()
            },
        );
        let distance_to_rival = |e: &mut MatchEngine, skill: u8| {
            for p in e.teams[0].players.iter_mut() {
                set_skill(&mut p.attributes, skill);
            }
            let target = e.compute_target(0, defender, None, Some(1));
            e.teams[1]
                .on_pitch()
                .map(|(_, p)| p.pos.distance(target))
                .fold(f32::MAX, f32::min)
        };
        let weak = distance_to_rival(&mut e, 20);
        let strong = distance_to_rival(&mut e, 95);
        assert!(
            strong < weak - 0.5,
            "marcaje alto debe pegarse más: fuerte {strong} vs flojo {weak}"
        );
    }

    #[test]
    fn interception_skill_extends_the_reach_for_the_ball() {
        // Balón a 1,7 m: el alcance base no llega y la lectura del pase sí.
        let wins = |skill: u8| {
            let mut won = 0;
            for seed in 0..20u64 {
                let mut e = engine(CompetitionRules::standard(), seed);
                e.phase = MatchPhase::Playing;
                for p in e.teams[0].players.iter_mut() {
                    p.on_pitch = false;
                }
                for p in e.teams[1].players.iter_mut() {
                    p.on_pitch = false;
                }
                let defender = &mut e.teams[0].players[1];
                defender.on_pitch = true;
                defender.pos = Vec2::new(50.0, 34.0);
                set_skill(&mut defender.attributes, skill);
                // El control con el pie no cambia entre los dos casos: lo único
                // distinto es el alcance de intercepción.
                defender.attributes.ball_control = 99;
                e.teams[1].players[0].on_pitch = true;
                e.teams[1].players[0].position = rb_data::Position::Gk;
                e.teams[1].players[0].pos = Vec2::new(100.0, 34.0);
                e.ball.owner = None;
                e.ball.pos = Vec2::new(51.7, 34.0);
                e.ball.velocity = Vec2::ZERO;
                e.ball.height = 0.0;
                for _ in 0..30 {
                    e.update_possession();
                    if e.ball.owner.is_some() {
                        won += 1;
                        break;
                    }
                }
            }
            won
        };
        assert_eq!(wins(10), 0, "sin alcance no llega al balón");
        assert_eq!(wins(99), 20, "con lectura del pase lo corta siempre");
    }

    #[test]
    fn defensive_instructions_change_the_off_ball_target() {
        let (mut e, defender, _) = marking_scene(1302);
        let target = |e: &mut MatchEngine, instructions: TeamInstructions| {
            e.set_instructions(0, instructions);
            e.compute_target(0, defender, None, Some(1))
        };
        let zonal = target(
            &mut e,
            TeamInstructions {
                marking: MarkingScheme::Zonal,
                ..TacticalPreset::Balanced.instructions()
            },
        );
        let man = target(
            &mut e,
            TeamInstructions {
                marking: MarkingScheme::Man,
                ..TacticalPreset::Balanced.instructions()
            },
        );
        assert_ne!(zonal, man, "el esquema de marcaje cambia el objetivo");
        let low = target(
            &mut e,
            TeamInstructions {
                marking: MarkingScheme::Zonal,
                pressing: PressingLevel::Low,
                ..TacticalPreset::Balanced.instructions()
            },
        );
        let high = target(
            &mut e,
            TeamInstructions {
                marking: MarkingScheme::Zonal,
                pressing: PressingLevel::High,
                ..TacticalPreset::Balanced.instructions()
            },
        );
        assert_ne!(low, high, "la presión cambia cuánto se abandona la zona");
    }

    #[test]
    fn offside_timing_improves_with_discipline() {
        // Misma situación y misma semilla por caso: sólo cambia la habilidad.
        let risky_runs = |skill: u8| {
            let mut risky = 0;
            for seed in 0..24u64 {
                let mut e = engine(CompetitionRules::standard(), seed);
                e.phase = MatchPhase::Playing;
                for p in e.teams[0].players.iter_mut() {
                    p.on_pitch = false;
                }
                for p in e.teams[1].players.iter_mut() {
                    p.on_pitch = false;
                }
                let runner = 1;
                e.teams[0].players[runner].on_pitch = true;
                e.teams[0].players[runner].role = crate::ai::AiRole::Attacker;
                e.teams[0].players[runner].position = rb_data::Position::Cf;
                e.teams[0].players[runner].pos = Vec2::new(60.0, 34.0);
                set_skill(&mut e.teams[0].players[runner].attributes, skill);
                e.teams[0].players[0].on_pitch = true;
                e.teams[0].players[0].pos = Vec2::new(65.0, 34.0);
                e.teams[1].players[0].on_pitch = true;
                e.teams[1].players[0].position = rb_data::Position::Gk;
                e.teams[1].players[0].pos = Vec2::new(95.0, 34.0);
                e.teams[1].players[1].on_pitch = true;
                e.teams[1].players[1].position = rb_data::Position::Cb;
                e.teams[1].players[1].pos = Vec2::new(75.0, 34.0);
                e.ball.pos = Vec2::new(65.0, 34.0);
                e.ball.owner = Some(PlayerRef {
                    team: 0,
                    player: 0,
                });
                for _ in 0..8 {
                    e.teams[0].players[runner].break_timer = 0.0;
                    let before = e.stats.off_ball.risky_runs[0];
                    e.arm_break_run(0, runner, Some(0), 0.8);
                    if e.stats.off_ball.risky_runs[0] > before {
                        risky += 1;
                    }
                }
            }
            risky
        };
        let sloppy = risky_runs(15);
        let sharp = risky_runs(95);
        assert_eq!(sharp, 0, "con disciplina alta nunca arranca adelantado");
        assert!(sloppy > sharp, "el flojo arriesga más: {sloppy} vs {sharp}");
    }

    #[test]
    fn a_marked_defender_beyond_the_line_returns_faster_with_discipline() {
        let pull_back = |skill: u8| {
            let mut e = offside_scene(1303);
            e.teams[0].players[1].pos = Vec2::new(85.0, 34.0);
            for p in e.teams[0].players.iter_mut() {
                set_skill(&mut p.attributes, skill);
            }
            e.compute_target(0, 1, None, Some(0)).x
        };
        let sloppy = pull_back(15);
        let sharp = pull_back(95);
        assert!(
            sharp < sloppy - 1.0,
            "el disciplinado vuelve más atrás: {sharp} vs {sloppy}"
        );
    }

    #[test]
    fn a_full_match_records_off_ball_metrics() {
        let mut e = engine(CompetitionRules::standard(), 4242);
        e.simulate_to_end();
        let metrics = *e.off_ball_metrics();
        assert!(
            metrics.pass_options.iter().sum::<u32>() > 0,
            "opciones de pase"
        );
        assert!(metrics.covers.iter().sum::<u32>() > 0, "coberturas");
        assert!(metrics.total() > 0);
        assert_eq!(
            metrics.goals[0] as u8, e.teams[0].score,
            "los goles medidos coinciden con el marcador"
        );
        assert_eq!(metrics.goals[1] as u8, e.teams[1].score);
        // El resumen no rompe y nombra las métricas principales.
        let summary = metrics.summary();
        assert!(summary.contains("opciones de pase"));
        assert!(summary.contains("intercepciones"));
    }

    #[test]
    fn the_cover_role_belongs_to_the_block_not_to_a_pressing_forward() {
        let mut e = engine(CompetitionRules::standard(), 1304);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        // Rival con balón.
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].position = rb_data::Position::Gk;
        e.teams[1].players[0].pos = Vec2::new(100.0, 34.0);
        e.teams[1].players[1].on_pitch = true;
        e.teams[1].players[1].pos = Vec2::new(60.0, 36.0);
        e.ball.pos = e.teams[1].players[1].pos;
        e.ball.owner = Some(PlayerRef { team: 1, player: 1 });
        // El delantero es el más cercano al balón: sale a presionar.
        e.teams[0].players[2].on_pitch = true;
        e.teams[0].players[2].role = crate::ai::AiRole::Attacker;
        e.teams[0].players[2].pos = Vec2::new(59.0, 35.0);
        // El bloque tiene dos hombres: defensor y volante.
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].role = crate::ai::AiRole::Defender;
        e.teams[0].players[1].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[3].on_pitch = true;
        e.teams[0].players[3].role = crate::ai::AiRole::Midfielder;
        e.teams[0].players[3].pos = Vec2::new(42.0, 34.0);
        let chaser = Some(2);
        let base = Vec2::new(45.0, 34.0);
        // El volante es el segundo del bloque: le toca cubrir.
        let cover = e.defence_off_ball_input(0, 3, base, chaser);
        assert_eq!(cover.cover_rank, Some(1));
        assert_eq!(
            offball::defence_decision(&cover).intent,
            offball::DefenceIntent::Cover
        );
        // El delantero que presiona no entra al reparto de coberturas.
        let presser = e.defence_off_ball_input(0, 2, base, chaser);
        assert_eq!(presser.cover_rank, None);
    }

    // -----------------------------------------------------------------
    // Ola 4: IA defensiva que se involucra
    // -----------------------------------------------------------------

    #[test]
    fn a_close_defender_engages_the_carrier_one_vs_one() {
        let (mut e, _, _) = marking_scene(1400);
        // A menos de ENGAGE_RADIUS el defensor encara al portador.
        e.teams[0].players[1].pos = Vec2::new(55.0, 34.0);
        let carrier = e.teams[1].players[1].pos;
        let engage = e.engage_target(0, 1).expect("debía encarar al portador");
        assert!(
            engage.distance(carrier) <= 2.0,
            "cierra al portador: {engage:?} vs {carrier:?}"
        );
        // Del lado del arco propio: entre el portador y su arco.
        let own_goal = geometry::goal_center(e.defending_goal_side(0));
        assert!((engage - own_goal).length() < (carrier - own_goal).length());
        // Lejos, no se abandona la marca ni la línea.
        e.teams[1].players[1].pos = Vec2::new(100.0, 34.0);
        e.ball.pos = e.teams[1].players[1].pos;
        assert!(e.engage_target(0, 1).is_none());
    }

    #[test]
    fn rival_defenders_step_to_the_carrier_when_attacking() {
        let (mut e, _, _) = marking_scene(1401);
        // Dos defensores del equipo 0 a distancia de jugada del portador.
        e.teams[0].players[2].on_pitch = true;
        e.teams[0].players[2].pos = Vec2::new(52.0, 36.0);
        e.teams[0].players[3].on_pitch = true;
        e.teams[0].players[3].pos = Vec2::new(55.0, 33.0);
        let carrier = e.teams[1].players[1].pos;
        let target = e.compute_target(0, 3, None, Some(1));
        assert!(
            target.distance(carrier) < 3.0,
            "el más cercano cierra al portador: {target:?} vs {carrier:?}"
        );
    }

    #[test]
    fn off_ball_defenders_block_the_best_pass_lane() {
        let (mut e, _, _) = marking_scene(1402);
        e.teams[1].players[2].on_pitch = true;
        e.teams[1].players[2].pos = Vec2::new(70.0, 20.0);
        let base = Vec2::new(45.0, 34.0);
        let (lane, weight) = e
            .block_lane_target(0, 1, base)
            .expect("hay un carril que bloquear");
        assert!(weight > 0.0 && weight < 0.5, "peso moderado: {weight}");
        let carrier = e.teams[1].players[1].pos;
        let receiver = e
            .best_pass_option(1, 1, true)
            .map(|i| e.teams[1].players[i].pos)
            .expect("el rival tiene una opción de pase");
        let off = geometry::point_segment_distance(lane, carrier, receiver);
        assert!(off < 1.0, "el bloqueo cae sobre el carril: {off}");
    }

    #[test]
    fn a_marking_defender_does_not_abandon_his_zone() {
        let (mut e, _, _) = marking_scene(1403);
        e.teams[0].players[1].position = rb_data::Position::Cb;
        // El rival se va lejos del puesto: el defensor lo sigue, pero el bloque
        // no se rompe (sin la disciplina de posición el objetivo sería ~70 m).
        e.teams[1].players[1].pos = Vec2::new(95.0, 36.0);
        e.ball.pos = e.teams[1].players[1].pos;
        let base = {
            let p = &e.teams[0].players[1];
            let raw = e.tactical_base(0, p, false);
            // El bloque coordinado con el balón: la línea acompaña la jugada.
            e.coordinate_defending_block(0, 1, raw)
        };
        let target = e.compute_target(0, 1, None, Some(1));
        assert!(
            target.distance(base) <= 23.0,
            "vuelve al bloque: {target:?} vs base {base:?}"
        );
    }

    #[test]
    fn central_advance_counts_forward_metres_in_the_middle_only() {
        let mut e = engine(CompetitionRules::standard(), 1404);
        e.phase = MatchPhase::Playing;
        let dir = e.teams[0].attacking_dir;
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = Vec2::new(geometry::CENTER.x, geometry::CENTER.y);
        e.track_central_advance();
        e.ball.pos = Vec2::new(geometry::CENTER.x + dir * 5.0, geometry::CENTER.y);
        e.track_central_advance();
        assert!((e.stats.central_advance[0] - 5.0).abs() < 0.01);
        // Salir del corredor corta la medición.
        e.ball.pos = Vec2::new(geometry::CENTER.x + dir * 10.0, 5.0);
        e.track_central_advance();
        e.ball.pos = Vec2::new(geometry::CENTER.x + dir * 15.0, geometry::CENTER.y);
        e.track_central_advance();
        assert!(
            (e.stats.central_advance[0] - 5.0).abs() < 0.01,
            "no suma el tramo fuera del corredor"
        );
        // Pasar para atrás no suma avance.
        e.ball.pos = Vec2::new(geometry::CENTER.x + dir * 12.0, geometry::CENTER.y);
        e.track_central_advance();
        assert!((e.stats.central_advance[0] - 5.0).abs() < 0.01);
    }

    #[test]
    fn a_full_match_records_one_v_one_and_central_advance_metrics() {
        let mut e = engine(CompetitionRules::standard(), 4243);
        // Ritmo realista: con el reloj muy acelerado apenas hay contacto.
        e.set_time_scale(12.0);
        e.simulate_to_end();
        assert!(
            e.stats.duels.iter().sum::<u32>() > 0,
            "hubo duelos 1v1: {:?}",
            e.stats.duels
        );
        assert!(
            e.stats.duels_won.iter().sum::<u32>() > 0,
            "alguno se ganó: {:?} de {:?} (quites {:?})",
            e.stats.duels_won,
            e.stats.duels,
            e.stats.tackles
        );
        for t in 0..2 {
            assert!(e.stats.duels_won[t] <= e.stats.duels[t]);
            assert_eq!(e.stats.duels_won[t] + e.stats.duels_lost[t], e.stats.duels[t]);
        }
        assert!(
            e.stats.central_advance.iter().sum::<f32>() > 0.0,
            "hubo avance por el centro: {:?}",
            e.stats.central_advance
        );
    }

    // ------------------------------------------------------------------
    // Cansancio, lesiones persistentes y rearme defensivo
    // ------------------------------------------------------------------

    #[test]
    fn fatigue_slows_the_player_and_its_acceleration() {
        let world = World::sample();
        let data = world.players.values().next().unwrap();
        let mut player = MatchPlayer::from_data(data, 0);
        player.stamina = 1.0;
        let fresh_speed = player.effective_speed();
        let fresh_accel = player.acceleration();
        player.stamina = 0.2;
        assert!(
            player.effective_speed() < fresh_speed,
            "la fatiga baja la velocidad máxima"
        );
        assert!(
            player.acceleration() < fresh_accel,
            "la fatiga también cuesta acelerar"
        );
        // La resistencia cambia el gasto, no la velocidad instantánea.
        assert!(
            crate::fitness::drain(0.8, true, 4.0, 30, 1.0)
                > crate::fitness::drain(0.8, true, 4.0, 90, 1.0) * 1.5
        );
    }

    #[test]
    fn an_injured_player_has_more_error_and_a_tired_one_more_injury_risk() {
        let world = World::sample();
        let data = world.players.values().next().unwrap();
        let mut player = MatchPlayer::from_data(data, 0);
        player.stamina = 0.8;
        let healthy = player.error_factor();
        player.injury = 1;
        let minor = player.error_factor();
        player.injury = 2;
        let serious = player.error_factor();
        assert!(minor > healthy, "el tocado reparte peor: {minor} vs {healthy}");
        assert!(serious > minor, "el grave peor todavía: {serious} vs {minor}");
        // El riesgo de lesión sube con el cansancio y baja con la resistencia.
        assert!(
            crate::injury::fatigue_injury_factor(0.15, 50)
                > crate::injury::fatigue_injury_factor(0.9, 50)
        );
        assert!(
            crate::injury::fatigue_injury_factor(0.15, 20)
                > crate::injury::fatigue_injury_factor(0.15, 90)
        );
    }

    #[test]
    fn a_low_endurance_player_loses_stamina_faster_than_a_durable_one() {
        let mut e = engine(CompetitionRules::standard(), 421);
        e.phase = MatchPhase::Playing;
        let pair: Vec<usize> = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .filter(|i| !e.teams[0].players[*i].is_goalkeeper())
            .take(2)
            .collect();
        assert_eq!(pair.len(), 2);
        // Mismo esfuerzo (mismo blanco, mismo sprint), distinta resistencia.
        for (k, index) in pair.iter().enumerate() {
            let p = &mut e.teams[0].players[*index];
            p.stamina = 1.0;
            p.attributes.stamina = if k == 0 { 20 } else { 95 };
            p.pos = Vec2::new(30.0, 20.0 + k as f32 * 8.0);
            p.vel = Vec2::ZERO;
            p.target = Vec2::new(95.0, 20.0 + k as f32 * 8.0);
            p.sprint = true;
        }
        for _ in 0..400 {
            e.move_players(1.0 / 60.0, 0.15);
        }
        let low = e.teams[0].players[pair[0]].stamina;
        let high = e.teams[0].players[pair[1]].stamina;
        assert!(
            low < high,
            "el de menor resistencia se cansa más: {low} vs {high}"
        );
        assert!(high - low > 0.02, "diferencia notable: {low} vs {high}");
    }

    #[test]
    fn the_ai_rotates_a_tired_player() {
        let mut e = engine(CompetitionRules::standard(), 411);
        e.phase = MatchPhase::Playing;
        let tired = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .expect("hay jugador de campo");
        assert!(!e.teams[0].bench_indices().is_empty(), "hay banco");
        for p in e.teams[0].players.iter_mut() {
            if p.on_pitch && !p.is_goalkeeper() {
                p.stamina = 0.92;
            }
        }
        e.teams[0].players[tired].stamina = 0.15;
        let subs_before = e.teams[0].subs_used;
        e.sub_check_timer = 0.0;
        e.update_substitutions(1.0);
        assert!(
            e.teams[0].subs_used > subs_before,
            "la IA debe rotar al cansado"
        );
        assert!(!e.teams[0].players[tired].on_pitch);
    }

    #[test]
    fn a_match_injury_is_saved_in_the_persistent_medical_list() {
        let mut e = engine(CompetitionRules::standard(), 41);
        e.phase = MatchPhase::Playing;
        let index = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        let player_id = e.teams[0].players[index].player_id;
        assert!(e.injure_player(0, index, true));
        let report = e.match_injury_report();
        assert_eq!(report.len(), 1, "una lesión deja un registro");
        assert_eq!(report[0].player, player_id);
        assert_eq!(report[0].kind, injury::InjuryKind::Serious);
        assert!(report[0].matches_remaining >= 3, "{:?}", report[0]);

        // El parte médico sobrevive al partido y se recupera tras la baja.
        let mut list = e.post_match_injury_list();
        assert!(!list.is_available(player_id));
        let remaining = list.matches_remaining(player_id);
        for _ in 0..remaining {
            list.advance_match();
        }
        assert!(list.is_available(player_id), "cumplida la baja, se recupera");
        // Guardar y cargar no pierde nada.
        assert_eq!(
            injury::InjuryList::from_entries(&e.post_match_injury_list().entries()),
            e.post_match_injury_list()
        );
    }

    #[test]
    fn a_preexisting_injury_reaches_the_pitch_and_forces_a_substitution() {
        let mut e = engine(CompetitionRules::standard(), 412);
        e.phase = MatchPhase::Playing;
        let index = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        let player_id = e.teams[0].players[index].player_id;
        let mut list = injury::InjuryList::new();
        list.register(injury::InjuryRecord::new(
            player_id,
            Some(e.teams[0].team_id),
            injury::InjuryKind::Serious,
            3,
        ));
        e.set_injury_list(list);
        assert_eq!(e.teams[0].players[index].injury, 2);
        assert!(e.teams[0].players[index].must_leave());
        for p in e.teams[0].players.iter_mut() {
            if p.on_pitch && !p.is_goalkeeper() {
                p.stamina = 0.95;
            }
        }
        let subs_before = e.teams[0].subs_used;
        e.sub_check_timer = 0.0;
        e.update_substitutions(1.0);
        assert!(e.teams[0].subs_used > subs_before);
        assert!(!e.teams[0].players[index].on_pitch);
    }

    #[test]
    fn a_friendly_carries_less_injury_risk() {
        let mut e = engine(CompetitionRules::standard(), 413);
        assert_eq!(e.match_kind(), injury::MatchKind::Competitive);
        e.set_friendly(true);
        assert_eq!(e.match_kind(), injury::MatchKind::Friendly);
        assert!(
            e.match_kind().injury_risk_factor()
                < injury::MatchKind::Competitive.injury_risk_factor() * 0.25
        );
    }

    /// Escena de pérdida: el equipo 0 ataca con tres jugadores adelantados y
    /// pierde la pelota en campo rival. La presión del equipo 0 decide si
    /// contra-presiona o repliega.
    fn loss_scene(seed: u64, pressing: PressingLevel) -> MatchEngine {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.set_time_scale(12.0);
        e.phase = MatchPhase::Playing;
        let mut instructions = e.base_instructions(0);
        instructions.pressing = pressing;
        e.set_instructions(0, instructions);
        let outfield: Vec<usize> = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .filter(|i| !e.teams[0].players[*i].is_goalkeeper())
            .collect();
        let carrier = outfield[0];
        for (rank, index) in outfield.iter().take(4).enumerate() {
            let base = e.teams[0].formation_base(&e.teams[0].players[*index]);
            e.teams[0].players[*index].pos = Vec2::new(
                (base.x + 24.0 + rank as f32 * 3.0).min(geometry::PITCH_LENGTH - 3.0),
                base.y,
            );
        }
        e.ball.pos = e.teams[0].players[carrier].pos;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: carrier,
        });
        e.ball.last_touch = e.ball.owner;
        e.last_owner_team = Some(0);
        // El rival recupera: un jugador suyo aparece sobre el balón.
        let rival = e.teams[1]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[1].players[*i].is_goalkeeper())
            .unwrap();
        e.teams[1].players[rival].pos = e.ball.pos + Vec2::new(1.0, 0.0);
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: rival,
        });
        e.ball.last_touch = e.ball.owner;
        e.track_tactical_events(1.0 / 60.0);
        e
    }

    #[test]
    fn defensive_transition_follows_the_pressing_instruction() {
        let low = loss_scene(37, PressingLevel::Low);
        assert!(
            !low.transition_defence[0].counter_press,
            "con presión baja se repliega"
        );
        let low_pressers = (0..low.teams[0].players.len())
            .filter(|i| low.is_counter_presser(0, *i))
            .count();
        assert_eq!(low_pressers, 0);

        let high = loss_scene(37, PressingLevel::High);
        assert!(
            high.transition_defence[0].counter_press,
            "con presión alta se contra-presiona"
        );
        let high_pressers = (0..high.teams[0].players.len())
            .filter(|i| high.is_counter_presser(0, *i))
            .count();
        assert!(
            (1..=3).contains(&high_pressers),
            "contra-presionan los primeros, no todos: {high_pressers}"
        );
    }

    #[test]
    fn the_block_rearms_after_losing_the_ball() {
        let mut e = loss_scene(37, PressingLevel::Low);
        let at_loss = e.stats.defensive_transitions[0];
        assert!(at_loss.losses >= 1, "se registró la pérdida");
        assert!(
            at_loss.max_out_of_position >= 2,
            "había jugadores adelantados al perder: {at_loss:?}"
        );
        assert!(
            at_loss.max_ahead_of_ball >= 2,
            "se registran los que se sumaron al ataque: {at_loss:?}"
        );
        let mut guard = 0;
        while e.transition_defence[0].active && guard < 4000 {
            e.step(1.0 / 60.0);
            guard += 1;
        }
        assert!(
            !e.transition_defence[0].active,
            "la ventana de rearme debe cerrarse"
        );
        let metrics = e.stats.defensive_transitions[0];
        assert_eq!(metrics.rearmed, 1);
        assert_eq!(
            metrics.failed_rearms, 0,
            "el bloque debe rearmarse dentro de la ventana: {metrics:?}"
        );
        assert!(
            metrics.average_rearm_seconds() <= REARM_WINDOW + 0.01,
            "tiempo de rearme: {}",
            metrics.average_rearm_seconds()
        );
        assert!(e.block_rearmed(0), "nadie queda colgado");
    }

    #[test]
    fn an_exhausted_player_does_not_counter_press() {
        let mut e = loss_scene(37, PressingLevel::High);
        let fresh_pressers = (0..e.teams[0].players.len())
            .filter(|i| e.is_counter_presser(0, *i))
            .count();
        assert!(fresh_pressers > 0, "con piernas hay contra-presión");
        // Fundidos: no tienen piernas para salir a recuperar; cubren y vuelven.
        for p in e.teams[0].players.iter_mut() {
            if p.on_pitch {
                p.stamina = 0.15;
            }
        }
        let tired_pressers = (0..e.teams[0].players.len())
            .filter(|i| e.is_counter_presser(0, *i))
            .count();
        assert_eq!(tired_pressers, 0, "el cansancio no contra-presa");
    }

    #[test]
    fn a_rearm_after_the_window_is_recorded_as_late_not_as_on_time() {
        let mut e = loss_scene(37, PressingLevel::Low);
        // Un jugador queda muy lejos de su puesto: el bloque no puede armarse
        // dentro de la ventana de 8 s y el seguimiento debe continuar.
        let straggler = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        let slot = e.defensive_slot(0, straggler);
        e.teams[0].players[straggler].pos =
            geometry::clamp_to_pitch(slot + Vec2::new(0.0, 45.0));
        assert!(!e.block_rearmed(0), "el bloque está abierto a propósito");
        // La ventana vence en el próximo paso: el rearme todavía no llegó.
        e.transition_defence[0].timer = 0.001;
        e.transition_defence[0].late = false;
        e.step(1.0 / 60.0);
        let metrics = e.stats.defensive_transitions[0];
        assert_eq!(
            metrics.failed_rearms, 1,
            "el rearme fuera de ventana no puede contarse como éxito a tiempo: {metrics:?}"
        );
        assert!(
            e.transition_defence[0].active && e.transition_defence[0].late,
            "se sigue persiguiendo el rearme hasta el tope"
        );
        let mut guard = 0;
        while e.transition_defence[0].active && guard < 8000 {
            e.step(1.0 / 60.0);
            guard += 1;
        }
        let metrics = e.stats.defensive_transitions[0];
        assert!(
            metrics.late_rearms + metrics.abandoned_rearms >= 1,
            "el desenlace tardío queda registrado: {metrics:?}"
        );
        // El promedio a tiempo no se contamina con los rearmes fuera de plazo.
        assert!(metrics.average_rearm_seconds() <= REARM_WINDOW + 0.01);
    }

    // ------------------------------------------------------------------
    // Jugadas preparadas de pelota parada
    // ------------------------------------------------------------------

    use crate::playbook::{PlayInstruction, PlaySector, PlaySide};

    /// Punto de córner del equipo 0: `left` es la banda izquierda del que
    /// ataca según su dirección de ataque.
    fn corner_spot(e: &MatchEngine, left: bool) -> Vec2 {
        let dir = e.teams[0].attacking_dir;
        let y = if (dir > 0.0) == left {
            geometry::PITCH_WIDTH
        } else {
            0.0
        };
        Vec2::new(geometry::attacking_goal(dir).x(), y)
    }

    /// Jugada de córner de ejemplo con los roles del pedido.
    fn sample_play(id: u16, kind: PlayKind, target: Option<usize>) -> SetPlay {
        let mut play = SetPlay::new(id, format!("Jugada {id}"), kind)
            .with_instructions(vec![
                PlayInstruction::new(PlayRole::NearPost),
                PlayInstruction::new(PlayRole::FarPost),
                PlayInstruction::new(PlayRole::Decoy).with_delay(0.2),
                PlayInstruction::new(PlayRole::SecondWave),
            ])
            .with_timing(0.7);
        play.preferred_target = target;
        play
    }

    fn outfield(e: &MatchEngine, team: usize) -> usize {
        e.teams[team]
            .on_pitch_indices()
            .into_iter()
            .find(|index| !e.teams[team].players[*index].is_goalkeeper())
            .unwrap()
    }

    /// Arma y ejecuta un córner con la jugada `id` asignada al botón 1.
    fn armed_corner_play(e: &mut MatchEngine, play: SetPlay) {
        e.set_human_team(Some(0));
        let id = play.id;
        e.add_play(0, play).unwrap();
        e.set_play_assignment(0, PlayKey::corner(PlaySide::Left, 1), id)
            .unwrap();
        let spot = corner_spot(e, true);
        e.begin_restart(RestartKind::Corner, 0, spot);
    }

    #[test]
    fn a_play_assignment_shapes_the_corner_plan() {
        let mut e = engine(CompetitionRules::standard(), 1300);
        let target = outfield(&e, 0);
        armed_corner_play(&mut e, sample_play(22, PlayKind::Corner, Some(target)));
        let info = e.active_play_info().expect("jugada armada");
        assert_eq!(info.play, 22);
        assert_eq!(info.button, 1);
        assert_eq!(info.phase, PlayPhase::Ready);
        assert_eq!(e.play_phase(), Some(PlayPhase::Ready));
        // El reparto congelado incluye los roles de la jugada.
        let roles: Vec<PlayRole> = e
            .active_play
            .as_ref()
            .unwrap()
            .assignments
            .iter()
            .map(|(_, role)| *role)
            .collect();
        assert!(roles.contains(&PlayRole::NearPost));
        assert!(roles.contains(&PlayRole::FarPost));
        assert!(roles.contains(&PlayRole::Decoy));
        assert!(roles.contains(&PlayRole::SecondWave));
        // Nadie cumple dos roles.
        let mut players: Vec<usize> = e
            .active_play
            .as_ref()
            .unwrap()
            .assignments
            .iter()
            .map(|(player, _)| *player)
            .collect();
        players.sort_unstable();
        let unique = players.len();
        players.dedup();
        assert_eq!(players.len(), unique);
        // El evento de selección queda registrado para el HUD.
        assert!(e.events().iter().any(|ev| matches!(
            &ev.kind,
            MatchEventKind::PlaySelected {
                play: 22,
                button: 1,
                ..
            }
        )));
    }

    #[test]
    fn the_preferred_target_receives_the_corner_cross() {
        let mut e = engine(CompetitionRules::standard(), 1301);
        let target = outfield(&e, 0);
        armed_corner_play(&mut e, sample_play(22, PlayKind::Corner, Some(target)));
        let spot = corner_spot(&e, true);
        let taker = e
            .assigned_taker(0, RestartKind::Corner)
            .or_else(|| e.nearest_outfield(0, spot))
            .unwrap();
        let aim = (e.attacking_goal(0) - spot).normalized_or(Vec2::X);
        assert!(e.take_set_piece_inner(
            RestartKind::Corner,
            0,
            taker,
            aim,
            0.6,
            Some(SetPieceAction::Cross),
        ));
        let flight = e.pass_flight.expect("el centro queda registrado");
        assert_eq!(flight.player, target, "el centro busca al destinatario");
        // La jugada pasó a fase extendida y quedó contada.
        assert_eq!(e.play_phase(), Some(PlayPhase::Extended));
        assert_eq!(e.stats.plays_executed[0], 1);
        assert!(e.events().iter().any(|ev| matches!(
            &ev.kind,
            MatchEventKind::PlayExecuted { play: 22, .. }
        )));
    }

    #[test]
    fn a_decoy_drags_his_marker_toward_the_goal() {
        let mut e = engine(CompetitionRules::standard(), 1302);
        armed_corner_play(&mut e, sample_play(23, PlayKind::Corner, None));
        let decoy = e
            .active_play
            .as_ref()
            .unwrap()
            .assignments
            .iter()
            .find(|(_, role)| *role == PlayRole::Decoy)
            .map(|(player, _)| *player)
            .unwrap();
        let decoy_spot = |plan: &[(usize, usize, Vec2)]| {
            plan.iter()
                .find(|(team, player, _)| *team == 0 && *player == decoy)
                .map(|(_, _, spot)| *spot)
                .unwrap()
        };
        let marker = |plan: &[(usize, usize, Vec2)], spot: Vec2| {
            plan.iter()
                .filter(|(team, _, _)| *team == 1)
                .map(|(_, _, mark)| *mark)
                .min_by(|a, b| {
                    a.distance(spot)
                        .partial_cmp(&b.distance(spot))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap()
        };
        let early = e.corner_plan(0, 0.0);
        let late = e.corner_plan(0, 1.0);
        let early_decoy = decoy_spot(&early);
        let late_decoy = decoy_spot(&late);
        assert!(early_decoy.distance(late_decoy) > 3.0, "el señuelo corre");
        let early_mark = marker(&early, early_decoy);
        let late_mark = marker(&late, late_decoy);
        assert!(
            early_mark.distance(early_decoy) < 2.0,
            "el marcador del señuelo lo sigue de cerca"
        );
        assert!(
            late_mark.distance(late_decoy) < 2.0,
            "y lo sigue cuando corre"
        );
        assert!(
            early_mark.distance(late_mark) > 2.0,
            "la marca se desplaza con el señuelo: {early_mark:?} -> {late_mark:?}"
        );
    }

    #[test]
    fn without_a_play_the_corner_plan_is_automatic() {
        let mut e = engine(CompetitionRules::standard(), 1303);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::Corner, 0, corner_spot(&e, true));
        assert!(e.active_play_info().is_none(), "sin asignación no hay jugada");
        let box_attackers = e
            .corner_assignments(0)
            .iter()
            .filter(|assignment| assignment.role.is_box())
            .count();
        assert_eq!(box_attackers, 5, "el plan automático sigue igual");
    }

    #[test]
    fn play_extended_phase_holds_with_hysteresis_and_rearms() {
        let mut e = engine(CompetitionRules::standard(), 1304);
        armed_corner_play(&mut e, sample_play(22, PlayKind::Corner, None));
        let spot = corner_spot(&e, true);
        let taker = e
            .assigned_taker(0, RestartKind::Corner)
            .or_else(|| e.nearest_outfield(0, spot))
            .unwrap();
        let aim = (e.attacking_goal(0) - spot).normalized_or(Vec2::X);
        assert!(e.take_set_piece_inner(
            RestartKind::Corner,
            0,
            taker,
            aim,
            0.6,
            Some(SetPieceAction::Cross),
        ));
        let mate = outfield(&e, 0);
        let rival = outfield(&e, 1);
        // Un compañero toma el balón en el área: la jugada se sostiene.
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: mate,
        });
        e.ball.pos = Vec2::new(95.0, 34.0);
        for _ in 0..40 {
            e.update_play_transition(1.0 / 60.0);
        }
        assert_eq!(e.play_phase(), Some(PlayPhase::Extended));
        assert!(e.play_attack_plan().is_some(), "los atacantes atacan el área");
        // Microtoque del rival (menos que la ventana de gracia): sigue.
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: rival,
        });
        for _ in 0..20 {
            e.update_play_transition(1.0 / 60.0);
        }
        assert_eq!(e.play_phase(), Some(PlayPhase::Extended));
        // El rival tiene la pelota: la defensa ya no sostiene las marcas.
        assert!(e.play_attack_plan().is_none(), "la defensa repliega");
        // Pérdida sostenida: se rearma la formación.
        for _ in 0..90 {
            e.update_play_transition(1.0 / 60.0);
            if e.play_phase().is_none() {
                break;
            }
        }
        assert!(e.play_phase().is_none());
        assert!(e.events().iter().any(|ev| matches!(
            &ev.kind,
            MatchEventKind::PlayEnded {
                reason: PlayEndReason::LostPossession,
                ..
            }
        )));
    }

    #[test]
    fn a_new_restart_rearms_the_play() {
        let mut e = engine(CompetitionRules::standard(), 1305);
        let target = outfield(&e, 0);
        armed_corner_play(&mut e, sample_play(22, PlayKind::Corner, Some(target)));
        let spot = corner_spot(&e, true);
        let taker = e.nearest_outfield(0, spot).unwrap();
        let aim = (e.attacking_goal(0) - spot).normalized_or(Vec2::X);
        assert!(e.take_set_piece_inner(
            RestartKind::Corner,
            0,
            taker,
            aim,
            0.6,
            Some(SetPieceAction::Cross),
        ));
        assert_eq!(e.play_phase(), Some(PlayPhase::Extended));
        // Sale por el lateral: se reanuda el reinicio y la formación normal.
        e.begin_restart(RestartKind::ThrowIn, 1, Vec2::new(60.0, 0.0));
        assert!(e.play_phase().is_none());
        assert!(e.events().iter().any(|ev| matches!(
            &ev.kind,
            MatchEventKind::PlayEnded {
                reason: PlayEndReason::Restart,
                ..
            }
        )));
    }

    #[test]
    fn cycling_buttons_picks_another_assigned_play() {
        let mut e = engine(CompetitionRules::standard(), 1306);
        e.set_human_team(Some(0));
        e.add_play(0, sample_play(22, PlayKind::Corner, None)).unwrap();
        e.add_play(0, sample_play(23, PlayKind::Corner, None)).unwrap();
        e.set_play_assignment(0, PlayKey::corner(PlaySide::Left, 1), 22)
            .unwrap();
        e.set_play_assignment(0, PlayKey::corner(PlaySide::Left, 2), 23)
            .unwrap();
        e.begin_restart(RestartKind::Corner, 0, corner_spot(&e, true));
        assert_eq!(e.active_play_info().unwrap().play, 22);
        assert_eq!(e.cycle_play(0, 1), Some(23));
        assert_eq!(e.play_button(0), 2);
        assert_eq!(e.active_play_info().unwrap().play, 23);
        assert_eq!(e.cycle_play(0, 1), Some(22), "vuelve al primero");
    }

    #[test]
    fn cycling_arms_the_first_play_when_none_was_armed() {
        let mut e = engine(CompetitionRules::standard(), 1309);
        e.set_human_team(Some(0));
        // El saque arranca sin jugadas en la biblioteca: no hay nada armado.
        e.begin_restart(RestartKind::Corner, 0, corner_spot(&e, true));
        assert!(e.active_play_info().is_none());
        // Las jugadas se asignan después de que el saque ya empezó.
        e.add_play(0, sample_play(22, PlayKind::Corner, None)).unwrap();
        e.add_play(0, sample_play(23, PlayKind::Corner, None)).unwrap();
        let zone = crate::playbook::classify_zone(
            PlayKind::Corner,
            e.ball.pos,
            e.teams[0].attacking_dir,
        );
        e.set_play_assignment(0, PlayKey::from_zone(PlayKind::Corner, zone, 1), 22)
            .unwrap();
        e.set_play_assignment(0, PlayKey::from_zone(PlayKind::Corner, zone, 2), 23)
            .unwrap();
        // Ciclar rearma aunque no hubiera una jugada previa.
        assert_eq!(e.cycle_play(0, 1), Some(23));
        let info = e.active_play_info().expect("la primera jugada queda armada");
        assert_eq!((info.play, info.button), (23, 2));
    }

    #[test]
    fn a_free_kick_play_arms_and_targets_its_role() {
        let mut e = engine(CompetitionRules::standard(), 1308);
        e.set_human_team(Some(0));
        e.add_play(
            0,
            sample_play(22, PlayKind::FreeKick, None).with_target_role(PlayRole::FarPost),
        )
        .unwrap();
        let key = PlayKey {
            kind: PlayKind::FreeKick,
            side: PlaySide::Left,
            sector: PlaySector::Offensive,
            button: 1,
        };
        e.set_play_assignment(0, key, 22).unwrap();
        let spot = Vec2::new(85.0, 60.0);
        e.begin_restart(RestartKind::FreeKick, 0, spot);
        assert_eq!(e.active_play_info().unwrap().play, 22);
        // El destinatario por rol es el jugador asignado al segundo palo.
        let far_post = e
            .active_play
            .as_ref()
            .unwrap()
            .assignments
            .iter()
            .find(|(_, role)| *role == PlayRole::FarPost)
            .map(|(player, _)| *player)
            .unwrap();
        assert_eq!(e.play_cross_target(0), Some(far_post));
        // El reparto del área lo ubica cerca del segundo palo.
        let goal = e.attacking_goal(0);
        let mate = &e.teams[0].players[far_post];
        assert!(geometry::in_penalty_area(mate.pos, geometry::attacking_goal(1.0)));
        assert!(mate.pos.distance(goal) < 25.0);
    }

    #[test]
    fn team_talk_moves_momentum_within_bounds() {
        let mut e = engine(CompetitionRules::standard(), 1307);
        let before = e.team_momentum(0);
        e.apply_team_talk(0, 0.4);
        assert!(e.team_momentum(0) > before);
        for _ in 0..10 {
            e.apply_team_talk(0, 0.5);
        }
        assert!(e.team_momentum(0) <= 1.0);
        e.apply_team_talk(0, -5.0);
        assert_eq!(e.team_momentum(0), -1.0);
        // Un equipo inválido no rompe nada.
        e.apply_team_talk(9, 0.5);
    }

    // -----------------------------------------------------------------
    // Habilidades de jugador (ver `crate::skills`)
    // -----------------------------------------------------------------

    /// Escena mínima de pase filtrado: pasador con el balón y un receptor
    /// delante, sin rivales en el carril.
    fn through_pass_scene(seed: u64) -> (MatchEngine, PlayerRef) {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.phase = MatchPhase::Playing;
        for t in 0..2 {
            for p in e.teams[t].players.iter_mut() {
                p.on_pitch = false;
            }
        }
        for i in 0..2 {
            let p = &mut e.teams[0].players[i];
            p.on_pitch = true;
            p.sent_off = false;
            p.pos = Vec2::new(30.0 + i as f32 * 12.0, 34.0);
            p.target = p.pos;
            p.facing = Vec2::X;
        }
        let owner = PlayerRef { team: 0, player: 0 };
        e.ball.pos = e.teams[0].players[0].pos;
        e.ball.owner = Some(owner);
        e.ball.velocity = Vec2::ZERO;
        (e, owner)
    }

    #[test]
    fn incisive_pass_reduces_the_through_pass_error() {
        let (mut base, owner) = through_pass_scene(21);
        let (mut skilled, _) = through_pass_scene(21);
        skilled.teams[0].players[owner.player]
            .profile
            .skills
            .insert(PlayerSkill::IncisivePass);
        base.through_pass_aimed(owner, Some(Vec2::X));
        skilled.through_pass_aimed(owner, Some(Vec2::X));
        // El ángulo de error es el mismo sorteo en ambos motores, escalado por
        // la habilidad: la desviación del pase incisivo es estrictamente menor.
        let aim = Vec2::X;
        let deviation = |e: &MatchEngine| {
            e.ball
                .velocity
                .normalized_or(aim)
                .dot(aim)
                .clamp(-1.0, 1.0)
                .acos()
        };
        assert!(
            deviation(&skilled) < deviation(&base),
            "con habilidad {} vs sin habilidad {}",
            deviation(&skilled),
            deviation(&base)
        );
        assert_eq!(
            skilled.stats.skill_usage[0].count(PlayerSkill::IncisivePass),
            1
        );
        assert_eq!(base.stats.skill_usage[0].total(), 0);
    }

    /// Remate desde el mismo punto y semilla con y sin una habilidad dada.
    /// Devuelve el motor y la posición del tirador.
    fn shot_scene(seed: u64, skills: PlayerSkills) -> (MatchEngine, usize) {
        let mut e = engine(CompetitionRules::standard(), seed);
        e.phase = MatchPhase::Playing;
        let shooter = e.teams[0].on_pitch_indices()[0];
        let p = &mut e.teams[0].players[shooter];
        p.pos = Vec2::new(60.0, 34.0);
        // Sin error de pase: el ángulo del remate mide sólo la dispersión.
        p.attributes.passing = 99;
        p.profile.skills = skills;
        e.ball.pos = p.pos;
        let owner = PlayerRef { team: 0, player: shooter };
        e.ball.owner = Some(owner);
        e.shoot_aimed_kind(owner, 20.0, 0.8, 0.0, ShotKind::Normal, 1.0);
        (e, shooter)
    }

    /// Lateral del punto apuntado por el remate medido sobre la línea del arco.
    fn aimed_lateral(e: &MatchEngine, shooter: usize) -> f32 {
        let from = e.teams[0].players[shooter].pos;
        let goal = e.attacking_goal(0);
        let v = e.ball.velocity;
        let aim_y = from.y + (v.y / v.x) * (goal.x - from.x);
        (aim_y - goal.y).abs()
    }

    #[test]
    fn finesse_shot_reduces_the_shot_spread() {
        // Misma escena y misma semilla: el único cambio es la habilidad, así
        // que el sorteo es idéntico y sólo se achica el lateral apuntado.
        let (base, shooter) = shot_scene(23, PlayerSkills::empty());
        let (skilled, _) = shot_scene(23, PlayerSkills::from_codes(["finesse_shot"]));
        assert_eq!(
            skilled.stats.skill_usage[0].count(PlayerSkill::FinesseShot),
            1
        );
        assert!(
            aimed_lateral(&skilled, shooter) < aimed_lateral(&base, shooter),
            "con habilidad {} vs sin habilidad {}",
            aimed_lateral(&skilled, shooter),
            aimed_lateral(&base, shooter)
        );
    }

    #[test]
    fn trivela_adds_curve_to_a_cross() {
        let cross_scene = |skills: PlayerSkills| {
            let mut e = engine(CompetitionRules::standard(), 24);
            e.phase = MatchPhase::Playing;
            let owner_index = e.teams[0].on_pitch_indices()[0];
            let p = &mut e.teams[0].players[owner_index];
            p.pos = Vec2::new(100.0, 10.0);
            p.profile.skills = skills;
            e.ball.pos = p.pos;
            let owner = PlayerRef { team: 0, player: owner_index };
            e.ball.owner = Some(owner);
            e.cross(owner);
            e
        };
        let base = cross_scene(PlayerSkills::empty());
        let skilled = cross_scene(PlayerSkills::from_codes(["trivela"]));
        assert!(base.ball.spin.abs() > 0.0);
        assert!(
            skilled.ball.spin.abs() > base.ball.spin.abs() + 3.0,
            "trivela {} vs base {}",
            skilled.ball.spin,
            base.ball.spin
        );
        assert_eq!(skilled.stats.skill_usage[0].count(PlayerSkill::Trivela), 1);
    }

    #[test]
    fn marking_skills_tighten_the_mark_and_sharpen_anticipation() {
        let mut e = engine(CompetitionRules::standard(), 25);
        let index = e.teams[0].on_pitch_indices()[0];
        let base = e.off_ball_effects(0, index);
        e.teams[0].players[index]
            .profile
            .skills
            .insert(PlayerSkill::ManMarking);
        e.teams[0].players[index]
            .profile
            .skills
            .insert(PlayerSkill::Anticipation);
        let skilled = e.off_ball_effects(0, index);
        assert!(skilled.mark_gap < base.mark_gap, "marca más pegada");
        assert!(skilled.mark_reaction > base.mark_reaction);
        assert!(skilled.anticipation > base.anticipation);
        assert!(skilled.intercept_reach > base.intercept_reach);
    }

    #[test]
    fn a_nearby_leader_lifts_his_team_mates() {
        let mut e = engine(CompetitionRules::standard(), 26);
        let ids = e.teams[0].on_pitch_indices();
        let (mate, leader) = (ids[0], ids[1]);
        let mate_pos = e.teams[0].players[mate].pos;
        // Lejos: el líder no llega.
        e.teams[0].players[leader].pos = mate_pos + Vec2::new(60.0, 0.0);
        let alone = e.off_ball_effects(0, mate);
        e.teams[0].players[leader]
            .profile
            .skills
            .insert(PlayerSkill::Leader);
        let far = e.off_ball_effects(0, mate);
        assert_eq!(far.line_coordination, alone.line_coordination);
        assert_eq!(far.anticipation, alone.anticipation);
        // Cerca: mejora leve.
        e.teams[0].players[leader].pos = mate_pos + Vec2::new(3.0, 0.0);
        let near = e.off_ball_effects(0, mate);
        assert!(near.line_coordination > alone.line_coordination);
        assert!(near.anticipation > alone.anticipation);
        assert!(near.cover_quality > alone.cover_quality);
    }

    #[test]
    fn heading_skill_wins_more_aerial_duels() {
        use crate::tactics::{AerialCandidate, AerialDuel};
        let skills = PlayerSkills::from_codes(["heading"]);
        let rival = AerialCandidate::new(60.0, 1.0, 0.25);
        let base = AerialDuel::resolve(AerialCandidate::new(60.0, 0.8, 0.2), rival, 1.2);
        let skilled = AerialDuel::resolve(
            AerialCandidate::new(60.0 + skills.aerial_skill_bonus(), 0.8, 0.2),
            rival,
            1.2,
        );
        assert!(skilled.first_win > base.first_win);
    }

    #[test]
    fn strength_skill_improves_ball_shielding() {
        use crate::spatial::{shielding, ShieldInput};
        let skills = PlayerSkills::from_codes(["strength"]);
        let base = ShieldInput {
            carrier_pos: Vec2::ZERO,
            carrier_facing: Vec2::new(-1.0, 0.0),
            carrier_balance: 0.5,
            carrier_radius: 0.6,
            defender_pos: Vec2::new(1.0, 0.0),
            ball_pos: Vec2::new(-0.4, 0.0),
            ..ShieldInput::default()
        };
        let skilled = ShieldInput {
            carrier_balance: (base.carrier_balance + skills.shield_balance_bonus()).clamp(0.0, 1.0),
            carrier_radius: base.carrier_radius + skills.shield_radius_bonus(),
            ..base
        };
        assert!(shielding(&skilled).quality > shielding(&base).quality);
    }

    #[test]
    fn gk_reflexes_extends_the_keeper_reach() {
        // Escena: balón cruzando el área del arquero a 3.15 m de su cuerpo,
        // justo entre el alcance normal y el alcance con la habilidad.
        let scene = |skills: PlayerSkills| {
            let mut e = engine(CompetitionRules::standard(), 27);
            e.phase = MatchPhase::Playing;
            let gk = e.teams[1].goalkeeper_index().unwrap();
            let p = &mut e.teams[1].players[gk];
            p.pos = Vec2::new(100.0, 34.0);
            p.attributes.gk_reflexes = 80;
            p.profile.skills = skills;
            e.ball.pos = Vec2::new(96.85, 34.0);
            e.ball.velocity = Vec2::new(0.0, 10.0);
            e.ball.height = 0.0;
            e.ball.owner = None;
            e.ball.last_touch = None;
            e.keeper_save_cooldown = [0.0; 2];
            e.check_goalkeeper_save(1.0 / 60.0);
            (e, gk)
        };
        let (base, gk) = scene(PlayerSkills::empty());
        let (skilled, _) = scene(PlayerSkills::from_codes(["gk_reflexes"]));
        assert_eq!(base.teams[1].players[gk].dive_timer, 0.0, "sin habilidad no llega");
        assert!(skilled.teams[1].players[gk].dive_timer > 0.0, "con habilidad se estira");
    }

    #[test]
    fn penalty_skills_shift_the_odds() {
        let taker = PlayerSkills::from_codes(["penalty_specialist"]);
        let keeper = PlayerSkills::from_codes(["gk_reflexes"]);
        let base =
            penalty_goal_probability(80.0, 80.0, 80.0, PlayerSkills::empty(), PlayerSkills::empty());
        let specialist = penalty_goal_probability(80.0, 80.0, 80.0, taker, PlayerSkills::empty());
        let wall = penalty_goal_probability(80.0, 80.0, 80.0, PlayerSkills::empty(), keeper);
        assert!(specialist > base);
        assert!(wall < base);
        // Sin habilidades la fórmula es exactamente la de siempre.
        let classic = (0.76f32 + (80.0 + 80.0 - 80.0 * 1.5) / 500.0).clamp(0.55, 0.93);
        assert!((base - classic).abs() < 1e-6);
        // Un especialista patea con menos dispersión.
        assert!(taker.penalty_spread_scale() < 1.0);
    }

    #[test]
    fn skills_change_a_full_match_and_leave_usage_metrics() {
        let all = PlayerSkills::from_codes([
            "incisive_pass", "finesse_shot", "trivela", "anticipation", "first_touch",
            "man_marking", "heading", "sprint_speed", "strength", "leader",
            "penalty_specialist", "gk_reflexes",
        ]);
        let mut base = engine(CompetitionRules::standard(), 77);
        base.simulate_to_end();
        let mut skilled = engine(CompetitionRules::standard(), 77);
        for p in skilled.teams[0].players.iter_mut() {
            p.profile.skills = all;
        }
        skilled.simulate_to_end();
        assert!(
            skilled.stats.skill_usage[0].total() > 0,
            "alguna habilidad debe activarse en el partido"
        );
        // El partido con habilidades no es el mismo: diverge en al menos una
        // métrica agregada (el RNG se comparte hasta el primer efecto).
        assert!(
            skilled.result() != base.result()
                || skilled.events().len() != base.events().len()
                || skilled.stats.passes_completed != base.stats.passes_completed
                || skilled.stats.shots != base.stats.shots
                || skilled.stats.saves != base.stats.saves
                || skilled.stats.aerial_won != base.stats.aerial_won
        );
    }

}
