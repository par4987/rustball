//! Métricas del repliegue defensivo: qué tan abierto queda un equipo al
//! perder el balón y cuánto tarda en rearmar el bloque.
//!
//! Uso: cargo run -p rb-sim --example transition_report -- [partidos] [semilla]
//!
//! Simula los mismos partidos con presión baja, media y alta (la instrucción
//! decide si se repliega o se contra-presiona) y resume por modo:
//! jugadores fuera de posición tras la pérdida, tiempo de rearme, rearmes
//! fallidos y goles recibidos con la transición abierta.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine, PressingLevel, TransitionMetrics};

fn main() {
    let mut args = std::env::args().skip(1);
    let n: u32 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(12);
    let first_seed: u64 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);

    let world = World::sample();
    let ids: Vec<_> = world.teams.keys().copied().collect();
    if ids.len() < 2 {
        eprintln!("el mundo de ejemplo necesita al menos 2 equipos");
        std::process::exit(1);
    }

    let modes = [
        ("repliegue (presión baja)", PressingLevel::Low),
        ("equilibrio (presión media)", PressingLevel::Medium),
        ("contra-presión (presión alta)", PressingLevel::High),
    ];
    for (label, pressing) in modes {
        let mut totals = TransitionMetrics::default();
        let mut conceded = 0u32;
        for k in 0..n {
            let seed = first_seed + k as u64;
            let home = ids[(seed as usize) % ids.len()];
            let away = ids[(seed as usize + 1) % ids.len()];
            let config = MatchConfig {
                home,
                away,
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed,
            };
            let mut engine = MatchEngine::new(&world, config);
            engine.set_time_scale(9.0);
            for team in 0..2 {
                let mut instructions = engine.base_instructions(team);
                instructions.pressing = pressing;
                engine.set_instructions(team, instructions);
            }
            engine.simulate_to_end();
            let metrics = engine.stats().defensive_transitions;
            totals.accumulate(&metrics[0]);
            totals.accumulate(&metrics[1]);
            let result = engine.result().unwrap_or_default();
            conceded += result.home_goals as u32 + result.away_goals as u32;
        }
        let nf = n.max(1) as f32;
        println!("== {label} ==");
        println!("Pérdidas medidas: {:.1}/partido", totals.losses as f32 / nf);
        println!(
            "Jugadores fuera de posición al perder: {:.2} (máx {})",
            totals.average_out_of_position(),
            totals.max_out_of_position
        );
        println!(
            "Jugadores adelantados respecto del balón al perder: {:.2} (máx {})",
            totals.average_ahead_of_ball(),
            totals.max_ahead_of_ball
        );
        println!(
            "Rearmes a tiempo: {} · fuera de ventana: {} (de esos, tardíos: {} · abandonados: {})",
            totals.rearmed,
            totals.failed_rearms,
            totals.late_rearms,
            totals.abandoned_rearms
        );
        println!(
            "Tiempo medio de rearme: {:.2} s (tardío: {:.2} s) · éxito: {:.1}%",
            totals.average_rearm_seconds(),
            totals.average_late_rearm_seconds(),
            totals.rearm_success_rate() * 100.0
        );
        println!(
            "Contra-presiones: {:.1}/partido · goles recibidos en contraataque: {:.2}/partido",
            totals.counter_presses as f32 / nf,
            totals.counter_goals_conceded as f32 / nf
        );
        println!("Goles recibidos en total: {:.2}/partido", conceded as f32 / nf);
    }
}
