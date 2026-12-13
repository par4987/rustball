//! Reporte de física del balón y disputa por la posesión.
//!
//! Uso: cargo run -p rb-sim --example physics_report -- [partidos] [semilla_inicial]
//!
//! Simula N partidos con semillas fijas y resume métricas para comparar
//! antes/después de tocar la física, el movimiento o la IA:
//!
//! - altura máxima del balón y tiempo en el aire (juego aéreo real),
//! - pérdidas de posesión bajo presión y cuánto se aguanta la pelota,
//! - quites ganados, faltas y tarjetas por partido,
//! - goles y remates por partido (para vigilar que el balance no se rompa).

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine, PlayerRef};

fn main() {
    let mut args = std::env::args().skip(1);
    let n: u32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(20);
    let first_seed: u64 = args.next().and_then(|v| v.parse().ok()).unwrap_or(0);

    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    if ids.len() < 2 {
        eprintln!("el mundo de ejemplo necesita al menos 2 equipos");
        std::process::exit(1);
    }

    let dt = 1.0 / 60.0;
    let mut max_height = 0f32;
    let mut airborne_share = 0f32;
    let mut high_share = 0f32;
    let mut pressure_losses = 0f32;
    let mut pressure_seconds = 0f32;
    let mut kept_under_pressure = 0f32;
    let mut fouls = 0f32;
    let mut tackles = 0f32;
    let mut cards = 0f32;
    let mut goals = 0f32;
    let mut shots = 0f32;
    let mut aerial_goals = 0f32;
    let mut played = 0u32;

    for seed in first_seed..first_seed + n as u64 {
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

        let mut steps = 0u32;
        let mut airborne_steps = 0u32;
        let mut high_steps = 0u32;
        let mut match_max_height = 0f32;
        let mut match_pressure_seconds = 0f32;
        let mut match_pressure_losses = 0u32;
        let mut match_pressure_kept = 0u32;
        let mut match_aerial_goals = 0u32;

        let mut owner: Option<PlayerRef> = engine.ball.owner;
        let mut pressure_time = 0f32;
        let mut event_cursor = 0usize;
        // Ventana de 1.5 s para saber si un gol llegó tras un balón aéreo.
        let mut recent_heights: std::collections::VecDeque<f32> = std::collections::VecDeque::new();

        while !engine.finished() {
            // Presión sobre el que lleva la pelota antes de avanzar el paso.
            let pressured_before = owner
                .map(|o| {
                    let pos = engine.teams[o.team].players[o.player].pos;
                    let rival = engine.teams[1 - o.team]
                        .players
                        .iter()
                        .filter(|p| p.on_pitch && !p.sent_off)
                        .map(|p| p.pos.distance(pos))
                        .fold(f32::INFINITY, f32::min);
                    rival <= 2.5
                })
                .unwrap_or(false);
            engine.step(dt);
            steps += 1;
            match_max_height = match_max_height.max(engine.ball.height);
            recent_heights.push_back(engine.ball.height);
            if recent_heights.len() > 90 {
                recent_heights.pop_front();
            }
            let recent_max_height = recent_heights.iter().copied().fold(0.0, f32::max);
            while event_cursor < engine.events().len() {
                if matches!(engine.events()[event_cursor].kind, rb_sim::MatchEventKind::Goal { .. })
                    && recent_max_height > 1.0
                {
                    match_aerial_goals += 1;
                }
                event_cursor += 1;
            }
            if engine.ball.height > 0.05 {
                airborne_steps += 1;
            }
            if engine.ball.height > 1.0 {
                high_steps += 1;
            }

            // Desenlace de la posesión anterior.
            let now: Option<PlayerRef> = engine.ball.owner;
            if let Some(o) = owner {
                if now != Some(o) {
                    let kicked = engine.ball.last_touch == Some(o) && engine.ball.speed() > 3.0;
                    let same_team = now.map(|n| n.team == o.team).unwrap_or(false);
                    if pressured_before {
                        if same_team || kicked {
                            match_pressure_kept += 1;
                        } else {
                            match_pressure_losses += 1;
                        }
                    }
                }
            }
            // Tiempo de posesión con un rival encima.
            let pressured_after = now
                .map(|o| {
                    let pos = engine.teams[o.team].players[o.player].pos;
                    let rival = engine.teams[1 - o.team]
                        .players
                        .iter()
                        .filter(|p| p.on_pitch && !p.sent_off)
                        .map(|p| p.pos.distance(pos))
                        .fold(f32::INFINITY, f32::min);
                    rival <= 2.5
                })
                .unwrap_or(false);
            if pressured_after {
                pressure_time += dt;
            } else if pressure_time > 0.0 {
                match_pressure_seconds += pressure_time;
                pressure_time = 0.0;
            }
            owner = now;
        }

        let stats = engine.stats();
        max_height += match_max_height;
        airborne_share += airborne_steps as f32 / steps.max(1) as f32;
        high_share += high_steps as f32 / steps.max(1) as f32;
        pressure_seconds += match_pressure_seconds;
        kept_under_pressure += match_pressure_kept as f32;
        pressure_losses += match_pressure_losses as f32;
        fouls += (stats.fouls[0] + stats.fouls[1]) as f32;
        tackles += (stats.tackles[0] + stats.tackles[1]) as f32;
        cards += (stats.yellow_cards[0]
            + stats.yellow_cards[1]
            + stats.red_cards[0]
            + stats.red_cards[1]) as f32;
        let score = engine.result().unwrap_or_default();
        goals += (score.home_goals + score.away_goals) as f32;
        shots += (stats.shots[0] + stats.shots[1]) as f32;
        aerial_goals += match_aerial_goals as f32;
        played += 1;
    }

    let n = played.max(1) as f32;
    println!("Partidos: {played} · semillas {first_seed}..{}", first_seed + played as u64);
    println!(
        "Balón: altura máx {:.2} m · tiempo en el aire {:.1}% · tiempo sobre 1 m {:.1}%",
        max_height / n,
        airborne_share / n * 100.0,
        high_share / n * 100.0
    );
    println!(
        "Posesión bajo presión: {:.1} s/partido con un rival encima · pérdidas {:.1}/partido · retenidas o descargadas {:.1}/partido",
        pressure_seconds / n,
        pressure_losses / n,
        kept_under_pressure / n
    );
    println!(
        "Quites ganados/partido: {:.1} · faltas/partido: {:.2} · tarjetas/partido: {:.2}",
        tackles / n,
        fouls / n,
        cards / n
    );
    println!(
        "Goles/partido: {:.2} · remates/partido: {:.1} · goles tras balón aéreo: {:.2}",
        goals / n,
        shots / n,
        aerial_goals / n
    );
}
