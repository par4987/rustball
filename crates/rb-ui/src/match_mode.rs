//! Simulación de partidos suelta (amistosos, copas, carrera).
//!
//! Usa el motor de `rb-sim`; si el motor todavía no terminó el partido (por
//! ejemplo mientras la simulación está en desarrollo) cae a un modelo rápido y
//! determinista basado en la fuerza de los planteles. Así la UI y la carrera
//! funcionan siempre y, cuando `rb-sim` complete el partido, se usan sus goles.

use rb_comp::MatchResult;
use rb_core::rng::Rng;
use rb_data::{CompetitionRules, PlayerId, TeamId, World};
use rb_sim::{MatchFormat, MatchModifiers};

use crate::coach::attach_coach_to_opponents;
use crate::gameplan::GamePlanBook;
use crate::prematch::apply_match_plans;

/// Resultado de un partido con metadatos para la UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchReport {
    pub home: TeamId,
    pub away: TeamId,
    pub home_goals: u8,
    pub away_goals: u8,
    pub home_penalties: Option<u8>,
    pub away_penalties: Option<u8>,
    /// `true` si los goles vienen del motor de `rb-sim`.
    pub from_sim: bool,
    pub seed: u64,
}

impl MatchReport {
    pub fn scoreline(&self) -> String {
        format!("{} - {}", self.home_goals, self.away_goals)
    }

    pub fn result(&self) -> MatchResult {
        MatchResult {
            home_goals: self.home_goals,
            away_goals: self.away_goals,
            home_penalties: self.home_penalties,
            away_penalties: self.away_penalties,
        }
    }

    pub fn winner(&self) -> Option<TeamId> {
        self.result().winner(self.home, self.away)
    }

    /// Texto con goleada, penales y origen de la simulación.
    pub fn summary(&self, world: &World) -> String {
        let home = crate::text::team_name(world, self.home);
        let away = crate::text::team_name(world, self.away);
        let mut text = format!("{home} {} {away}", self.scoreline());
        if let (Some(hp), Some(ap)) = (self.home_penalties, self.away_penalties) {
            text.push_str(&format!(" · penales {hp}-{ap}"));
        }
        text.push_str(if self.from_sim {
            " · simulado con rb-sim"
        } else {
            " · simulación rápida (motor placeholder)"
        });
        text
    }
}

/// Tope corto del camino barato: si el motor no termina en estos pasos se usa
/// el modelo rápido de respaldo (la simulación de una competición entera no
/// puede pagar un partido completo por encuentro).
const MAX_STEPS: u32 = 60 * 180;
/// Tope de pasos de una simulación detallada sin ventana. Al reloj por defecto
/// del motor (12×) un partido de 90 minutos consume ~27.400 pasos; el margen
/// cubre alargue, descuento y tanda de penales.
const MAX_DETAILED_STEPS: u32 = 60_000;
const STEP_DT: f32 = 1.0 / 60.0;

/// Fuerza de un equipo: promedio de los 11 mejores del plantel.
pub fn team_strength(world: &World, team: TeamId) -> u8 {
    let Some(team) = world.team(team) else {
        return 50;
    };
    let mut overalls: Vec<u8> = team
        .squad
        .iter()
        .filter_map(|p| world.player(*p))
        .map(|p| p.overall())
        .collect();
    if overalls.is_empty() {
        return team.reputation.max(1);
    }
    overalls.sort_unstable_by(|a, b| b.cmp(a));
    let take = overalls.len().min(11);
    let sum: u32 = overalls[..take].iter().map(|o| *o as u32).sum();
    (sum / take as u32) as u8
}

/// Juega un partido con las reglas indicadas.
pub fn simulate_match(
    world: &World,
    home: TeamId,
    away: TeamId,
    rules: &CompetitionRules,
    seed: u64,
) -> MatchReport {
    let engine = match_engine(world, home, away, rules, seed);
    report_from_engine(engine, world, home, away, seed, MAX_STEPS).0
}

/// Como [`simulate_match`], pero con jugadores que no pueden jugar (lesiones o
/// sanciones del torneo) y devolviendo también las lesiones nuevas del motor.
///
/// Los no disponibles se sacan del once antes de empezar y el motor los marca
/// igual como red de seguridad. Corre un partido completo de verdad (reloj
/// normal y tope detallado): sólo tiene sentido para los partidos de los
/// equipos cuyo parte médico se sigue, no para simular un torneo entero.
pub fn simulate_match_with_unavailable(
    world: &World,
    home: TeamId,
    away: TeamId,
    rules: &CompetitionRules,
    seed: u64,
    unavailable: &[PlayerId],
) -> (MatchReport, Vec<rb_sim::MatchInjury>) {
    let mut engine = match_engine(world, home, away, rules, seed);
    engine.set_time_scale(rb_sim::DEFAULT_TIME_SCALE);
    exclude_unavailable(&mut engine, unavailable);
    report_from_engine(engine, world, home, away, seed, MAX_DETAILED_STEPS)
}

/// Saca del once a los jugadores no disponibles, mandando al banco a quienes
/// estén en cancha (mismo puesto: un arquero por otro arquero).
///
/// No consume cambios ni deja eventos: es una decisión previa al partido. Si
/// no hay reemplazo en el banco, el jugador queda marcado con lesión grave para
/// que el motor lo sustituya en la primera ventana.
fn exclude_unavailable(engine: &mut rb_sim::MatchEngine, unavailable: &[PlayerId]) {
    if unavailable.is_empty() {
        return;
    }
    for team in 0..engine.teams.len() {
        loop {
            let out = (0..engine.teams[team].players.len()).find(|&index| {
                let player = &engine.teams[team].players[index];
                player.on_pitch && !player.sent_off && unavailable.contains(&player.player_id)
            });
            let Some(out) = out else { break };
            let keeper = engine.teams[team].players[out].is_goalkeeper();
            let incoming = (0..engine.teams[team].players.len()).find(|&index| {
                let player = &engine.teams[team].players[index];
                !player.on_pitch
                    && !player.sent_off
                    && !player.has_played
                    && player.is_goalkeeper() == keeper
                    && !unavailable.contains(&player.player_id)
            });
            let Some(incoming) = incoming else { break };
            let pos = engine.teams[team].players[out].pos;
            let slot = engine.teams[team].players[out].formation_slot;
            let incoming_player = &mut engine.teams[team].players[incoming];
            incoming_player.on_pitch = true;
            incoming_player.pos = pos;
            incoming_player.target = pos;
            incoming_player.formation_slot = slot;
            let outgoing = &mut engine.teams[team].players[out];
            outgoing.on_pitch = false;
            // Ya jugó su partido desde el punto de vista del motor: no puede
            // volver a entrar como suplente.
            outgoing.has_played = true;
        }
    }
    engine.set_unavailable_players(unavailable);
}

/// Como [`simulate_match`], pero con modificadores de reglas y balón
/// (offside, faltas, primero a N goles, gol de oro, preset de balón).
pub fn simulate_match_with_modifiers(
    world: &World,
    home: TeamId,
    away: TeamId,
    rules: &CompetitionRules,
    seed: u64,
    modifiers: MatchModifiers,
) -> MatchReport {
    let config = rb_sim::MatchConfig {
        home,
        away,
        rules: rules.clone(),
        physics: world.physics,
        seed,
    };
    let engine = config.with_modifiers(modifiers).engine(world);
    report_from_engine(engine, world, home, away, seed, MAX_STEPS).0
}

/// Como [`simulate_match_with_modifiers`], pero con un formato de partido:
/// fútbol reducido (4v4) arma los equipos con [`rb_sim::build_match_team_for_format`]
/// sobre la cancha escalada del formato y con sus reglas simplificadas.
///
/// Es la misma configuración que usa la ventana para jugar el amistoso, así que
/// el resultado de la simulación rápida y el del partido jugable coinciden en
/// formato, cancha y reglas.
pub fn simulate_match_with_format(
    world: &World,
    home: TeamId,
    away: TeamId,
    rules: &CompetitionRules,
    seed: u64,
    modifiers: MatchModifiers,
    format: MatchFormat,
) -> MatchReport {
    let config = rb_sim::MatchConfig {
        home,
        away,
        rules: rules.clone(),
        physics: world.physics,
        seed,
    };
    let mut engine = rb_sim::MatchSetup::new(config)
        .with_modifiers(modifiers)
        .with_format(format)
        .engine(world);
    // Igual que la simulación con planes: al reloj normal para que la IA tenga
    // pasos suficientes y el partido termine de verdad.
    engine.set_time_scale(rb_sim::DEFAULT_TIME_SCALE);
    report_from_engine(engine, world, home, away, seed, MAX_DETAILED_STEPS).0
}

/// Como [`simulate_match`], pero aplica antes los planes tácticos guardados:
/// el plan del equipo humano y el plan generado para la IA rival (ver
/// [`apply_match_plans`]). `human_teams` son los equipos que maneja el jugador.
///
/// Con `coach` activo, el rival recibe además el entrenador dinámico de
/// `rb-sim`: ajusta el plan durante el partido según el marcador y el minuto.
#[allow(clippy::too_many_arguments)]
pub fn simulate_match_with_plans(
    world: &World,
    home: TeamId,
    away: TeamId,
    rules: &CompetitionRules,
    seed: u64,
    plans: &GamePlanBook,
    human_teams: &[TeamId],
    coach: bool,
) -> MatchReport {
    let mut engine = match_engine(world, home, away, rules, seed);
    // Simulación sin ventana al reloj normal del motor: con el reloj acelerado
    // el partido termina antes pero la IA y los jugadores casi no tienen pasos
    // para armar jugadas, y los marcadores salen 0-0.
    engine.set_time_scale(rb_sim::DEFAULT_TIME_SCALE);
    apply_match_plans(&mut engine, world, plans, human_teams);
    if coach {
        attach_coach_to_opponents(&mut engine, world, human_teams);
    }
    report_from_engine(engine, world, home, away, seed, MAX_DETAILED_STEPS).0
}

/// Motor listo para jugar un partido entre dos equipos del mundo.
fn match_engine(
    world: &World,
    home: TeamId,
    away: TeamId,
    rules: &CompetitionRules,
    seed: u64,
) -> rb_sim::MatchEngine {
    let config = rb_sim::MatchConfig {
        home,
        away,
        rules: rules.clone(),
        physics: world.physics,
        seed,
    };
    rb_sim::MatchEngine::new(world, config)
}

/// Corre el motor hasta el final (o hasta el tope de pasos) y arma el reporte.
fn report_from_engine(
    mut engine: rb_sim::MatchEngine,
    world: &World,
    home: TeamId,
    away: TeamId,
    seed: u64,
    max_steps: u32,
) -> (MatchReport, Vec<rb_sim::MatchInjury>) {
    let mut steps = 0;
    while !engine.finished() && steps < max_steps {
        engine.step(STEP_DT);
        steps += 1;
    }
    let injuries = engine.match_injury_report().to_vec();
    let report = match engine.result() {
        Some(score) => MatchReport {
            home,
            away,
            home_goals: score.home_goals,
            away_goals: score.away_goals,
            home_penalties: score.home_penalties,
            away_penalties: score.away_penalties,
            from_sim: true,
            seed,
        },
        None => MatchReport {
            home,
            away,
            home_goals: 0,
            away_goals: 0,
            home_penalties: None,
            away_penalties: None,
            from_sim: false,
            seed,
        }
        .with_fallback_score(world),
    };
    (report, injuries)
}

impl MatchReport {
    /// Completa un reporte vacío con el modelo rápido.
    fn with_fallback_score(mut self, world: &World) -> Self {
        let mut rng = Rng::new(self.seed);
        let home_strength = team_strength(world, self.home) as f32;
        let away_strength = team_strength(world, self.away) as f32;
        let diff = (home_strength - away_strength) / 22.0;
        let home_lambda = (1.5 + diff * 0.35).clamp(0.25, 3.5);
        let away_lambda = (1.1 - diff * 0.35).clamp(0.25, 3.5);
        self.home_goals = poisson(&mut rng, home_lambda);
        self.away_goals = poisson(&mut rng, away_lambda);
        self
    }
}

/// Juega un partido y, si queda empatado y las reglas lo piden, define por
/// penales.
pub fn simulate_match_with_penalties(
    world: &World,
    home: TeamId,
    away: TeamId,
    rules: &CompetitionRules,
    seed: u64,
) -> MatchReport {
    let mut report = simulate_match(world, home, away, rules, seed);
    if report.home_goals == report.away_goals && rules.penalties {
        let (hp, ap) = shootout(seed, home, away);
        report.home_penalties = Some(hp);
        report.away_penalties = Some(ap);
    }
    report
}

/// Tanda de penales determinista y sin empates.
pub fn shootout(seed: u64, home: TeamId, away: TeamId) -> (u8, u8) {
    let mut rng = Rng::from_parts(
        seed ^ 0x9E37_79B9_7F4A_7C15,
        home.0 as u64 ^ (away.0 as u64) << 32,
    );
    let mut home_score = 3 + rng.range_u32(0, 2);
    let mut away_score = 3 + rng.range_u32(0, 2);
    if home_score == away_score {
        if rng.chance(0.5) {
            home_score += 1;
        } else {
            away_score += 1;
        }
    }
    (home_score as u8, away_score as u8)
}

/// Muestreo de Poisson por transformada inversa (Knuth).
fn poisson(rng: &mut Rng, lambda: f32) -> u8 {
    let limit = (-lambda).exp();
    let mut k: u8 = 0;
    let mut product = 1.0f32;
    loop {
        product *= rng.next_f32();
        if product <= limit || k >= 9 {
            break;
        }
        k += 1;
    }
    k
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulation_is_deterministic() {
        let world = World::sample();
        let teams: Vec<TeamId> = world.teams.keys().take(2).copied().collect();
        let rules = CompetitionRules::default();
        let a = simulate_match(&world, teams[0], teams[1], &rules, 42);
        let b = simulate_match(&world, teams[0], teams[1], &rules, 42);
        assert_eq!(a, b);
        // Otro seed puede dar otro resultado, pero nunca panickea.
        let _ = simulate_match(&world, teams[0], teams[1], &rules, 43);
    }

    #[test]
    fn simulation_with_saved_plans_is_deterministic() {
        let world = World::sample();
        let teams: Vec<TeamId> = world.teams.keys().take(2).copied().collect();
        let rules = CompetitionRules::standard();
        let mut book = GamePlanBook::new();
        book.set_plan(
            teams[0],
            rb_sim::TacticalPreset::HighPress.instructions(),
            rb_sim::TeamOrders::new(),
        );
        let a = simulate_match_with_plans(
            &world,
            teams[0],
            teams[1],
            &rules,
            7,
            &book,
            &[teams[0]],
            false,
        );
        let b = simulate_match_with_plans(
            &world,
            teams[0],
            teams[1],
            &rules,
            7,
            &book,
            &[teams[0]],
            false,
        );
        assert_eq!(a, b);
        assert!(a.from_sim, "el motor detallado termina el partido");
    }

    #[test]
    fn simulation_with_coach_is_deterministic_and_finishes() {
        let world = World::sample();
        let teams: Vec<TeamId> = world.teams.keys().take(2).copied().collect();
        let rules = CompetitionRules::standard();
        let book = GamePlanBook::new();
        let a = simulate_match_with_plans(
            &world,
            teams[0],
            teams[1],
            &rules,
            9,
            &book,
            &[teams[0]],
            true,
        );
        let b = simulate_match_with_plans(
            &world,
            teams[0],
            teams[1],
            &rules,
            9,
            &book,
            &[teams[0]],
            true,
        );
        assert_eq!(a, b, "el entrenador también es determinista");
        assert!(a.from_sim, "el motor detallado termina el partido con coach");
    }

    #[test]
    fn off_window_simulation_scores_goals() {
        let world = World::sample();
        let mut teams: Vec<TeamId> = world.teams.keys().copied().collect();
        teams.sort();
        let rules = CompetitionRules::standard();
        let book = GamePlanBook::new();
        let reports: Vec<MatchReport> = (1..=3)
            .map(|seed| {
                simulate_match_with_plans(
                    &world,
                    teams[0],
                    teams[1],
                    &rules,
                    seed,
                    &book,
                    &[teams[0]],
                    false,
                )
            })
            .collect();
        // El motor termina el partido en todos los casos (no cae al respaldo).
        assert!(reports.iter().all(|report| report.from_sim));
        let goals: u32 = reports
            .iter()
            .map(|report| report.home_goals as u32 + report.away_goals as u32)
            .sum();
        assert!(
            goals > 0,
            "una simulación completa no puede terminar toda 0-0: {reports:?}"
        );
    }

    #[test]
    fn report_converts_to_match_result() {
        let report = MatchReport {
            home: TeamId(1),
            away: TeamId(2),
            home_goals: 2,
            away_goals: 1,
            home_penalties: None,
            away_penalties: None,
            from_sim: false,
            seed: 1,
        };
        assert_eq!(report.winner(), Some(TeamId(1)));
        assert_eq!(report.result(), MatchResult::new(2, 1));
        assert_eq!(report.scoreline(), "2 - 1");
    }

    #[test]
    fn stronger_squad_has_higher_strength() {
        let world = World::sample();
        let mut teams: Vec<TeamId> = world.teams.keys().copied().collect();
        teams.sort_by_key(|t| std::cmp::Reverse(team_strength(&world, *t)));
        assert!(team_strength(&world, teams[0]) >= team_strength(&world, teams[1]));
    }

    #[test]
    fn shootout_never_ties() {
        for seed in 0..100 {
            let (home, away) = shootout(seed, TeamId(1), TeamId(2));
            assert_ne!(home, away, "seed {seed}");
        }
    }

    #[test]
    fn penalties_are_added_only_when_needed() {
        let world = World::sample();
        let teams: Vec<TeamId> = world.teams.keys().take(2).copied().collect();
        let rules = CompetitionRules::cup();
        let report = simulate_match_with_penalties(&world, teams[0], teams[1], &rules, 7);
        if report.home_goals == report.away_goals {
            assert!(report.home_penalties.is_some());
        }
    }

    #[test]
    fn modifiers_simulation_is_deterministic() {
        let world = World::sample();
        let teams: Vec<TeamId> = world.teams.keys().take(2).copied().collect();
        let mut rules = CompetitionRules::standard();
        rules.match_minutes = 1;
        let modifiers = MatchModifiers::default().with_offside(false).with_fouls(false);
        let first = simulate_match_with_modifiers(
            &world,
            teams[0],
            teams[1],
            &rules,
            5,
            modifiers.clone(),
        );
        let again = simulate_match_with_modifiers(&world, teams[0], teams[1], &rules, 5, modifiers);
        assert_eq!(first, again, "los modificadores también son deterministas");
        assert_eq!(first.seed, 5);
    }

    #[test]
    fn rush_format_simulation_uses_four_a_side_and_scaled_pitch() {
        let world = World::sample();
        let teams: Vec<TeamId> = world.teams.keys().take(2).copied().collect();
        let mut rules = CompetitionRules::standard();
        rules.match_minutes = 1;

        // El motor del formato arma 4 titulares por lado en la cancha escalada.
        let config = rb_sim::MatchConfig {
            home: teams[0],
            away: teams[1],
            rules: rules.clone(),
            physics: world.physics,
            seed: 21,
        };
        let engine = rb_sim::MatchSetup::new(config)
            .with_format(MatchFormat::rush())
            .engine(&world);
        assert_eq!(engine.format, MatchFormat::rush());
        assert_eq!(engine.pitch, MatchFormat::rush().pitch());
        for slot in 0..2 {
            let on_pitch = engine.teams[slot]
                .players
                .iter()
                .filter(|player| player.on_pitch)
                .count();
            assert_eq!(on_pitch, 4, "el 4v4 pone 4 por lado");
        }

        let modifiers = MatchFormat::rush().default_modifiers();
        let first = simulate_match_with_format(
            &world,
            teams[0],
            teams[1],
            &rules,
            21,
            modifiers.clone(),
            MatchFormat::rush(),
        );
        let again = simulate_match_with_format(
            &world,
            teams[0],
            teams[1],
            &rules,
            21,
            modifiers,
            MatchFormat::rush(),
        );
        assert_eq!(first, again, "el 4v4 también es determinista");
        assert!(first.from_sim, "el partido reducido termina en el motor");
    }

    #[test]
    fn unavailable_players_leave_the_eleven_before_kickoff() {
        let world = World::sample();
        let teams: Vec<TeamId> = world.teams.keys().take(2).copied().collect();
        let rules = CompetitionRules::standard();
        let mut engine = match_engine(&world, teams[0], teams[1], &rules, 3);
        let starter = engine.teams[0]
            .players
            .iter()
            .find(|p| p.on_pitch && !p.is_goalkeeper())
            .unwrap()
            .player_id;
        let keeper = engine.teams[0]
            .players
            .iter()
            .find(|p| p.on_pitch && p.is_goalkeeper())
            .unwrap()
            .player_id;
        let before = engine.teams[0]
            .players
            .iter()
            .filter(|p| p.on_pitch)
            .count();
        exclude_unavailable(&mut engine, &[starter, keeper]);
        assert!(
            !engine.teams[0]
                .players
                .iter()
                .any(|p| p.on_pitch && [starter, keeper].contains(&p.player_id)),
            "los no disponibles salen del once"
        );
        assert_eq!(
            engine.teams[0].players.iter().filter(|p| p.on_pitch).count(),
            before,
            "el once sigue completo"
        );
        assert!(
            engine.teams[0]
                .players
                .iter()
                .any(|p| p.on_pitch && p.is_goalkeeper()),
            "y con un arquero"
        );
    }

    #[test]
    fn unavailable_simulation_is_deterministic_and_reports_injuries() {
        let world = World::sample();
        let teams: Vec<TeamId> = world.teams.keys().take(2).copied().collect();
        let mut rules = CompetitionRules::standard();
        rules.match_minutes = 10;
        let first = simulate_match_with_unavailable(&world, teams[0], teams[1], &rules, 5, &[]);
        let again = simulate_match_with_unavailable(&world, teams[0], teams[1], &rules, 5, &[]);
        assert_eq!(first, again, "la simulación detallada es determinista");
        assert!(first.0.from_sim, "el camino detallado termina el partido");
    }
}
