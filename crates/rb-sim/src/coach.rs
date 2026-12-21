//! Entrenador de la IA: elige el plan inicial según la fuerza de los equipos y
//! lo ajusta durante el partido con las mismas decisiones que tomaría un
//! técnico: atacar si va perdiendo, cerrar si va ganando y reacomodar las
//! órdenes individuales.
//!
//! # Plan inicial
//!
//! La diferencia de nivel entre el equipo y su rival decide el preset:
//!
//! | Diferencia (propia - rival) | Preset |
//! |---|---|
//! | ≤ -6 | `Catenaccio` (el más débil, el más conservador) |
//! | -6 .. -2 | `CounterAttack` |
//! | -2 .. 2 | `Balanced` |
//! | 2 .. 6 | `TikiTaka` |
//! | ≥ 6 | `HighPress` (el más fuerte, el más ofensivo) |
//!
//! # Ajustes durante el partido
//!
//! Se evalúa como mucho una vez por minuto de juego y, además, cuando cambia
//! el marcador, una expulsión o el descanso. La actitud resultante combina:
//!
//! - **Marcador y minuto**: perdiendo desde el 62' se sube el bloque
//!   ([`CoachAttitude::PushForward`]) y desde el 78' (o 68' por dos goles) se
//!   va con todo ([`CoachAttitude::AllOut`]). Ganando desde el 68' se cierra el
//!   partido ([`CoachAttitude::SeeOut`]) y desde el 82' (o 72' por dos goles)
//!   se aparca el colectivo ([`CoachAttitude::ParkTheBus`]).
//! - **Expulsiones**: con un hombre menos el equipo se repliega (salvo que
//!   vaya perdiendo sobre el final, que sigue atacando); contra diez se anima
//!   un escalón.
//! - **Posesión**: perdiendo y sin la pelota se redobla la presión; ganando con
//!   la pelota se baja el ritmo y se duerme el partido.
//!
//! Cada actitud reescribe presión, línea, ritmo, apoyo, fluidez y agresividad
//! sobre el preset base, sin acumular cambios (el plan se recalcula entero en
//! cada decisión).
//!
//! # Órdenes por jugador
//!
//! El entrenador asigna los roles de córner y tiro libre (ejecutor, palos,
//! punto penal, frontal, rebote, pase corto, quedarse) según técnica y juego
//! aéreo, y los deberes individuales:
//!
//! - el mejor defensor marca al hombre al atacante rival más peligroso;
//! - si va ganando sobre el final, uno o dos jugadores ofensivos se quedan
//!   atrás;
//! - si va con todo, un lateral se suma siempre al ataque.
//!
//! Las órdenes cargadas a mano antes de adjuntar el entrenador se respetan:
//! el entrenador sólo completa lo que está libre.
//!
//! # Métricas
//!
//! En cada decisión se guarda un [`CoachCheckpoint`] con goles, posesión,
//! recuperaciones y remates. Cada [`CoachDecision`] tiene el checkpoint
//! `before` y, cuando llega la siguiente medición, el `after`: así se puede
//! comparar qué cambió después del ajuste con [`AiCoach::checkpoints`].
//!
//! # Ejemplo
//!
//! ```
//! use rb_sim::{AiCoach, CoachAttitude, CoachContext, CoachSnapshot};
//!
//! let mut coach = AiCoach::new(70.0, 70.0);
//! assert_eq!(coach.attitude(), CoachAttitude::Balanced);
//! let context = CoachContext {
//!     minute: 80.0,
//!     goals_for: 0,
//!     goals_against: 1,
//!     possession: 0.45,
//!     ..CoachContext::default()
//! };
//! let snapshot = CoachSnapshot { context, squad: Vec::new(), rivals: Vec::new() };
//! let decision = coach.update(&snapshot).expect("cambia de actitud");
//! assert_eq!(decision.attitude, CoachAttitude::AllOut);
//! assert!(coach.instructions().attack_support >= 3);
//! ```

use rb_data::{Attributes, PlayerId, Position};

use crate::{
    quick::TeamStrength,
    tactics::{
        corner_box_runners, header_rating, PlayerDuty, PlayingStyle, PressingLevel, SetPieceRole,
        TacticalPreset, TeamInstructions, TeamOrders,
    },
};

/// Intervalo mínimo entre decisiones tácticas, en minutos de juego.
pub const COACH_DECISION_INTERVAL_MINUTES: f32 = 1.0;
/// A partir de este minuto el entrenador considera que el partido entra en su
/// tramo final.
pub const COACH_LATE_MINUTE: f32 = 70.0;
/// Tramo decisivo: los ajustes se vuelven extremos.
pub const COACH_FINAL_MINUTE: f32 = 82.0;

/// Jugador que ve el entrenador: lo mínimo para decidir roles y marcajes sin
/// depender del motor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoachPlayer {
    pub id: PlayerId,
    pub position: Position,
    pub attributes: Attributes,
    pub height_cm: u16,
}

impl CoachPlayer {
    pub fn new(id: PlayerId, position: Position, attributes: Attributes, height_cm: u16) -> Self {
        Self {
            id,
            position,
            attributes,
            height_cm,
        }
    }

    pub fn is_goalkeeper(&self) -> bool {
        self.position.is_goalkeeper()
    }

    pub fn overall(&self) -> u8 {
        self.attributes.weighted_overall(self.position)
    }

    pub fn header_score(&self) -> f32 {
        header_rating(
            self.height_cm,
            self.attributes.physical,
            self.attributes.finishing,
        )
    }
}

/// Foto del partido que usa el entrenador para decidir. Todo lo que no sea
/// marcador, minuto y expulsiones es contexto (posesión, recuperaciones,
/// remates) para afinar la decisión y para las métricas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoachContext {
    pub minute: f32,
    pub half: u8,
    pub goals_for: u8,
    pub goals_against: u8,
    pub red_cards_for: u8,
    pub red_cards_against: u8,
    /// Posesión propia (0..1).
    pub possession: f32,
    pub recoveries: u32,
    pub shots: u32,
    pub shots_on_target: u32,
}

impl Default for CoachContext {
    fn default() -> Self {
        Self {
            minute: 0.0,
            half: 1,
            goals_for: 0,
            goals_against: 0,
            red_cards_for: 0,
            red_cards_against: 0,
            possession: 0.5,
            recoveries: 0,
            shots: 0,
            shots_on_target: 0,
        }
    }
}

impl CoachContext {
    /// Contexto mínimo: minuto y marcador. El resto queda en valores neutros.
    pub fn new(minute: f32, goals_for: u8, goals_against: u8) -> Self {
        Self {
            minute,
            goals_for,
            goals_against,
            ..Self::default()
        }
    }

    pub fn goal_diff(&self) -> i32 {
        self.goals_for as i32 - self.goals_against as i32
    }

    /// Diferencia de hombres en cancha: positivo si el rival tiene una
    /// expulsión de más.
    pub fn men_diff(&self) -> i32 {
        self.red_cards_against as i32 - self.red_cards_for as i32
    }

    pub fn is_late(&self) -> bool {
        self.minute >= COACH_LATE_MINUTE
    }
}

/// Medición tomada en el momento de una decisión (o al final del partido).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoachCheckpoint {
    pub minute: f32,
    pub goals_for: u8,
    pub goals_against: u8,
    pub possession: f32,
    pub recoveries: u32,
    pub shots: u32,
    pub shots_on_target: u32,
}

impl From<&CoachContext> for CoachCheckpoint {
    fn from(context: &CoachContext) -> Self {
        Self {
            minute: context.minute,
            goals_for: context.goals_for,
            goals_against: context.goals_against,
            possession: context.possession,
            recoveries: context.recoveries,
            shots: context.shots,
            shots_on_target: context.shots_on_target,
        }
    }
}

/// Actitud del entrenador, de la más conservadora a la más ofensiva.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum CoachAttitude {
    /// Aparcar el colectivo: línea honda, pocos jugadores arriba.
    ParkTheBus,
    /// Cerrar el partido: bajar línea y ritmo, juntar líneas.
    SeeOut,
    /// Mantener el plan base.
    #[default]
    Balanced,
    /// Subir el bloque y sumar gente al ataque.
    PushForward,
    /// Todo al ataque.
    AllOut,
}

impl CoachAttitude {
    pub const ALL: [CoachAttitude; 5] = [
        CoachAttitude::ParkTheBus,
        CoachAttitude::SeeOut,
        CoachAttitude::Balanced,
        CoachAttitude::PushForward,
        CoachAttitude::AllOut,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CoachAttitude::ParkTheBus => "aguantar el resultado",
            CoachAttitude::SeeOut => "cerrar el partido",
            CoachAttitude::Balanced => "equilibrado",
            CoachAttitude::PushForward => "ir al ataque",
            CoachAttitude::AllOut => "todo al ataque",
        }
    }

    /// Un escalón más ofensivo (el máximo se queda en [`CoachAttitude::AllOut`]).
    pub fn more_attacking(self) -> Self {
        match self {
            CoachAttitude::ParkTheBus => CoachAttitude::SeeOut,
            CoachAttitude::SeeOut => CoachAttitude::Balanced,
            CoachAttitude::Balanced => CoachAttitude::PushForward,
            CoachAttitude::PushForward | CoachAttitude::AllOut => CoachAttitude::AllOut,
        }
    }

    /// Un escalón más conservador.
    pub fn more_conservative(self) -> Self {
        match self {
            CoachAttitude::AllOut => CoachAttitude::PushForward,
            CoachAttitude::PushForward => CoachAttitude::Balanced,
            CoachAttitude::Balanced => CoachAttitude::SeeOut,
            CoachAttitude::SeeOut | CoachAttitude::ParkTheBus => CoachAttitude::ParkTheBus,
        }
    }

    pub fn is_defensive(self) -> bool {
        self <= CoachAttitude::SeeOut
    }

    pub fn is_attacking(self) -> bool {
        self >= CoachAttitude::PushForward
    }
}

/// Motivo principal de una decisión (para reportes y tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoachReason {
    /// Arranque del partido.
    Start,
    /// Sin cambios: se mantiene la forma.
    KeepShape,
    /// Perdiendo y quedando poco.
    LosingLate,
    /// Perdiendo sin urgencia todavía.
    Losing,
    /// Ganando y quedando poco.
    WinningLate,
    /// Ganando sin urgencia todavía.
    Winning,
    /// Empatando sobre el final con mejor equipo.
    DrawLateEdge,
    /// Empatando sobre el final: se asegura el punto.
    DrawLateHold,
    /// Expulsión propia: el equipo se repliega.
    RedCardOwn,
    /// Expulsión rival: el equipo se anima.
    RedCardRival,
    /// Perdiendo sin la pelota: se redobla la presión.
    UrgentChase,
}

impl CoachReason {
    pub fn label(self) -> &'static str {
        match self {
            CoachReason::Start => "inicio",
            CoachReason::KeepShape => "mantener forma",
            CoachReason::LosingLate => "perdiendo sobre el final",
            CoachReason::Losing => "perdiendo",
            CoachReason::WinningLate => "ganando sobre el final",
            CoachReason::Winning => "ganando",
            CoachReason::DrawLateEdge => "empate, buscar la victoria",
            CoachReason::DrawLateHold => "empate, asegurar el punto",
            CoachReason::RedCardOwn => "expulsión propia",
            CoachReason::RedCardRival => "expulsión rival",
            CoachReason::UrgentChase => "perseguir el empate",
        }
    }
}

/// Decisión registrada: qué se decidió y con qué medición lo hizo.
#[derive(Debug, Clone, PartialEq)]
pub struct CoachDecision {
    pub minute: f32,
    pub attitude: CoachAttitude,
    pub preset: TacticalPreset,
    pub reason: CoachReason,
    pub before: CoachCheckpoint,
    /// Medición de la próxima decisión (o del final del partido).
    pub after: Option<CoachCheckpoint>,
}

/// Todo lo que necesita el entrenador para decidir en un instante dado.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CoachSnapshot {
    pub context: CoachContext,
    /// Jugadores propios en cancha (incluido el arquero).
    pub squad: Vec<CoachPlayer>,
    /// Jugadores rivales en cancha.
    pub rivals: Vec<CoachPlayer>,
}

impl CoachSnapshot {
    pub fn new(context: CoachContext, squad: Vec<CoachPlayer>, rivals: Vec<CoachPlayer>) -> Self {
        Self {
            context,
            squad,
            rivals,
        }
    }
}

/// Entrenador de la IA: guarda el plan vigente, sus decisiones y las métricas
/// de cada una.
#[derive(Debug, Clone)]
pub struct AiCoach {
    preset: TacticalPreset,
    strength_edge: f32,
    attitude: CoachAttitude,
    instructions: TeamInstructions,
    manual_orders: TeamOrders,
    orders: TeamOrders,
    decisions: Vec<CoachDecision>,
    checkpoints: Vec<CoachCheckpoint>,
    last_context: Option<CoachContext>,
    next_decision_minute: f32,
}

impl AiCoach {
    /// Entrenador para dos niveles de plantel: elige el preset inicial y deja
    /// el plan listo para la primera decisión.
    pub fn new(own_strength: f32, rival_strength: f32) -> Self {
        Self::from_edge(own_strength - rival_strength)
    }

    /// Igual que [`AiCoach::new`] pero con la fuerza completa de cada equipo
    /// (ver [`crate::team_strength`]): la diferencia de ataque contra defensa
    /// pesa además del nivel general.
    pub fn for_strengths(own: TeamStrength, rival: TeamStrength) -> Self {
        let edge = (own.overall - rival.overall) + (own.attack - rival.defence) * 0.35
            - (rival.attack - own.defence) * 0.25
            + (own.midfield - rival.midfield) * 0.15;
        Self::from_edge(edge)
    }

    /// Entrenador a partir de la ventaja de nivel (propia - rival).
    pub fn from_edge(edge: f32) -> Self {
        Self::with_preset(edge, Self::preset_for_edge(edge))
    }

    /// Entrenador con un preset impuesto a mano (sigue ajustando durante el
    /// partido).
    pub fn with_preset(edge: f32, preset: TacticalPreset) -> Self {
        Self {
            preset,
            strength_edge: edge,
            attitude: CoachAttitude::Balanced,
            instructions: preset.instructions(),
            manual_orders: TeamOrders::new(),
            orders: TeamOrders::new(),
            decisions: Vec::new(),
            checkpoints: Vec::new(),
            last_context: None,
            next_decision_minute: 0.0,
        }
    }

    /// Preset inicial según la diferencia de nivel entre los equipos.
    pub fn preset_for_strength(own_strength: f32, rival_strength: f32) -> TacticalPreset {
        Self::preset_for_edge(own_strength - rival_strength)
    }

    /// Preset inicial según la ventaja de nivel: el que va justo de nivel juega
    /// equilibrado, el más débil se repliega y el más fuerte presiona arriba.
    pub fn preset_for_edge(edge: f32) -> TacticalPreset {
        if edge <= -6.0 {
            TacticalPreset::Catenaccio
        } else if edge <= -2.0 {
            TacticalPreset::CounterAttack
        } else if edge < 2.0 {
            TacticalPreset::Balanced
        } else if edge < 6.0 {
            TacticalPreset::TikiTaka
        } else {
            TacticalPreset::HighPress
        }
    }

    /// Ventaja de nivel usada para elegir el plan.
    pub fn strength_edge(&self) -> f32 {
        self.strength_edge
    }

    pub fn preset(&self) -> TacticalPreset {
        self.preset
    }

    pub fn attitude(&self) -> CoachAttitude {
        self.attitude
    }

    /// Plan vigente (preset base con los ajustes de la última decisión).
    pub fn instructions(&self) -> TeamInstructions {
        self.instructions
    }

    /// Órdenes por jugador vigentes (manuales respetadas + las del entrenador).
    pub fn orders(&self) -> &TeamOrders {
        &self.orders
    }

    pub fn decisions(&self) -> &[CoachDecision] {
        &self.decisions
    }

    pub fn checkpoints(&self) -> &[CoachCheckpoint] {
        &self.checkpoints
    }

    /// Última medición registrada (la del final del partido si ya terminó).
    pub fn last_checkpoint(&self) -> Option<CoachCheckpoint> {
        self.checkpoints.last().copied()
    }

    pub fn last_context(&self) -> Option<CoachContext> {
        self.last_context
    }

    /// Órdenes que el técnico humano ya había cargado: se respetan y el
    /// entrenador sólo completa lo que quedó libre.
    pub fn with_manual_orders(mut self, orders: TeamOrders) -> Self {
        self.manual_orders = orders;
        self
    }

    pub fn set_manual_orders(&mut self, orders: TeamOrders) {
        self.manual_orders = orders;
    }

    pub fn manual_orders(&self) -> &TeamOrders {
        &self.manual_orders
    }

    /// ¿Toca decidir ahora? Es barato a propósito: el motor lo consulta en
    /// cada paso y sólo arma la foto completa cuando hace falta.
    pub fn wants_update(&self, context: &CoachContext) -> bool {
        let Some(last) = self.last_context else {
            return true;
        };
        let reacted = last.goals_for != context.goals_for
            || last.goals_against != context.goals_against
            || last.red_cards_for != context.red_cards_for
            || last.red_cards_against != context.red_cards_against
            || last.half != context.half;
        reacted || context.minute + f32::EPSILON >= self.next_decision_minute
    }

    /// Decide si toca (por minuto o por un evento) y actualiza el plan.
    pub fn update(&mut self, snapshot: &CoachSnapshot) -> Option<CoachDecision> {
        if !self.wants_update(&snapshot.context) {
            return None;
        }
        self.decide(snapshot)
    }

    /// Fuerza una decisión ahora, sin importar el intervalo (descanso,
    /// sustitución o un test determinista).
    pub fn decide(&mut self, snapshot: &CoachSnapshot) -> Option<CoachDecision> {
        let context = snapshot.context;
        self.next_decision_minute = context.minute + COACH_DECISION_INTERVAL_MINUTES;
        let start = self.last_context.is_none();
        self.last_context = Some(context);

        let (attitude, mut reason) = self.choose_attitude(&context);
        if start && attitude == CoachAttitude::Balanced {
            reason = CoachReason::Start;
        }
        let instructions = self.plan_instructions(attitude, &context);
        let orders = self.plan_orders(snapshot, attitude, &instructions);

        let checkpoint = CoachCheckpoint::from(&context);
        if let Some(last) = self.decisions.last_mut() {
            if last.after.is_none() {
                last.after = Some(checkpoint);
            }
        }
        self.checkpoints.push(checkpoint);

        let changed =
            attitude != self.attitude || instructions != self.instructions || orders != self.orders;
        self.attitude = attitude;
        self.instructions = instructions;
        self.orders = orders;
        if !changed {
            return None;
        }
        let decision = CoachDecision {
            minute: context.minute,
            attitude,
            preset: self.preset,
            reason,
            before: checkpoint,
            after: None,
        };
        self.decisions.push(decision.clone());
        Some(decision)
    }

    /// Cierra las métricas: completa el `after` de la última decisión con la
    /// medición final. El motor lo llama al terminar el partido.
    pub fn finalize(&mut self, context: &CoachContext) {
        let checkpoint = CoachCheckpoint::from(context);
        if let Some(last) = self.decisions.last_mut() {
            if last.after.is_none() {
                last.after = Some(checkpoint);
            }
        }
        if self.checkpoints.last() != Some(&checkpoint) {
            self.checkpoints.push(checkpoint);
        }
        self.last_context = Some(*context);
    }

    // ------------------------------------------------------------------
    // Reglas de decisión
    // ------------------------------------------------------------------

    fn choose_attitude(&self, context: &CoachContext) -> (CoachAttitude, CoachReason) {
        let diff = context.goal_diff();
        let minute = context.minute;
        let mut attitude = CoachAttitude::Balanced;
        let mut reason = CoachReason::KeepShape;

        if diff < 0 {
            if minute >= 78.0 || (minute >= 68.0 && diff <= -2) {
                attitude = CoachAttitude::AllOut;
                reason = CoachReason::LosingLate;
            } else if minute >= 62.0 || (minute >= 45.0 && diff <= -2) {
                attitude = CoachAttitude::PushForward;
                reason = CoachReason::Losing;
            }
        } else if diff > 0 {
            if minute >= COACH_FINAL_MINUTE || (minute >= 72.0 && diff >= 2) {
                attitude = CoachAttitude::ParkTheBus;
                reason = CoachReason::WinningLate;
            } else if minute >= 68.0 || (minute >= 55.0 && diff >= 2) {
                attitude = CoachAttitude::SeeOut;
                reason = CoachReason::Winning;
            }
        } else if minute >= 88.0 {
            if self.strength_edge >= 0.0 {
                attitude = CoachAttitude::PushForward;
                reason = CoachReason::DrawLateEdge;
            } else {
                attitude = CoachAttitude::SeeOut;
                reason = CoachReason::DrawLateHold;
            }
        } else if minute >= 80.0 && self.strength_edge >= 3.0 {
            attitude = CoachAttitude::PushForward;
            reason = CoachReason::DrawLateEdge;
        }

        // Expulsiones: el que se queda con uno menos protege; el que tiene un
        // hombre de más se anima. Perdiendo sobre el final no se frena.
        let men = context.men_diff();
        if men > 0 {
            let next = attitude.more_attacking();
            if next != attitude {
                attitude = next;
                reason = CoachReason::RedCardRival;
            }
        } else if men < 0 && !(diff < 0 && minute >= 75.0) {
            let next = attitude.more_conservative();
            if next != attitude {
                attitude = next;
                reason = CoachReason::RedCardOwn;
            }
        }

        // Posesión: perdiendo y sin la pelota, se redobla la presión.
        if diff < 0 && minute >= 60.0 && context.possession < 0.42 {
            if attitude < CoachAttitude::AllOut {
                attitude = CoachAttitude::AllOut;
            }
            reason = CoachReason::UrgentChase;
        }

        (attitude, reason)
    }

    fn plan_instructions(
        &self,
        attitude: CoachAttitude,
        context: &CoachContext,
    ) -> TeamInstructions {
        let mut plan = self.preset.instructions();

        match attitude {
            CoachAttitude::Balanced => {}
            CoachAttitude::PushForward => {
                ensure_pressing(&mut plan, PressingLevel::High);
                plan.defensive_line = plan.defensive_line.max(62).saturating_add(4).min(100);
                plan.tempo = plan.tempo.max(62);
                plan.attack_support = 3;
                plan.tackle_aggression = plan.tackle_aggression.max(65);
            }
            CoachAttitude::AllOut => {
                ensure_pressing(&mut plan, PressingLevel::High);
                plan.defensive_line = plan.defensive_line.max(70).saturating_add(8).min(100);
                plan.tempo = plan.tempo.max(72);
                plan.attack_support = 3;
                plan.tackle_aggression = plan.tackle_aggression.max(80);
                plan.fluidity = plan.fluidity.max(70);
                plan.width = plan.width.min(55);
                // Con todo el equipo arriba, la trampa del offside es suicida.
                plan.offside_trap = false;
            }
            CoachAttitude::SeeOut => {
                cap_pressing(&mut plan, PressingLevel::Medium);
                plan.defensive_line = plan.defensive_line.min(38);
                plan.tempo = plan.tempo.min(38);
                plan.attack_support = 1;
                plan.width = plan.width.min(40);
                plan.fluidity = plan.fluidity.min(30);
                plan.offside_trap = false;
            }
            CoachAttitude::ParkTheBus => {
                plan.pressing = PressingLevel::Low;
                plan.defensive_line = plan.defensive_line.min(20);
                plan.tempo = plan.tempo.min(28);
                plan.attack_support = 1;
                plan.width = plan.width.min(32);
                plan.tackle_aggression = plan.tackle_aggression.max(60);
                plan.fluidity = plan.fluidity.min(12);
                plan.offside_trap = false;
                plan.style = PlayingStyle::Counter;
            }
        }

        // Expulsiones: con uno menos el bloque se hunde y el apoyo baja;
        // contra diez, el equipo se estira.
        let men = context.men_diff();
        if men < 0 {
            plan.defensive_line = plan.defensive_line.saturating_sub(8);
            plan.attack_support = plan.attack_support.saturating_sub(1).max(1);
            plan.fluidity = plan.fluidity.min(50);
        } else if men > 0 {
            plan.attack_support = (plan.attack_support + 1).min(3);
            plan.defensive_line = (plan.defensive_line + 4).min(100);
        }

        // Ganando y con la pelota: posesión para dormir el partido. Sin la
        // pelota: salida directa. Perdiendo sin la pelota: directo para llegar
        // antes.
        if context.goal_diff() > 0 && attitude.is_defensive() && context.minute >= 70.0 {
            plan.style = if context.possession >= 0.55 {
                PlayingStyle::Possession
            } else {
                PlayingStyle::Counter
            };
            if context.possession >= 0.55 {
                plan.tempo = plan.tempo.min(35);
            }
        } else if context.goal_diff() < 0 && context.minute >= 70.0 && context.possession < 0.42 {
            plan.style = PlayingStyle::Counter;
        }

        plan
    }

    // ------------------------------------------------------------------
    // Órdenes por jugador
    // ------------------------------------------------------------------

    fn plan_orders(
        &self,
        snapshot: &CoachSnapshot,
        attitude: CoachAttitude,
        instructions: &TeamInstructions,
    ) -> TeamOrders {
        let mut orders = self.manual_orders.clone();
        let squad: Vec<CoachPlayer> = snapshot
            .squad
            .iter()
            .copied()
            .filter(|player| !player.is_goalkeeper())
            .collect();
        let rivals: Vec<CoachPlayer> = snapshot
            .rivals
            .iter()
            .copied()
            .filter(|player| !player.is_goalkeeper())
            .collect();
        if squad.is_empty() {
            return orders;
        }
        self.plan_set_piece(&mut orders, &squad, instructions, true);
        self.plan_set_piece(&mut orders, &squad, instructions, false);
        self.plan_duties(&mut orders, &squad, &rivals, attitude);
        orders
    }

    fn plan_set_piece(
        &self,
        orders: &mut TeamOrders,
        squad: &[CoachPlayer],
        instructions: &TeamInstructions,
        corner: bool,
    ) {
        let manual = &self.manual_orders;
        let manual_role = |id: PlayerId| {
            if corner {
                manual.corner_role(id)
            } else {
                manual.free_kick_role(id)
            }
        };
        // Los que ya tienen un rol manual no se tocan, y su rol no se repite.
        let mut used: Vec<PlayerId> = squad
            .iter()
            .filter(|player| manual_role(player.id).is_some())
            .map(|player| player.id)
            .collect();
        let mut taken: Vec<SetPieceRole> = used.iter().filter_map(|id| manual_role(*id)).collect();

        // Rol y función que puntúa a los candidatos: el alias mantiene corta
        // la firma de la lista sin cambiar nada de lo que se guarda en ella.
        type RoleScore = fn(&CoachPlayer) -> f32;
        let taker_score: RoleScore = if corner {
            crossing_score
        } else {
            free_kick_score
        };
        let mut wanted: Vec<(SetPieceRole, RoleScore)> = vec![(SetPieceRole::Taker, taker_score)];
        for role in SetPieceRole::BOX_ROLES
            .iter()
            .take(corner_box_runners(instructions.support_level()))
        {
            wanted.push((*role, role_score(*role)));
        }
        wanted.push((SetPieceRole::ShortPass, passing_score));
        wanted.push((SetPieceRole::StayBack, defensive_score));

        for (role, score) in wanted {
            if taken.contains(&role) {
                continue;
            }
            let Some(best) = best_by(squad, &used, score) else {
                continue;
            };
            used.push(best.id);
            taken.push(role);
            if corner {
                orders.set_corner_role(best.id, Some(role));
            } else {
                orders.set_free_kick_role(best.id, Some(role));
            }
        }
    }

    fn plan_duties(
        &self,
        orders: &mut TeamOrders,
        squad: &[CoachPlayer],
        rivals: &[CoachPlayer],
        attitude: CoachAttitude,
    ) {
        let manual = &self.manual_orders;

        // El mejor defensor se pega al atacante rival más peligroso.
        let target = rivals.iter().max_by(|a, b| {
            danger_score(a)
                .partial_cmp(&danger_score(b))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.id.raw().cmp(&a.id.raw()))
        });
        if let Some(target) = target {
            let marker = squad
                .iter()
                .filter(|player| player.position.is_defender() || player.position.is_midfielder())
                .filter(|player| manual.duty(player.id) == PlayerDuty::Default)
                .max_by(|a, b| {
                    marking_score(a)
                        .partial_cmp(&marking_score(b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(b.id.raw().cmp(&a.id.raw()))
                });
            if let Some(marker) = marker {
                orders.set_duty(marker.id, PlayerDuty::ManMark(target.id));
            }
        }

        match attitude {
            CoachAttitude::SeeOut | CoachAttitude::ParkTheBus => {
                // Cerrar el partido: los de arriba se quedan atrás.
                let wanted = if attitude == CoachAttitude::ParkTheBus {
                    2
                } else {
                    1
                };
                let mut candidates: Vec<&CoachPlayer> = squad
                    .iter()
                    .filter(|player| !player.position.is_defender())
                    .filter(|player| manual.duty(player.id) == PlayerDuty::Default)
                    .filter(|player| orders.duty(player.id) == PlayerDuty::Default)
                    .collect();
                candidates.sort_by(|a, b| {
                    b.overall()
                        .cmp(&a.overall())
                        .then(a.id.raw().cmp(&b.id.raw()))
                });
                for player in candidates.into_iter().take(wanted) {
                    orders.set_duty(player.id, PlayerDuty::StayBack);
                }
            }
            CoachAttitude::AllOut => {
                // Todo al ataque: un lateral se suma siempre.
                let fullback = squad
                    .iter()
                    .filter(|player| player.position.is_defender())
                    .filter(|player| manual.duty(player.id) == PlayerDuty::Default)
                    .filter(|player| orders.duty(player.id) == PlayerDuty::Default)
                    .max_by(|a, b| {
                        attacking_defender_score(a)
                            .partial_cmp(&attacking_defender_score(b))
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then(b.id.raw().cmp(&a.id.raw()))
                    });
                if let Some(fullback) = fullback {
                    orders.set_duty(fullback.id, PlayerDuty::AlwaysAttack);
                }
            }
            CoachAttitude::Balanced | CoachAttitude::PushForward => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Puntajes usados para repartir roles
// ---------------------------------------------------------------------------

fn crossing_score(player: &CoachPlayer) -> f32 {
    let a = &player.attributes;
    a.passing as f32 * 0.60 + a.vision as f32 * 0.25 + a.ball_control as f32 * 0.15
}

fn free_kick_score(player: &CoachPlayer) -> f32 {
    let a = &player.attributes;
    a.shooting as f32 * 0.45 + a.passing as f32 * 0.35 + a.vision as f32 * 0.20
}

fn finishing_score(player: &CoachPlayer) -> f32 {
    let a = &player.attributes;
    a.finishing as f32 * 0.55 + a.shooting as f32 * 0.30 + a.physical as f32 * 0.15
}

fn long_shot_score(player: &CoachPlayer) -> f32 {
    let a = &player.attributes;
    a.shooting as f32 * 0.60 + a.finishing as f32 * 0.20 + a.vision as f32 * 0.20
}

fn passing_score(player: &CoachPlayer) -> f32 {
    let a = &player.attributes;
    a.passing as f32 * 0.60 + a.vision as f32 * 0.30 + a.ball_control as f32 * 0.10
}

fn defensive_score(player: &CoachPlayer) -> f32 {
    let a = &player.attributes;
    a.defending as f32 * 0.45 + a.tackling as f32 * 0.35 + a.physical as f32 * 0.20
}

fn pace_score(player: &CoachPlayer) -> f32 {
    let a = &player.attributes;
    a.pace as f32 * 0.60 + a.acceleration as f32 * 0.40
}

fn marking_score(player: &CoachPlayer) -> f32 {
    defensive_score(player) * 0.75 + player.overall() as f32 * 0.25
}

fn attacking_defender_score(player: &CoachPlayer) -> f32 {
    let a = &player.attributes;
    a.passing as f32 * 0.35
        + a.pace as f32 * 0.30
        + a.ball_control as f32 * 0.20
        + a.shooting as f32 * 0.15
}

/// Peligro ofensivo de un rival: nivel general, definición y remate, con un
/// empujón por jugar en posiciones de ataque.
fn danger_score(player: &CoachPlayer) -> f32 {
    let a = &player.attributes;
    let base =
        player.overall() as f32 * 0.55 + a.finishing as f32 * 0.25 + a.shooting as f32 * 0.20;
    base + match player.position {
        Position::Cf | Position::Ss | Position::Lwf | Position::Rwf => 6.0,
        p if p.is_midfielder() => 3.0,
        _ => 0.0,
    }
}

fn role_score(role: SetPieceRole) -> fn(&CoachPlayer) -> f32 {
    match role {
        SetPieceRole::Taker => crossing_score,
        SetPieceRole::NearPost
        | SetPieceRole::FarPost
        | SetPieceRole::PenaltySpot
        | SetPieceRole::Rebound => header_target_score,
        SetPieceRole::EdgeOfBox => long_shot_score,
        SetPieceRole::ShortPass => passing_score,
        SetPieceRole::StayBack => defensive_score,
        SetPieceRole::SecondWave => pace_score,
    }
}

fn header_target_score(player: &CoachPlayer) -> f32 {
    player.header_score() * 0.8 + finishing_score(player) * 0.2
}

fn ensure_pressing(plan: &mut TeamInstructions, minimum: PressingLevel) {
    if plan.pressing.value() < minimum.value() {
        plan.pressing = minimum;
    }
}

fn cap_pressing(plan: &mut TeamInstructions, maximum: PressingLevel) {
    if plan.pressing.value() > maximum.value() {
        plan.pressing = maximum;
    }
}

/// Mejor jugador no usado según un puntaje; a igual puntaje gana el id más
/// bajo para que el reparto sea determinista.
fn best_by<'a, F>(
    players: &'a [CoachPlayer],
    used: &[PlayerId],
    score: F,
) -> Option<&'a CoachPlayer>
where
    F: Fn(&CoachPlayer) -> f32,
{
    players
        .iter()
        .filter(|player| !used.contains(&player.id))
        .max_by(|a, b| {
            score(a)
                .partial_cmp(&score(b))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.id.raw().cmp(&a.id.raw()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(id: u32, position: Position, attributes: Attributes, height_cm: u16) -> CoachPlayer {
        CoachPlayer::new(PlayerId(id), position, attributes, height_cm)
    }

    fn sample_squad() -> Vec<CoachPlayer> {
        vec![
            player(
                1,
                Position::Gk,
                Attributes {
                    gk_reflexes: 88,
                    gk_handling: 85,
                    ..Attributes::default()
                },
                190,
            ),
            player(
                2,
                Position::Cb,
                Attributes {
                    defending: 92,
                    tackling: 90,
                    physical: 88,
                    ..Attributes::default()
                },
                188,
            ),
            player(
                3,
                Position::Cmf,
                Attributes {
                    passing: 95,
                    vision: 90,
                    ball_control: 88,
                    ..Attributes::default()
                },
                178,
            ),
            player(
                4,
                Position::Cf,
                Attributes {
                    finishing: 92,
                    shooting: 90,
                    physical: 86,
                    ..Attributes::default()
                },
                192,
            ),
            player(
                5,
                Position::Rb,
                Attributes {
                    pace: 88,
                    acceleration: 85,
                    passing: 70,
                    ..Attributes::default()
                },
                175,
            ),
            player(
                6,
                Position::Lmf,
                Attributes {
                    pace: 90,
                    acceleration: 88,
                    dribbling: 86,
                    ..Attributes::default()
                },
                176,
            ),
        ]
    }

    fn sample_rivals() -> Vec<CoachPlayer> {
        vec![
            player(
                20,
                Position::Cf,
                Attributes {
                    finishing: 95,
                    shooting: 92,
                    ..Attributes::default()
                },
                185,
            ),
            player(
                21,
                Position::Cb,
                Attributes {
                    defending: 84,
                    tackling: 82,
                    physical: 86,
                    ..Attributes::default()
                },
                188,
            ),
            player(
                22,
                Position::Cmf,
                Attributes {
                    passing: 80,
                    vision: 78,
                    ..Attributes::default()
                },
                180,
            ),
        ]
    }

    fn snapshot(context: CoachContext) -> CoachSnapshot {
        CoachSnapshot::new(context, sample_squad(), sample_rivals())
    }

    #[test]
    fn preset_ladder_follows_the_strength_gap() {
        assert_eq!(
            AiCoach::preset_for_strength(60.0, 80.0),
            TacticalPreset::Catenaccio
        );
        assert_eq!(
            AiCoach::preset_for_strength(68.0, 72.0),
            TacticalPreset::CounterAttack
        );
        assert_eq!(
            AiCoach::preset_for_strength(70.0, 70.0),
            TacticalPreset::Balanced
        );
        assert_eq!(
            AiCoach::preset_for_strength(73.0, 70.0),
            TacticalPreset::TikiTaka
        );
        assert_eq!(
            AiCoach::preset_for_strength(80.0, 60.0),
            TacticalPreset::HighPress
        );
        // Del más débil al más fuerte la línea defensiva sube sin saltos raros.
        let ladder = [
            TacticalPreset::Catenaccio,
            TacticalPreset::CounterAttack,
            TacticalPreset::Balanced,
            TacticalPreset::TikiTaka,
            TacticalPreset::HighPress,
        ];
        for pair in ladder.windows(2) {
            assert!(
                pair[1].instructions().defensive_line > pair[0].instructions().defensive_line,
                "{:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn preset_can_be_derived_from_full_team_strength() {
        let own = TeamStrength {
            overall: 78.0,
            attack: 82.0,
            midfield: 80.0,
            defence: 76.0,
        };
        let rival = TeamStrength {
            overall: 72.0,
            attack: 70.0,
            midfield: 71.0,
            defence: 70.0,
        };
        let coach = AiCoach::for_strengths(own, rival);
        assert!(coach.strength_edge() > 0.0);
        assert!(coach.preset().instructions().defensive_line >= 50);
    }

    #[test]
    fn losing_late_turns_more_offensive() {
        let base = AiCoach::new(70.0, 70.0).instructions();
        let mut coach = AiCoach::new(70.0, 70.0);
        let context = CoachContext {
            minute: 80.0,
            goals_for: 0,
            goals_against: 1,
            possession: 0.45,
            recoveries: 5,
            shots: 4,
            shots_on_target: 1,
            ..CoachContext::default()
        };
        let decision = coach.update(&snapshot(context)).expect("decide");
        assert_eq!(decision.attitude, CoachAttitude::AllOut);
        assert_eq!(decision.reason, CoachReason::LosingLate);
        let plan = coach.instructions();
        assert!(plan.pressing.value() >= PressingLevel::High.value());
        assert!(plan.defensive_line > base.defensive_line);
        assert!(plan.tempo > base.tempo);
        assert_eq!(plan.attack_support, 3);
        assert!(coach
            .orders()
            .entries()
            .iter()
            .any(|order| matches!(order.duty, PlayerDuty::AlwaysAttack)));
    }

    #[test]
    fn winning_late_closes_ranks() {
        let base = AiCoach::new(70.0, 70.0).instructions();
        let mut coach = AiCoach::new(70.0, 70.0);
        let context = CoachContext {
            minute: 85.0,
            goals_for: 1,
            goals_against: 0,
            possession: 0.60,
            recoveries: 20,
            shots: 8,
            shots_on_target: 4,
            ..CoachContext::default()
        };
        let decision = coach.update(&snapshot(context)).expect("decide");
        let plan = coach.instructions();
        assert!(decision.attitude.is_defensive());
        assert!(plan.defensive_line <= 20);
        assert!(plan.tempo <= 28);
        assert_eq!(plan.attack_support, 1);
        assert!(plan.defensive_line < base.defensive_line);
        assert!(plan.tempo < base.tempo);
        assert!(
            coach
                .orders()
                .entries()
                .iter()
                .any(|order| order.duty == PlayerDuty::StayBack),
            "cerrando el partido alguien se queda atrás"
        );
    }

    #[test]
    fn red_cards_move_the_attitude_one_notch() {
        let mut own = AiCoach::new(70.0, 70.0);
        let context = CoachContext {
            minute: 60.0,
            red_cards_for: 1,
            ..CoachContext::default()
        };
        own.update(&snapshot(context));
        assert_eq!(own.attitude(), CoachAttitude::SeeOut);
        assert!(own.instructions().defensive_line < 50);

        let mut rival = AiCoach::new(70.0, 70.0);
        let context = CoachContext {
            minute: 60.0,
            red_cards_against: 1,
            ..CoachContext::default()
        };
        rival.update(&snapshot(context));
        assert_eq!(rival.attitude(), CoachAttitude::PushForward);
        assert!(rival.instructions().defensive_line > 50);
    }

    #[test]
    fn down_a_man_still_chases_a_late_deficit() {
        let mut coach = AiCoach::new(70.0, 70.0);
        let context = CoachContext {
            minute: 84.0,
            goals_for: 0,
            goals_against: 1,
            red_cards_for: 1,
            ..CoachContext::default()
        };
        coach.update(&snapshot(context));
        assert_eq!(coach.attitude(), CoachAttitude::AllOut);
    }

    #[test]
    fn set_piece_roles_and_man_marking_are_assigned() {
        let mut coach = AiCoach::new(70.0, 70.0);
        let context = CoachContext::new(10.0, 0, 0);
        coach.update(&snapshot(context));
        let orders = coach.orders();
        // El mejor centro (id 3) ejecuta y el mejor cabeceador (id 4) ataca el
        // primer palo.
        assert_eq!(orders.corner_role(PlayerId(3)), Some(SetPieceRole::Taker));
        assert_eq!(
            orders.corner_role(PlayerId(4)),
            Some(SetPieceRole::NearPost)
        );
        assert!(orders.free_kick_role(PlayerId(3)).is_some());
        // El mejor defensor (id 2) marca al delantero rival más peligroso.
        assert_eq!(orders.duty(PlayerId(2)), PlayerDuty::ManMark(PlayerId(20)));
    }

    #[test]
    fn manual_orders_are_respected() {
        let mut manual = TeamOrders::new();
        manual.set_corner_role(PlayerId(3), Some(SetPieceRole::StayBack));
        manual.set_duty(PlayerId(2), PlayerDuty::AlwaysAttack);
        let mut coach = AiCoach::new(70.0, 70.0).with_manual_orders(manual);
        coach.update(&snapshot(CoachContext::new(10.0, 0, 0)));
        let orders = coach.orders();
        assert_eq!(
            orders.corner_role(PlayerId(3)),
            Some(SetPieceRole::StayBack),
            "el rol manual manda"
        );
        assert_eq!(orders.duty(PlayerId(2)), PlayerDuty::AlwaysAttack);
        // Y no se repite el rol manual en otro jugador.
        let stay_backs = orders
            .entries()
            .iter()
            .filter(|order| order.corner_role == Some(SetPieceRole::StayBack))
            .count();
        assert_eq!(stay_backs, 1);
    }

    #[test]
    fn decisions_store_metrics_before_and_after() {
        let mut coach = AiCoach::new(70.0, 70.0);
        let first = CoachContext {
            minute: 70.0,
            goals_for: 0,
            goals_against: 1,
            possession: 0.45,
            recoveries: 3,
            shots: 2,
            shots_on_target: 0,
            ..CoachContext::default()
        };
        coach.update(&snapshot(first));
        let second = CoachContext {
            minute: 75.0,
            goals_for: 1,
            goals_against: 1,
            possession: 0.58,
            recoveries: 11,
            shots: 7,
            shots_on_target: 3,
            ..CoachContext::default()
        };
        coach.update(&snapshot(second));

        let decisions = coach.decisions();
        assert!(!decisions.is_empty());
        let first_decision = &decisions[0];
        assert_eq!(first_decision.before.recoveries, 3);
        assert_eq!(first_decision.before.possession, 0.45);
        let after = first_decision
            .after
            .expect("la siguiente medición lo cierra");
        assert_eq!(after.recoveries, 11);
        assert_eq!(after.shots_on_target, 3);
        assert!(coach.checkpoints().len() >= 2);
        assert_eq!(coach.last_checkpoint().unwrap().minute, 75.0);
    }

    #[test]
    fn decisions_are_throttled_but_react_to_goals() {
        let mut coach = AiCoach::new(70.0, 70.0);
        let context = CoachContext::new(20.0, 0, 0);
        coach.update(&snapshot(context));
        assert!(!coach.wants_update(&CoachContext::new(20.5, 0, 0)));
        assert!(coach.wants_update(&CoachContext::new(21.5, 0, 0)));
        // Un gol fuerza la decisión aunque no haya pasado el minuto.
        assert!(coach.wants_update(&CoachContext::new(20.2, 1, 0)));
    }
}
