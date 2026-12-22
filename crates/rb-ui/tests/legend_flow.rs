//! Carrera «Ser leyenda» completa usando solo la API pública de `rb-ui`.
//!
//! Recorre el mismo camino que un frontend: menús, activación de ítems y
//! comandos expuestos, sin tocar internos del crate.

use rb_ui::{AppState, Screen};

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
fn legend_season_market_and_retirement_through_public_api() {
    let mut state = AppState::sample();
    state.navigate(Screen::LegendSetup);
    activate_label(&mut state, "Iniciar leyenda");
    assert_eq!(state.screen, Screen::LegendHub);
    assert!(state.legend.is_some());

    // Temporada completa con el motor compartido (rb-comp + rb-sim).
    activate_label(&mut state, "Simular resto de la temporada");
    {
        let legend = state.legend.as_ref().expect("leyenda activa");
        assert!(legend.season_finished);
        assert_eq!(legend.history.len(), 1);
        assert!(legend.stats.matches > 0);
        assert!(
            !legend.offers.is_empty(),
            "una buena temporada genera ofertas"
        );
        assert!(legend.position(&state.world) >= 1);
    }

    // Mercado: aceptar la primera oferta cambia de club para la próxima temporada.
    let old_club = state.legend.as_ref().unwrap().club;
    state.navigate(Screen::LegendMarket);
    activate_label(&mut state, "Aceptar oferta");
    assert_ne!(state.legend.as_ref().unwrap().club, old_club);
    assert_eq!(state.screen, Screen::LegendHub);
    assert_eq!(state.legend.as_ref().unwrap().round, 0);

    // Retiro manual a partir de los 30 años y resumen disponible.
    state.legend.as_mut().unwrap().player.age = rb_ui::LEGEND_RETIRE_AGE;
    activate_label(&mut state, "Retirarse");
    {
        let legend = state.legend.as_ref().unwrap();
        assert!(legend.retired);
        assert!(legend.summary.is_some());
    }
    activate_label(&mut state, "Ver resumen");
    assert_eq!(state.screen, Screen::LegendStats);
    assert!(state.view().to_text().contains("Resumen de retiro"));
}

#[test]
fn legend_setup_prompt_and_save_flow() {
    let dir = rb_core::testing::tmp_root().join(format!("rustball-legend-flow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut state = AppState::sample();
    state.set_save_dir(dir.clone());
    state.navigate(Screen::LegendSetup);
    state.begin_prompt(rb_ui::PromptTarget::Legend(rb_ui::LegendField::Name));
    state.submit_prompt("El Diez").unwrap();
    assert_eq!(state.legend_setup.name, "El Diez");

    activate_label(&mut state, "Iniciar leyenda");
    activate_label(&mut state, "Guardar leyenda");
    state.submit_prompt("mi-leyenda").unwrap();
    assert!(
        state
            .legend_saves
            .iter()
            .any(|slot| slot.name == "mi-leyenda"),
        "la leyenda guardada debería aparecer en la lista"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
