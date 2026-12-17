//! Reporte de la capa espacial del motor.
//!
//! Juega partidos IA vs IA y resume las métricas nuevas de `MatchStats`
//! (pases bombeados, pases a la corrida, coberturas corporales, faltas por
//! carga por la espalda, lecturas balísticas del arquero) junto con las
//! clásicas (goles, remates, atajadas, offsides, precisión de pase). Además
//! imprime una foto determinista de los modelos puros: sombra de carril,
//! apoyo vs ruptura, lectura balística y barrera.
//!
//! Uso: `cargo run -p rb-sim --example spatial_report --offline -- [partidos]`

use rb_core::math::Vec2;
use rb_data::{CompetitionRules, TeamId, World};
use rb_sim::spatial::{
    self, DefenderShadow, FirstTouchInput, PitchControl, PlayerMotion, SupportBreakInput,
};
use rb_sim::{MatchBall, MatchConfig, MatchEngine};

fn engine(world: &World, ids: &[TeamId], seed: u64) -> MatchEngine {
    let config = MatchConfig {
        home: ids[0],
        away: ids[1],
        rules: CompetitionRules::standard(),
        physics: world.physics,
        seed,
    };
    let mut engine = MatchEngine::new(world, config);
    // Reloj comprimido: el reporte corre en segundos, no en minutos.
    engine.set_time_scale(120.0);
    engine
}

fn main() {
    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    if ids.len() < 2 {
        eprintln!("el mundo de ejemplo necesita al menos 2 equipos");
        return;
    }
    let matches: u64 = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(6);

    let mut totals = [0u64; 14];
    for seed in 0..matches {
        let mut engine = engine(&world, &ids, seed);
        engine.simulate_to_end();
        let stats = engine.stats();
        let goals = stats.off_ball.goals[0] as u64 + stats.off_ball.goals[1] as u64;
        let shots = stats.shots[0] as u64 + stats.shots[1] as u64;
        let saves = stats.saves[0] as u64 + stats.saves[1] as u64;
        let offsides = stats.offsides[0] as u64 + stats.offsides[1] as u64;
        let passes = stats.passes[0] as u64 + stats.passes[1] as u64;
        let completed = stats.passes_completed[0] as u64 + stats.passes_completed[1] as u64;
        let values = [
            goals,
            shots,
            saves,
            offsides,
            passes,
            completed,
            stats.lob_passes[0] as u64 + stats.lob_passes[1] as u64,
            stats.lead_passes[0] as u64 + stats.lead_passes[1] as u64,
            stats.shield_holds[0] as u64 + stats.shield_holds[1] as u64,
            stats.shield_fouls[0] as u64 + stats.shield_fouls[1] as u64,
            stats.ballistic_reads[0] as u64 + stats.ballistic_reads[1] as u64,
            stats.keeper_dives[0] as u64 + stats.keeper_dives[1] as u64,
            stats.off_ball.interceptions[0] as u64 + stats.off_ball.interceptions[1] as u64,
            stats.off_ball.useful_runs[0] as u64 + stats.off_ball.useful_runs[1] as u64,
        ];
        for (total, value) in totals.iter_mut().zip(values) {
            *total += value;
        }
    }

    println!("== Capa espacial en {matches} partidos IA vs IA (los dos equipos) ==");
    for (name, value) in [
        ("goles", totals[0]),
        ("remates", totals[1]),
        ("atajadas", totals[2]),
        ("offsides", totals[3]),
        ("pases", totals[4]),
        ("pases completados", totals[5]),
        ("pases bombeados (sombra)", totals[6]),
        ("pases a la corrida", totals[7]),
        ("coberturas corporales", totals[8]),
        ("faltas por carga de espalda", totals[9]),
        ("lecturas balísticas", totals[10]),
        ("estiradas del arquero", totals[11]),
        ("intercepciones", totals[12]),
        ("desmarques útiles", totals[13]),
    ] {
        println!("{name:<28} {value:>8}");
    }
    if totals[4] > 0 {
        println!(
            "precisión de pase agregada: {:.1}%",
            totals[5] as f32 / totals[4] as f32 * 100.0
        );
    }

    // -- Foto determinista de los modelos puros ---------------------------
    println!();
    println!("== Modelos puros (determinista) ==");
    let passer = Vec2::new(40.0, 34.0);
    let receiver = Vec2::new(70.0, 34.0);
    let blocker = DefenderShadow::new(Vec2::new(47.0, 34.0), Vec2::new(-2.0, 0.0), 7.5, 0.25);
    let open = spatial::pass_lane_openness(passer, receiver, 18.0, &[]);
    let shadowed = spatial::pass_lane_openness(passer, receiver, 18.0, &[blocker]);
    println!("sombra de carril: libre {open:.2} · con defensor {shadowed:.2}");
    println!(
        "elevación: {:?} (bloqueador cerca del pasador)",
        spatial::pass_lift(shadowed, Some(0.25), 30.0)
    );

    for (label, possession, long_ball) in [
        ("posesión", 0.9, 0.2),
        ("contraataque", 0.1, 0.9),
    ] {
        let decision = spatial::support_or_break(&SupportBreakInput {
            carrier_pressure: 2.5,
            space_behind_line: 12.0,
            central_lateral_gap: -7.0,
            possession_bias: possession,
            long_ball_bias: long_ball,
            run_frequency: 0.8,
            role_attacker: true,
            ..SupportBreakInput::default()
        });
        println!(
            "{label}: {} (apoyo {:.2} / ruptura {:.2}) -> {:?}",
            decision.choice.label(),
            decision.support_score,
            decision.break_score,
            decision.target
        );
    }

    let mut ball = MatchBall::new();
    ball.pos = Vec2::new(80.0, 34.0);
    ball.velocity = Vec2::new(-26.0, 1.5);
    ball.height = 0.6;
    ball.spin = 16.0;
    if let Some(read) = spatial::read_shot(
        &ball,
        Vec2::new(2.0, 34.0),
        0.0,
        34.0,
        &world.physics,
    ) {
        println!(
            "lectura balística: cruce y {:.2} m a {:.2} s (arquero a {:.2} m) · ¿al arco? {}",
            read.cross_y, read.time, read.closest_distance, read.on_target
        );
    }

    let goal = Vec2::new(0.0, 34.0);
    let near_post = Vec2::new(0.0, 34.0 + 3.66);
    let wall = spatial::defensive_wall(Vec2::new(25.0, 40.0), goal, near_post, 3);
    println!("barrera (3): {wall:?}");
    let keeper = spatial::keeper_bisector(
        Vec2::new(25.0, 40.0),
        goal,
        near_post,
        Vec2::new(0.0, 30.34),
        2.0,
    );
    println!("arquero en bisectriz: {keeper:?}");

    let motion = [
        (PlayerMotion::new(Vec2::new(40.0, 34.0), Vec2::ZERO, 7.5, 0.2), 0),
        (PlayerMotion::new(Vec2::new(65.0, 34.0), Vec2::ZERO, 7.5, 0.2), 1),
    ];
    let control = PitchControl::compute(&motion);
    let point = Vec2::new(52.5, 34.0);
    println!(
        "control espacial en el medio: local {:.2} · rival {:.2}",
        control.control(point, 0),
        control.control(point, 1)
    );

    let touch = spatial::first_touch(&FirstTouchInput {
        incoming_speed: 22.0,
        height: 1.4,
        angle_to_torso: 1.2,
        mode: spatial::TouchMode::OrientedRun,
        ..FirstTouchInput::default()
    });
    println!(
        "primer toque en carrera: keep {:.2} · error {:.2} · avance {:.2} m",
        touch.keep, touch.error, touch.forward_gain
    );
}
