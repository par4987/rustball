//! Reporte de métricas de posicionamiento por situación.
//!
//! Juega un partido con un equipo "humano" (el motor aplica la forma por
//! situación) y agrega, para cada situación detectada: distancia media entre
//! líneas, largo/ancho del bloque, jugadores fuera de puesto y opciones de
//! pase. Sirve para comparar el antes/después de una jugada sin mirar el
//! marcador.
//!
//! Uso: `cargo run -p rb-sim --example positioning_report --offline`

use std::collections::BTreeMap;

use rb_data::World;
use rb_sim::{geometry, positioning, MatchConfig, MatchEngine};
use rb_sim::positioning::Situation;

fn main() {
    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    let config = MatchConfig::friendly(&world, ids[0], ids[1], 7);
    let mut engine = MatchEngine::new(&world, config);
    engine.set_time_scale(12.0);
    engine.set_human_team(Some(0));

    #[derive(Default, Clone)]
    struct Aggregate {
        samples: u32,
        defence_to_midfield: f32,
        midfield_to_attack: f32,
        team_length: f32,
        team_width: f32,
        out_of_position: f32,
        pass_options: f32,
    }
    let mut report: BTreeMap<&'static str, Aggregate> = BTreeMap::new();

    let mut steps = 0u32;
    while !engine.finished() && steps < 60 * 60 * 4 {
        engine.step(1.0 / 60.0);
        steps += 1;
        if !steps.is_multiple_of(10) {
            continue;
        }
        for team in 0..2 {
            let situation = engine.situation_for(team, engine.ball.owner.map(|o| o.team) == Some(team));
            let metrics = positioning::team_line_metrics(&engine.teams[team]);
            let out = positioning::players_out_of_position(&engine.teams[team], 14.0) as f32;
            let carrier = engine.teams[team]
                .on_pitch_indices()
                .into_iter()
                .min_by(|a, b| {
                    engine.teams[team].players[*a]
                        .pos
                        .distance_sq(engine.ball.pos)
                        .partial_cmp(&engine.teams[team].players[*b].pos.distance_sq(engine.ball.pos))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            let options = carrier
                .map(|c| positioning::pass_options(&engine.teams[team], &engine.teams[1 - team], c, 30.0))
                .unwrap_or(0) as f32;
            let entry = report.entry(situation.label()).or_default();
            entry.samples += 1;
            entry.defence_to_midfield += metrics.defence_to_midfield;
            entry.midfield_to_attack += metrics.midfield_to_attack;
            entry.team_length += metrics.team_length;
            entry.team_width += metrics.team_width;
            entry.out_of_position += out;
            entry.pass_options += options;
        }
    }

    println!(
        "Partido {} vs {} · {} pasos · cancha {:.0}x{:.0} m",
        engine.teams[0].name,
        engine.teams[1].name,
        steps,
        geometry::PITCH_LENGTH,
        geometry::PITCH_WIDTH
    );
    println!(
        "{:<24} {:>7} {:>10} {:>10} {:>9} {:>8} {:>10} {:>9}",
        "situación", "muestras", "def-medio", "medio-ata", "largo", "ancho", "fuera pto", "opciones"
    );
    for (name, a) in &report {
        let n = a.samples as f32;
        println!(
            "{:<24} {:>7} {:>10.1} {:>10.1} {:>9.1} {:>8.1} {:>10.2} {:>9.2}",
            name,
            a.samples,
            a.defence_to_midfield / n,
            a.midfield_to_attack / n,
            a.team_length / n,
            a.team_width / n,
            a.out_of_position / n,
            a.pass_options / n
        );
    }
    // Referencia de las situaciones que el reporte puede no haber visto en un
    // partido corto: se listan para que la tabla sea completa.
    for situation in [
        Situation::Kickoff,
        Situation::OrganisedAttack,
        Situation::CounterAttack,
        Situation::OrganisedDefence,
        Situation::DeepDefence,
        Situation::OwnGoalKick,
        Situation::RivalGoalKick,
        Situation::OwnFreeKick,
        Situation::RivalFreeKick,
        Situation::OwnCorner,
        Situation::RivalCorner,
        Situation::OwnThrowIn,
        Situation::RivalThrowIn,
        Situation::Penalty,
    ] {
        if !report.contains_key(situation.label()) {
            println!("{:<24} {:>7}", situation.label(), 0);
        }
    }
}
