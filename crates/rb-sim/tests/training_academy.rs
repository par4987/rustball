//! Academia de entrenamiento de punta a punta usando sólo la API pública.

use rb_core::math::Vec2;
use rb_data::World;
use rb_sim::{
    medal_for, medal_thresholds, Difficulty, Medal, PlayerInput, TrainingAcademy, TrainingDrill,
    TrainingSpec,
};

fn academy(drill: TrainingDrill, seed: u64) -> TrainingAcademy {
    let world = World::sample();
    let team = *world.teams.keys().next().unwrap();
    TrainingAcademy::with_spec(&world, team, TrainingSpec::new(drill).with_seed(seed), None)
}

#[test]
fn academy_api_round_trip() {
    let mut a = academy(TrainingDrill::Shooting, 11);
    assert!(!a.is_finished());
    assert_eq!(a.spec().seed, 11);
    for _ in 0..30 {
        a.step(1.0 / 60.0, PlayerInput::default());
    }
    let mid = a.result();
    assert!(mid.stars <= 3);
    a.restart();
    assert!(!a.is_finished());
    assert_eq!(a.result().score, 0);
    assert!(a.progress().is_empty());
}

#[test]
fn free_arena_never_ends_by_time_and_restarts_by_hand() {
    let mut a = academy(TrainingDrill::FreeArena, 3);
    assert_eq!(a.spec().duration, None);
    for _ in 0..(90 * 60) {
        a.step(1.0 / 60.0, PlayerInput::default());
    }
    assert!(!a.is_finished());
    assert_eq!(a.result().medal, None);
    a.finish();
    assert!(a.is_finished());
    a.restart();
    assert!(!a.is_finished());
}

#[test]
fn same_seed_same_session() {
    let input = PlayerInput {
        move_dir: Vec2::new(1.0, 0.2),
        sprint: true,
        ..Default::default()
    };
    let mut a = academy(TrainingDrill::Dribbling, 99);
    let mut b = academy(TrainingDrill::Dribbling, 99);
    for _ in 0..180 {
        a.step(1.0 / 60.0, input);
        b.step(1.0 / 60.0, input);
    }
    assert_eq!(a.result(), b.result());
    assert_eq!(a.engine().player.pos, b.engine().player.pos);
    assert_eq!(a.engine().ball.pos, b.engine().ball.pos);
}

#[test]
fn every_drill_ends_with_a_valid_result() {
    let world = World::sample();
    let team = *world.teams.keys().next().unwrap();
    for drill in TrainingDrill::ALL {
        let mut a = TrainingAcademy::with_spec(
            &world,
            team,
            TrainingSpec::new(drill)
                .with_seed(5)
                .with_duration(Some(0.25)),
            None,
        );
        let mut guard = 0;
        while !a.is_finished() && guard < 60 {
            a.step(1.0 / 60.0, PlayerInput::default());
            guard += 1;
        }
        assert!(a.is_finished(), "{drill:?} no terminó");
        let result = a.result();
        assert!(result.stars <= 3);
        assert!(a.progress().best(drill, Difficulty::Normal).is_some());
    }
}

#[test]
fn difficulty_changes_the_demand() {
    for drill in TrainingDrill::ALL {
        let easy = medal_thresholds(drill, Difficulty::Easy);
        let hard = medal_thresholds(drill, Difficulty::Hard);
        assert!(easy[2] < hard[2], "{drill:?}");
    }
    let [bronze, _, _] = medal_thresholds(TrainingDrill::Shooting, Difficulty::Normal);
    assert_eq!(
        medal_for(TrainingDrill::Shooting, Difficulty::Normal, bronze),
        Some(Medal::Bronze)
    );
    assert_eq!(
        medal_for(TrainingDrill::Shooting, Difficulty::Normal, bronze - 1),
        None
    );
}
