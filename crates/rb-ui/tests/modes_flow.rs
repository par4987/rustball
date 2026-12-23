//! Flujo de los tres modos nuevos (academia, escenarios y party) por la API
//! pública de `rb-ui`, sin ventana.
//!
//! Los tests usan la máquina de estados real: navegan menús, activan filas y
//! comprueban la transición a la sesión/partido con la configuración elegida y
//! el registro en el perfil local.

use rb_data::Difficulty;
use rb_sim::{ScenarioGoal, ScenarioSpec};
use rb_ui::{Action, AppState, Command, Medal, PromptTarget, Screen};

/// Posición del primer ítem de menú cuyo texto empieza con `prefix`.
fn row(state: &AppState, prefix: &str) -> usize {
    state
        .menu_items()
        .iter()
        .position(|item| item.label.starts_with(prefix))
        .unwrap_or_else(|| panic!("no hay fila «{prefix}»"))
}

/// Activa la fila que empieza con `prefix`.
fn activate_row(state: &mut AppState, prefix: &str) {
    let index = row(state, prefix);
    state.set_cursor(index);
    state.activate();
}

// ---------------------------------------------------------------------------
// Academia
// ---------------------------------------------------------------------------

#[test]
fn academy_selection_transitions_to_a_configured_session() {
    let mut state = AppState::sample();
    state.navigate(Screen::AcademySetup);

    // Cada fila rota su valor con enter.
    let drill_before = state.academy.drill;
    activate_row(&mut state, "Ejercicio:");
    assert_ne!(state.academy.drill, drill_before);

    let difficulty_before = state.academy.difficulty;
    activate_row(&mut state, "Dificultad:");
    assert_ne!(state.academy.difficulty, difficulty_before);

    let duration_before = state.academy.duration();
    activate_row(&mut state, "Duración:");
    assert_ne!(state.academy.duration(), duration_before);

    let expected = state.academy.clone();
    activate_row(&mut state, "Empezar sesión");

    assert_eq!(state.screen, Screen::AcademySession);
    let spec = state
        .academy_spec()
        .expect("sesión de academia configurada");
    assert_eq!(spec.drill, expected.drill);
    assert_eq!(spec.difficulty, expected.difficulty);
    assert_eq!(spec.duration, expected.duration());
    assert!(spec.seed > 0, "la semilla es explícita");
    assert!(state.academy_session.is_some());
}

#[test]
fn academy_result_registers_medal_and_stars_in_profile() {
    let mut state = AppState::sample();
    state.navigate(Screen::AcademySetup);
    activate_row(&mut state, "Empezar sesión");
    let key = state.academy.record_key();

    // La UI pura no juega la física: el test fija el puntaje del motor.
    state
        .academy_session
        .as_mut()
        .expect("sesión activa")
        .engine_mut()
        .score = 10_000;

    activate_row(&mut state, "Terminar sesión");
    assert_eq!(state.screen, Screen::AcademyResult);
    assert!(state.profile_dirty, "el perfil queda pendiente de guardar");

    let summary = state.academy_result.expect("resumen del resultado");
    assert_eq!(summary.medal, Some(rb_sim::Medal::Gold));
    assert_eq!(summary.stars, 3);
    assert!(summary.improved);

    let record = state
        .profile
        .academy_record(&key)
        .expect("récord guardado en el perfil");
    assert_eq!(record.medal, Some(Medal::Gold));
    assert_eq!(record.best_stars, 3);
    assert_eq!(record.best_score, 10_000);
    assert_eq!(record.plays, 1);
    // También suma al récord de entrenamiento de la actividad.
    assert_eq!(state.profile.stats.trainings, 1);
}

#[test]
fn academy_session_plays_with_the_engine_and_registers_its_result() {
    use rb_sim::{PlayerInput, TrainingEngine};
    let mut state = AppState::sample();
    state.navigate(Screen::AcademySetup);
    // Sesión corta (30 s) para jugarla de verdad con el mismo motor del entrenamiento.
    state.academy.duration_index = 0;
    assert_eq!(state.academy.duration(), Some(30.0));
    activate_row(&mut state, "Empezar sesión");
    let spec = state.academy_spec().expect("sesión de academia configurada");
    let team = state
        .academy_session
        .as_ref()
        .expect("sesión activa")
        .team();
    // Lo que hace la ventana: juega el ejercicio con la spec elegida.
    let mut engine = TrainingEngine::with_spec(&state.world, team, spec, None);
    for _ in 0..(30 * 60 + 120) {
        engine.step(
            1.0 / 60.0,
            PlayerInput {
                shoot: true,
                shot_power: 1.0,
                ..Default::default()
            },
        );
        if engine.is_finished() {
            break;
        }
    }
    assert!(engine.is_finished(), "la sesión termina al agotarse el reloj");
    engine.score = 10_000;
    let result = engine.result();
    assert_eq!(result.medal, Some(Medal::Gold));
    // Al salir, la ventana cierra la academia con ese resultado.
    state.finish_academy_with_result(result);
    assert_eq!(state.screen, Screen::AcademyResult);
    assert!(state.academy_session.is_none());
    let summary = state.academy_result.expect("resumen del resultado");
    assert_eq!(summary.score, 10_000);
    assert_eq!(summary.medal, Some(Medal::Gold));
    assert_eq!(summary.stars, 3);
    let record = state
        .profile
        .academy_record(&state.academy.record_key())
        .expect("récord guardado en el perfil");
    assert_eq!(record.best_score, 10_000);
    assert_eq!(record.medal, Some(Medal::Gold));
    assert_eq!(record.plays, 1);
}

// ---------------------------------------------------------------------------
// Escenarios
// ---------------------------------------------------------------------------

#[test]
fn scenario_selection_transitions_to_a_configured_match() {
    let mut state = AppState::sample();
    state.navigate(Screen::ScenarioCatalog);

    let open = state
        .menu_items()
        .iter()
        .position(|item| matches!(item.action, Action::Run(Command::OpenScenario(_))))
        .expect("el catálogo lista escenarios");
    state.set_cursor(open);
    state.activate();
    assert_eq!(state.screen, Screen::ScenarioDetail);
    let card = state
        .scenarios
        .selected()
        .cloned()
        .expect("escenario elegido");

    activate_row(&mut state, "Jugar escenario");
    assert_eq!(state.screen, Screen::ScenarioMatch);
    let scenario = state
        .scenario_match
        .as_ref()
        .expect("partido del escenario");
    assert_eq!(scenario.card_id(), card.id);
    assert_eq!(scenario.spec(), &card.spec);
    let engine = scenario.engine();
    assert_eq!(engine.teams[0].score, card.spec.score.0);
    assert_eq!(engine.teams[1].score, card.spec.score.1);
    assert_eq!(engine.difficulty(), card.spec.difficulty);
    assert!((engine.minute() - card.spec.minute as f32).abs() < 0.01);

    // Termina el escenario con un marcador que da vuelta la remontada.
    {
        let engine = state.scenario_match.as_mut().unwrap().engine_mut();
        engine.teams[0].score = 3;
        engine.teams[1].score = 2;
    }
    state.finish_scenario();
    assert_eq!(state.screen, Screen::ScenarioResult);
    let outcome = state.scenario_outcome.expect("resultado evaluado");
    assert!(outcome.achieved);
    assert_eq!(outcome.stars, 2);
    let record = state
        .profile
        .scenario_record(&card.id)
        .expect("récord del escenario");
    assert_eq!(record.best_stars, 2);
    assert_eq!(record.completions, 1);
}

#[test]
fn invalid_scenario_code_is_rejected_and_valid_code_accepted() {
    let mut state = AppState::sample();
    state.navigate(Screen::ScenarioCatalog);
    state.begin_prompt(PromptTarget::ScenarioCode);

    let error = state
        .submit_prompt("RB1-NOPE-P-1-00")
        .expect_err("código inválido");
    assert!(!error.is_empty());
    assert!(
        state.scenarios.custom.is_none(),
        "no se agrega el escenario"
    );
    assert!(state.scenarios.code_error.is_some());
    assert!(
        state.pending_prompt.is_some(),
        "el prompt queda abierto para reintentar"
    );
    assert_eq!(
        state.screen,
        Screen::ScenarioCatalog,
        "la pantalla no cambia"
    );

    // Un código válido sí entra y abre el detalle.
    let spec = ScenarioSpec::new(ScenarioGoal::Ganar, Difficulty::Regular, 77);
    let code = spec.share_code();
    state.submit_prompt(&code).expect("código válido");
    assert!(state.scenarios.code_error.is_none());
    let card = state.scenarios.custom.clone().expect("escenario pegado");
    assert_eq!(card.spec.seed, 77);
    assert_eq!(card.spec.objective, ScenarioGoal::Ganar);
    assert_eq!(card.share_code(), code);
    assert_eq!(state.screen, Screen::ScenarioDetail);
    assert_eq!(state.scenarios.selected().unwrap().id, card.id);
}

// ---------------------------------------------------------------------------
// Party rules
// ---------------------------------------------------------------------------

#[test]
fn party_rules_cycle_and_translate_to_match_modifiers() {
    let mut state = AppState::sample();
    state.navigate(Screen::PartyRules);

    activate_row(&mut state, "Offside:");
    assert!(!state.party.rules.offside);
    assert!(state.party.rules.house_summary().contains("Sin offside"));
    assert!(state.party.rules.modifiers().offside_disabled());

    activate_row(&mut state, "Formato de serie:");
    assert_eq!(
        state.party.rules.best_of, 3,
        "de partido único a mejor de 3"
    );

    activate_row(&mut state, "Primero a:");
    assert_eq!(state.party.rules.first_to, Some(1));
    assert_eq!(
        state.party.rules.modifiers().win_condition,
        rb_sim::WinCondition::FirstTo(1)
    );
}

#[test]
fn party_series_advances_until_wins_needed() {
    let mut state = AppState::sample();
    state.navigate(Screen::FriendlySetup);
    activate_row(&mut state, "Serie:");
    assert_eq!(state.party.rules.best_of, 3);

    let home = state.friendly_home.expect("local");
    let away = state.friendly_away.expect("visitante");
    state
        .party
        .ensure_series(home, away, 7)
        .expect("serie creada");

    let first = state.record_party_result(2, 0).expect("primer partido");
    assert!(first.contains("1 - 0"));
    let second = state.record_party_result(1, 0).expect("segundo partido");
    assert!(second.contains("Serie terminada"));
    assert_eq!(state.party.champion(), Some(home));

    // Con la serie terminada no se registra otro partido.
    assert!(state.record_party_result(1, 0).is_err());
}

#[test]
fn party_draw_does_not_advance_the_series() {
    let mut state = AppState::sample();
    state.party.rules.best_of = 5;
    let home = state.friendly_home.unwrap();
    let away = state.friendly_away.unwrap();
    state.party.ensure_series(home, away, 3).unwrap();
    assert!(
        state.record_party_result(1, 1).is_err(),
        "el empate no cuenta"
    );
    assert_eq!(state.party.series.as_ref().unwrap().games_played, 0);
    assert_eq!(state.party.series.as_ref().unwrap().wins_home, 0);
}
