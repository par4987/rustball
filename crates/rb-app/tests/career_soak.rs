//! Soak de carrera y temporada: ciclos guardar/cargar y fechas jugadas.
//!
//! Verifica que:
//!
//! - el ida y vuelta por JSON de [`Career`] no cambia el estado (y lo mismo
//!   guardando a disco y cargando);
//! - el ida y vuelta por JSON de [`rb_comp::Season`] conserva la temporada
//!   entera (tablas, llaves, resultados);
//! - jugar fechas mantiene la tabla consistente (partidos = ganados + empatados
//!   + perdidos, puntos según las reglas y goles a favor = en contra);
//! - cerrar una temporada y arrancar la siguiente no rompe la carrera.
//!
//! Se corre con `cargo test -p rb-app --offline`.

use std::path::{Path, PathBuf};

use rb_comp::Season;
use rb_data::{TeamId, World};
use rb_ui::{Career, CareerSave};

/// Mundo de ejemplo y una carrera recién empezada en el primer club.
fn start_career() -> (World, Career) {
    let world = World::sample();
    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    ids.sort();
    let career = Career::new(&world, ids[0], 0x5EED).expect("la carrera debe arrancar");
    (world, career)
}

/// Carpeta temporal única dentro de `target/tmp` (la da Cargo a los tests de
/// integración), sin tocar el árbol de fuentes.
fn temp_dir(tag: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// `Career` no deriva `PartialEq`: el estado se compara por su JSON canónico.
fn assert_career_json_roundtrip(career: &Career, context: &str) {
    let before = career.to_json();
    let reloaded = Career::from_json(&before)
        .unwrap_or_else(|error| panic!("{context}: no se pudo releer la carrera: {error}"));
    let after = reloaded.to_json();
    assert_eq!(
        after, before,
        "{context}: el ida y vuelta por JSON cambió la carrera"
    );
}

fn assert_career_file_roundtrip(career: &Career, dir: &Path, name: &str, context: &str) {
    let path = career
        .save_named(dir, name)
        .unwrap_or_else(|error| panic!("{context}: no se pudo guardar: {error}"));
    let loaded =
        Career::load(&path).unwrap_or_else(|error| panic!("{context}: no se pudo cargar: {error}"));
    assert_eq!(
        loaded.to_json(),
        career.to_json(),
        "{context}: guardar y cargar cambió la carrera"
    );
}

/// Tabla del equipo de la carrera: coherencia interna y con las reglas.
fn assert_table_consistent(career: &Career, world: &World, context: &str) {
    let rules = career.rules(world);
    let table = career.table(world);
    let mut goals_for = 0u32;
    let mut goals_against = 0u32;
    for entry in table.entries() {
        assert_eq!(
            entry.played,
            entry.won + entry.drawn + entry.lost,
            "{context}: partidos inconsistentes en {:?}",
            entry.team
        );
        let expected_points = entry.won * rules.points_win as u32
            + entry.drawn * rules.points_draw as u32
            + entry.lost * rules.points_loss as u32;
        assert_eq!(
            entry.points, expected_points,
            "{context}: puntos inconsistentes en {:?}",
            entry.team
        );
        goals_for += entry.goals_for;
        goals_against += entry.goals_against;
    }
    assert_eq!(
        goals_for, goals_against,
        "{context}: los goles a favor y en contra no cuadran"
    );
}

#[test]
fn career_rounds_keep_the_state_consistent_across_save_load() {
    let (mut world, mut career) = start_career();
    let dir = temp_dir("career-rounds");
    assert_table_consistent(&career, &world, "antes de jugar");
    assert_career_json_roundtrip(&career, "antes de jugar");
    assert_career_file_roundtrip(&career, &dir, "jornada-0", "antes de jugar");

    for round in 0..6u64 {
        let previous_round = career.round;
        let played = career
            .play_next_round(&mut world, 0x1234 + round)
            .unwrap_or_else(|error| panic!("jornada {}: {error}", round + 1));
        assert!(!played.is_empty(), "jornada {} sin partidos", round + 1);
        assert!(
            career.round > previous_round,
            "jornada {} no avanzó la carrera ({} -> {})",
            round + 1,
            previous_round,
            career.round
        );
        let context = format!("después de la jornada {}", round + 1);
        assert_table_consistent(&career, &world, &context);
        assert_career_json_roundtrip(&career, &context);
        if round % 2 == 0 {
            assert_career_file_roundtrip(
                &career,
                &dir,
                &format!("jornada-{}", round + 1),
                &context,
            );
        }
    }

    // La temporada completa (tablas, llaves, resultados) también sobrevive.
    let season = career.season_state().clone();
    let decoded = Season::from_json(&season.to_json()).expect("la temporada se relee");
    assert_eq!(
        decoded, season,
        "el ida y vuelta por JSON cambió la temporada"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_short_career_runs_through_a_season_rollover() {
    let (mut world, mut career) = start_career();
    let first_season = career.season;
    for round in 0..3u64 {
        career
            .play_next_round(&mut world, 0xABC + round)
            .expect("la fecha se juega");
    }
    assert_career_json_roundtrip(&career, "media temporada");

    career
        .simulate_rest(&mut world, 0xDEAD)
        .expect("se puede simular el resto de la temporada");
    assert!(career.finished, "la temporada debe quedar cerrada");
    assert_career_json_roundtrip(&career, "temporada terminada");

    // Partida completa (mundo + carrera) en un solo JSON: se relee entera.
    let save = CareerSave {
        world: world.clone(),
        career: career.clone(),
    };
    let reloaded = CareerSave::from_json(&save.to_json()).expect("la partida se relee");
    assert_eq!(
        reloaded.career.to_json(),
        career.to_json(),
        "la carrera cambió al releer la partida"
    );
    assert_eq!(
        reloaded.world.to_json(),
        world.to_json(),
        "el mundo cambió al releer la partida"
    );

    // Cierre de temporada: premios, historia y mercado; arranca la siguiente.
    career
        .next_season(&mut world)
        .expect("arranca la temporada siguiente");
    assert!(!career.finished);
    assert!(
        career.season > first_season,
        "la temporada no avanzó: {} -> {}",
        first_season,
        career.season
    );
    assert_career_json_roundtrip(&career, "temporada nueva");

    career
        .play_next_round(&mut world, 0xBEEF)
        .expect("se juega la primera fecha de la temporada nueva");
    assert_table_consistent(&career, &world, "temporada nueva");
    assert!(
        world.validate().is_empty(),
        "el mundo quedó inconsistente: {:?}",
        world.validate()
    );
}
