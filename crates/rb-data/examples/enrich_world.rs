//! Enriquece un mundo ya guardado con competiciones internacionales y presets.
//!
//! Uso:
//!   cargo run -p rb-data --example enrich_world -- [mundo.json] [salida.json]
//!
//! Por defecto lee `saves/world.json` y escribe en el mismo archivo. El proceso
//! es idempotente: correrlo dos veces no duplica competiciones.
//!
//! No se corre la pirámide acá: está pensada para un mundo de un solo país y sus
//! nombres genéricos ("Segunda División") pisarían ligas reales ya cargadas.
//!
//! Ejemplo:
//!   cargo run -p rb-data --example enrich_world -- saves/world.json saves/world.json

use rb_data::{international, presets, World};

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args
        .next()
        .unwrap_or_else(|| "saves/world.json".to_string());
    let output = args.next().unwrap_or_else(|| input.clone());

    let mut world = match World::load(&input) {
        Ok(world) => world,
        Err(error) => {
            eprintln!("No se pudo cargar {input}: {error}");
            std::process::exit(1);
        }
    };
    println!(
        "Mundo cargado: {} equipos · {} jugadores · {} competiciones",
        world.teams.len(),
        world.players.len(),
        world.competitions.len()
    );

    let international_report = international::build_international(&mut world);
    println!(
        "Selecciones: {} · Mundial {:?} · Continentales {} · Amistosos {:?}",
        international_report.teams.len(),
        international_report.world_cup,
        international_report.continental.len(),
        international_report.friendlies
    );
    for warning in &international_report.warnings {
        eprintln!("  aviso: {warning}");
    }

    let preset_report = presets::apply_all_presets(&mut world);
    for (key, id) in &preset_report.applied {
        println!("  preset {key}: competición {id}");
    }
    for (key, reason) in &preset_report.skipped {
        eprintln!("  preset {key} salteado: {reason}");
    }

    let problems = world.validate();
    if problems.is_empty() {
        println!("Validación: OK");
    } else {
        println!("Validación: {} problemas", problems.len());
        for problem in problems.iter().take(10) {
            eprintln!("  - {problem}");
        }
    }

    world.save(&output).expect("no se pudo guardar el mundo");
    println!(
        "Guardado en {output} · {} equipos · {} jugadores · {} competiciones",
        world.teams.len(),
        world.players.len(),
        world.competitions.len()
    );
}
