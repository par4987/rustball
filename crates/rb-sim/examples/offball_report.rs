//! Reporte de la IA sin balón.
//!
//! Juega partidos IA vs IA y resume las métricas de `MatchStats::off_ball`
//! (opciones de pase, desmarques útiles, tercer hombre, coberturas,
//! intercepciones, offsides provocados/evitados, contra-presiones y goles).
//! Además compara la misma semilla con la plantilla del equipo 0 en habilidad
//! baja contra alta: así se ve el vínculo atributo -> comportamiento.
//!
//! Uso: `cargo run -p rb-sim --example offball_report --offline -- [partidos]`

use rb_data::{CompetitionRules, TeamId, World};
use rb_sim::offball::OffBallMetrics;
use rb_sim::{MatchConfig, MatchEngine};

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

/// Deja todos los atributos del equipo en un valor (1..99).
fn set_team_skill(engine: &mut MatchEngine, team: usize, value: u8) {
    for player in engine.teams[team].players.iter_mut() {
        player.attributes = rb_data::Attributes::default();
        player.attributes.adjust(value as i32 - 60);
    }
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

    // 1) Métricas agregadas de partidos normales.
    let mut total = OffBallMetrics::default();
    for seed in 0..matches {
        let mut engine = engine(&world, &ids, seed);
        engine.simulate_to_end();
        total.accumulate(engine.off_ball_metrics());
    }
    println!("== IA sin balón en {matches} partidos IA vs IA (equipo 0 / equipo 1) ==");
    println!("{}", total.summary());
    println!(
        "timing de corridas: equipo 0 {:.2} · equipo 1 {:.2} (1 = todas habilitadas)",
        total.run_timing_ratio(0),
        total.run_timing_ratio(1)
    );

    // 2) Misma semilla, misma escena: sólo cambia la habilidad del equipo 0.
    let compare = |skill: u8| -> OffBallMetrics {
        let mut sum = OffBallMetrics::default();
        for seed in 0..matches {
            let mut engine = engine(&world, &ids, seed);
            set_team_skill(&mut engine, 0, skill);
            engine.simulate_to_end();
            sum.accumulate(engine.off_ball_metrics());
        }
        sum
    };
    let weak = compare(25);
    let strong = compare(95);
    println!();
    println!("== Misma semilla, habilidad del equipo 0: baja (25) vs alta (95) ==");
    println!("{:<22} {:>10} {:>10}", "métrica", "baja", "alta");
    for (name, low, high) in [
        (
            "opciones de pase",
            weak.pass_options[0],
            strong.pass_options[0],
        ),
        (
            "desmarques útiles",
            weak.useful_runs[0],
            strong.useful_runs[0],
        ),
        (
            "tercer hombre",
            weak.third_man_options[0],
            strong.third_man_options[0],
        ),
        ("coberturas", weak.covers[0], strong.covers[0]),
        (
            "intercepciones",
            weak.interceptions[0],
            strong.interceptions[0],
        ),
        (
            "corridas habilitadas",
            weak.offsides_avoided[0],
            strong.offsides_avoided[0],
        ),
        (
            "corridas arriesgadas",
            weak.risky_runs[0],
            strong.risky_runs[0],
        ),
        (
            "contra-presiones",
            weak.counter_presses[0],
            strong.counter_presses[0],
        ),
    ] {
        println!("{name:<22} {low:>10} {high:>10}");
    }
    println!(
        "timing: baja {:.2} · alta {:.2}",
        weak.run_timing_ratio(0),
        strong.run_timing_ratio(0)
    );
}
