//! Métricas de reglas del motor de partido.
//!
//! Uso: cargo run -p rb-sim --example rules_metrics -- [partidos] [semilla_inicial]
//!
//! Simula N partidos IA vs IA con semillas consecutivas y resume goles,
//! offsides, manos, penales, tarjetas y jugadas anuladas para comparar antes y
//! después de tocar las reglas.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine, MatchEventKind};

fn main() {
    let mut args = std::env::args().skip(1);
    let n: u32 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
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

    let mut goals = 0u32;
    let mut offsides = 0u32;
    let mut handballs = 0u32;
    let mut penalties = 0u32;
    let mut yellows = 0u32;
    let mut reds = 0u32;
    let mut disallowed = 0u32;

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
        engine.simulate_to_end();
        let result = engine.result().unwrap_or_default();
        goals += result.home_goals as u32 + result.away_goals as u32;
        let stats = engine.stats();
        offsides += stats.offsides[0] + stats.offsides[1];
        yellows += stats.yellow_cards[0] + stats.yellow_cards[1];
        reds += stats.red_cards[0] + stats.red_cards[1];
        for event in engine.events() {
            match event.kind {
                MatchEventKind::Handball { .. } => handballs += 1,
                MatchEventKind::PenaltyAwarded { .. } => penalties += 1,
                MatchEventKind::GoalDisallowed { .. } => disallowed += 1,
                _ => {}
            }
        }
    }

    let nf = n.max(1) as f32;
    println!("Partidos: {n}");
    println!("Goles/partido: {:.2}", goals as f32 / nf);
    println!("Offsides/partido: {:.2}", offsides as f32 / nf);
    println!("Manos/partido: {:.2}", handballs as f32 / nf);
    println!("Penales/partido: {:.2}", penalties as f32 / nf);
    println!("Amarillas/partido: {:.2}", yellows as f32 / nf);
    println!("Rojas/partido: {:.2}", reds as f32 / nf);
    println!("Goles anulados/partido: {:.2}", disallowed as f32 / nf);
}
