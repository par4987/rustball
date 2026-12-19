//! Ley 10: la tanda de penales no se cierra antes de que los dos equipos
//! hayan pateado la misma cantidad de remates.
//!
//! Recorre muchas semillas de partidos de copa reales y comprueba, con una
//! regla independiente de la del motor, que ninguna tanda termina dejando al
//! rival con un remate pendiente que todavía podría empatar.

use rb_data::{CompetitionRules, TeamId, World};
use rb_sim::{MatchConfig, MatchEngine, MatchEventKind, MatchPhase};

fn sample_ids(world: &World) -> Vec<TeamId> {
    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    ids.sort();
    ids
}

fn engine(world: &World, home: TeamId, away: TeamId, seed: u64) -> MatchEngine {
    MatchEngine::new(
        world,
        MatchConfig {
            home,
            away,
            rules: CompetitionRules::cup(),
            physics: world.physics,
            seed,
        },
    )
}

/// La tanda terminó de forma válida según la Ley 10.
///
/// Si los dos patearon lo mismo, el marcador tiene que estar desnivelado. Si no,
/// sólo puede haber terminado porque el que falta patear ya no alcanza a
/// empatar dentro de sus cinco remates reglamentarios (en muerte súbita no hay
/// forma matemática de cerrarla antes de que ambos pateen).
fn ended_by_law10(attempts: [u32; 2], goals: [u32; 2]) -> bool {
    if attempts[0] == attempts[1] {
        return goals[0] != goals[1];
    }
    let less = if attempts[0] < attempts[1] { 0 } else { 1 };
    let more = 1 - less;
    // En muerte súbita no se cierra hasta que ambos patean. En las cinco
    // rondas, o el que patea ya gana, o el otro no alcanza a empatar.
    attempts[less] < 5
        && (goals[less] > goals[more] || goals[more] > goals[less] + (5 - attempts[less]))
}

#[test]
fn a_shootout_never_ends_with_the_other_team_pending() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut shootouts = 0u32;
    for seed in 0..200u64 {
        let mut e = engine(&world, ids[0], ids[1], seed);
        e.set_time_scale(120.0);
        e.start_shootout();
        let start = e.events().len();
        let mut guard = 0u32;
        while e.phase == MatchPhase::Shootout && guard < 20_000 {
            e.step(1.0 / 60.0);
            guard += 1;
        }
        assert_ne!(
            e.phase,
            MatchPhase::Shootout,
            "seed {seed}: la tanda no terminó en {guard} pasos"
        );
        shootouts += 1;
        let mut attempts = [0u32; 2];
        let mut goals = [0u32; 2];
        for ev in &e.events()[start..] {
            match &ev.kind {
                MatchEventKind::PenaltyGoal { team } => {
                    let t = e.team_index(*team).expect("equipo del evento");
                    attempts[t] += 1;
                    goals[t] += 1;
                }
                MatchEventKind::PenaltyMiss { team } => {
                    let t = e.team_index(*team).expect("equipo del evento");
                    attempts[t] += 1;
                }
                _ => {}
            }
        }
        assert!(
            ended_by_law10(attempts, goals),
            "seed {seed}: la tanda se cerró con remates pendientes: intentos {attempts:?}, goles {goals:?}"
        );
        let result = e.result().expect("resultado de la tanda");
        assert_eq!(result.home_penalties, Some(goals[0] as u8));
        assert_eq!(result.away_penalties, Some(goals[1] as u8));
    }
    assert_eq!(shootouts, 200);
}
