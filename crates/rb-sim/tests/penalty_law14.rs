//! Ley 14 en el penal ejecutado por el humano, usando sólo la API pública.

use rb_core::math::Vec2;
use rb_data::World;
use rb_sim::{
    MatchConfig, MatchEngine, MatchEventKind, MatchPhase, PenaltyOutcome, PenaltySituation,
    PlayerInput, RestartKind,
};

fn engine(seed: u64) -> MatchEngine {
    let world = World::sample();
    let home = *world.teams.keys().next().unwrap();
    let away = *world.teams.keys().nth(1).unwrap();
    MatchEngine::new(&world, MatchConfig::friendly(&world, home, away, seed))
}

/// Avanza hasta que el penal humano entra en fase de set piece.
fn wait_for_penalty_set_piece(e: &mut MatchEngine) {
    for _ in 0..300 {
        if e.set_piece_kind() == Some(RestartKind::Penalty) {
            return;
        }
        e.step(1.0 / 60.0);
    }
    panic!("el penal nunca entró en set piece");
}

/// Remata el penal con la entrada del jugador humano.
fn shoot_penalty(e: &mut MatchEngine) {
    e.apply_input(PlayerInput {
        shoot: true,
        shot_power: 0.8,
        ..Default::default()
    });
    e.step(1.0 / 60.0);
}

fn has_penalty_event(e: &MatchEngine, kind: &str) -> bool {
    e.events().iter().any(|ev| match &ev.kind {
        MatchEventKind::PenaltyGoal { .. } => kind == "goal",
        MatchEventKind::PenaltyMiss { .. } => kind == "miss",
        MatchEventKind::PenaltyRetake { .. } => kind == "retake",
        _ => false,
    })
}

#[test]
fn law_14_helpers_are_public() {
    let situation = PenaltySituation {
        attacker_encroach: true,
        ..Default::default()
    };
    assert_eq!(situation.outcome(true), PenaltyOutcome::Retake);
    assert_eq!(
        MatchEngine::penalty_outcome(false, false, false, true),
        PenaltyOutcome::Retake
    );
    assert_eq!(
        MatchEngine::penalty_outcome(true, false, false, false),
        PenaltyOutcome::Goal
    );
}

#[test]
fn a_defender_invading_does_not_cancel_a_human_penalty_goal() {
    let mut e = engine(11);
    assert!(e.set_human_team(Some(0)));
    e.begin_penalty(0);
    wait_for_penalty_set_piece(&mut e);
    let spot = e.ball.pos;
    let defender = (0..e.teams[1].players.len())
        .find(|i| e.teams[1].players[*i].on_pitch && !e.teams[1].players[*i].is_goalkeeper())
        .unwrap();
    e.teams[1].players[defender].pos = spot + Vec2::new(-2.0, 1.0);
    assert!(e.penalty_situation(0).defender_encroach);
    shoot_penalty(&mut e);
    assert_eq!(e.resolve_penalty_kick(true), Some(PenaltyOutcome::Goal));
    assert!(has_penalty_event(&e, "goal"));
    assert_eq!(e.score().home_goals + e.score().away_goals, 1);
}

#[test]
fn an_attacking_invader_forces_a_retake_after_a_scored_human_penalty() {
    let mut e = engine(12);
    assert!(e.set_human_team(Some(0)));
    e.begin_penalty(0);
    wait_for_penalty_set_piece(&mut e);
    let spot = e.ball.pos;
    let taker = e.controlled_index().expect("el ejecutor está controlado");
    let invader = (0..e.teams[0].players.len())
        .find(|i| {
            *i != taker
                && e.teams[0].players[*i].on_pitch
                && !e.teams[0].players[*i].is_goalkeeper()
        })
        .unwrap();
    e.teams[0].players[invader].pos = spot + Vec2::new(-2.0, 1.0);
    assert!(e.penalty_situation(0).attacker_encroach);
    shoot_penalty(&mut e);
    assert_eq!(e.resolve_penalty_kick(true), Some(PenaltyOutcome::Retake));
    assert!(has_penalty_event(&e, "retake"));
    assert_eq!(e.score().home_goals + e.score().away_goals, 0);
    assert!(matches!(e.phase, MatchPhase::Penalty { .. }));
}

#[test]
fn a_keeper_off_his_line_forces_a_retake_after_a_missed_human_penalty() {
    let mut e = engine(13);
    assert!(e.set_human_team(Some(0)));
    e.begin_penalty(0);
    wait_for_penalty_set_piece(&mut e);
    let gk = e.teams[1].goalkeeper_index().unwrap();
    e.teams[1].players[gk].pos.x -= 1.5;
    assert!(e.penalty_situation(0).keeper_off_line);
    shoot_penalty(&mut e);
    assert_eq!(e.resolve_penalty_kick(false), Some(PenaltyOutcome::Retake));
    assert!(matches!(e.phase, MatchPhase::Penalty { .. }));
}

#[test]
fn a_clean_human_penalty_miss_restarts_with_a_goal_kick() {
    let mut e = engine(14);
    assert!(e.set_human_team(Some(0)));
    e.begin_penalty(0);
    wait_for_penalty_set_piece(&mut e);
    shoot_penalty(&mut e);
    assert_eq!(e.resolve_penalty_kick(false), Some(PenaltyOutcome::Miss));
    assert!(has_penalty_event(&e, "miss"));
    assert!(matches!(
        e.phase,
        MatchPhase::Restart {
            kind: RestartKind::GoalKick,
            ..
        }
    ));
}
