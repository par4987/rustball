//! Mercado y contratos de la carrera usando solo la API pública de `rb-ui`.
//!
//! Recorre el mismo camino que un frontend: navegar pantallas, activar ítems
//! del menú y leer el estado resultante, sin tocar internos del crate.

use rb_ui::{AppState, MarketOffer, OfferKind, OfferStatus, Screen};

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

/// Activa la primera acción `needle` que aparece después del encabezado que
/// contiene `heading` (el detalle largo vive en el encabezado, no en cada
/// acción).
fn activate_after_heading(state: &mut AppState, heading: &str, needle: &str) {
    let items = state.menu_items();
    let start = items
        .iter()
        .position(|item| item.label.contains(heading))
        .unwrap_or_else(|| panic!("no hay encabezado con '{heading}'"));
    let index = items
        .iter()
        .enumerate()
        .skip(start + 1)
        .find(|(_, item)| item.label.contains(needle))
        .map(|(index, _)| index)
        .unwrap_or_else(|| panic!("no hay acción '{needle}' después de '{heading}'"));
    state.set_cursor(index);
    state.activate();
}

fn start_career() -> AppState {
    let mut state = AppState::sample();
    state.navigate(Screen::CareerSetup);
    activate_label(&mut state, "Iniciar carrera");
    let team = state.career.as_ref().unwrap().team;
    state.world.team_mut(team).unwrap().budget = 1_000_000;
    state
}

#[test]
fn career_market_negotiation_through_public_api() {
    let mut state = start_career();
    let team = state.career.as_ref().unwrap().team;
    let candidate = state
        .career
        .as_ref()
        .unwrap()
        .market_candidates(&state.world)[0];
    let name = state.world.player(candidate).unwrap().name.clone();

    state.navigate(Screen::CareerMarket);
    activate_label(&mut state, &format!("Negociar por {name}"));

    // Si el club contraofert, se acepta; si aceptó de entrada, ya está fichado.
    if let Some(pending) = state
        .career
        .as_ref()
        .unwrap()
        .market
        .pending_transfer(candidate)
    {
        activate_after_heading(
            &mut state,
            &format!("{name} · te piden {}", pending.counter),
            "Aceptar contraoferta",
        );
    }
    assert_eq!(state.world.player(candidate).unwrap().team, Some(team));
    assert!(state
        .career
        .as_ref()
        .unwrap()
        .contract_of(candidate)
        .unwrap()
        .release_clause
        > 0);
}

#[test]
fn career_incoming_offer_through_public_api() {
    let mut state = start_career();
    let team = state.career.as_ref().unwrap().team;
    let player = state.career.as_ref().unwrap().squad_players(&state.world)[0];
    let buyer = state
        .world
        .teams
        .values()
        .find(|club| club.id != team)
        .unwrap()
        .id;
    state.world.team_mut(buyer).unwrap().budget = 1_000_000;
    let value = rb_ui::player_value(state.world.player(player).unwrap());
    let name = state.world.player(player).unwrap().name.clone();
    let buyer_short = state.world.team(buyer).unwrap().short_name.clone();
    // La carrera puede arrancar con ofertas propias: se vacían para que la
    // oferta armada acá sea la que muestra el menú.
    state.career.as_mut().unwrap().market.incoming.clear();
    state.career.as_mut().unwrap().market.incoming.push(MarketOffer {
        player,
        club: buyer,
        fee: value,
        wage: 100,
        years: 3,
        kind: OfferKind::Transfer,
        status: OfferStatus::Pending,
        counter_fee: 0,
    });
    let budget = state.career.as_ref().unwrap().budget(&state.world);

    state.navigate(Screen::CareerMarket);
    activate_after_heading(
        &mut state,
        &format!("{buyer_short} ofrece {value} por {name}"),
        "Aceptar oferta",
    );

    assert_eq!(state.world.player(player).unwrap().team, Some(buyer));
    assert!(state.career.as_ref().unwrap().budget(&state.world) > budget);
}

#[test]
fn career_renewal_through_public_api() {
    let mut state = start_career();
    let player = state.career.as_ref().unwrap().squad_players(&state.world)[0];
    let name = state.world.player(player).unwrap().name.clone();
    // Un sueldo alto hace que la oferta supere el pedido del jugador.
    state
        .career
        .as_mut()
        .unwrap()
        .contracts
        .set(player, rb_ui::Contract::new(2, 100_000));

    state.navigate(Screen::CareerContracts);
    activate_after_heading(&mut state, &format!("{name} · "), "Negociar renovación");

    let contract = state.career.as_ref().unwrap().contract_of(player).unwrap();
    assert!(contract.release_clause > 0);
    assert!(contract.years >= 1);
}
