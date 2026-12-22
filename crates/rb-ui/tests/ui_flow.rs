//! Flujo completo usando solo la API pública de `rb-ui` (sin tocar internos).
//!
//! Sirve como contrato para futuros frontends: ventana, consola o tests.

use rb_sim::{MatchConfig, MatchEngine};
use rb_ui::{status_lines, Action, AppState, PromptTarget, Screen, ScreenInfo, TeamField};

/// Baja la jerarquía del selector (país -> división) hasta la lista de equipos.
fn enter_team_stage(state: &mut AppState) {
    for _ in 0..2 {
        let index = state
            .menu_items()
            .iter()
            .position(|item| {
                matches!(
                    item.action,
                    Action::PickerCountry(_) | Action::PickerDivision(_)
                )
            })
            .expect("hay países y divisiones");
        state.set_cursor(index);
        state.activate();
    }
}

/// Elige el primer equipo disponible navegando la jerarquía completa.
fn pick_first_team(state: &mut AppState) -> rb_data::TeamId {
    enter_team_stage(state);
    let index = state
        .menu_items()
        .iter()
        .position(|item| matches!(item.action, Action::PickTeam(_)))
        .expect("hay equipos en el selector");
    let team = match state.menu_items()[index].action {
        Action::PickTeam(team) => team,
        _ => unreachable!(),
    };
    state.set_cursor(index);
    state.activate();
    team
}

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
    // El selector abre en el primer nivel: país -> división -> equipo.
    pick_first_team(&mut state);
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
fn choose_teams_edit_formations_then_play() {
    let mut state = AppState::sample();
    state.navigate(Screen::FriendlySetup);

    // Local: activar «Local» y elegir el primer equipo de la jerarquía.
    state.set_cursor(0);
    state.activate();
    assert_eq!(state.screen, Screen::TeamPicker);
    let home = pick_first_team(&mut state);

    // Visitante: se usa la búsqueda para elegir otro equipo distinto.
    let away_item = state
        .menu_items()
        .iter()
        .position(|item| item.label.starts_with("Visitante"))
        .expect("ítem visitante");
    state.set_cursor(away_item);
    state.activate();
    let other_name = state
        .world
        .teams
        .values()
        .find(|team| team.id != home)
        .expect("hay más de un equipo")
        .name
        .clone();
    state.picker_set_query(&other_name);
    let other_team = state
        .menu_items()
        .iter()
        .position(|item| matches!(&item.action, Action::PickTeam(id) if *id != home))
        .expect("hay otro equipo");
    state.set_cursor(other_team);
    state.activate();
    let away = state.friendly_away.expect("visitante elegido");
    assert_ne!(home, away);

    // Formación de ambos equipos antes de jugar (el prompt del editor).
    for (team, formation) in [(home, "4-4-2"), (away, "3-5-2")] {
        state.begin_prompt(rb_ui::PromptTarget::Team(
            team,
            rb_ui::TeamField::Formation,
        ));
        state.submit_prompt(formation).unwrap();
    }
    assert_eq!(state.world.team(home).unwrap().tactics.formation.name, "4-4-2");
    assert_eq!(state.world.team(away).unwrap().tactics.formation.name, "3-5-2");

    // Iniciar el partido usa las formaciones editadas.
    let play = state
        .menu_items()
        .iter()
        .position(|item| item.label.contains("Jugar amistoso"))
        .expect("ítem jugar");
    state.set_cursor(play);
    state.activate();
    assert_eq!(state.screen, Screen::MatchResult);
    let report = state.last_match.as_ref().expect("partido jugado");
    assert_eq!((report.home, report.away), (home, away));

    let engine = MatchEngine::new(
        &state.world,
        MatchConfig::friendly(&state.world, home, away, 7),
    );
    assert_eq!(engine.teams[0].formation.name, "4-4-2");
    assert_eq!(engine.teams[1].formation.name, "3-5-2");
}

#[test]
fn team_picker_shows_hierarchy_entries() {
    let mut state = AppState::sample();
    state.navigate(Screen::FriendlySetup);
    state.set_cursor(0);
    state.activate();
    assert_eq!(state.screen, Screen::TeamPicker);

    let items = state.menu_items();
    let countries = items
        .iter()
        .filter(|item| matches!(item.action, Action::PickerCountry(_)))
        .count();
    assert!(countries >= 8, "países en el primer nivel: {countries}");
    assert!(
        items
            .iter()
            .any(|item| item.action == Action::PickerCountry(rb_ui::PickerScope::National)),
        "las selecciones son una categoría propia"
    );
    assert!(
        items.last().unwrap().action == Action::Back,
        "el menú cierra con Volver"
    );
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
    let dir = rb_core::testing::tmp_root().join(format!("rustball-ui-integration-{}", std::process::id()));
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
fn app_state_files_are_not_listed_or_overwritten_as_saves() {
    let dir = rb_core::testing::tmp_root().join(format!(
        "rustball-ui-integration-state-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let profile = r#"{"version":1,"stats":{"matches_played":5}}"#;
    std::fs::write(dir.join("profile.json"), profile).unwrap();
    std::fs::write(dir.join("display.json"), r#"{"width":1280}"#).unwrap();
    std::fs::write(dir.join("controls.json"), r#"{"bindings":[]}"#).unwrap();
    std::fs::write(dir.join("audio.cfg"), "master=80\n").unwrap();

    let mut state = AppState::sample();
    state.set_save_dir(dir.clone());
    state.refresh_saves();
    assert!(
        state.saves.is_empty(),
        "sólo hay estado de la app: {:?}",
        state.saves
    );
    let saved = status_lines(&state, ScreenInfo::new(false, 1600, 900))
        .into_iter()
        .find(|line| line.label == "GUARDADO")
        .expect("el menú principal muestra la línea GUARDADO");
    assert_eq!(saved.value, "Sin partidas guardadas");

    // Guardar con un nombre reservado falla y no toca profile.json.
    state.begin_prompt(PromptTarget::Save);
    let error = state.submit_prompt("profile").unwrap_err();
    assert!(error.contains("reservado"), "{error}");
    assert_eq!(
        std::fs::read_to_string(dir.join("profile.json")).unwrap(),
        profile
    );
    state.cancel_prompt();

    // Una partida normal sí se guarda, se lista y no tapa el perfil.
    state.begin_prompt(PromptTarget::Save);
    state.submit_prompt("mi mundo").unwrap();
    assert_eq!(state.saves.len(), 1);
    assert_eq!(state.saves[0].name, "mi-mundo");
    assert_eq!(
        std::fs::read_to_string(dir.join("profile.json")).unwrap(),
        profile
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn picker_search_through_public_api() {
    let mut state = AppState::sample();
    state.navigate(Screen::FriendlySetup);
    state.set_cursor(0);
    state.activate();
    assert_eq!(state.screen, Screen::TeamPicker);

    let (target, target_name) = state
        .world
        .teams
        .values()
        .find(|team| team.name.contains("Sur"))
        .map(|team| (team.id, team.name.clone()))
        .expect("equipo de ejemplo")
        ;

    // El prompt dedicado aplica el filtro al enviar el texto. El mundo de
    // ejemplo crece con las ligas, así que buscamos el nombre completo (único)
    // en vez de un fragmento compartido por varios equipos.
    state.begin_prompt(PromptTarget::PickerSearch);
    state.submit_prompt(&target_name).unwrap();
    assert_eq!(state.picker_query(), target_name);
    assert!(state.picker_result_count() >= 1);
    let position = state
        .menu_items()
        .iter()
        .position(|item| item.action == rb_ui::Action::PickTeam(target))
        .expect("el equipo buscado está en la lista");
    state.set_cursor(position);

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
    let total = state.sorted_team_ids().len();

    state.picker_set_query("sur");
    assert!(state.picker_result_count() < total);
    state.begin_prompt(PromptTarget::PickerSearch);
    state.submit_prompt("").unwrap();
    assert_eq!(state.picker_query(), "");
    assert_eq!(state.sorted_team_ids().len(), total);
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
