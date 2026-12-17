//! Mide el costo del mundo de ejemplo: construcción, JSON, pirámide y cierre de
//! temporada. Sirve para comparar antes/después al ampliar el contenido.
//!
//! Uso:
//!   cargo run -p rb-data --release --example world_timing
//!
//! Cada bloque corre varias veces y se queda con el mínimo (el ruido de la
//! máquina sólo puede empeorar una medición, nunca mejorarla). El cierre de
//! temporada usa `PlayerLifecycle::advance_season` sobre el mundo completo:
//! desarrollo, retiros y cantera de todos los clubes.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use rb_data::lifecycle::{LifecycleConfig, PlayerLifecycle};
use rb_data::pyramid::build_pyramid;
use rb_data::World;

const BUILDS: usize = 5;
const SEASONS: usize = 3;

fn best(runs: usize, mut task: impl FnMut()) -> Duration {
    let mut best = Duration::MAX;
    for _ in 0..runs {
        let start = Instant::now();
        task();
        best = best.min(start.elapsed());
    }
    best
}

fn main() {
    // Calentamiento: deja listas las páginas y el cache del binario.
    let warm = World::sample();
    let _ = warm.to_json().to_string_pretty();

    let build = best(BUILDS, || {
        std::hint::black_box(World::sample());
    });

    let world = World::sample();
    let text = world.to_json().to_string_pretty();
    let json = best(BUILDS, || {
        std::hint::black_box(world.to_json().to_string_pretty());
    });
    let parse = best(BUILDS, || {
        let parsed = rb_core::json::parse(&text).expect("JSON generado válido");
        std::hint::black_box(World::from_json(&parsed).expect("mundo reconstruible"));
    });

    let pyramid = best(BUILDS, || {
        let mut copy = world.clone();
        std::hint::black_box(build_pyramid(&mut copy));
    });

    let season = best(SEASONS, || {
        let mut copy = World::sample();
        let mut lifecycle = PlayerLifecycle::new(LifecycleConfig::standard());
        std::hint::black_box(lifecycle.advance_season(
            &mut copy,
            2027,
            &BTreeMap::new(),
            38,
            0x2017_0001,
        ));
    });

    println!(
        "mundo: {} equipos · {} jugadores · {} competiciones",
        world.teams.len(),
        world.players.len(),
        world.competitions.len()
    );
    println!("build_sample_world: {build:?}");
    println!("to_json (pretty):    {json:?} ({} KB)", text.len() / 1000);
    println!("parse + from_json:   {parse:?}");
    println!("build_pyramid:      {pyramid:?}");
    println!("cierre de temporada: {season:?}");
}
