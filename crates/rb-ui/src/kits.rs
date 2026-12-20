//! Elección de kits por partido para que dos equipos nunca salgan con
//! camisetas parecidas.
//!
//! La lógica vive en [`rb_data::kit`], junto a la matemática de color (sRGB,
//! CIELAB y ΔE00) y a la elección del kit del árbitro. Este módulo sólo
//! re-exporta ese superconjunto para que `rb_ui::kits::...` y los nombres que
//! `lib.rs` publica en la raíz del crate sigan funcionando igual.
//!
//! Es lógica pura: no dibuja ni depende de la app.

pub use rb_data::kit::{
    alternate_color, blends_with_grass, color_distance, colors_clash, delta_e2000,
    delta_e2000_lab, delta_e76, kits_clash, neutrality_bonus, on_pitch_kits, referee_candidates,
    referee_contrast, referee_kit, select_match_kits, select_match_kits_with, KitChoice,
    KitPriority, KitSource, Lab, MatchKits, Rgb, TeamKit, TeamSide, ALTERNATE_COUNT,
    CLASSIC_REFEREE_YELLOW, CLASH_THRESHOLD, DEFAULT_KIT_PRIORITY, KIT_CLASH_THRESHOLD,
    MIN_REFEREE_CONTRAST, NEUTRALITY_BONUS, REFEREE_KITS, SAFETY_COLORS,
};
