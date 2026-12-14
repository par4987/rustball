//! Multijugador local de punta a punta con la API pública: hasta 4 ranuras
//! humanas, co-op en el mismo equipo, 2v1 y 2v2.

use rb_data::{CompetitionRules, TeamId, World};
use rb_sim::{MatchConfig, MatchEngine, MAX_HUMAN_SLOTS};

fn engine(seed: u64) -> MatchEngine {
    let world = World::sample();
    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    ids.sort();
    let config = MatchConfig {
        home: ids[0],
        away: ids[1],
        rules: CompetitionRules::standard(),
        physics: world.physics,
        seed,
    };
    MatchEngine::new(&world, config)
}

/// Ninguna ranura comparte jugador con otra del mismo equipo.
fn assert_unique_controls(e: &MatchEngine) {
    let slots = e.human_slots();
    for (i, a) in slots.iter().enumerate() {
        for b in &slots[i + 1..] {
            if a.team != b.team {
                continue;
            }
            if let (Some(pa), Some(pb)) = (a.controlled, b.controlled) {
                assert_ne!(pa, pb, "dos ranuras controlan al mismo jugador: {a:?} {b:?}");
            }
        }
    }
}

#[test]
fn public_api_covers_every_local_mode() {
    assert_eq!(MAX_HUMAN_SLOTS, 4);
    let mut e = engine(1);
    // 1v1: un humano.
    assert!(e.set_human_slot(0, 0, None));
    assert_eq!(e.human_count(), 1);
    assert_eq!(e.human_slots().len(), 1);
    assert!(e.controlled_player(0).is_some());
    // Co-op: dos humanos en el mismo equipo.
    assert!(e.set_human_slot(1, 0, None));
    assert_eq!(e.human_count(), 2);
    assert_eq!(e.human_slots_for_team(0), vec![0, 1]);
    // 2v1 y 2v2.
    assert!(e.set_human_slot(2, 1, None));
    assert!(e.set_human_slot(3, 1, None));
    assert_eq!(e.human_count(), 4);
    assert_eq!(e.human_slots_for_team(1), vec![2, 3]);
    assert_unique_controls(&e);
    // La API anterior sigue viva y ahora admite co-op.
    assert!(e.set_human_team_slot(0, Some(0)));
    assert!(e.set_human_team_slot(1, Some(0)));
    assert_eq!(e.human_team(), Some(0));
    assert!(!e.set_human_team(None));
    assert!(e.human_team().is_none());
    // Liberar ranura.
    assert!(e.clear_human_slot(1));
    assert!(!e.clear_human_slot(1));
    assert_eq!(e.human_count(), 2);
}

#[test]
fn two_humans_on_one_team_move_different_players() {
    let mut e = engine(2);
    assert!(e.set_human_slot(0, 0, None));
    assert!(e.set_human_slot(1, 0, None));
    let p0 = e.controlled_player(0).expect("ranura 0 con jugador");
    let p1 = e.controlled_player(1).expect("ranura 1 con jugador");
    assert_ne!(p0, p1, "cada humano lleva un jugador distinto");
    for _ in 0..30 {
        e.step(1.0 / 60.0);
        assert_unique_controls(&e);
    }
    assert_ne!(e.controlled_player(0), e.controlled_player(1));
}

#[test]
fn four_slots_never_share_a_player() {
    let mut e = engine(3);
    for (slot, team) in [(0, 0), (1, 0), (2, 1), (3, 1)] {
        assert!(e.set_human_slot(slot, team, None), "ranura {slot}");
    }
    assert_eq!(e.human_count(), 4);
    for _ in 0..60 {
        e.step(1.0 / 60.0);
        assert_unique_controls(&e);
    }
    // Cambios de jugador en todas las ranuras: siguen sin pisarse.
    for slot in 0..MAX_HUMAN_SLOTS {
        e.apply_input_slot(
            slot,
            rb_sim::PlayerInput {
                switch: true,
                ..Default::default()
            },
        );
    }
    for _ in 0..10 {
        e.step(1.0 / 60.0);
        assert_unique_controls(&e);
    }
}
