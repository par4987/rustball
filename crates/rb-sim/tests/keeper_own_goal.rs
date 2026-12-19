//! Métrica del arquero en partidos completos: nunca se hace un gol en contra.
//!
//! Un arquero con el balón en su poder no puede meterlo en su propio arco: si
//! queda atrapado sobre la línea, la jugada se resuelve con saque de arco. Un
//! gol en contra sólo puede venir de un desvío real del balón suelto, así que
//! ninguno se acredita al arquero como último toque de una posesión suya.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine, MatchEventKind};

/// ¿El jugador es arquero de alguno de los dos equipos?
fn is_keeper(engine: &MatchEngine, id: rb_data::PlayerId) -> bool {
    engine.teams.iter().any(|team| {
        team.players
            .iter()
            .any(|player| player.player_id == id && player.is_goalkeeper())
    })
}

#[test]
fn no_full_match_credits_an_own_goal_to_a_keeper() {
    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    let mut own_goals = 0u32;
    let mut keeper_own_goals = 0u32;
    for seed in 0..2u64 {
        let config = MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed,
        };
        let mut engine = MatchEngine::new(&world, config);
        engine.set_time_scale(1.0);
        engine.simulate_to_end();
        for event in engine.events() {
            if let MatchEventKind::Goal {
                own_goal: true,
                scorer: Some(scorer),
                ..
            } = event.kind
            {
                own_goals += 1;
                if is_keeper(&engine, scorer) {
                    keeper_own_goals += 1;
                }
            }
        }
    }
    assert_eq!(
        keeper_own_goals, 0,
        "{keeper_own_goals} de {own_goals} goles en contra acreditados al arquero"
    );
}
