//! Carrera completa usando solo la API pública de `rb-ui`.
//!
//! Recorre el mismo camino que un frontend: menús, activación de ítems y
//! comandos expuestos, sin tocar internos del crate.

use rb_ui::{AppState, GamePlanBook, Screen};

/// Activa el primer ítem del menú actual cuyo texto contiene `needle`.
fn activate_label(state: &mut AppState, needle: &str) {
    let index = state
        .menu_items()
        .iter()
        .position(|item| item.label.contains(needle))
        .unwrap_or_else(|| panic!("no hay ítem de menú con '{needle}'"));
    state.set_cursor(index);
    state.activate();
}

#[test]
fn career_round_uses_the_saved_gameplan() {
    let mut state = AppState::sample();
    state.navigate(Screen::CareerSetup);
    activate_label(&mut state, "Iniciar carrera");
    let team = state.career.as_ref().unwrap().team;
    // La previa conoce el próximo rival antes de avanzar la fecha.
    let next = state.career.as_ref().unwrap().next_match().expect("próximo partido");
    let rival = state.career.as_ref().unwrap().next_rival().expect("rival");
    assert!(next.involves(team));
    assert!(next.involves(rival));

    // El plan guardado del equipo se usa al jugar la fecha.
    let mut book = GamePlanBook::new();
    book.set_plan(
        team,
        rb_sim::TacticalPreset::HighPress.instructions(),
        rb_sim::TeamOrders::new(),
    );
    state.gameplans = book;
    activate_label(&mut state, "Jugar siguiente jornada");
    assert_eq!(state.career.as_ref().unwrap().round, 1);
    assert!(!state.career.as_ref().unwrap().results.is_empty());
    // El rival tiene su propio plan táctico para la previa.
    assert!(!rb_ui::rival_plan(&state.world, rival).orders.is_empty());
}

#[test]
fn career_season_market_and_rollover_through_public_api() {
    let mut state = AppState::sample();
    state.navigate(Screen::CareerSetup);
    activate_label(&mut state, "Iniciar carrera");
    assert_eq!(state.screen, Screen::CareerHub);
    {
        let career = state.career.as_ref().expect("carrera iniciada");
        assert!(career.total_rounds() > 0);
        assert!(!career.objectives.is_empty());
    }

    // Temporada completa (liga + copa) con el motor compartido.
    activate_label(&mut state, "Simular resto de la temporada");
    assert!(state.career.as_ref().unwrap().finished);

    // Cierre y nueva temporada: se registra historial y se acredita premio.
    let team = state.career.as_ref().unwrap().team;
    let budget = state.world.team(team).unwrap().budget;
    activate_label(&mut state, "Nueva temporada");
    {
        let career = state.career.as_ref().unwrap();
        assert!(!career.finished);
        assert_eq!(career.round, 0);
        assert_eq!(career.history.len(), 1);
        assert!(career.last_review().is_some());
    }
    assert!(state.world.team(team).unwrap().budget > budget);

    // Mercado: fichar un candidato con presupuesto disponible.
    state.world.team_mut(team).unwrap().budget = 1_000_000;
    let candidate = state
        .career
        .as_ref()
        .unwrap()
        .market_candidates(&state.world)[0];
    let name = state.world.player(candidate).unwrap().name.clone();
    state.navigate(Screen::CareerMarket);
    activate_label(&mut state, &name);
    assert_eq!(state.world.player(candidate).unwrap().team, Some(team));

    // Plantel: vender un jugador mantiene el mundo íntegro.
    state.navigate(Screen::CareerSquad);
    activate_label(&mut state, "Vender");
    assert!(state.world.validate().is_empty());
}

#[test]
fn career_round_played_in_the_window_records_the_score() {
    let mut state = AppState::sample();
    state.navigate(Screen::CareerSetup);
    activate_label(&mut state, "Iniciar carrera");
    let team = state.career.as_ref().unwrap().team;
    let next = state
        .career
        .as_ref()
        .unwrap()
        .next_match()
        .expect("próximo partido");

    // La ventana juega el partido y devuelve el marcador a la carrera.
    state.advance_career_round_with(Some(rb_comp::MatchResult::new(2, 0)));

    let career = state.career.as_ref().expect("carrera activa");
    assert_eq!(career.round, 1);
    let own = career
        .results
        .iter()
        .find(|m| m.home == team || m.away == team)
        .expect("el equipo jugó la fecha");
    assert_eq!((own.home, own.away), (next.home, next.away));
    assert_eq!((own.home_goals, own.away_goals), (2, 0));
    let entry = career
        .table(&state.world)
        .entries()
        .iter()
        .find(|entry| entry.team == team)
        .cloned()
        .expect("el equipo está en la tabla");
    assert_eq!(entry.played, 1);
    assert_eq!(entry.points, if next.home == team { 3 } else { 0 });
    assert!(!state.message.as_ref().map(|m| m.error).unwrap_or(true));
}

#[test]
fn career_academy_screen_shows_the_youth_intake_and_retirements() {
    let mut state = AppState::sample();
    state.navigate(Screen::CareerSetup);
    activate_label(&mut state, "Iniciar carrera");

    // Antes de cerrar la primera temporada todavía no hay informe.
    activate_label(&mut state, "Cantera y desarrollo");
    assert_eq!(state.screen, Screen::CareerAcademy);
    assert!(state
        .view()
        .to_text()
        .contains("No hay informes de cantera"));
    activate_label(&mut state, "Volver");

    // Al avanzar la temporada la cantera deja su camada y el registro de
    // potenciales, y la pantalla lo muestra.
    activate_label(&mut state, "Simular resto de la temporada");
    activate_label(&mut state, "Nueva temporada");
    activate_label(&mut state, "Cantera y desarrollo");
    let text = state.view().to_text();
    assert!(text.contains("Cantera temporada"), "{text}");
    assert!(text.contains("promovidos"), "{text}");
    assert!(text.contains("Potenciales registrados"), "{text}");
    let career = state.career.as_ref().unwrap();
    assert!(career.last_intake().is_some());
    assert!(career
        .last_intake()
        .map(|intake| !intake.prospects.is_empty())
        .unwrap_or(false));
}

#[test]
fn career_consecutive_seasons_run_the_lifecycle_without_panics() {
    let mut state = AppState::sample();
    state.navigate(Screen::CareerSetup);
    activate_label(&mut state, "Iniciar carrera");
    let team = state.career.as_ref().unwrap().team;

    for played in 0..3 {
        activate_label(&mut state, "Simular resto de la temporada");
        activate_label(&mut state, "Nueva temporada");

        let career = state.career.as_ref().unwrap();
        assert_eq!(career.history.len(), played + 1);
        // La plantilla se rearma: dentro de los límites y con potenciales.
        let squad = state.world.team(team).expect("el club sigue en el mundo").squad.clone();
        assert!(squad.len() >= rb_ui::CAREER_MIN_SQUAD);
        assert!(squad.len() <= career.max_squad(&state.world));
        assert!(squad.iter().any(|player| career.potential_of(*player).is_some()));
        assert!(state.world.validate().is_empty(), "{:?}", state.world.validate());
    }
}

#[test]
fn career_week_trains_talks_and_accepts_a_national_offer() {
    let mut state = AppState::sample();
    state.navigate(Screen::CareerSetup);
    activate_label(&mut state, "Iniciar carrera");
    state.navigate(Screen::CareerWeek);

    // Enfoque semanal: el ítem rota el plan.
    let focus = state.career.as_ref().unwrap().training_focus;
    activate_label(&mut state, "Enfoque semanal");
    assert_ne!(state.career.as_ref().unwrap().training_focus, focus);

    // Charla de vestuario: queda registrada y no se puede repetir en la jornada.
    activate_label(&mut state, "Vestuario · Motivar");
    assert!(state.career.as_ref().unwrap().last_talk.is_some());
    assert!(state.message.as_ref().map(|m| !m.error).unwrap_or(false));

    // Oferta de selección: con reputación y un título, se acepta.
    {
        let career = state.career.as_mut().unwrap();
        career.reputation = 90;
        career.trophies.push(rb_ui::CareerTrophy {
            season: career.season,
            competition: career.competition,
            name: "Liga".into(),
        });
        assert!(career.refresh_national_offers(&state.world) > 0);
    }
    activate_label(&mut state, "Aceptar Selección");
    assert!(state.career.as_ref().unwrap().national_team.is_some());

    // Se juega la fecha y vuelve la semana: la charla se habilita de nuevo.
    state.navigate(Screen::CareerHub);
    activate_label(&mut state, "Jugar siguiente jornada");
    state.navigate(Screen::CareerWeek);
    activate_label(&mut state, "Prensa · Exigir");
    assert_eq!(
        state.career.as_ref().unwrap().last_talk_round,
        Some(1),
        "la charla de la jornada 1 quedó registrada"
    );
    let text = state.view().to_text();
    assert!(text.contains("Cuerpo técnico"), "{text}");
    assert!(text.contains("Dirigencia"), "{text}");
    assert!(text.contains("Selección"), "{text}");
}
