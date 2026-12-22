//! Reporte de la ola 5 del motor: coordinación de líneas, juego aéreo, cesiones
//! al arquero y color del árbitro.
//!
//! Uso: cargo run -p rb-sim --offline --example wave5_report -- [partidos]
//!
//! Simula partidos completos con semillas fijas y resume:
//! - **líneas**: altura media de la línea defensiva, brecha línea-balón y largo
//!   del equipo (delantero más adelantado menos defensor más atrasado);
//! - **offside**: offsides cobrados y posiciones adelantadas al toque;
//! - **juego aéreo**: duelos, cabezazos, bajadas de pecho y cabezazos ganados;
//! - **arquero**: cesiones jugadas con pie/pecho/cabeza, infracciones y
//!   bloqueos con el cuerpo;
//! - **árbitro**: camiseta elegida y contraste ΔE00 mínimo contra los cuatro
//!   kits reales del partido.
//!
//! Sirve para comparar antes/después de tocar la IA o el reglamento sin mirar
//! el partido: los números son deterministas para la misma semilla.

use rb_data::{CompetitionRules, World};
use rb_sim::{kits, positioning, MatchConfig, MatchEngine};

fn main() {
    let n: u32 = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(2);
    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    if ids.len() < 2 {
        eprintln!("el mundo de ejemplo necesita al menos 2 equipos");
        std::process::exit(1);
    }

    let dt = 1.0 / 60.0;
    let time_scale = 9.0;
    let mut line_sum = [0.0f32; 2];
    let mut gap_sum = [0.0f32; 2];
    let mut length_sum = [0.0f32; 2];
    let mut samples = [0u32; 2];
    let mut offsides = [0u32; 2];
    let mut offside_positions = [0u32; 2];
    let mut aerial_duels = [0u32; 2];
    let mut aerial_won = [0u32; 2];
    let mut aerial_lost = [0u32; 2];
    let mut headers = [0u32; 2];
    let mut chest = [0u32; 2];
    let mut backpass_feet = [0u32; 2];
    let mut backpass_chest = [0u32; 2];
    let mut backpass_head = [0u32; 2];
    let mut backpass_offences = [0u32; 2];
    let mut body_blocks = [0u32; 2];
    let mut worst_referee = f32::INFINITY;
    let mut worst_referee_case = String::new();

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
        // Árbitro: quinto color contra los cuatro kits reales del partido.
        let on_pitch = engine.on_pitch_kit_colors();
        let shirt = engine.referee_kit_color();
        let contrast = kits::referee_contrast(shirt, &on_pitch);
        if contrast < worst_referee {
            worst_referee = contrast;
            worst_referee_case = format!(
                "{} vs {}: árbitro {} contra {:?}",
                world.teams[&home].name,
                world.teams[&away].name,
                shirt.to_hex(),
                on_pitch.iter().map(|c| c.to_hex()).collect::<Vec<_>>()
            );
        }
        let mut step = 0u32;
        while !engine.finished() {
            engine.step(dt);
            step += 1;
            if !step.is_multiple_of(60) {
                continue;
            }
            for team in 0..2 {
                let metrics = positioning::team_line_metrics(&engine.teams[team]);
                line_sum[team] += metrics.defensive_line;
                let dir = engine.teams[team].attacking_dir;
                let ball_advance = (engine.ball.pos.x - rb_sim::geometry::CENTER.x) * dir;
                gap_sum[team] += metrics.defensive_line - ball_advance;
                length_sum[team] += metrics.team_length;
                samples[team] += 1;
            }
        }
        let stats = engine.stats();
        for team in 0..2 {
            offsides[team] += stats.offsides[team];
            offside_positions[team] += stats.offside_positions_at_kick[team];
            aerial_duels[team] += stats.aerial_duels[team];
            aerial_won[team] += stats.aerial_won[team];
            aerial_lost[team] += stats.aerial_lost[team];
            headers[team] += stats.headers[team];
            chest[team] += stats.chest_controls[team];
            backpass_feet[team] += stats.keeper_backpass_feet[team];
            backpass_chest[team] += stats.keeper_backpass_chest[team];
            backpass_head[team] += stats.keeper_backpass_head[team];
            backpass_offences[team] += stats.keeper_backpass_offences[team];
            body_blocks[team] += stats.keeper_body_blocks[team];
        }
    }

    println!("Partidos: {n}");
    for team in 0..2 {
        let s = samples[team].max(1) as f32;
        let side = if team == 0 { "local" } else { "visitante" };
        println!("{side}:");
        println!(
            "  línea defensiva media: {:+.1} m del centro · brecha línea-balón: {:.1} m · largo del equipo: {:.1} m",
            line_sum[team] / s,
            gap_sum[team] / s,
            length_sum[team] / s
        );
        println!(
            "  offsides: {} · posiciones adelantadas al toque: {}",
            offsides[team], offside_positions[team]
        );
        println!(
            "  aéreo: disputados {} · ganados {} · perdidos {} · cabezazos {} · bajadas de pecho {}",
            aerial_duels[team], aerial_won[team], aerial_lost[team], headers[team], chest[team]
        );
        println!(
            "  arquero: cesiones pie {} / pecho {} / cabeza {} · infracciones {} · bloqueos con el cuerpo {}",
            backpass_feet[team],
            backpass_chest[team],
            backpass_head[team],
            backpass_offences[team],
            body_blocks[team]
        );
    }
    println!(
        "Árbitro: peor contraste ΔE00 {:.1} ({})",
        worst_referee, worst_referee_case
    );
}
