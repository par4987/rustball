//! Flujo de los modos conectados al hub: fútbol reducido, draft, escalera y
//! torneo local, por la API pública de `rb-ui` y sin ventana.
//!
//! Cada test navega los menús reales (fila → activar) y comprueba la transición
//! de pantalla, el estado del modo y el registro final (tabla, división, llave).

use rb_sim::MatchFormat;
use rb_ui::{AppState, Screen};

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

/// Mundo de ejemplo con partidos cortos para que los tests no tarden.
fn fast_state() -> AppState {
    let mut state = AppState::sample();
    state.world.settings.half_minutes = 1;
    state
}

// ---------------------------------------------------------------------------
// Fútbol reducido 4v4 en el amistoso
// ---------------------------------------------------------------------------

#[test]
fn friendly_offers_rush_4v4_and_plays_it() {
    let mut state = fast_state();
    state.navigate(Screen::FriendlySetup);

    assert_eq!(state.friendly_format, MatchFormat::ElevenASide);
    activate_row(&mut state, "Formato:");
    assert_eq!(state.friendly_format, MatchFormat::rush(), "11v11 → 4v4");
    assert!(state
        .menu_items()
        .iter()
        .any(|item| item.label.contains("4v4")));
    // Otra activación vuelve al 11v11 y una más al 4v4 para jugar.
    activate_row(&mut state, "Formato:");
    assert_eq!(state.friendly_format, MatchFormat::ElevenASide);
    activate_row(&mut state, "Formato:");

    activate_row(&mut state, "Jugar amistoso");
    assert_eq!(state.screen, Screen::MatchResult);
    let report = state.last_match.as_ref().expect("partido jugado");
    assert!(report.from_sim, "el 4v4 termina en el motor de rb-sim");
    assert!(
        state
            .message
            .as_ref()
            .map(|message| message.text.contains("4v4"))
            .unwrap_or(false),
        "el resultado informa el formato: {:?}",
        state.message
    );
    assert!(state.view().to_text().contains("4v4"));
}

#[test]
fn rush_pitch_is_scaled_and_keeps_eleven_a_side_intact() {
    let rush = MatchFormat::rush();
    let eleven = MatchFormat::ElevenASide;
    assert!(rush.is_small_sided());
    assert_eq!(rush.per_side(), 4);
    assert!(rush.pitch().length < eleven.pitch().length);
    assert!(rush.pitch().width < eleven.pitch().width);
    assert!(rush.default_modifiers().offside_disabled());
    assert!(eleven.default_modifiers().offside_enabled);
}

// ---------------------------------------------------------------------------
// Draft
// ---------------------------------------------------------------------------

#[test]
fn draft_flow_from_setup_to_finished_board_and_tournament() {
    let mut state = fast_state();
    state.navigate(Screen::DraftSetup);
    assert!(state
        .view()
        .lines
        .iter()
        .any(|line| line.starts_with("Liga de origen:")));

    activate_row(&mut state, "Empezar draft");
    assert_eq!(state.screen, Screen::DraftBoard);
    assert!(state.draft.state.is_some());
    assert!(
        state.draft.shortlist.len() > 1,
        "el tablero ofrece candidatos"
    );

    let mut guard = 0;
    while !state.draft.is_finished() {
        guard += 1;
        assert!(guard < 40, "el draft no avanza");
        activate_row(&mut state, "Elegir el mejor disponible");
    }
    let draft = state.draft.state.as_ref().expect("draft en curso");
    assert!(draft.squads_are_valid(), "los dos onces quedan válidos");
    assert_eq!(draft.human.filled(), 11);
    assert_eq!(draft.ai.filled(), 11);

    activate_row(&mut state, "Jugar final única");
    assert_eq!(state.screen, Screen::DraftTournament);
    assert!(state.draft.tournament.is_some());

    activate_row(&mut state, "Simular el torneo");
    let tournament = state.draft.tournament.as_ref().expect("torneo");
    assert!(tournament.bracket.is_complete());
    assert!(tournament.bracket.champion().is_some());
    assert!(state.view().to_text().contains("Campeón:"));
}

#[test]
fn draft_setup_cycles_pool_filters_and_formation() {
    let mut state = fast_state();
    state.navigate(Screen::DraftSetup);
    let competition_before = state.draft.spec.pool_filter.competition;
    activate_row(&mut state, "Liga de origen:");
    assert_ne!(
        state.draft.spec.pool_filter.competition, competition_before,
        "la liga de origen rota"
    );

    let rounds_before = state.draft.spec.rounds;
    assert_eq!(rounds_before, 11, "el draft juega una ronda por puesto");
    let formation_before = state.draft.spec.formation.clone();
    activate_row(&mut state, "Formación:");
    assert_ne!(state.draft.spec.formation, formation_before);

    let budget_before = state.draft.spec.pool_filter.budget;
    activate_row(&mut state, "Presupuesto:");
    assert_ne!(state.draft.spec.pool_filter.budget, budget_before);

    let min_before = state.draft.spec.pool_filter.min_level;
    activate_row(&mut state, "Nivel mínimo:");
    assert_eq!(state.draft.spec.pool_filter.min_level, min_before + 1);

    let first_before = state.draft.spec.human_first;
    activate_row(&mut state, "Elige primero:");
    assert_ne!(state.draft.spec.human_first, first_before);
}

// ---------------------------------------------------------------------------
// Escalera
// ---------------------------------------------------------------------------

#[test]
fn ladder_season_plays_all_matches_and_records_promotion_history() {
    let mut state = fast_state();
    state.navigate(Screen::LadderHub);
    assert!(state.ladder.state.is_none());
    activate_row(&mut state, "Nueva escalera");
    let ladder = state.ladder.state.as_ref().expect("escalera iniciada");
    assert_eq!(ladder.division, rb_comp::LADDER_MAX_DIVISION);
    assert_eq!(ladder.season, 1);

    let matches = ladder.match_count() as u32;
    for _ in 0..matches {
        activate_row(&mut state, "Jugar el próximo partido");
    }
    assert!(state.ladder.season_complete());
    let line = state
        .view()
        .lines
        .iter()
        .any(|line| line.contains("CALENDARIO DE LA TEMPORADA"));
    assert!(line, "el hub muestra el calendario");

    activate_row(&mut state, "Cerrar temporada");
    let ladder = state.ladder.state.as_ref().unwrap();
    assert_eq!(ladder.history.len(), 1, "la temporada queda en el historial");
    assert_eq!(ladder.season, 2);
    let record = ladder.history[0];
    // En 10 se jugó la temporada: se mantiene o asciende según los puntos.
    assert_eq!(
        record.next_division,
        match record.verdict {
            rb_comp::LadderVerdict::Promoted => record.division - 1,
            rb_comp::LadderVerdict::Relegated => record.division + 1,
            rb_comp::LadderVerdict::Stayed => record.division,
        }
    );
    assert!(state.view().to_text().contains("HISTORIAL"));
}

// ---------------------------------------------------------------------------
// Torneo local
// ---------------------------------------------------------------------------

#[test]
fn local_tournament_flow_plays_to_champion() {
    let mut state = fast_state();
    state.navigate(Screen::LocalSetup);
    assert_eq!(state.local.spec.human_count(), 2);
    activate_row(&mut state, "Empezar torneo");
    assert_eq!(state.screen, Screen::LocalTable);
    let tournament = state.local.state.as_ref().expect("torneo en curso");
    assert_eq!(tournament.human_count(), 2);

    let mut guard = 0;
    while !state.local.finished() {
        guard += 1;
        assert!(guard < 30, "el torneo no avanza");
        activate_row(&mut state, "Jugar el próximo partido");
    }
    let tournament = state.local.state.as_ref().unwrap();
    assert!(tournament.champion().is_some());
    assert!(state.view().to_text().contains("Campeón:"));
}

#[test]
fn local_setup_configures_humans_teams_and_format() {
    let mut state = fast_state();
    state.navigate(Screen::LocalSetup);

    let format_before = state.local.spec.format;
    activate_row(&mut state, "Formato:");
    assert_ne!(state.local.spec.format, format_before);

    activate_row(&mut state, "Humanos:");
    assert_eq!(state.local.spec.human_count(), 3);
    activate_row(&mut state, "Humanos:");
    assert_eq!(state.local.spec.human_count(), 4);
    activate_row(&mut state, "Humanos:");
    assert_eq!(state.local.spec.human_count(), 2, "da la vuelta en 2");

    let ai_before = state.local.spec.ai_fill;
    activate_row(&mut state, "Completar con IA:");
    assert_ne!(state.local.spec.ai_fill, ai_before);

    let legs_before = state.local.spec.legs;
    activate_row(&mut state, "Partidos por cruce:");
    assert_ne!(state.local.spec.legs, legs_before);

    // Cambiar el equipo de un humano pasa por el selector jerárquico.
    activate_row(&mut state, "H1 ·");
    assert_eq!(state.screen, Screen::TeamPicker);
    // País → división → equipo (estilo PES).
    for _ in 0..2 {
        let index = state
            .menu_items()
            .iter()
            .position(|item| {
                matches!(
                    item.action,
                    rb_ui::Action::PickerCountry(_) | rb_ui::Action::PickerDivision(_)
                )
            })
            .expect("el selector entra a país y división");
        state.set_cursor(index);
        state.activate();
    }
    let first_team = state
        .menu_items()
        .iter()
        .position(|item| matches!(item.action, rb_ui::Action::PickTeam(_)))
        .expect("el selector lista equipos");
    state.set_cursor(first_team);
    state.activate();
    assert_eq!(state.screen, Screen::LocalSetup);
}

// ---------------------------------------------------------------------------
// Persistencia de los modos
// ---------------------------------------------------------------------------

#[test]
fn ladder_and_local_and_draft_save_and_load() {
    let dir = rb_core::testing::tmp_root().join(format!(
        "rustball-modes-persist-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let mut state = fast_state();
    state.set_save_dir(dir.clone());

    // Escalera: jugar una fecha, guardar y recuperar.
    state.navigate(Screen::LadderHub);
    activate_row(&mut state, "Nueva escalera");
    activate_row(&mut state, "Jugar el próximo partido");
    let played = state.ladder.state.as_ref().unwrap().played;
    activate_row(&mut state, "Guardar escalera");
    assert!(dir.join(rb_ui::LADDER_FILE).exists());
    state.ladder.state = None;
    activate_row(&mut state, "Cargar escalera guardada");
    assert_eq!(state.ladder.state.as_ref().unwrap().played, played);

    // Torneo local: arrancar, jugar, guardar y recuperar.
    state.navigate(Screen::LocalSetup);
    activate_row(&mut state, "Empezar torneo");
    activate_row(&mut state, "Jugar el próximo partido");
    let played = state.local.state.as_ref().unwrap().played_count();
    activate_row(&mut state, "Guardar torneo");
    assert!(dir.join(rb_ui::LOCAL_FILE).exists());
    state.local.state = None;
    state.navigate(Screen::LocalSetup);
    activate_row(&mut state, "Continuar torneo guardado");
    assert_eq!(state.local.state.as_ref().unwrap().played_count(), played);

    // Draft: empezar, elegir una vez, guardar y reanudar.
    state.navigate(Screen::DraftSetup);
    activate_row(&mut state, "Empezar draft");
    activate_row(&mut state, "Elegir el mejor disponible");
    let picks = state.draft.state.as_ref().unwrap().picks_made();
    activate_row(&mut state, "Guardar draft");
    assert!(dir.join(rb_ui::DRAFT_FILE).exists());
    state.draft.state = None;
    state.navigate(Screen::DraftSetup);
    activate_row(&mut state, "Reanudar draft guardado");
    assert_eq!(state.draft.state.as_ref().unwrap().picks_made(), picks);

    let _ = std::fs::remove_dir_all(&dir);
}
