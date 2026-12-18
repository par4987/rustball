//! Flujo de convocatoria de selecciones (fase 2) a través de la API pública.

use rb_data::import::generate_player;
use rb_data::international::{is_national_team, national_teams, player_eligible, MAX_CALLUP};
use rb_data::{Position, TeamId, World};
use rb_ui::national::{
    auto_callup, ensure_ai_callups, ensure_callup, remove_callup, suggested_captain,
};
use rb_ui::{AppState, Career, CareerSave, Screen};

fn selection_of(world: &World, name: &str) -> TeamId {
    national_teams(world)
        .into_iter()
        .find(|national| national.country.name == name)
        .unwrap_or_else(|| panic!("el mundo de ejemplo no tiene {name}"))
        .team
}

fn club_of(world: &World) -> TeamId {
    world
        .competitions
        .values()
        .find(|competition| competition.is_league())
        .and_then(|competition| competition.teams.first().copied())
        .expect("el mundo de ejemplo tiene una liga")
}

/// Mundo chico con una selección y un club con `count` jugadores elegibles.
fn callup_world(count: usize) -> (World, TeamId, TeamId) {
    let mut world = World::empty();
    let selection = world.create_team("Argentina");
    let club = world.create_team("Club Atlético");
    for number in 1..=count {
        let mut player = generate_player(
            club,
            Position::from_index((number % 13) as u8),
            number as u8,
            &format!("Jugador {number}"),
        );
        player.nationality = "Argentina".into();
        world.add_player(player);
    }
    (world, selection, club)
}

#[test]
fn callup_rejects_ineligible_duplicates_and_the_24th_and_keeps_player_team() {
    let (mut world, selection, club) = callup_world(24);
    let players = world.players_of(club);
    let first = players[0].id;

    world.call_up(selection, first).unwrap();
    // Convocar no cambia la pertenencia del jugador.
    assert_eq!(world.player(first).unwrap().team, Some(club));
    assert!(world.team(club).unwrap().squad.contains(&first));

    // Duplicado.
    let error = world.call_up(selection, first).unwrap_err();
    assert!(error.contains("ya está convocado"), "{error}");

    // Inelegible: un jugador de otra nacionalidad.
    let mut brazilian = generate_player(club, Position::Cmf, 99, "Brasileño");
    brazilian.nationality = "Brasil".into();
    let brazilian = world.add_player(brazilian);
    let error = world.call_up(selection, brazilian).unwrap_err();
    assert!(error.contains("no elegible"), "{error}");

    // Completar hasta 23 y rechazar el 24º.
    let others: Vec<_> = world
        .players_of(club)
        .iter()
        .skip(1)
        .take(22)
        .map(|player| player.id)
        .collect();
    for player in others {
        world.call_up(selection, player).unwrap();
    }
    assert_eq!(world.national_squad(selection).unwrap().len(), MAX_CALLUP);
    let extra = world
        .players_of(club)
        .iter()
        .find(|player| {
            player.nationality == "Argentina"
                && !world.national_squad(selection).unwrap().contains(player.id)
        })
        .map(|player| player.id)
        .expect("queda un elegible afuera");
    let error = world.call_up(selection, extra).unwrap_err();
    assert!(error.contains("23"), "{error}");
    assert_eq!(world.national_squad(selection).unwrap().len(), MAX_CALLUP);
}

#[test]
fn ai_callups_are_valid_and_do_not_overwrite_the_user_squad() {
    let mut world = World::sample();
    let selection = selection_of(&world, "Argentina");
    let user_player = world
        .players
        .values()
        .find(|player| player_eligible(&world, selection, player.id))
        .map(|player| player.id)
        .expect("hay elegibles");
    world.call_up(selection, user_player).unwrap();
    let user_squad = world.national_squad(selection).cloned().unwrap();

    let created = ensure_ai_callups(&mut world);
    assert!(created > 0, "arma las selecciones sin convocatoria");
    assert_eq!(
        world.national_squad(selection),
        Some(&user_squad),
        "no pisa la convocatoria del usuario"
    );
    for national in national_teams(&world) {
        let squad = world
            .national_squad(national.team)
            .expect("toda selección quedó con lista");
        assert!(squad.is_ready(&world));
        assert!(squad.len() <= MAX_CALLUP);
        assert!(squad
            .players
            .iter()
            .all(|id| player_eligible(&world, national.team, *id)));
    }
    assert_eq!(ensure_ai_callups(&mut world), 0, "idempotente");
}

#[test]
fn auto_callup_is_balanced_by_line_and_deterministic() {
    let mut world = World::sample();
    let selection = selection_of(&world, "Argentina");
    let count = auto_callup(&mut world, selection).unwrap();
    assert!(count > 0);
    let squad = world.national_squad(selection).unwrap().clone();
    assert_eq!(squad.captain, suggested_captain(&world, &squad.players));

    let mut other = world.clone();
    let again = auto_callup(&mut other, selection).unwrap();
    assert_eq!(again, count);
    assert_eq!(
        other.national_squad(selection).unwrap().players,
        squad.players,
        "determinista"
    );
}

#[test]
fn removing_a_callup_prunes_the_lineup() {
    use rb_ui::LineupBook;

    let mut world = World::sample();
    let selection = selection_of(&world, "Argentina");
    auto_callup(&mut world, selection).unwrap();
    let mut lineups = LineupBook::new();
    lineups.auto(&world, selection);
    let called = world.national_squad(selection).unwrap().players.clone();
    assert!(lineups
        .get(selection)
        .unwrap()
        .starters
        .iter()
        .all(|id| called.contains(id)));

    let removed = called[0];
    remove_callup(&mut world, &mut lineups, selection, removed).unwrap();
    let remaining = world.national_squad(selection).unwrap().players.clone();
    let lineup = lineups.get(selection).unwrap();
    assert!(!lineup.starters.contains(&removed));
    assert!(!lineup.bench.contains(&removed));
    assert!(lineup.starters.iter().all(|id| remaining.contains(id)));
}

#[test]
fn playing_an_international_date_records_result_and_history() {
    let mut world = World::sample();
    let club = club_of(&world);
    let selection = selection_of(&world, "Argentina");
    auto_callup(&mut world, selection).unwrap();
    let mut career = Career::new(&world, club, 0x2017).unwrap();
    career.national_team = Some(selection);
    career.refresh_calendar_for_national(&world).unwrap();

    let mut rounds = 0;
    while !career.finished && career.national_records.is_empty() {
        career.play_next_round(&mut world, 11).unwrap();
        rounds += 1;
        assert!(rounds < 500, "el calendario internacional no aparece");
    }
    let record = career
        .national_records
        .first()
        .expect("la selección jugó una fecha internacional");
    assert_eq!(record.season, career.season);
    assert!(record.matches >= 1);
    assert_eq!(
        record.matches,
        record.wins + record.draws + record.losses,
        "el historial suma resultados"
    );
    assert_eq!(record.matches, 1, "una selección juega una vez por fecha");
    // El partido internacional también quedó en la temporada compartida.
    let national = Some(selection);
    assert!(career
        .season_state()
        .competitions
        .iter()
        .any(|competition| {
            competition.matches.iter().any(|m| {
                m.result.is_some() && (Some(m.home) == national || Some(m.away) == national)
            })
        }));
}

#[test]
fn window_result_is_injected_into_the_national_fixture() {
    use rb_ui::national::InjectedResult;
    use rb_ui::{CoachSettings, GamePlanBook};

    let mut world = World::sample();
    let club = club_of(&world);
    let selection = selection_of(&world, "Argentina");
    auto_callup(&mut world, selection).unwrap();
    let mut career = Career::new(&world, club, 0x2017).unwrap();
    career.national_team = Some(selection);
    career.refresh_calendar_for_national(&world).unwrap();

    // Avanzar hasta que la selección juegue en la fecha en curso.
    let mut guard = 0;
    while career.next_window_fixture().map(|(team, _, _, _)| team) != Some(selection) {
        if career.finished {
            panic!("la selección no tuvo una fecha propia en la temporada");
        }
        career.play_next_round(&mut world, 3).unwrap();
        guard += 1;
        assert!(guard < 500);
    }
    let (competition, index, scheduled) = career.next_national_fixture().unwrap();
    // El marcador se expresa en orientación local-visitante; se arma 4-0 a
    // favor de la selección para comprobar el historial.
    let result = if scheduled.home == selection {
        rb_comp::MatchResult::new(4, 0)
    } else {
        rb_comp::MatchResult::new(0, 4)
    };
    let injected = InjectedResult {
        team: selection,
        competition,
        index,
        result,
    };
    career
        .play_next_round_with_window_result(
            &mut world,
            3,
            &GamePlanBook::new(),
            CoachSettings::default(),
            Some(injected),
        )
        .unwrap();

    let recorded = career
        .season_state()
        .match_at(competition, index)
        .and_then(|m| m.result)
        .expect("el resultado quedó en la temporada");
    assert_eq!(
        (recorded.home_goals, recorded.away_goals),
        (result.home_goals, result.away_goals),
        "se registra el marcador jugado en la ventana"
    );
    assert!(career
        .national_records
        .iter()
        .any(|record| record.goals_for >= 4));
}

#[test]
fn career_save_roundtrip_keeps_callups_and_national_history() {
    let mut world = World::sample();
    let club = club_of(&world);
    let selection = selection_of(&world, "Argentina");
    auto_callup(&mut world, selection).unwrap();
    let mut career = Career::new(&world, club, 5).unwrap();
    career.national_team = Some(selection);
    career.refresh_calendar_for_national(&world).unwrap();
    career.register_national_match(selection, club, rb_comp::MatchResult::new(3, 1));

    let packed = CareerSave {
        world: world.clone(),
        career: career.clone(),
    };
    let json = packed.to_json();
    let back = CareerSave::from_json(&json).unwrap();
    assert_eq!(back.world.international, world.international);
    assert_eq!(
        back.world.national_squad(selection),
        world.national_squad(selection)
    );
    assert_eq!(back.career.national_records, career.national_records);
    assert_eq!(back.career.national_team, Some(selection));
    assert_eq!(back.career.season, career.season);
}

#[test]
fn editor_shows_callup_for_selections_and_rejects_transfers_to_them() {
    let mut state = AppState::sample();
    let selection = selection_of(&state.world, "Argentina");
    let club_player = state
        .world
        .players
        .values()
        .find(|player| player.team.is_some())
        .map(|player| player.id)
        .unwrap();

    // Fichar/transferir a una selección falla con un mensaje claro.
    let error = state.transfer_to(club_player, selection).unwrap_err();
    assert!(error.contains("convocatoria"), "{error}");
    assert_eq!(
        state.world.player(club_player).unwrap().team.is_some(),
        true,
        "el jugador no se movió"
    );

    // El editor del selección muestra la convocatoria, no las acciones de club.
    state.selected_team = Some(selection);
    state.navigate(Screen::TeamSquad);
    let labels: Vec<String> = state
        .menu_items()
        .into_iter()
        .map(|item| item.label)
        .collect();
    assert!(labels.iter().any(|label| label.contains("Convocar")));
    assert!(labels.iter().any(|label| label.contains("Alinear")));
    assert!(!labels
        .iter()
        .any(|label| label.contains("Fichar agente libre")));
    assert!(!labels.iter().any(|label| label.contains("Crear jugador")));
    let view = state.view().to_text();
    assert!(view.contains("selección nacional"));
}

#[test]
fn career_national_screen_lists_callup_actions() {
    let mut state = AppState::sample();
    let club = club_of(&state.world);
    let selection = selection_of(&state.world, "Argentina");
    ensure_callup(&mut state.world, selection).unwrap();
    let mut career = Career::new(&state.world, club, 1).unwrap();
    career.national_team = Some(selection);
    career.refresh_calendar_for_national(&state.world).unwrap();
    state.career = Some(career);
    state.navigate(Screen::CareerNational);

    let labels: Vec<String> = state
        .menu_items()
        .into_iter()
        .map(|item| item.label)
        .collect();
    for expected in ["Convocar", "Auto-convocar", "Alinear", "Confirmar"] {
        assert!(
            labels.iter().any(|label| label.contains(expected)),
            "falta {expected}: {labels:?}"
        );
    }
    let view = state.view().to_text();
    assert!(view.contains("Convocatoria"), "{view}");
    assert!(view.contains("Elegibles"), "{view}");
    assert!(view.contains("Alineación"), "{view}");
    assert!(!is_national_team(&state.world, club));
}
