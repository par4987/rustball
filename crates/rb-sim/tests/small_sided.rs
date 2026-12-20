//! Fútbol reducido (Rush/Rematch): 4v4 en cancha escalada, reglas
//! simplificadas y una IA que sigue jugando. El 11v11 queda intacto.

use rb_data::{FormationContext, FormationSlot, TeamId, World};
use rb_sim::geometry::PitchGeometry;
use rb_sim::{MatchConfig, MatchEngine, MatchFormat, MatchModifiers};

fn sample_ids(world: &World) -> Vec<TeamId> {
    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    ids.sort();
    ids
}

fn engine_with_format(world: &World, format: MatchFormat, seed: u64) -> MatchEngine {
    let ids = sample_ids(world);
    MatchConfig::friendly(world, ids[0], ids[1], seed)
        .with_format(format)
        .engine(world)
}

fn rush_engine(seed: u64) -> MatchEngine {
    let world = World::sample();
    engine_with_format(&world, MatchFormat::rush(), seed)
}

/// Juega el partido completo a 30x (3 minutos de simulación) y devuelve el
/// motor terminado.
fn play_to_end(engine: &mut MatchEngine) {
    engine.set_time_scale(30.0);
    let mut guard = 0u32;
    while !engine.finished() && guard < 300_000 {
        engine.step(1.0 / 60.0);
        guard += 1;
    }
    assert!(engine.finished(), "el partido no terminó en {guard} pasos");
}

#[test]
fn rush_starts_four_a_side_on_a_scaled_pitch() {
    let e = rush_engine(7);
    assert_eq!(e.format, MatchFormat::rush());
    assert_eq!(e.pitch, PitchGeometry::for_players(4));
    assert!(e.pitch.length < 105.0 && e.pitch.width < 68.0);
    for team in 0..2 {
        let on_pitch = e.teams[team].on_pitch_indices();
        assert_eq!(on_pitch.len(), 4, "equipo {team}: {on_pitch:?}");
        assert!(e.teams[team].goalkeeper_index().is_some());
        assert_eq!(e.teams[team].formation.slots.len(), 4);
        for index in on_pitch {
            let player = &e.teams[team].players[index];
            assert!(player.formation_slot < e.teams[team].formation.slots.len());
            assert!(
                e.pitch.contains(player.pos),
                "jugador {index} del equipo {team} fuera de cancha: {:?}",
                player.pos
            );
        }
    }
    // No hay índices fuera de rango en el estado inicial del partido.
    for team in 0..2 {
        assert!(e.teams[team].goalkeeper_index().unwrap() < e.teams[team].players.len());
    }
}

#[test]
fn rush_keeps_the_formation_context_overrides() {
    let mut world = World::sample();
    let ids = sample_ids(&world);
    // El local lleva una variante "con pelota" propia de 11 puestos...
    let home = &mut world.teams.get_mut(&ids[0]).unwrap().tactics.formation;
    let with_ball: Vec<FormationSlot> = home
        .slots
        .iter()
        .map(|slot| FormationSlot {
            position: slot.position,
            x: if slot.position.is_goalkeeper() {
                slot.x
            } else {
                (slot.x + 0.1).min(0.95)
            },
            y: slot.y,
        })
        .collect();
    assert!(home.set_context_slots(FormationContext::WithBall, with_ball));
    // ...y el visitante no tiene ninguna.
    let away = world.teams.get_mut(&ids[1]).unwrap();
    away.tactics.formation.contexts = Default::default();

    let e = engine_with_format(&world, MatchFormat::rush(), 7);
    for team in 0..2 {
        assert_eq!(e.teams[team].formation.slots.len(), 4);
    }
    let with_ball = e.teams[0]
        .formation
        .context_slots(FormationContext::WithBall);
    assert_eq!(with_ball.len(), 4, "la variante se recorta al 4v4");
    assert!(with_ball[0].position.is_goalkeeper());
    assert_ne!(
        with_ball,
        e.teams[0].formation.slots.as_slice(),
        "el reducido no juega siempre la forma base"
    );
    // Sin variante, el contexto sigue cayendo en la base.
    assert_eq!(
        e.teams[0]
            .formation
            .context_slots(FormationContext::WithoutBall),
        e.teams[0].formation.slots.as_slice()
    );
    // El equipo sin overrides conserva los contextos vacíos.
    assert!(e.teams[1].formation.contexts.is_empty());
}

#[test]
fn rush_full_match_finishes_without_panics_and_without_offside() {
    for seed in [1u64, 2, 3] {
        let mut e = rush_engine(seed);
        assert!(
            e.modifiers().offside_disabled(),
            "el reducido no tiene offside"
        );
        play_to_end(&mut e);
        let score = e.result().expect("resultado al terminar");
        assert!(score.home_goals < 100 && score.away_goals < 100);
        assert_eq!(
            e.stats().offsides,
            [0, 0],
            "semilla {seed}: offside cobrado"
        );
        // Después del partido no quedó ningún jugador fuera de la cancha
        // escalada (margen por el balón sobre la línea y pausas de reinicio).
        for team in 0..2 {
            for player in &e.teams[team].players {
                if !player.on_pitch {
                    continue;
                }
                assert!(
                    player.pos.x >= -2.0
                        && player.pos.x <= e.pitch.length + 2.0
                        && player.pos.y >= -2.0
                        && player.pos.y <= e.pitch.width + 2.0,
                    "semilla {seed}: jugador fuera de la cancha escalada: {:?}",
                    player.pos
                );
            }
        }
    }
}

#[test]
fn rush_players_and_indices_stay_valid_while_playing() {
    let mut e = rush_engine(11);
    e.set_time_scale(30.0);
    for step in 0..6000 {
        e.step(1.0 / 60.0);
        if step % 60 != 0 {
            continue;
        }
        for team in 0..2 {
            let players = e.teams[team].players.len();
            let slots = e.teams[team].formation.slots.len();
            if let Some(gk) = e.teams[team].goalkeeper_index() {
                assert!(gk < players, "arquero fuera de rango: {gk} >= {players}");
            }
            for index in e.teams[team].on_pitch_indices() {
                let player = &e.teams[team].players[index];
                assert!(
                    player.formation_slot < slots,
                    "puesto fuera de rango: {} >= {slots}",
                    player.formation_slot
                );
                assert!(
                    player.pos.x >= -3.0
                        && player.pos.x <= e.pitch.length + 3.0
                        && player.pos.y >= -3.0
                        && player.pos.y <= e.pitch.width + 3.0,
                    "paso {step}: jugador en {:?} fuera de la cancha escalada",
                    player.pos
                );
            }
        }
        if let Some(owner) = e.ball.owner {
            assert!(owner.team < 2);
            assert!(owner.player < e.teams[owner.team].players.len());
            assert!(e.teams[owner.team].players[owner.player].on_pitch);
        }
    }
}

#[test]
fn rush_ai_creates_goals_across_many_seeds() {
    let mut total_goals = 0u32;
    let mut matches_with_goals = 0u32;
    let mut total_shots = 0u32;
    let mut total_passes = 0u32;
    let mut total_saves = 0u32;
    let mut total_recoveries = 0u32;
    let mut total_keeper_hands = 0u32;
    let seeds: Vec<u64> = (1..=10).collect();
    for seed in seeds {
        let mut e = rush_engine(seed);
        play_to_end(&mut e);
        let score = e.result().unwrap();
        let goals = score.home_goals as u32 + score.away_goals as u32;
        let stats = e.stats();
        total_shots += stats.shots[0] + stats.shots[1];
        total_passes += stats.passes[0] + stats.passes[1];
        total_saves += stats.saves[0] + stats.saves[1];
        total_recoveries += stats.recoveries[0] + stats.recoveries[1];
        total_keeper_hands += stats.keeper_hand_saves[0] + stats.keeper_hand_saves[1];
        total_goals += goals;
        if goals > 0 {
            matches_with_goals += 1;
        }
    }
    assert!(
        total_goals >= 4,
        "la IA apenas generó goles en 10 partidos 4v4: {total_goals}"
    );
    assert!(
        matches_with_goals >= 3,
        "sólo {matches_with_goals} de 10 partidos 4v4 tuvieron goles"
    );
    // La IA no sólo convierte: juega (remates, pases y atajadas del arquero).
    assert!(
        total_shots >= 10,
        "pocos remates en 10 partidos 4v4: {total_shots}"
    );
    assert!(
        total_passes >= 100,
        "pocos pases en 10 partidos 4v4: {total_passes}"
    );
    assert!(
        total_saves >= 1,
        "los arqueros no atajaron nada: {total_saves}"
    );
    assert!(
        total_recoveries >= 10,
        "la presión no recuperó balones: {total_recoveries}"
    );
    assert!(
        total_keeper_hands >= 1,
        "los arqueros no tomaron el balón con las manos: {total_keeper_hands}"
    );
}

#[test]
fn rush_modifiers_can_turn_off_fouls_and_cards() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = MatchConfig::friendly(&world, ids[0], ids[1], 5)
        .with_format(MatchFormat::rush())
        .with_modifiers(
            MatchModifiers::standard()
                .with_fouls(false)
                .with_cards(false),
        )
        .engine(&world);
    play_to_end(&mut e);
    let stats = e.stats();
    assert_eq!(stats.fouls, [0, 0], "faltas desactivadas");
    assert_eq!(stats.yellow_cards, [0, 0], "tarjetas desactivadas");
    assert_eq!(stats.red_cards, [0, 0], "expulsiones desactivadas");
    assert!(
        e.modifiers().offside_disabled(),
        "el reducido sigue sin offside"
    );
}

#[test]
fn rush_corner_roles_fit_inside_the_scaled_pitch() {
    let mut e = rush_engine(4);
    // Córner del equipo 0 (ataca +x) desde la esquina derecha de su arco rival.
    e.ball.pos.x = e.pitch.length;
    e.ball.pos.y = 0.0;
    let spots = e.corner_assignments(0);
    assert!(!spots.is_empty(), "el córner 4v4 no repartió roles");
    for assignment in spots {
        assert!(
            e.pitch.contains(assignment.spot),
            "rol {:?} fuera de la cancha escalada: {:?}",
            assignment.role,
            assignment.spot
        );
    }
}

#[test]
fn rush_human_control_works_with_four_players() {
    let mut e = rush_engine(8);
    assert!(e.set_human_slot(0, 0, None));
    for _ in 0..900 {
        e.step(1.0 / 60.0);
        if let Some(id) = e.controlled_player(0) {
            let found = (0..2).any(|team| {
                e.teams[team]
                    .players
                    .iter()
                    .any(|player| player.player_id == id && player.on_pitch)
            });
            assert!(found, "jugador controlado inexistente: {id:?}");
        }
    }
    assert!(e.controlled_player(0).is_some(), "sin jugador controlado");
}

#[test]
fn eleven_a_side_keeps_the_regulation_pitch_and_lineup() {
    let world = World::sample();
    let e = engine_with_format(&world, MatchFormat::default(), 7);
    assert_eq!(e.format, MatchFormat::ElevenASide);
    assert_eq!(e.pitch, PitchGeometry::STANDARD);
    for team in 0..2 {
        assert_eq!(e.teams[team].on_pitch_indices().len(), 11);
        assert_eq!(e.teams[team].pitch, PitchGeometry::STANDARD);
    }
}
