//! Métricas de ritmo del motor de partido.
//!
//! Uso: cargo run -p rb-sim --example rhythm_metrics -- [partidos] [time_scale]
//!
//! Simula N partidos IA vs IA con semillas fijas y resume acciones por minuto
//! (de juego y reales), goles y duración real del partido. Sirve para comparar
//! el ritmo percibido antes y después de tocar velocidades, tiempos de pelota
//! parada o el time_scale por defecto.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine};

fn main() {
    let mut args = std::env::args().skip(1);
    let n: u32 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let time_scale: f32 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(9.0);

    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    if ids.len() < 2 {
        eprintln!("el mundo de ejemplo necesita al menos 2 equipos");
        std::process::exit(1);
    }

    let mut goals = 0u32;
    let mut passes = 0u32;
    let mut shots = 0u32;
    let mut tackles = 0u32;
    let mut saves = 0u32;
    let mut recoveries = 0u32;
    let mut corners = 0u32;
    let mut fouls = 0u32;
    let mut play_minutes = 0f32;
    let mut real_seconds = 0f32;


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
        let stats = engine.stats();
        goals += result.home_goals as u32 + result.away_goals as u32;
        passes += stats.passes[0] + stats.passes[1];
        shots += stats.shots[0] + stats.shots[1];
        tackles += stats.tackle_attempts[0] + stats.tackle_attempts[1];
        saves += stats.saves[0] + stats.saves[1];
        recoveries += stats.recoveries[0] + stats.recoveries[1];
        corners += stats.corners[0] + stats.corners[1];
        fouls += stats.fouls[0] + stats.fouls[1];
        play_minutes += engine.clock.minute();
        // Tiempo real de simulación: reloj de juego / time_scale.
        real_seconds += engine.clock.elapsed / time_scale;
    }

    let nf = n.max(1) as f32;
    let actions = (passes + shots + tackles) as f32 / nf;
    let play_minutes = (play_minutes / nf).max(1.0);
    let real_minutes = (real_seconds / nf / 60.0).max(0.01);
    println!("Partidos: {} · time_scale: {}", n, time_scale);
    println!(
        "Goles/partido: {:.2} · goles cada 90': {:.2}",
        goals as f32 / nf,
        goals as f32 / nf
    );
    println!(
        "Acciones/partido (pases+tiros+quites): {:.0} · por minuto de juego: {:.2} · por minuto real: {:.2}",
        actions,
        actions / play_minutes,
        actions / real_minutes
    );
    println!(
        "Pases {:.0} · tiros {:.0} · quites intentados {:.0} · atajadas {:.0} · recuperaciones {:.0} · córners {:.0} · faltas {:.0}",
        passes as f32 / nf,
        shots as f32 / nf,
        tackles as f32 / nf,
        saves as f32 / nf,
        recoveries as f32 / nf,
        corners as f32 / nf,
        fouls as f32 / nf
    );
    println!(
        "Duración real media del partido: {:.0} s ({:.1} min) · minutos de juego: {:.0}",
        real_seconds / nf,
        real_minutes,
        play_minutes
    );

}
