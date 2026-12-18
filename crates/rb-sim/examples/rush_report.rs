//! Reporte corto del modo reducido (Rush/Rematch): arma un 4v4, juega un
//! partido completo IA vs IA y muestra el marcador y las métricas de juego.
//!
//! Uso: `cargo run -p rb-sim --example rush_report --offline`

use rb_data::World;
use rb_sim::{MatchConfig, MatchEngine, MatchFormat};

fn main() {
    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    let format = MatchFormat::rush();
    let mut engine = MatchConfig::friendly(&world, ids[0], ids[1], 7)
        .with_format(format)
        .engine(&world);
    println!(
        "Formato {} · cancha {:.1}x{:.1} m · {} jugadores por lado",
        format.label(),
        engine.pitch.length,
        engine.pitch.width,
        engine.teams[0].on_pitch_indices().len()
    );
    println!(
        "Reglas: offside {} · reinicios rápidos {} · barrera {} · tiro libre directo {}",
        if engine.modifiers().offside_enabled {
            "sí"
        } else {
            "no"
        },
        engine.format.quick_restarts(),
        engine.format.wall_enabled(),
        engine.format.direct_free_kicks()
    );
    engine.set_time_scale(30.0);
    let mut steps = 0u32;
    while !engine.finished() && steps < 300_000 {
        engine.step(1.0 / 60.0);
        steps += 1;
    }
    let score = engine.result().expect("partido terminado");
    let stats = engine.stats();
    println!(
        "Marcador: {} {} - {} {} ({} pasos)",
        engine.teams[0].short_name,
        score.home_goals,
        score.away_goals,
        engine.teams[1].short_name,
        steps
    );
    println!(
        "Remates {} | al arco {} | pases {} | atajadas {} | córners {} | faltas {} | offsides {}",
        stats.shots[0] + stats.shots[1],
        stats.shots_on_target[0] + stats.shots_on_target[1],
        stats.passes[0] + stats.passes[1],
        stats.saves[0] + stats.saves[1],
        stats.corners[0] + stats.corners[1],
        stats.fouls[0] + stats.fouls[1],
        stats.offsides[0] + stats.offsides[1],
    );
    let possession = stats.possession_percent();
    println!(
        "Posesión {:.0}% - {:.0}% · arqueros: {} atajadas con las manos",
        possession[0],
        possession[1],
        stats.keeper_hand_saves[0] + stats.keeper_hand_saves[1],
    );
    // El 11v11 sigue igual: misma semilla, cancha reglamentaria.
    let eleven: MatchEngine = MatchConfig::friendly(&world, ids[0], ids[1], 7)
        .with_format(MatchFormat::default())
        .engine(&world);
    println!(
        "11v11: cancha {:.0}x{:.0} m · {} jugadores por lado · formato {:?}",
        eleven.pitch.length,
        eleven.pitch.width,
        eleven.teams[0].on_pitch_indices().len(),
        eleven.format
    );
}
