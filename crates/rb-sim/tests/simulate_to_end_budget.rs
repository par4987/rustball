//! `simulate_to_end` no se rinde en silencio: el presupuesto de pasos sale de
//! la duración real del partido y del reloj comprimido, y si se agota lo avisa.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine};

fn engine(rules: CompetitionRules, seed: u64) -> MatchEngine {
    let world = World::sample();
    let home = *world.teams.keys().next().unwrap();
    let away = *world.teams.keys().nth(1).unwrap();
    MatchEngine::new(
        &world,
        MatchConfig {
            home,
            away,
            rules,
            physics: world.physics,
            seed,
        },
    )
}

/// Con `match_minutes = 120` y ritmo 1x el guard fijo de 400000 pasos se
/// quedaba corto y el partido volvía a medias: ahora termina.
#[test]
fn a_120_minute_match_at_real_time_scale_finishes() {
    let mut rules = CompetitionRules::standard();
    rules.match_minutes = 120;
    let mut e = engine(rules, 7);
    e.set_time_scale(1.0);
    assert!(
        e.simulate_to_end(),
        "simulate_to_end se rindió: mitad {} t {:.0}s, presupuesto {} pasos",
        e.clock.half,
        e.clock.elapsed,
        e.simulation_step_budget()
    );
    assert!(e.finished());
    assert!(!e.simulation_exhausted());
    assert!(e.result().is_some());
}
