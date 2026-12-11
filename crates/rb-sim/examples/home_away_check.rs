//! Diagnóstico: juega el mismo partido dos veces con localía invertida.
//!
//! Uso: cargo run -p rb-sim --example home_away_check -- [semilla]

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine};

fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let world = World::sample();
    let ids: Vec<_> = world.teams.keys().copied().collect();
    let a = ids[0];
    let b = ids[1];
    let rules = CompetitionRules::standard();

    let pairs = if std::env::args().nth(2).as_deref() == Some("self") {
        vec![(a, a, "A local vs A"), (b, b, "B local vs B")]
    } else {
        vec![(a, b, "A local vs B"), (b, a, "B local vs A")]
    };
    for (home, away, label) in pairs {
        let config = MatchConfig {
            home,
            away,
            rules: rules.clone(),
            physics: world.physics,
            seed,
        };
        let mut engine = MatchEngine::new(&world, config);
        engine.set_time_scale(9.0);
        engine.simulate_to_end();
        let result = engine.result().unwrap_or_default();
        let stats = engine.stats();
        let possession = stats.possession_percent();
        println!(
            "{label}: {}-{} · tiros {} / {} · faltas {} / {} · posesión {:.0}% / {:.0}% · cambios {} / {}",
            result.home_goals,
            result.away_goals,
            stats.shots[0],
            stats.shots[1],
            stats.fouls[0],
            stats.fouls[1],
            possession[0],
            possession[1],
            engine.teams[0].subs_used,
            engine.teams[1].subs_used
        );
        let share = |team: usize, third: usize| {
            if stats.possession[team] > 0.0 {
                stats.third_time[team][third] / stats.possession[team] * 100.0
            } else {
                0.0
            }
        };
        for team in 0..2 {
            println!(
                "    equipo {}: tercios {:.0}% / {:.0}% / {:.0}%",
                team,
                share(team, 0),
                share(team, 1),
                share(team, 2)
            );
        }
    }
}
