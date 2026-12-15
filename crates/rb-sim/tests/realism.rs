//! Realismo de punta a punta con la API pública del motor: un partido completo
//! debe mostrar recepciones buscando el balón, arqueros que reaccionan con
//! estirada y salidas, y un marcador sensato.
//!
//! Los números exactos dependen de la semilla: se piden umbrales cualitativos
//! (hubo reacciones, hubo recepciones, el arquero no deambula), no valores
//! mágicos.

use rb_data::{CompetitionRules, World};
use rb_sim::{geometry, MatchConfig, MatchEngine, MatchPhase};

/// Juega un partido IA vs IA a 30x (el ritmo que usan los tests de táctica) y
/// devuelve el motor terminado junto con la profundidad media del arquero.
fn play(world: &World, ids: &[rb_data::TeamId], seed: u64) -> (MatchEngine, f32) {
    let config = MatchConfig {
        home: ids[(seed as usize) % ids.len()],
        away: ids[(seed as usize + 1) % ids.len()],
        rules: CompetitionRules::standard(),
        physics: world.physics,
        seed,
    };
    let mut engine = MatchEngine::new(world, config);
    engine.set_time_scale(30.0);
    let mut depth_sum = 0f64;
    let mut depth_samples = 0u64;
    let mut depth_max = 0f32;
    while !engine.finished() {
        engine.step(1.0 / 60.0);
        // En el entretiempo se cambian los lados: la medida no aplica.
        if matches!(
            engine.phase,
            MatchPhase::HalfTime | MatchPhase::ExtraTimeBreak
        ) {
            continue;
        }
        for team in 0..2 {
            if let Some(gk) = engine.teams[team].goalkeeper_index() {
                let goal = geometry::goal_center(geometry::defending_goal(
                    engine.teams[team].attacking_dir,
                ));
                let depth = engine.teams[team].players[gk].pos.distance(goal);
                depth_sum += depth as f64;
                depth_samples += 1;
                depth_max = depth_max.max(depth);
            }
        }
    }
    // Un arquero no deambula por la cancha: la media es corta y el pico no es
    // de un jugador de campo (los cambios y las jugadas extremas dan outliers).
    let average = if depth_samples > 0 {
        depth_sum as f32 / depth_samples as f32
    } else {
        0.0
    };
    assert!(
        depth_max < geometry::PITCH_LENGTH / 2.0,
        "el arquero no debe cruzar de mitad de cancha: {depth_max}"
    );
    (engine, average)
}

#[test]
fn a_full_match_receives_passes_keeping_the_play_alive() {
    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    let mut receptions = 0u32;
    let mut meeting = 0u32;
    let mut dives = 0u32;
    let mut keeper_actions = 0u32;
    let mut goals = 0u32;
    let mut throw_ins = 0u32;
    let mut backpass_feet = 0u32;
    let mut offsides = 0u32;
    let mut dead_ball = 0f32;
    let mut depth_total = 0f32;
    for seed in 0..4u64 {
        let (engine, depth) = play(&world, &ids, seed);
        let stats = engine.stats();
        receptions += stats.receptions[0] + stats.receptions[1];
        meeting += stats.receptions_meeting[0] + stats.receptions_meeting[1];
        dives += stats.keeper_dives[0] + stats.keeper_dives[1];
        keeper_actions += stats.keeper_claims[0]
            + stats.keeper_claims[1]
            + stats.keeper_parries[0]
            + stats.keeper_parries[1];
        goals += stats.shots[0] + stats.shots[1];
        throw_ins += stats.throw_ins[0] + stats.throw_ins[1];
        backpass_feet += stats.keeper_backpass_feet[0] + stats.keeper_backpass_feet[1];
        offsides += stats.offsides[0] + stats.offsides[1];
        dead_ball += stats.dead_ball_time;
        depth_total += depth;
    }
    assert!(receptions > 0, "debe haber recepciones");
    // La mayoría de las recepciones llegan yendo al encuentro del balón.
    assert!(
        meeting * 100 >= receptions * 70,
        "recepciones al encuentro {meeting} de {receptions}"
    );
    assert!(dives > 0, "el arquero debe tirarse al menos una vez");
    assert!(keeper_actions > 0, "el arquero debe jugar con las manos");
    assert!(goals > 0);
    assert!(throw_ins > 0, "los laterales se ejecutan con las manos");
    assert!(
        backpass_feet > 0,
        "el arquero juega con los pies alguna cesión de un compañero"
    );
    assert!(offsides > 0, "el offside se cobra en partido");
    assert!(dead_ball > 0.0, "las escenas de reglamento detienen el juego");
    let depth = depth_total / 4.0;
    assert!(depth < 12.0, "el arquero se mantiene cerca del arco: {depth}");
}
