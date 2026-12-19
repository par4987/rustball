//! Entrenador dinámico del rival: enganche al motor, configuración por modo y
//! carteles de los ajustes tácticos.
//!
//! `rb-sim` expone [`AiCoach`]: elige un plan según la fuerza de los equipos y
//! lo reajusta durante el partido (marcador, minuto, expulsiones, posesión).
//! Acá se decide **cuándo** se engancha (según el modo de juego y la
//! configuración del usuario), con qué plan base y cómo se avisa en el HUD.
//!
//! - [`CoachSettings`]: preferencias persistidas por el frontend. El amistoso
//!   es opcional; competición y carrera vienen activadas.
//! - [`attach_coach_to_opponents`]: engancha el entrenador a los equipos que no
//!   maneja el humano. Parte del plan rival ya aplicado al motor: conserva sus
//!   órdenes individuales como base y elige el preset más cercano a sus
//!   instrucciones (el API del entrenador redefine las instrucciones con el
//!   preset).
//! - [`CoachWatcher`] / [`coach_change_text`]: convierten las decisiones nuevas
//!   en un cartel breve (`RIVAL: presión alta / va al ataque · perdiendo`).

use rb_core::json::Json;
use rb_data::{TeamId, World};
use rb_sim::{
    AiCoach, CoachAttitude, CoachDecision, CoachReason, MatchEngine, TacticalPreset,
    TeamInstructions,
};

use crate::match_mode::team_strength;

// ---------------------------------------------------------------------------
// Configuración
// ---------------------------------------------------------------------------

/// Modo de juego en el que se puede enganchar el entrenador rival.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CoachMode {
    Friendly,
    Competition,
    Career,
}

impl CoachMode {
    pub const ALL: [CoachMode; 3] = [
        CoachMode::Friendly,
        CoachMode::Competition,
        CoachMode::Career,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CoachMode::Friendly => "amistoso",
            CoachMode::Competition => "competición",
            CoachMode::Career => "carrera",
        }
    }

    /// Valor por defecto: opcional en el amistoso, activo en competición y
    /// carrera.
    pub fn default_enabled(self) -> bool {
        match self {
            CoachMode::Friendly => false,
            CoachMode::Competition | CoachMode::Career => true,
        }
    }
}

/// Preferencias del entrenador dinámico. Se guardan con la configuración de la
/// aplicación (una casilla por modo) y sobreviven entre sesiones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoachSettings {
    pub friendly: bool,
    pub competition: bool,
    pub career: bool,
}

impl Default for CoachSettings {
    fn default() -> Self {
        Self {
            friendly: CoachMode::Friendly.default_enabled(),
            competition: CoachMode::Competition.default_enabled(),
            career: CoachMode::Career.default_enabled(),
        }
    }
}

impl CoachSettings {
    /// Si el entrenador dinámico se engancha en ese modo.
    pub fn enabled(self, mode: CoachMode) -> bool {
        match mode {
            CoachMode::Friendly => self.friendly,
            CoachMode::Competition => self.competition,
            CoachMode::Career => self.career,
        }
    }

    /// Cambia la casilla del modo y devuelve el valor nuevo.
    pub fn toggle(&mut self, mode: CoachMode) -> bool {
        match mode {
            CoachMode::Friendly => self.friendly = !self.friendly,
            CoachMode::Competition => self.competition = !self.competition,
            CoachMode::Career => self.career = !self.career,
        }
        self.enabled(mode)
    }

    /// Fija la casilla del modo y devuelve el valor resultante.
    pub fn set(&mut self, mode: CoachMode, enabled: bool) -> bool {
        match mode {
            CoachMode::Friendly => self.friendly = enabled,
            CoachMode::Competition => self.competition = enabled,
            CoachMode::Career => self.career = enabled,
        }
        self.enabled(mode)
    }

    /// Texto corto para los menús: `amistoso: no · competición: sí · carrera: sí`.
    pub fn summary(self) -> String {
        CoachMode::ALL
            .iter()
            .map(|mode| {
                format!(
                    "{}: {}",
                    mode.label(),
                    if self.enabled(*mode) { "sí" } else { "no" }
                )
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Serializa a JSON para la configuración del frontend.
    pub fn to_json(self) -> Json {
        Json::Obj(vec![
            ("friendly".into(), Json::Bool(self.friendly)),
            ("competition".into(), Json::Bool(self.competition)),
            ("career".into(), Json::Bool(self.career)),
        ])
    }

    /// Lee la configuración tolerando claves faltantes (configs viejas): lo que
    /// no está en el archivo vuelve a su valor por defecto.
    pub fn from_json(json: &Json) -> Self {
        let defaults = Self::default();
        let read = |key: &str, fallback: bool| {
            json.get(key)
                .and_then(|value| value.as_bool())
                .unwrap_or(fallback)
        };
        Self {
            friendly: read("friendly", defaults.friendly),
            competition: read("competition", defaults.competition),
            career: read("career", defaults.career),
        }
    }
}

// ---------------------------------------------------------------------------
// Enganche del entrenador
// ---------------------------------------------------------------------------

/// Resultado de enganchar el entrenador a una ranura del motor.
#[derive(Debug, Clone, PartialEq)]
pub struct CoachSetup {
    /// Ranura del equipo (0 = local, 1 = visitante).
    pub slot: usize,
    /// Preset elegido como base: el más cercano al plan que ya tenía el equipo.
    pub preset: TacticalPreset,
    /// Instrucciones que tenía el equipo antes de ceder el mando al entrenador.
    pub base: TeamInstructions,
    /// Órdenes individuales del plan rival que se conservan.
    pub manual_orders: usize,
    /// Primera decisión tomada al enganchar (plan inicial aplicado).
    pub decision: Option<CoachDecision>,
}

impl CoachSetup {
    /// Etiqueta corta para la previa: `Equilibrado · equilibrado`.
    pub fn label(&self) -> String {
        match &self.decision {
            Some(decision) => format!("{} · {}", self.preset.label(), decision.attitude.label()),
            None => self.preset.label().to_string(),
        }
    }
}

/// Distancia entre dos juegos de instrucciones, para elegir el preset base.
fn instruction_distance(a: &TeamInstructions, b: &TeamInstructions) -> u32 {
    let mut distance = 0u32;
    let diff = |x: u8, y: u8| (x as i32 - y as i32).unsigned_abs();
    distance += diff(a.pressing.value(), b.pressing.value()) * 2;
    distance += diff(a.defensive_line, b.defensive_line);
    distance += diff(a.width, b.width);
    distance += diff(a.tempo, b.tempo);
    distance += diff(a.tackle_aggression, b.tackle_aggression);
    distance += diff(a.fluidity, b.fluidity);
    distance += diff(a.support_level(), b.support_level()) * 12;
    if a.style != b.style {
        distance += 25;
    }
    if a.marking != b.marking {
        distance += 8;
    }
    if a.offside_trap != b.offside_trap {
        distance += 6;
    }
    distance
}

/// Preset de `rb-sim` más parecido a un plan cualquiera. Es la forma de que el
/// entrenador arranque desde la idea del plan rival: el API del entrenador
/// recompone las instrucciones a partir de un preset.
pub fn closest_preset(instructions: &TeamInstructions) -> TacticalPreset {
    TacticalPreset::ALL
        .iter()
        .copied()
        .min_by_key(|preset| instruction_distance(instructions, &preset.instructions()))
        .unwrap_or_default()
}

/// Engancha el entrenador dinámico a una ranura del motor.
///
/// El plan que el equipo ya tiene aplicado es la base: se elige el preset más
/// cercano a sus instrucciones y sus órdenes individuales se pasan como
/// manuales (el entrenador sólo completa lo que está libre). Devuelve `None`
/// si la ranura no existe.
pub fn attach_coach(engine: &mut MatchEngine, world: &World, slot: usize) -> Option<CoachSetup> {
    if slot > 1 {
        return None;
    }
    let base = engine.instructions(slot);
    let preset = closest_preset(&base);
    let manual_orders = engine.orders(slot).len();
    let team = engine.teams[slot].team_id;
    let rival = engine.teams[1 - slot].team_id;
    let edge = team_strength(world, team) as f32 - team_strength(world, rival) as f32;
    engine.set_ai_coach(slot, AiCoach::with_preset(edge, preset));
    let decision = engine
        .ai_coach(slot)
        .and_then(|coach| coach.decisions().last().cloned());
    Some(CoachSetup {
        slot,
        preset,
        base,
        manual_orders,
        decision,
    })
}

/// Engancha el entrenador a todos los equipos que no maneja el humano.
///
/// `human_teams` son los equipos del jugador: en un partido jugable salen de
/// las ranuras humanas del motor; en una simulación rápida los pasa el modo.
pub fn attach_coach_to_opponents(
    engine: &mut MatchEngine,
    world: &World,
    human_teams: &[TeamId],
) -> Vec<CoachSetup> {
    let mut setups = Vec::new();
    for slot in 0..2 {
        if human_teams.contains(&engine.teams[slot].team_id) {
            continue;
        }
        if let Some(setup) = attach_coach(engine, world, slot) {
            setups.push(setup);
        }
    }
    setups
}

/// Línea de estado del entrenador rival para la previa, si está enganchado.
pub fn coach_status_line(engine: &MatchEngine, slot: usize) -> Option<String> {
    let coach = engine.ai_coach(slot)?;
    Some(format!(
        "Entrenador rival: {} · ahora {}",
        coach.preset().label(),
        coach.attitude().label()
    ))
}

// ---------------------------------------------------------------------------
// Carteles de cambios
// ---------------------------------------------------------------------------

/// Cambio táctico del rival listo para mostrar.
#[derive(Debug, Clone, PartialEq)]
pub struct CoachChange {
    /// Minuto de juego en el que decidió.
    pub minute: f32,
    pub attitude: CoachAttitude,
    pub reason: CoachReason,
    /// Texto breve para el cartel: `RIVAL: presión alta / va al ataque · perdiendo`.
    pub text: String,
}

impl CoachChange {
    pub fn from_decision(decision: &CoachDecision) -> Self {
        Self {
            minute: decision.minute,
            attitude: decision.attitude,
            reason: decision.reason,
            text: coach_change_text(decision),
        }
    }
}

/// Frase de la actitud: presión y qué hace el equipo.
fn attitude_phrase(attitude: CoachAttitude) -> &'static str {
    match attitude {
        CoachAttitude::ParkTheBus => "presión baja / se repliega",
        CoachAttitude::SeeOut => "presión media / cierra el partido",
        CoachAttitude::Balanced => "presión media / equilibrio",
        CoachAttitude::PushForward => "presión alta / va al ataque",
        CoachAttitude::AllOut => "presión alta / todo al ataque",
    }
}

/// Cartel breve de una decisión: actitud, presión y motivo.
pub fn coach_change_text(decision: &CoachDecision) -> String {
    format!(
        "RIVAL: {} · {}",
        attitude_phrase(decision.attitude),
        decision.reason.label()
    )
}

/// Sigue las decisiones de un entrenador y devuelve sólo las nuevas.
///
/// El frontend crea el observador al enganchar al entrenador: la decisión
/// inicial ya está aplicada y no se anuncia. Después, en cada cuadro consulta
/// [`CoachWatcher::poll`] y muestra el cartel cuando aparece un cambio.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoachWatcher {
    seen: usize,
}

impl CoachWatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Observador que da por vistas las decisiones ya tomadas por el coach.
    pub fn tracking(coach: &AiCoach) -> Self {
        Self {
            seen: coach.decisions().len(),
        }
    }

    /// Vuelve a sincronizar con el entrenador (descarta lo pendiente).
    pub fn reset(&mut self, coach: &AiCoach) {
        self.seen = coach.decisions().len();
    }

    pub fn seen(&self) -> usize {
        self.seen
    }

    /// Última decisión nueva, si hubo alguna desde la consulta anterior.
    pub fn poll(&mut self, coach: &AiCoach) -> Option<CoachChange> {
        let decisions = coach.decisions();
        if decisions.len() <= self.seen {
            return None;
        }
        self.seen = decisions.len();
        decisions.last().map(CoachChange::from_decision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_sim::{CoachContext, CoachSnapshot};

    fn sample_engine() -> (World, MatchEngine) {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let config = rb_sim::MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: rb_data::CompetitionRules::standard(),
            physics: world.physics,
            seed: 5,
        };
        let engine = MatchEngine::new(&world, config);
        (world, engine)
    }

    #[test]
    fn defaults_are_optional_for_friendly_and_on_for_the_rest() {
        let settings = CoachSettings::default();
        assert!(!settings.enabled(CoachMode::Friendly));
        assert!(settings.enabled(CoachMode::Competition));
        assert!(settings.enabled(CoachMode::Career));
        for mode in CoachMode::ALL {
            assert_eq!(settings.enabled(mode), mode.default_enabled());
        }
    }

    #[test]
    fn toggle_changes_only_its_mode_and_is_persisted_as_json() {
        let mut settings = CoachSettings::default();
        assert!(settings.toggle(CoachMode::Friendly));
        assert!(settings.enabled(CoachMode::Friendly));
        assert!(settings.enabled(CoachMode::Competition));
        assert!(!settings.toggle(CoachMode::Friendly));
        assert!(!settings.enabled(CoachMode::Friendly));

        settings.set(CoachMode::Competition, false);
        let json = settings.to_json();
        assert_eq!(CoachSettings::from_json(&json), settings);
        // Una config vieja sin la clave nueva usa el valor por defecto.
        let legacy = Json::Obj(vec![("friendly".into(), Json::Bool(true))]);
        let parsed = CoachSettings::from_json(&legacy);
        assert!(parsed.friendly);
        assert_eq!(parsed.competition, CoachSettings::default().competition);
        assert!(settings.summary().contains("amistoso: no"));
    }

    #[test]
    fn every_preset_is_its_own_closest_match() {
        for preset in TacticalPreset::ALL {
            assert_eq!(
                closest_preset(&preset.instructions()),
                preset,
                "{:?}",
                preset
            );
        }
        // Un plan apenas distinto del preset sigue cayendo en el mismo preset.
        let mut plan = TacticalPreset::HighPress.instructions();
        plan.tempo = plan.tempo.saturating_add(3).min(100);
        assert_eq!(closest_preset(&plan), TacticalPreset::HighPress);
    }

    #[test]
    fn coach_starts_from_the_rival_plan_and_keeps_its_orders() {
        let (world, mut engine) = sample_engine();
        let away = engine.teams[1].team_id;
        let plan = crate::prematch::rival_plan(&world, away);
        crate::prematch::apply_plan(&mut engine, 1, &plan);
        let expected_preset = closest_preset(&plan.instructions);

        let setup = attach_coach(&mut engine, &world, 1).expect("se engancha");
        assert_eq!(setup.slot, 1);
        assert_eq!(setup.base, plan.instructions);
        assert_eq!(setup.preset, expected_preset);
        assert_eq!(setup.manual_orders, plan.orders.len());
        assert!(engine.has_ai_coach(1));
        assert!(!engine.has_ai_coach(0));

        let coach = engine.ai_coach(1).unwrap();
        // Las órdenes del plan siguen ahí como base y el plan del coach manda.
        assert_eq!(coach.manual_orders(), &plan.orders);
        assert_eq!(engine.instructions(1), coach.instructions());
        for order in plan.orders.entries() {
            // Las órdenes del plan mandan. Un jugador sin deber fijo (por
            // ejemplo, sólo con rol de balón parado) lo puede completar el
            // entrenador: eso no pisa nada.
            if order.duty == rb_sim::PlayerDuty::Default {
                continue;
            }
            assert_eq!(
                coach.orders().duty(order.player),
                order.duty,
                "deber del plan perdido para {:?}",
                order.player
            );
        }
        assert!(setup.decision.is_some(), "el plan inicial se aplica ya");
    }

    #[test]
    fn attaching_respects_human_teams() {
        let (world, mut engine) = sample_engine();
        let home = engine.teams[0].team_id;
        let setups = attach_coach_to_opponents(&mut engine, &world, &[home]);
        assert_eq!(setups.len(), 1);
        assert_eq!(setups[0].slot, 1);
        assert!(!engine.has_ai_coach(0));
        assert!(engine.has_ai_coach(1));
        // Sin equipos humanos (mirar un partido IA vs IA) se enganchan los dos.
        let (world, mut engine) = sample_engine();
        let setups = attach_coach_to_opponents(&mut engine, &world, &[]);
        assert_eq!(setups.len(), 2);
        assert!(engine.has_ai_coach(0) && engine.has_ai_coach(1));
    }

    #[test]
    fn coach_keeps_command_after_a_late_decision() {
        let (world, mut engine) = sample_engine();
        let away = engine.teams[1].team_id;
        let plan = crate::prematch::rival_plan(&world, away);
        crate::prematch::apply_plan(&mut engine, 1, &plan);
        attach_coach(&mut engine, &world, 1).unwrap();

        // Perdiendo al 80' el entrenador manda todo al ataque y el plan del
        // coach sigue siendo el que juega el motor (no el plan estático).
        engine.teams[1].score = 0;
        engine.teams[0].score = 1;
        engine.clock.elapsed = 80.0 * 60.0;
        let decision = engine.force_coach_update(1).expect("decide");
        assert_eq!(decision.attitude, CoachAttitude::AllOut);
        let coach = engine.ai_coach(1).unwrap();
        assert_eq!(engine.instructions(1), coach.instructions());
        assert_eq!(engine.orders(1), coach.orders());
        assert!(!engine.instructions(1).offside_trap);
        assert_ne!(engine.instructions(1), plan.instructions);
    }

    #[test]
    fn watcher_reports_only_new_decisions() {
        let mut coach = AiCoach::new(70.0, 70.0);
        // Perdiendo al 70': el entrenador sube el bloque.
        let first = CoachSnapshot::new(CoachContext::new(70.0, 0, 1), Vec::new(), Vec::new());
        assert!(coach.decide(&first).is_some(), "decisión inicial");
        let mut watcher = CoachWatcher::tracking(&coach);
        assert_eq!(watcher.poll(&coach), None, "la inicial ya está aplicada");

        // Al 80' y perdiendo: ya va con todo.
        let losing_late = CoachSnapshot::new(CoachContext::new(80.0, 0, 1), Vec::new(), Vec::new());
        let decision = coach.decide(&losing_late).expect("cambia de actitud");
        assert_eq!(decision.attitude, CoachAttitude::AllOut);
        let change = watcher.poll(&coach).expect("cartel nuevo");
        assert_eq!(change.attitude, decision.attitude);
        assert_eq!(change.reason, decision.reason);
        assert!(change.text.starts_with("RIVAL:"));
        assert!(change.text.contains(decision.reason.label()));
        assert!(change.text.contains("todo al ataque"));
        assert_eq!(watcher.poll(&coach), None, "no se repite");
    }

    #[test]
    fn status_line_summarizes_the_attached_coach() {
        let (world, mut engine) = sample_engine();
        assert_eq!(coach_status_line(&engine, 1), None);
        attach_coach(&mut engine, &world, 1).unwrap();
        let line = coach_status_line(&engine, 1).expect("hay entrenador");
        assert!(line.contains("Entrenador rival:"));
        assert!(line.contains("ahora"));
    }
}
