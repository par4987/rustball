//! Mide el costo de cargar un mundo grande por fases.

use std::time::Instant;

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "saves/world.json".to_string());

    let start = Instant::now();
    let text = std::fs::read_to_string(&path).expect("leer mundo");
    println!("leer archivo: {:?} ({} MB)", start.elapsed(), text.len() / 1_000_000);

    let start = Instant::now();
    let json = rb_core::json::parse(&text).expect("parsear JSON");
    println!("parsear JSON: {:?}", start.elapsed());

    let start = Instant::now();
    let world = rb_data::World::from_json(&json).expect("construir mundo");
    println!("construir mundo: {:?}", start.elapsed());

    println!(
        "resultado: {} equipos · {} jugadores · {} competiciones",
        world.teams.len(),
        world.players.len(),
        world.competitions.len()
    );
}
