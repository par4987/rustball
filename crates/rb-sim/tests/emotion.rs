//! Emoción y moral de equipo de punta a punta: eventos del motor, efecto
//! acotado en la decisión, entretiempo y partido completo determinista.

use rb_data::{CompetitionRules, TeamId, World};
use rb_sim::{
    EmotionAspect, EmotionEvent, MatchConfig, MatchEngine, MatchPhase, TeamEmotion,
    EMOTION_EFFECT_LIMIT,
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

#[test]
fn emotion_events_move_the_morale_through_the_engine() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 1);
    assert_eq!(e.emotion(0).morale(), 0.0);
    assert_eq!(e.emotion(1).morale(), 0.0);
    assert_eq!(e.emotion_delta(0), 0.0);
    assert!(e.emotion_enabled());

    let delta = e.apply_emotion_event(0, EmotionEvent::GoalFor);
    assert!((delta - 0.20).abs() < 1e-6);
    assert!((e.emotion(0).morale() - 0.20).abs() < 1e-6);
    assert!((e.emotion_delta(0) - 0.20).abs() < 1e-6);
    // El rival no se contagia: cada equipo tiene su moral.
    assert_eq!(e.emotion(1).morale(), 0.0);

    e.apply_emotion_event(1, EmotionEvent::RedCard);
    assert!((e.emotion(1).morale() + 0.15).abs() < 1e-6);
    assert_eq!(e.emotion(1).events_applied(), 1);

    // Un equipo inválido no rompe nada.
    assert_eq!(e.apply_emotion_event(9, EmotionEvent::GoalFor), 0.0);
    assert_eq!(e.emotion(9), TeamEmotion::new());
}

#[test]
fn morale_modulates_every_aspect_within_the_bounded_band() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 2);
    for _ in 0..10 {
        e.apply_emotion_event(0, EmotionEvent::GoalFor);
    }
    assert_eq!(e.emotion(0).morale(), 1.0);
    for aspect in EmotionAspect::ALL {
        let factor = e.emotion_factor(0, aspect);
        assert!(
            (1.0..=1.0 + EMOTION_EFFECT_LIMIT).contains(&factor),
            "{aspect:?}: {factor}"
        );
    }
    // Un aspecto sin peso no cambia; todos los declarados sí.
    assert!(EmotionAspect::ALL
        .iter()
        .all(|aspect| aspect.weight() > 0.0 && aspect.weight() <= 1.0));

    // Moral por el piso: todos los factores bajan.
    for _ in 0..10 {
        e.apply_emotion_event(1, EmotionEvent::RedCard);
    }
    assert_eq!(e.emotion(1).morale(), -1.0);
    for aspect in EmotionAspect::ALL {
        let factor = e.emotion_factor(1, aspect);
        assert!(factor < 1.0, "{aspect:?}: {factor}");
        assert!(factor >= 1.0 - EMOTION_EFFECT_LIMIT);
    }

    // Apagada, la moral no toca la decisión ni cambia con eventos.
    e.set_emotion_enabled(false);
    assert!(!e.emotion_enabled());
    assert_eq!(e.emotion_factor(0, EmotionAspect::Aggression), 1.0);
    assert_eq!(e.apply_emotion_event(0, EmotionEvent::GoalFor), 0.0);
    e.set_emotion_enabled(true);
}

#[test]
fn goals_are_not_counted_twice_between_momentum_and_morale() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 3);
    let before = e.momentum(0);
    e.apply_emotion_event(0, EmotionEvent::GoalFor);
    assert_eq!(
        e.momentum(0),
        before,
        "el gol ya mueve el momentum: la emoción no lo repite"
    );
    // Los demás eventos sí dejan una fracción en el momentum.
    e.apply_emotion_event(0, EmotionEvent::KeeperSave);
    assert!(e.momentum(0) > before);
    // Y el momentum sigue siendo una señal distinta de la moral.
    assert!(e.emotion(0).morale() > 0.0);
}

#[test]
fn halftime_keeps_half_and_the_team_talk_moves_morale() {
    let world = World::sample();
    let ids = sample_ids(&world);
    // La semilla no es el objeto del test: se usa la primera que genera algún
    // evento emocional en la primera mitad, así un ajuste de balance no lo
    // rompe por depender de un partido concreto.
    let mut chosen = None;
    for seed in 1..=12u64 {
        let mut e = engine(&world, &ids, seed);
        let mut peak = 0.0f32;
        let mut reached = false;
        for _ in 0..400_000 {
            e.step(1.0 / 60.0);
            if e.phase == MatchPhase::HalfTime {
                reached = true;
                break;
            }
            peak = peak.max(e.emotion(0).morale().abs());
        }
        if reached && peak > 0.0 {
            chosen = Some((e, peak));
            break;
        }
    }
    let (mut e, peak) = chosen.expect("el partido llega al entretiempo con eventos de moral");
    let at_halftime = e.emotion(0).morale();
    assert!(
        at_halftime.abs() <= peak * 0.5 + 1e-5,
        "el entretiempo resetea a medias: {at_halftime} vs pico {peak}"
    );

    // La charla técnica mueve momentum y moral en la misma dirección.
    let morale = e.emotion(0).morale();
    let momentum = e.team_momentum(0);
    e.apply_team_talk(0, 0.2);
    assert!(e.team_momentum(0) > momentum);
    assert!(e.emotion(0).morale() > morale);
}

#[test]
fn full_match_with_emotion_finishes_without_panics() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 5);
    e.simulate_to_end();
    assert!(e.finished());
    let result = e.result().expect("terminó");
    assert!(
        result.home_goals <= 10 && result.away_goals <= 10,
        "marcador roto: {result:?}"
    );
    let mut total_events = 0;
    for team in 0..2 {
        let emotion = e.emotion(team);
        assert!(
            (-1.0..=1.0).contains(&emotion.morale()),
            "equipo {team}: moral {emotion:?}"
        );
        total_events += emotion.events_applied();
    }
    assert!(total_events > 0, "el partido movió la moral");
}

#[test]
fn morale_has_a_measurable_effect_with_the_same_seed() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut differences = 0;
    for seed in [3u64, 11, 17, 23] {
        let mut with = engine(&world, &ids, seed);
        let mut without = engine(&world, &ids, seed);
        without.set_emotion_enabled(false);
        with.simulate_to_end();
        without.simulate_to_end();
        assert!(with.finished() && without.finished());

        // Sin moral no hay estado emocional en absoluto.
        for team in 0..2 {
            assert_eq!(without.emotion(team), TeamEmotion::new());
        }
        // Con moral, el partido dejó eventos y ánimo.
        let applied: u32 = (0..2).map(|t| with.emotion(t).events_applied()).sum();
        assert!(applied > 0, "semilla {seed}: sin eventos");

        let a = with.result().unwrap();
        let b = without.result().unwrap();
        let changed = (a.home_goals, a.away_goals, with.events().len())
            != (b.home_goals, b.away_goals, without.events().len());
        if changed {
            differences += 1;
        }
    }
    assert!(
        differences > 0,
        "la moral debe cambiar el desarrollo de algún partido con la misma semilla"
    );
}
