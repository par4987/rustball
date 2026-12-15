//! Entrenador IA de punta a punta: preset por fuerza, ajustes en vivo y
//! métricas de antes/después sobre partidos deterministas.

use rb_data::{CompetitionRules, TeamId, World};
use rb_sim::{
    AiCoach, CoachAttitude, CoachReason, MatchConfig, MatchEngine, PlayerDuty, PressingLevel,
    TeamStrength,
};

fn sample_ids(world: &World) -> Vec<TeamId> {
    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    ids.sort();
    ids
}

fn engine(world: &World, ids: &[TeamId], seed: u64) -> MatchEngine {
    let config = MatchConfig {
        home: ids[0],
        away: ids[1],
        rules: CompetitionRules::standard(),
        physics: world.physics,
        seed,
    };
    let mut engine = MatchEngine::new(world, config);
    engine.set_time_scale(30.0);
    engine
}

/// Promedio de nivel de los jugadores en cancha: la misma fuerza relativa que
/// usa el entrenador al adjuntarse.
fn on_pitch_strength(engine: &MatchEngine, team: usize) -> f32 {
    let mut sum = 0.0;
    let mut count = 0u32;
    for (_, player) in engine.teams[team].on_pitch() {
        sum += player.overall() as f32;
        count += 1;
    }
    sum / count as f32
}

#[test]
fn coach_attaches_manages_orders_and_reports_metrics() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 7);
    assert!(!e.has_ai_coach(0));
    assert!(e.attach_ai_coach(0));
    assert!(e.has_ai_coach(0));
    assert!(e.ai_coach(1).is_none(), "el rival no tiene entrenador");

    // Preset inicial según la diferencia de nivel de los equipos.
    let expected = AiCoach::preset_for_strength(on_pitch_strength(&e, 0), on_pitch_strength(&e, 1));
    assert_eq!(e.ai_coach(0).unwrap().preset(), expected);
    assert_eq!(e.ai_coach(0).unwrap().attitude(), CoachAttitude::Balanced);
    // Ya dejó roles a balón parado y un marcaje al hombre.
    let orders = e.orders(0);
    assert!(orders
        .entries()
        .iter()
        .any(|order| order.corner_role.is_some()));
    assert!(orders
        .entries()
        .iter()
        .any(|order| order.free_kick_role.is_some()));
    assert!(orders
        .entries()
        .iter()
        .any(|order| matches!(order.duty, PlayerDuty::ManMark(_))));

    // Escenario determinista: perdiendo 0-1 a los 80', el técnico va con todo.
    e.clock.half = 2;
    e.clock.elapsed = 80.0 * 60.0;
    e.teams[0].score = 0;
    e.teams[1].score = 1;
    let before = e.instructions(0);
    let decision = e.force_coach_update(0).expect("decide");
    assert_eq!(decision.attitude, CoachAttitude::AllOut);
    assert_eq!(decision.reason, CoachReason::LosingLate);
    let after = e.instructions(0);
    assert!(after.pressing.value() >= PressingLevel::High.value());
    assert!(after.defensive_line > before.defensive_line);
    assert!(after.tempo > before.tempo);
    assert_eq!(after.attack_support, 3);
    assert!(e.attack_joiners(0) >= 6, "se suman más jugadores al ataque");

    // Juega los últimos minutos: el partido termina y quedan métricas.
    e.simulate_to_end();
    assert!(e.finished());
    let result = e.result().expect("terminó");
    assert!(
        result.home_goals <= 10 && result.away_goals <= 10,
        "marcador roto: {result:?}"
    );
    let coach = e.ai_coach(0).unwrap();
    assert!(!coach.decisions().is_empty());
    assert!(
        coach.decisions()[0].after.is_some(),
        "la decisión tiene métricas de antes y después"
    );
    assert!(coach.checkpoints().len() >= 2);
    assert!(coach.last_checkpoint().unwrap().minute >= 80.0);
}

#[test]
fn coach_closes_the_game_when_winning_late() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 11);
    assert!(e.attach_ai_coach(1));

    e.clock.half = 2;
    e.clock.elapsed = 85.0 * 60.0;
    e.teams[1].score = 1;
    e.teams[0].score = 0;
    let decision = e.force_coach_update(1).expect("decide");
    assert!(decision.attitude.is_defensive());
    assert_eq!(decision.reason, CoachReason::WinningLate);
    let plan = e.instructions(1);
    assert!(plan.defensive_line <= 20);
    assert!(plan.tempo <= 28);
    assert_eq!(plan.attack_support, 1);
    assert!(
        e.orders(1)
            .entries()
            .iter()
            .any(|order| order.duty == PlayerDuty::StayBack),
        "cerrando el partido alguien se queda atrás"
    );
    // El banco de suplentes y el partido siguen funcionando.
    e.simulate_to_end();
    assert!(e.finished());
}

#[test]
fn full_strength_picks_a_more_ambitious_preset() {
    let strong = AiCoach::for_strengths(
        TeamStrength {
            overall: 80.0,
            attack: 84.0,
            midfield: 82.0,
            defence: 78.0,
        },
        TeamStrength {
            overall: 70.0,
            attack: 68.0,
            midfield: 69.0,
            defence: 67.0,
        },
    );
    let weak = AiCoach::for_strengths(
        TeamStrength {
            overall: 70.0,
            attack: 68.0,
            midfield: 69.0,
            defence: 67.0,
        },
        TeamStrength {
            overall: 80.0,
            attack: 84.0,
            midfield: 82.0,
            defence: 78.0,
        },
    );
    assert_eq!(strong.preset(), rb_sim::TacticalPreset::HighPress);
    assert_eq!(weak.preset(), rb_sim::TacticalPreset::Catenaccio);
    assert!(
        strong.preset().instructions().defensive_line > weak.preset().instructions().defensive_line
    );
}

#[test]
fn two_coached_matches_stay_balanced_and_record_everything() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut total_goals = 0u32;
    for seed in 0..2 {
        let mut e = engine(&world, &ids, seed);
        assert!(e.attach_ai_coach(0));
        assert!(e.attach_ai_coach(1));
        e.simulate_to_end();
        let result = e.result().expect("terminó");
        assert!(
            result.home_goals <= 10 && result.away_goals <= 10,
            "semilla {seed}: marcador roto {result:?}"
        );
        total_goals += result.home_goals as u32 + result.away_goals as u32;
        for team in 0..2 {
            let coach = e.ai_coach(team).unwrap();
            assert!(
                !coach.decisions().is_empty(),
                "semilla {seed}, equipo {team}"
            );
            assert!(coach.checkpoints().len() >= 2);
            assert!(coach.last_checkpoint().is_some());
            // Las decisiones siempre traen el estado del partido.
            for decision in coach.decisions() {
                assert!(decision.before.minute <= decision.minute + f32::EPSILON);
            }
        }
    }
    assert!(total_goals <= 40, "demasiados goles: {total_goals}");
}

#[test]
fn match_without_a_coach_keeps_the_old_behaviour() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 3);
    assert!(e.ai_coach(0).is_none());
    assert!(e.ai_coach(1).is_none());
    let before = e.instructions(0);
    e.simulate_to_end();
    assert!(e.finished());
    // Sin entrenador nadie reescribe el plan.
    assert_eq!(e.instructions(0), before);
    assert_eq!(e.ai_coach(0).map(|c| c.decisions().len()).unwrap_or(0), 0);
}
