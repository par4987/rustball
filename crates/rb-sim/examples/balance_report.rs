//! Reporte de balance del motor de partido.
//!
//! Uso: cargo run -p rb-sim --example balance_report -- [partidos] [velocidad]
//!
//! Simula N partidos entre equipos del mundo de ejemplo y resume goles,
//! tiros, posesión, tarjetas, faltas, lesiones, penales y cambios para
//! detectar desbalances al tunear el motor.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine, MatchEventKind};

fn main() {
    let mut args = std::env::args().skip(1);
    let n: u32 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(30);
    let time_scale: f32 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(9.0);

    let world = World::sample();
    let ids: Vec<_> = world.teams.keys().copied().collect();
    if ids.len() < 2 {
        eprintln!("el mundo de ejemplo necesita al menos 2 equipos");
        std::process::exit(1);
    }

    let mut goals = [0u32; 2];
    let mut shots = [0u32; 2];
    let mut saves = 0u32;
    let mut cards = 0u32;
    let mut reds = 0u32;
    let mut fouls = 0u32;
    let mut injuries = 0u32;
    let mut penalties = 0u32;
    let mut subs = 0u32;
    let mut possession = [0f32; 2];
    let mut draws = 0u32;
    let mut wins_home = 0u32;
    let mut wins_away = 0u32;

    for seed in 0..n as u64 {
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
        engine.set_time_scale(time_scale);
        engine.simulate_to_end();
        let result = engine.result().unwrap_or_default();
        goals[0] += result.home_goals as u32;
        goals[1] += result.away_goals as u32;
        match result.home_goals.cmp(&result.away_goals) {
            std::cmp::Ordering::Greater => wins_home += 1,
            std::cmp::Ordering::Less => wins_away += 1,
            std::cmp::Ordering::Equal => draws += 1,
        }
        let stats = engine.stats();
        shots[0] += stats.shots[0];
        shots[1] += stats.shots[1];
        saves += stats.saves[0] + stats.saves[1];
        cards += stats.yellow_cards[0] + stats.yellow_cards[1];
        reds += stats.red_cards[0] + stats.red_cards[1];
        fouls += stats.fouls[0] + stats.fouls[1];
        injuries += stats.injuries[0] + stats.injuries[1];
        penalties += stats.penalties_awarded[0] + stats.penalties_awarded[1];
        subs += engine.teams[0].subs_used as u32 + engine.teams[1].subs_used as u32;
        let percent = stats.possession_percent();
        possession[0] += percent[0];
        possession[1] += percent[1];
        let _ = MatchEventKind::Goal {
            team: home,
            scorer: None,
            own_goal: false,
        };
    }

    let n = n.max(1) as f32;
    println!("Partidos: {}", n as u32);
    println!(
        "Goles/partido: {:.2} (local {:.2}, visitante {:.2})",
        (goals[0] + goals[1]) as f32 / n,
        goals[0] as f32 / n,
        goals[1] as f32 / n
    );
    println!(
        "Resultados: {} victorias locales · {} visitantes · {} empates",
        wins_home, wins_away, draws
    );
    println!(
        "Tiros/partido: {:.1} (local {:.1}, visitante {:.1}) · atajadas {:.1}",
        (shots[0] + shots[1]) as f32 / n,
        shots[0] as f32 / n,
        shots[1] as f32 / n,
        saves as f32 / n
    );
    println!(
        "Posesión media: {:.1}% / {:.1}%",
        possession[0] / n,
        possession[1] / n
    );
    println!(
        "Faltas {:.1} · amarillas {:.2} · rojas {:.2} · lesiones {:.2} · penales {:.2} · cambios {:.2}",
        fouls as f32 / n,
        cards as f32 / n,
        reds as f32 / n,
        injuries as f32 / n,
        penalties as f32 / n,
        subs as f32 / n
    );

    // Alertas de balance (rangos esperados para un partido de fútbol).
    let per_match_goals = (goals[0] + goals[1]) as f32 / n;
    if !(1.5..=5.0).contains(&per_match_goals) {
        println!("⚠ goles/partido fuera de rango esperado (1.5..5.0)");
    }
    if (possession[0] - possession[1]).abs() / n > 20.0 {
        println!("⚠ posesión muy despareja");
    }
    if penalties as f32 / n > 1.0 {
        println!("⚠ demasiados penales por partido");
    }
}
