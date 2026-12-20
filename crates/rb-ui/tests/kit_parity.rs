//! Contrato de paridad del resolutor único de kits.
//!
//! `rb-sim` y `rb-ui` ya no tienen cada uno su espejo del resolutor: las dos
//! fachadas re-exportan la misma lógica de [`rb_data::kit`]. Este test fija ese
//! contrato sobre el mundo de ejemplo: los cuatro colores en cancha, el kit del
//! árbitro y los umbrales tienen que coincidir exactamente entre las dos.

use rb_data::{TeamColors, World};
use rb_ui::{select_match_kits, select_match_kits_with, KitPriority, Rgb, TeamSide};

/// Pares ordenados de equipos del mundo de ejemplo.
fn sample_pairs() -> Vec<[TeamColors; 2]> {
    let world = World::sample();
    let teams: Vec<TeamColors> = world
        .teams
        .values()
        .map(|team| team.colors.clone())
        .take(8)
        .collect();
    assert!(teams.len() >= 8, "mundo de ejemplo chico: {}", teams.len());
    let mut pairs = Vec::new();
    for home in &teams {
        for away in &teams {
            pairs.push([home.clone(), away.clone()]);
        }
    }
    pairs
}

#[test]
fn the_four_resolved_kits_agree_between_rb_sim_and_rb_ui() {
    for pair in sample_pairs() {
        let kits = select_match_kits(&pair[0], &pair[1]);
        let ui = [
            kits.outfield(TeamSide::Home),
            kits.outfield(TeamSide::Away),
            kits.goalkeeper(TeamSide::Home),
            kits.goalkeeper(TeamSide::Away),
        ];
        let sim = rb_sim::kits::match_kit_colors(&pair);
        assert_eq!(sim, ui, "{:?} vs {:?}", pair[0], pair[1]);

        // La prioridad también atraviesa las dos fachadas como el mismo objeto.
        let away_first = select_match_kits_with(&pair[0], &pair[1], KitPriority::Away);
        let sim_away_first =
            rb_sim::kits::select_match_kits_with(&pair[0], &pair[1], KitPriority::Away);
        assert_eq!(away_first, sim_away_first);
        assert_eq!(away_first.priority, KitPriority::Away);
    }
}

#[test]
fn the_referee_shirt_agrees_between_rb_sim_and_rb_ui() {
    for pair in sample_pairs() {
        let on_pitch = rb_sim::kits::match_kit_colors(&pair);
        let sim = rb_sim::kits::referee_kit(&on_pitch);
        let ui = rb_ui::kits::referee_kit(&on_pitch);
        assert_eq!(sim, ui, "{:?} vs {:?}", pair[0], pair[1]);
        assert_eq!(
            rb_sim::kits::referee_contrast(sim, &on_pitch),
            rb_ui::kits::referee_contrast(ui, &on_pitch)
        );
    }
}

#[test]
fn the_shared_constants_are_the_same_ones() {
    assert_eq!(rb_sim::kits::ALTERNATE_COUNT, rb_ui::kits::ALTERNATE_COUNT);
    assert_eq!(rb_sim::kits::CLASH_THRESHOLD, rb_ui::kits::CLASH_THRESHOLD);
    assert_eq!(
        rb_sim::kits::KIT_CLASH_THRESHOLD,
        rb_ui::kits::KIT_CLASH_THRESHOLD
    );
    assert_eq!(
        rb_sim::kits::MIN_REFEREE_CONTRAST,
        rb_ui::kits::MIN_REFEREE_CONTRAST
    );
    assert_eq!(rb_sim::kits::REFEREE_KITS, rb_ui::kits::REFEREE_KITS);
    assert_eq!(rb_sim::kits::SAFETY_COLORS, rb_ui::kits::SAFETY_COLORS);
    // La forma corta #RGB se acepta igual en las dos fachadas.
    assert_eq!(Rgb::from_hex("#F80"), Some(Rgb::new(255, 136, 0)));
    assert_eq!(
        rb_sim::kits::Rgb::from_hex("#F80"),
        Some(rb_sim::kits::Rgb::new(255, 136, 0))
    );
}
