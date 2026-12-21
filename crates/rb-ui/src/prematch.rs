//! Previa del partido: plan táctico por equipo y resumen del rival.
//!
//! Une la pantalla de estrategia ([`crate::gameplan`]) con los modos de juego:
//!
//! - [`plan_for`] decide qué plan usa cada equipo: el guardado en
//!   `saves/gameplans.txt`, uno generado por la IA rival o las tácticas base
//!   del equipo humano cuando todavía no guardó nada.
//! - [`rival_plan`] arma el plan de la IA a partir de la reputación, la
//!   formación y el plantel rival: estilo, presión, línea y roles de balón
//!   parado.
//! - [`TacticalBrief`] es el resumen estilo kit de PES que se muestra en la
//!   previa: formación, estilo, presión estimada, marcaje y órdenes.
//! - [`apply_match_plans`] escribe los planes en un [`MatchEngine`] recién
//!   creado, así todo partido de competición o carrera arranca con la
//!   estrategia guardada.

use std::collections::BTreeSet;

use rb_data::{PlayerId, TeamId, World};
use rb_sim::{
    header_rating, MatchEngine, PlayerDuty, PlayingStyle, PressingLevel, SetPieceRole,
    TeamInstructions, TeamOrders,
};

use crate::gameplan::{GamePlanBook, SavedGamePlan};

// ---------------------------------------------------------------------------
// Origen del plan
// ---------------------------------------------------------------------------

/// De dónde salió el plan que juega un equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanSource {
    /// Guardado por el usuario para ese equipo.
    Saved,
    /// Generado por la IA rival a partir de las tácticas y el plantel.
    Generated,
    /// Sin plan: se juega con las tácticas del equipo en `rb_data`.
    Base,
}

impl PlanSource {
    pub fn label(self) -> &'static str {
        match self {
            PlanSource::Saved => "plan guardado",
            PlanSource::Generated => "plan de la IA",
            PlanSource::Base => "tácticas del equipo",
        }
    }

    pub fn is_saved(self) -> bool {
        matches!(self, PlanSource::Saved)
    }
}

// ---------------------------------------------------------------------------
// Resumen táctico
// ---------------------------------------------------------------------------

/// Ficha táctica de un equipo para la previa del partido.
#[derive(Debug, Clone, PartialEq)]
pub struct TacticalBrief {
    pub team: TeamId,
    pub team_name: String,
    /// Nombre de la formación, por ejemplo `4-3-3`.
    pub formation: String,
    pub instructions: TeamInstructions,
    /// Cantidad de órdenes individuales cargadas.
    pub orders: usize,
    pub source: PlanSource,
}

impl TacticalBrief {
    /// Ficha a partir de un plan explícito.
    pub fn from_plan(
        world: &World,
        team: TeamId,
        plan: &SavedGamePlan,
        source: PlanSource,
    ) -> Self {
        let (team_name, formation) = team_identity(world, team);
        Self {
            team,
            team_name,
            formation,
            instructions: plan.instructions,
            orders: plan.orders.len(),
            source,
        }
    }

    /// Ficha leyendo el plan que corresponde al equipo en la previa.
    ///
    /// `human` indica si el equipo lo maneja el jugador: sin plan guardado se
    /// muestran sus tácticas base en vez de inventarle un plan de IA.
    pub fn from_book(world: &World, book: &GamePlanBook, team: TeamId, human: bool) -> Self {
        let (plan, source) = plan_for(world, book, team, human);
        Self::from_plan(world, team, &plan, source)
    }

    /// Ficha de un equipo ya cargado en el motor (después de aplicar planes).
    pub fn from_engine(engine: &MatchEngine, team_slot: usize, source: PlanSource) -> Self {
        let slot = team_slot.min(1);
        let match_team = &engine.teams[slot];
        Self {
            team: match_team.team_id,
            team_name: match_team.name.clone(),
            formation: match_team.formation.name.clone(),
            instructions: engine.instructions(slot),
            orders: engine.orders(slot).len(),
            source,
        }
    }

    /// Presión estimada 0..100: mezcla presión, altura de línea, agresividad,
    /// trampa del offside y apoyo al ataque.
    pub fn pressure_score(&self) -> u8 {
        estimate_pressure(&self.instructions)
    }

    /// Etiqueta corta de la presión estimada.
    pub fn pressure_label(&self) -> &'static str {
        pressure_label(self.pressure_score())
    }

    /// Estilo con balón en texto.
    pub fn style_label(&self) -> &'static str {
        self.instructions.style.label()
    }

    /// Una línea con lo esencial: `4-3-3 · posesión · presión alta (78/100)`.
    pub fn summary(&self) -> String {
        format!(
            "{} · {} · presión {} ({}/100)",
            self.formation,
            self.style_label(),
            self.pressure_label(),
            self.pressure_score()
        )
    }

    /// Líneas del informe para dibujar (se truncan en la pantalla).
    pub fn lines(&self) -> Vec<String> {
        let i = self.instructions;
        vec![
            format!("Formación: {}", self.formation),
            format!(
                "Estilo: {} · presión {} ({} /100)",
                i.style.label(),
                i.pressing.label(),
                self.pressure_score()
            ),
            format!(
                "Línea defensiva {} · amplitud {} · ritmo {}",
                i.defensive_line, i.width, i.tempo
            ),
            format!(
                "Marcaje {} · trampa offside {}",
                i.marking.label(),
                if i.offside_trap { "sí" } else { "no" }
            ),
            format!(
                "Agresividad {} · apoyo al ataque {} · fluidez {}",
                i.tackle_aggression,
                i.support_level(),
                i.fluidity
            ),
            format!(
                "{} órdenes individuales · {}",
                self.orders,
                self.source.label()
            ),
        ]
    }
}

fn team_identity(world: &World, team: TeamId) -> (String, String) {
    world
        .team(team)
        .map(|club| {
            (
                club.name.clone(),
                club.tactics.formation.name.clone(),
            )
        })
        .unwrap_or_else(|| (format!("Equipo {}", team.0), "-".into()))
}

/// Presión estimada 0..100 de unas instrucciones.
pub fn estimate_pressure(instructions: &TeamInstructions) -> u8 {
    let pressing = instructions.pressing.value() as u32;
    let line = instructions.defensive_line as u32;
    let aggression = instructions.tackle_aggression as u32;
    let trap = if instructions.offside_trap { 8 } else { 0 };
    let support = (instructions.support_level() as u32).saturating_sub(1) * 3;
    let score = pressing * 45 / 100 + line * 30 / 100 + aggression * 17 / 100 + trap + support;
    score.min(100) as u8
}

/// Etiqueta de una presión estimada.
pub fn pressure_label(score: u8) -> &'static str {
    if score <= 33 {
        "baja"
    } else if score <= 66 {
        "media"
    } else {
        "alta"
    }
}

// ---------------------------------------------------------------------------
// Planes por equipo
// ---------------------------------------------------------------------------

/// Plan que usa un equipo: el guardado, uno generado para la IA o las tácticas
/// base del equipo humano.
pub fn plan_for(
    world: &World,
    book: &GamePlanBook,
    team: TeamId,
    human: bool,
) -> (SavedGamePlan, PlanSource) {
    if let Some(saved) = book.get(team) {
        return (saved.clone(), PlanSource::Saved);
    }
    if human {
        let instructions = world
            .team(team)
            .map(|club| TeamInstructions::from_tactics(&club.tactics))
            .unwrap_or_default();
        return (
            SavedGamePlan {
                instructions,
                orders: TeamOrders::new(),
            },
            PlanSource::Base,
        );
    }
    (rival_plan(world, team), PlanSource::Generated)
}

/// Escribe un plan en la ranura del equipo dentro del motor.
pub fn apply_plan(engine: &mut MatchEngine, team_slot: usize, plan: &SavedGamePlan) {
    engine.set_instructions(team_slot, plan.instructions);
    engine.set_orders(team_slot, plan.orders.clone());
}

/// Aplica los planes de los dos equipos al motor recién creado.
///
/// `human_teams` son los equipos manejados por el jugador: sin plan guardado
/// conservan sus tácticas base. Los rivales reciben el plan generado por la
/// IA (o el guardado, si lo hay). Devuelve el origen usado en cada ranura
/// (0 = local, 1 = visitante).
pub fn apply_match_plans(
    engine: &mut MatchEngine,
    world: &World,
    book: &GamePlanBook,
    human_teams: &[TeamId],
) -> [PlanSource; 2] {
    let mut sources = [PlanSource::Base; 2];
    for (slot, source_slot) in sources.iter_mut().enumerate() {
        let team = engine.teams[slot].team_id;
        let human = human_teams.contains(&team);
        let (plan, source) = plan_for(world, book, team, human);
        if source != PlanSource::Base {
            apply_plan(engine, slot, &plan);
        }
        *source_slot = source;
    }
    sources
}

/// Plan de la IA rival para un equipo: estilo y órdenes coherentes con su
/// nivel, su formación y su plantel. Es determinista para el mismo mundo.
pub fn rival_plan(world: &World, team: TeamId) -> SavedGamePlan {
    let Some(club) = world.team(team) else {
        return SavedGamePlan {
            instructions: TeamInstructions::default(),
            orders: TeamOrders::new(),
        };
    };
    let mut instructions = TeamInstructions::from_tactics(&club.tactics);

    // Nivel relativo del club frente a la media del mundo.
    let edge = if world.teams.is_empty() {
        0
    } else {
        let sum: u32 = world.teams.values().map(|t| t.reputation as u32).sum();
        let average = (sum / world.teams.len() as u32) as i32;
        club.reputation as i32 - average
    };

    // Bloques por nivel: el fuerte propone, el débil espera y sale rápido.
    if edge >= 8 {
        instructions.style = PlayingStyle::Possession;
        instructions.pressing = PressingLevel::High;
        instructions.defensive_line = instructions.defensive_line.max(58);
        instructions.attack_support = instructions.attack_support.max(3);
        instructions.fluidity = instructions.fluidity.max(55);
        instructions.width = instructions.width.max(55);
    } else if edge <= -8 {
        instructions.style = PlayingStyle::Counter;
        if instructions.pressing == PressingLevel::High {
            instructions.pressing = PressingLevel::Medium;
        }
        instructions.defensive_line = instructions.defensive_line.min(44);
        instructions.attack_support = instructions.attack_support.clamp(1, 2);
        instructions.tackle_aggression = instructions.tackle_aggression.max(60);
        instructions.tempo = instructions.tempo.max(55);
    } else {
        instructions.attack_support = instructions.attack_support.clamp(2, 3);
        instructions.fluidity = instructions.fluidity.max(30);
    }

    // La formación manda: cinco atrás repliega, tres atrás presiona arriba.
    let defenders = club
        .tactics
        .formation
        .slots
        .iter()
        .filter(|slot| slot.position.is_defender())
        .count();
    if defenders >= 5 {
        instructions.defensive_line = instructions.defensive_line.saturating_sub(10);
        instructions.attack_support = instructions.attack_support.min(2);
    } else if defenders <= 3 {
        instructions.defensive_line = instructions.defensive_line.saturating_add(6).min(100);
        instructions.attack_support = instructions.attack_support.max(2);
    }

    SavedGamePlan {
        instructions,
        orders: rival_orders(world, team),
    }
}

/// Órdenes individuales de la IA: ejecutores y rematadores de balón parado y
/// un par de deberes por puesto.
fn rival_orders(world: &World, team: TeamId) -> TeamOrders {
    let mut orders = TeamOrders::new();
    let mut squad = world.players_of(team);
    if squad.is_empty() {
        return orders;
    }
    squad.sort_by(|a, b| {
        b.overall()
            .cmp(&a.overall())
            .then(a.id.0.cmp(&b.id.0))
    });
    let top: Vec<&rb_data::Player> = squad.iter().copied().take(11).collect();

    // Córner: el mejor pasador la ejecuta y los tres mejores cabeceadores
    // atacan el área.
    let mut used = BTreeSet::new();
    if let Some(taker) = best_of(&top, &mut used, |p| p.attributes.passing as u32) {
        orders.set_corner_role(taker, Some(SetPieceRole::Taker));
    }
    for role in [SetPieceRole::NearPost, SetPieceRole::FarPost, SetPieceRole::PenaltySpot] {
        if let Some(player) = best_of(&top, &mut used, |p| {
            header_rating(p.height_cm, p.attributes.physical, p.attributes.finishing) as u32
        }) {
            orders.set_corner_role(player, Some(role));
        }
    }

    // Tiro libre: el mejor rematador ejecuta y el mejor cabeceador va al área.
    let mut used = BTreeSet::new();
    if let Some(taker) = best_of(&top, &mut used, |p| {
        p.attributes.shooting as u32 + p.attributes.finishing as u32
    }) {
        orders.set_free_kick_role(taker, Some(SetPieceRole::Taker));
    }
    if let Some(player) = best_of(&top, &mut used, |p| {
        header_rating(p.height_cm, p.attributes.physical, p.attributes.finishing) as u32
    }) {
        orders.set_free_kick_role(player, Some(SetPieceRole::FarPost));
    }

    // Deberes: el defensor más experimentado se queda y el atacante más
    // definidor sube siempre.
    if let Some(anchor) = top
        .iter()
        .filter(|p| p.position.is_defender())
        .max_by_key(|p| p.attributes.defending as u32 + p.attributes.tackling as u32)
    {
        orders.set_duty(anchor.id, PlayerDuty::StayBack);
    }
    if let Some(finisher) = top
        .iter()
        .filter(|p| p.position.is_forward())
        .max_by_key(|p| p.attributes.finishing)
    {
        if Some(finisher.id) != orders.entries().iter().find(|o| o.duty == PlayerDuty::StayBack).map(|o| o.player) {
            orders.set_duty(finisher.id, PlayerDuty::AlwaysAttack);
        }
    }
    orders
}

/// Mejor jugador disponible para un rol según un puntaje; lo saca del conjunto
/// de usados para que no haya dos roles en el mismo jugador.
fn best_of(
    players: &[&rb_data::Player],
    used: &mut BTreeSet<PlayerId>,
    score: impl Fn(&rb_data::Player) -> u32,
) -> Option<PlayerId> {
    let mut candidates: Vec<&rb_data::Player> = players
        .iter()
        .copied()
        .filter(|p| !used.contains(&p.id))
        .collect();
    candidates.sort_by_key(|p| (std::cmp::Reverse(score(p)), p.id.0));
    let best = candidates.first()?;
    used.insert(best.id);
    Some(best.id)
}

// ---------------------------------------------------------------------------
// Resumen para la previa
// ---------------------------------------------------------------------------

/// Líneas de la previa para un partido: qué plan usa cada lado y el informe
/// del rival.
pub fn preview_lines(
    world: &World,
    book: &GamePlanBook,
    human: TeamId,
    rival: TeamId,
) -> Vec<String> {
    let human_brief = TacticalBrief::from_book(world, book, human, true);
    let rival_brief = TacticalBrief::from_book(world, book, rival, false);
    let mut lines = vec![
        format!("Tu equipo · {}", human_brief.summary()),
        format!("Rival · {}", rival_brief.summary()),
        format!("Tu plan: {}", human_brief.source.label()),
        format!("Plan rival: {}", rival_brief.source.label()),
    ];
    lines.extend(rival_brief.lines().into_iter().map(|line| format!("  {line}")));
    lines
}

/// Aplica un plan generado a un equipo concreto del motor y lo devuelve.
pub fn assign_rival_plan(engine: &mut MatchEngine, world: &World, team_slot: usize) -> PlanSource {
    let team = engine.teams[team_slot.min(1)].team_id;
    let plan = rival_plan(world, team);
    apply_plan(engine, team_slot, &plan);
    PlanSource::Generated
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::World;
    use rb_sim::{MarkingScheme, MatchConfig, TacticalPreset};

    fn sample_pair() -> (World, TeamId, TeamId) {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        (world, ids[0], ids[1])
    }

    fn engine_for(world: &World, home: TeamId, away: TeamId) -> MatchEngine {
        MatchEngine::new(
            world,
            MatchConfig {
                home,
                away,
                rules: rb_data::CompetitionRules::standard(),
                physics: world.physics,
                seed: 11,
            },
        )
    }

    #[test]
    fn pressure_estimate_grows_with_pressing_and_line() {
        let low = TacticalPreset::Catenaccio.instructions();
        let medium = TacticalPreset::Balanced.instructions();
        let high = TacticalPreset::HighPress.instructions();
        let (a, b, c) = (
            estimate_pressure(&low),
            estimate_pressure(&medium),
            estimate_pressure(&high),
        );
        assert!(a < b && b < c, "{a} < {b} < {c}");
        assert_eq!(pressure_label(a), "baja");
        assert_eq!(pressure_label(100), "alta");
        // Un cambio de presión siempre sube la estimación.
        let mut more = low;
        more.pressing = PressingLevel::High;
        assert!(estimate_pressure(&more) >= a);
    }

    #[test]
    fn rival_plan_is_deterministic_and_reads_the_squad() {
        let (world, home, _) = sample_pair();
        let a = rival_plan(&world, home);
        let b = rival_plan(&world, home);
        assert_eq!(a, b, "mismo mundo, mismo plan");
        assert!(!a.orders.is_empty(), "la IA asigna órdenes");
        let squad: BTreeSet<PlayerId> = world
            .players_of(home)
            .iter()
            .map(|player| player.id)
            .collect();
        for order in a.orders.entries() {
            assert!(squad.contains(&order.player), "orden de un jugador ajeno");
        }
        // Un solo ejecutor de córner y un solo ejecutor de tiro libre.
        let corner_takers = a
            .orders
            .entries()
            .iter()
            .filter(|o| o.corner_role == Some(SetPieceRole::Taker))
            .count();
        let free_kick_takers = a
            .orders
            .entries()
            .iter()
            .filter(|o| o.free_kick_role == Some(SetPieceRole::Taker))
            .count();
        assert!(corner_takers <= 1);
        assert!(free_kick_takers <= 1);
    }

    #[test]
    fn rival_plan_levels_follow_reputation() {
        let mut world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let strong = ids[0];
        let weak = ids[1];
        if let Some(team) = world.teams.get_mut(&strong) {
            team.reputation = 90;
        }
        if let Some(team) = world.teams.get_mut(&weak) {
            team.reputation = 20;
        }
        // La media del mundo queda entre ambos extremos.
        let strong_plan = rival_plan(&world, strong);
        let weak_plan = rival_plan(&world, weak);
        assert_eq!(strong_plan.instructions.style, PlayingStyle::Possession);
        assert_eq!(weak_plan.instructions.style, PlayingStyle::Counter);
        assert!(estimate_pressure(&strong_plan.instructions) > estimate_pressure(&weak_plan.instructions));
        assert!(weak_plan.instructions.defensive_line <= 44);
    }

    #[test]
    fn plan_for_prefers_saved_then_generates_for_rivals() {
        let (world, human, rival) = sample_pair();
        let mut book = GamePlanBook::new();
        // Humano sin plan: tácticas base, no un plan inventado.
        let (_, source) = plan_for(&world, &book, human, true);
        assert_eq!(source, PlanSource::Base);
        // Rival sin plan: lo genera la IA.
        let (_, source) = plan_for(&world, &book, rival, false);
        assert_eq!(source, PlanSource::Generated);
        // Con plan guardado gana el guardado para cualquier equipo.
        book.set_plan(human, TacticalPreset::TikiTaka.instructions(), TeamOrders::new());
        let (plan, source) = plan_for(&world, &book, human, true);
        assert_eq!(source, PlanSource::Saved);
        assert_eq!(plan.instructions, TacticalPreset::TikiTaka.instructions());
        book.set_plan(rival, TacticalPreset::Catenaccio.instructions(), TeamOrders::new());
        let (_, source) = plan_for(&world, &book, rival, false);
        assert_eq!(source, PlanSource::Saved);
    }

    #[test]
    fn apply_match_plans_writes_both_sides() {
        let (world, home, away) = sample_pair();
        let mut book = GamePlanBook::new();
        book.set_plan(home, TacticalPreset::HighPress.instructions(), TeamOrders::new());
        let mut engine = engine_for(&world, home, away);
        let sources = apply_match_plans(&mut engine, &world, &book, &[home]);
        assert_eq!(sources, [PlanSource::Saved, PlanSource::Generated]);
        assert_eq!(
            engine.instructions(0),
            TacticalPreset::HighPress.instructions()
        );
        // El rival quedó con el plan generado, no con sus tácticas base.
        let generated = rival_plan(&world, away);
        assert_eq!(engine.instructions(1), generated.instructions);
        assert_eq!(engine.orders(1), &generated.orders);
    }

    #[test]
    fn brief_summarizes_formation_style_and_pressure() {
        let (world, home, away) = sample_pair();
        let book = GamePlanBook::new();
        let rival = TacticalBrief::from_book(&world, &book, away, false);
        assert_eq!(rival.source, PlanSource::Generated);
        assert!(rival.lines().len() >= 5);
        assert!(rival.summary().contains("presión"));
        assert!(rival.summary().contains(&rival.formation));
        assert!(!rival.team_name.is_empty());

        let lines = preview_lines(&world, &book, home, away);
        assert!(lines.iter().any(|line| line.starts_with("Rival ·")));
        assert!(lines.iter().any(|line| line.contains("Plan rival")));
        assert!(lines.iter().any(|line| line.contains("Formación:")));
    }

    #[test]
    fn brief_from_engine_matches_applied_plan() {
        let (world, home, away) = sample_pair();
        let mut engine = engine_for(&world, home, away);
        engine.set_instructions(1, TacticalPreset::CounterAttack.instructions());
        let brief = TacticalBrief::from_engine(&engine, 1, PlanSource::Generated);
        assert_eq!(brief.team, away);
        assert_eq!(brief.style_label(), "contragolpe");
        assert_eq!(brief.instructions, TacticalPreset::CounterAttack.instructions());
        assert_eq!(brief.formation, engine.teams[1].formation.name);
    }

    #[test]
    fn assign_rival_plan_changes_the_engine_and_reports_source() {
        let (world, home, away) = sample_pair();
        let mut engine = engine_for(&world, home, away);
        let source = assign_rival_plan(&mut engine, &world, 1);
        assert_eq!(source, PlanSource::Generated);
        assert_eq!(engine.instructions(1), rival_plan(&world, away).instructions);
    }

    #[test]
    fn plan_source_labels_are_distinct() {
        let labels = [
            PlanSource::Saved.label(),
            PlanSource::Generated.label(),
            PlanSource::Base.label(),
        ];
        assert!(labels.iter().all(|label| !label.is_empty()));
        assert_ne!(labels[0], labels[1]);
        assert_ne!(labels[1], labels[2]);
        assert!(PlanSource::Saved.is_saved());
        assert!(!PlanSource::Generated.is_saved());
    }

    #[test]
    fn marking_scheme_survives_the_round_trip() {
        let (world, home, away) = sample_pair();
        let mut book = GamePlanBook::new();
        let mut instructions = TacticalPreset::HighPress.instructions();
        instructions.marking = MarkingScheme::Man;
        let mut orders = TeamOrders::new();
        orders.set_corner_role(PlayerId(1), Some(SetPieceRole::NearPost));
        book.set_plan(home, instructions, orders);
        let mut engine = engine_for(&world, home, away);
        apply_match_plans(&mut engine, &world, &book, &[home]);
        assert_eq!(engine.instructions(0).marking, MarkingScheme::Man);
        assert_eq!(
            engine.orders(0).corner_role(PlayerId(1)),
            Some(SetPieceRole::NearPost)
        );
    }
}
