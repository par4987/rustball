//! Flujo completo usando solo la API pública de `rb-ui` (sin tocar internos).
//!
//! Sirve como contrato para futuros frontends: ventana, consola o tests.

use rb_ui::{AppState, PromptTarget, Screen, TeamField};

#[test]
fn friendly_flow_through_public_api() {
    let mut state = AppState::sample();
    assert_eq!(state.screen, Screen::MainMenu);

    state.set_cursor(0); // Amistoso
    state.activate();
    assert_eq!(state.screen, Screen::FriendlySetup);

    state.set_cursor(0); // Local
    state.activate();
    assert_eq!(state.screen, Screen::TeamPicker);
    // El selector abre con los controles de búsqueda: se elige el primer equipo.
    let first_team = state
        .menu_items()
        .iter()
        .position(|item| matches!(item.action, rb_ui::Action::PickTeam(_)))
        .expect("hay equipos en el selector");
    state.set_cursor(first_team);
    state.activate();
    assert_eq!(state.screen, Screen::FriendlySetup);
    assert!(state.friendly_home.is_some());

    let play = state
        .menu_items()
        .iter()
        .position(|item| item.label.contains("Jugar"))
        .expect("ítem jugar");
    state.set_cursor(play);
    state.activate();
    assert_eq!(state.screen, Screen::MatchResult);
    assert!(state.last_match.is_some());

    let view = state.view();
    assert!(view.title.contains("Resultado"));
    assert!(view.to_text().contains(" - "));
}

#[test]
fn prompt_flow_edits_world_from_outside() {
    let mut state = AppState::sample();
    let team = *state.world.teams.keys().next().unwrap();
    state.selected_team = Some(team);
    state.navigate(Screen::TeamEditor);

    state.begin_prompt(PromptTarget::Team(team, TeamField::Name));
    let prompt = state.pending_prompt.clone().expect("prompt pendiente");
    assert_eq!(prompt.label, "Nombre");

    state.submit_prompt("Renombrado desde test").unwrap();
    assert_eq!(
        state.world.team(team).unwrap().name,
        "Renombrado desde test"
    );
}

#[test]
fn save_and_load_through_public_api() {
    let dir = std::env::temp_dir().join(format!("rustball-ui-integration-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut state = AppState::sample();
    state.set_save_dir(dir.clone());
    state.begin_prompt(PromptTarget::Save);
    state.submit_prompt("integracion").unwrap();
    assert_eq!(state.saves.len(), 1);

    let team = *state.world.teams.keys().next().unwrap();
    state.world.remove_team(team);
    state.run_command_load_for_test("integracion");
    assert!(state.world.team(team).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn picker_search_through_public_api() {
    let mut state = AppState::sample();
    state.navigate(Screen::FriendlySetup);
    state.set_cursor(0);
    state.activate();
    assert_eq!(state.screen, Screen::TeamPicker);

    let target = state
        .world
        .teams
        .values()
        .find(|team| team.name.contains("Sur"))
        .expect("equipo de ejemplo")
        .id;

    // El prompt dedicado aplica el filtro al enviar el texto.
    state.begin_prompt(PromptTarget::PickerSearch);
    state.submit_prompt("sur").unwrap();
    assert_eq!(state.picker_query(), "sur");
    assert_eq!(state.picker_result_count(), 1);
    assert_eq!(
        state.menu_items()[state.cursor].action,
        rb_ui::Action::PickTeam(target)
    );

    state.activate();
    assert_eq!(state.screen, Screen::FriendlySetup);
    assert_eq!(state.friendly_home, Some(target));
}

#[test]
fn picker_empty_search_clears_filter() {
    let mut state = AppState::sample();
    state.navigate(Screen::FriendlySetup);
    state.set_cursor(0);
    state.activate();
    let total = state.picker_result_count();

    state.picker_set_query("sur");
    assert!(state.picker_result_count() < total);
    state.begin_prompt(PromptTarget::PickerSearch);
    state.submit_prompt("").unwrap();
    assert_eq!(state.picker_query(), "");
    assert_eq!(state.picker_result_count(), total);
}

/// Helper de test: la consola usa `Command::LoadSave`, expuesto en el crate.
trait LoadHelper {
    fn run_command_load_for_test(&mut self, name: &str);
}

impl LoadHelper for AppState {
    fn run_command_load_for_test(&mut self, name: &str) {
        // Se navega a Guardar/Cargar y se activa el ítem de carga del slot.
        self.navigate(Screen::SaveLoad);
        let index = self
            .menu_items()
            .iter()
            .position(|item| item.label == format!("Cargar {name}"))
            .expect("slot de carga");
        self.set_cursor(index);
        self.activate();
    }
}
