//! Métricas de la ola 5 (arquero, juego aéreo, goles).
//!
//! Corre una tanda fija de partidos completos con semillas fijas y suma las
//! métricas del motor para poder comparar antes/después de un cambio de IA.
//! Es determinista: las mismas semillas dan el mismo marcador y las mismas
//! estadísticas.
//!
//! Se ejecuta con `cargo test -p rb-sim --offline --test ola5_metrics -- --nocapture`
//! para ver la tabla de métricas.

use rb_data::World;
use rb_sim::engine::{MatchConfig, MatchEngine};

/// Semillas de la tanda: pocas pero distintas, para que el promedio no dependa
/// de un partido raro.
const SEEDS: u64 = 8;

#[derive(Default)]
struct Totals {
    goals: u32,
    shots: u32,
    shots_on_target: u32,
    saves: u32,
    keeper_dives: u32,
    keeper_rushes: u32,
    keeper_claims: u32,
    keeper_parries: u32,
    aerial_duels: u32,
    aerial_won: u32,
    aerial_lost: u32,
    headers: u32,
    possession: f32,
}

#[test]
fn ola5_metrics() {
    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    let mut totals = Totals::default();
    for seed in 0..SEEDS {
        let config = MatchConfig::friendly(&world, ids[0], ids[1], seed);
        let mut e = MatchEngine::new(&world, config);
        // Ritmo comprimido: el partido se juega en tiempo de test.
        e.set_time_scale(30.0);
        while !e.finished() {
            e.step(1.0 / 60.0);
        }
        let score = e.result().unwrap();
        let stats = e.stats();
        totals.goals += score.home_goals as u32 + score.away_goals as u32;
        totals.shots += stats.shots.iter().sum::<u32>();
        totals.shots_on_target += stats.shots_on_target.iter().sum::<u32>();
        totals.saves += stats.saves.iter().sum::<u32>();
        totals.keeper_dives += stats.keeper_dives.iter().sum::<u32>();
        totals.keeper_rushes += stats.keeper_rushes.iter().sum::<u32>();
        totals.keeper_claims += stats.keeper_claims.iter().sum::<u32>();
        totals.keeper_parries += stats.keeper_parries.iter().sum::<u32>();
        totals.aerial_duels += stats.aerial_duels.iter().sum::<u32>();
        totals.aerial_won += stats.aerial_won.iter().sum::<u32>();
        totals.aerial_lost += stats.aerial_lost.iter().sum::<u32>();
        totals.headers += stats.headers.iter().sum::<u32>();
        totals.possession += stats.possession[0];
    }
    let per_match = |v: u32| v as f32 / SEEDS as f32;
    eprintln!(
        "OLA5 METRICS ({SEEDS} partidos) goals={} shots={:.2} on_target={:.2} saves={:.2} \
         dives={:.2} rushes={:.2} claims={:.2} parries={:.2} aerial_duels={:.2} \
         aerial_won={:.2} aerial_lost={:.2} headers={:.2}",
        totals.goals,
        per_match(totals.shots),
        per_match(totals.shots_on_target),
        per_match(totals.saves),
        per_match(totals.keeper_dives),
        per_match(totals.keeper_rushes),
        per_match(totals.keeper_claims),
        per_match(totals.keeper_parries),
        per_match(totals.aerial_duels),
        per_match(totals.aerial_won),
        per_match(totals.aerial_lost),
        per_match(totals.headers),
    );
    // Invariantes mínimas: el partido se juega y las áreas de la ola 5 se usan.
    assert!(totals.goals >= 1, "sin goles en {SEEDS} partidos");
    assert!(totals.aerial_duels > 0, "sin duelos aéreos");
    assert!(totals.saves > 0, "sin atajadas");
}
