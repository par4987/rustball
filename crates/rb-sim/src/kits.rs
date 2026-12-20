//! Colores de los kits en cancha y elección del kit del árbitro.
//!
//! La matemática de color (sRGB, CIELAB y ΔE00), el resolutor de kits y la
//! elección del kit del árbitro viven en `rb_data::kit`; este módulo los
//! re-exporta para no romper `rb_sim::kits::...` (ni `rb_sim::...`, porque
//! `lib.rs` hace `pub use kits::*`).
//!
//! [`match_kit_colors`] queda como proyección del resolutor único al orden que
//! espera el motor: `[local, visitante, arquero local, arquero visitante]`.
//!
//! El motor expone el resultado a la capa de render con
//! [`crate::MatchEngine::referee_kit_color`] y
//! [`crate::MatchEngine::on_pitch_kit_colors`]: `rb-render`/`rb-app` pueden
//! dibujar al árbitro con ese color en vez de elegirlo por su cuenta.
//! [`crate::MatchEngine::set_on_pitch_kit_colors`] permite además recalcularlo
//! con los kits exactos que resolvió la app.
//!
//! # Cómo se elige el quinto color
//!
//! El árbitro no elige de una lista corta: se evalúa una malla densa y
//! determinista de candidatos (círculo cromático en tres tonos más una familia
//! de neutros) y se queda el que **maximiza la distancia mínima** (ΔE00) a los
//! cuatro kits en cancha. Con eso el kit elegido es el quinto color más
//! separado posible de los dos equipos y de sus dos arqueros, no el menos malo
//! de una paleta fija. Ante un empate (o una diferencia imperceptible) se
//! prefiere el color neutro: negro o blanco primero y el amarillo clásico
//! después, como se documenta en [`neutrality_bonus`].
//!
//! Los verdes quedan fuera de la malla: el árbitro se perdería contra el
//! césped ([`blends_with_grass`]).

use rb_data::TeamColors;

pub use rb_data::kit::{
    alternate_color, blends_with_grass, color_distance, colors_clash, delta_e2000,
    delta_e2000_lab, delta_e76, kits_clash, neutrality_bonus, on_pitch_kits, referee_candidates,
    referee_contrast, referee_kit, select_match_kits, select_match_kits_with, KitChoice,
    KitPriority, KitSource, Lab, MatchKits, Rgb, TeamKit, TeamSide, ALTERNATE_COUNT,
    CLASSIC_REFEREE_YELLOW, CLASH_THRESHOLD, DEFAULT_KIT_PRIORITY, KIT_CLASH_THRESHOLD,
    MIN_REFEREE_CONTRAST, NEUTRALITY_BONUS, REFEREE_KITS, SAFETY_COLORS,
};

/// Los cuatro kits que se ven en cancha después de resolver choques de color,
/// en el orden `[local, visitante, arquero local, arquero visitante]`.
///
/// Es una proyección del resolutor único ([`select_match_kits`]): el motor no
/// guarda el origen de cada color, sólo los cuatro colores que se dibujan.
pub fn match_kit_colors(colors: &[TeamColors; 2]) -> [Rgb; 4] {
    let kits = select_match_kits(&colors[0], &colors[1]);
    [
        kits.home.outfield.color,
        kits.away.outfield.color,
        kits.home.goalkeeper.color,
        kits.away.goalkeeper.color,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color(hex: &str) -> Rgb {
        Rgb::from_hex(hex).expect("hex válido")
    }

    #[test]
    fn hex_round_trip_and_invalid_values() {
        assert_eq!(color("#E30613").to_hex(), "#E30613");
        assert_eq!(color("0055A4"), Rgb::new(0, 85, 164));
        // El resolutor único acepta la forma corta #RGB (la que también
        // acepta rb-ui): antes este espejo la rechazaba y era una divergencia.
        assert_eq!(Rgb::from_hex("#FFF"), Some(Rgb::WHITE));
        assert_eq!(Rgb::from_hex("#GGGGGG"), None);
        assert_eq!(Rgb::from_hex(""), None);
    }

    #[test]
    fn same_color_has_zero_distance_and_black_white_the_maximum() {
        assert_eq!(color("#123456").delta_e(color("#123456")), 0.0);
        let black_white = color("#000000").delta_e(color("#FFFFFF"));
        assert!(
            black_white > MIN_REFEREE_CONTRAST,
            "negro y blanco deben ser lo más distinto: {black_white}"
        );
        // Dos tonos de verde cercanos se distinguen poco aunque en RGB difieran.
        let near = color("#0B6E4F").delta_e(color("#0B7050"));
        assert!(near < 2.0, "verdes casi iguales: {near}");
    }

    #[test]
    fn distance_is_symmetric() {
        let a = color("#E30613");
        let b = color("#0055A4");
        assert!((a.delta_e(b) - b.delta_e(a)).abs() < 1e-4);
    }

    #[test]
    fn the_chosen_shirt_is_the_best_candidate_up_to_the_neutral_tiebreak() {
        // El árbitro elegido nunca puede estar peor que el mejor candidato por
        // más que el desempate neutro (que como máximo vale NEUTRALITY_BONUS).
        let cases: [&[&str]; 7] = [
            &["#E30613", "#0055A4", "#0B6E4F", "#7A1FA2"],
            &["#F2D030", "#28D0DC", "#E840A0", "#FA8228"],
            &["#121216", "#121216", "#FFFFFF", "#FFFFFF"],
            &["#E840A0", "#E840A0", "#FA8228", "#FA8228"],
            &["#00AA00", "#0B6E4F", "#1B5E20", "#4CAF50"],
            &["#FFFFFF", "#F0F0F0", "#E0E0E0", "#101010"],
            &["#0033A0", "#75AADB", "#5CBFEB", "#001F5C"],
        ];
        for case in cases {
            let kits: Vec<Rgb> = case.iter().map(|hex| color(hex)).collect();
            let shirt = referee_kit(&kits);
            let best = referee_candidates()
                .into_iter()
                .map(|candidate| referee_contrast(candidate, &kits))
                .fold(f32::NEG_INFINITY, f32::max);
            let chosen = referee_contrast(shirt, &kits);
            assert!(
                chosen + NEUTRALITY_BONUS + 1e-3 >= best,
                "{case:?}: eligió {} con {chosen}, el mejor candidato da {best}",
                shirt.to_hex()
            );
        }
    }

    #[test]
    fn a_referee_shirt_never_looks_like_grass() {
        for candidate in referee_candidates() {
            assert!(
                !blends_with_grass(candidate),
                "{} se confunde con el césped",
                candidate.to_hex()
            );
        }
    }

    #[test]
    fn neutral_colors_win_the_tiebreak() {
        // Negro, blanco y grises tienen la ventaja; un magenta vivo no.
        assert_eq!(neutrality_bonus(color("#121216")), NEUTRALITY_BONUS);
        assert_eq!(neutrality_bonus(color("#F0F0F4")), NEUTRALITY_BONUS);
        assert_eq!(neutrality_bonus(color("#808082")), NEUTRALITY_BONUS);
        assert_eq!(neutrality_bonus(color("#E840A0")), 0.0);
        // El amarillo clásico entra por la mitad de la ventaja.
        assert!(neutrality_bonus(CLASSIC_REFEREE_YELLOW) > 0.0);
        assert!(neutrality_bonus(CLASSIC_REFEREE_YELLOW) < NEUTRALITY_BONUS);
    }

    #[test]
    fn every_pair_of_world_teams_gets_a_distinguishable_referee() {
        // Exhaustivo sobre el mundo de ejemplo: todos los pares ordenados de
        // equipos, con sus cuatro kits reales ya resueltos, deben dejar una
        // camiseta de árbitro claramente distinta de las cuatro.
        let world = rb_data::World::sample();
        let colors: Vec<TeamColors> = world
            .teams
            .values()
            .map(|team| team.colors.clone())
            .collect();
        assert!(colors.len() >= 40, "mundo de ejemplo chico: {}", colors.len());
        let mut checked = 0usize;
        let mut worst = f32::INFINITY;
        let mut worst_case = String::new();
        for home in &colors {
            for away in &colors {
                let pair = [home.clone(), away.clone()];
                let kits = match_kit_colors(&pair);
                let shirt = referee_kit(&kits);
                let contrast = referee_contrast(shirt, &kits);
                if contrast < worst {
                    worst = contrast;
                    worst_case = format!(
                        "{} ({}) vs {} ({}): árbitro {}",
                        home.primary, home.goalkeeper, away.primary, away.goalkeeper,
                        shirt.to_hex()
                    );
                }
                assert!(
                    contrast >= MIN_REFEREE_CONTRAST,
                    "par {}/{}/{}//{}: árbitro {} con contraste {contrast}",
                    home.primary,
                    away.primary,
                    home.goalkeeper,
                    away.goalkeeper,
                    shirt.to_hex()
                );
                checked += 1;
            }
        }
        assert!(checked > 1000, "se esperaban miles de pares, hubo {checked}");
        assert!(
            worst >= MIN_REFEREE_CONTRAST,
            "peor par: {worst} ({worst_case})"
        );
    }

    #[test]
    fn referee_never_matches_any_kit() {
        // Combinaciones difíciles: los cuatro kits de la misma familia, los
        // cuatro iguales y una mezcla que incluye el propio amarillo.
        let cases: [&[&str]; 5] = [
            &["#F2D030", "#F2D030", "#F2D030", "#F2D030"],
            &["#E840A0", "#E840A0", "#FA8228", "#FA8228"],
            &["#121216", "#121216", "#FFFFFF", "#FFFFFF"],
            &["#F2D030", "#28D0DC", "#E840A0", "#FA8228"],
            &["#E30613", "#FFFFFF", "#00AA00", "#FF8800"],
        ];
        for case in cases {
            let kits: Vec<Rgb> = case.iter().map(|hex| color(hex)).collect();
            let shirt = referee_kit(&kits);
            let contrast = referee_contrast(shirt, &kits);
            assert!(
                contrast >= MIN_REFEREE_CONTRAST,
                "{case:?}: eligió {} con contraste {contrast}",
                shirt.to_hex()
            );
            // Y no es ninguna de las camisetas en cancha.
            assert!(kits.iter().all(|kit| *kit != shirt));
        }
    }

    #[test]
    fn choice_is_deterministic() {
        let kits = [
            color("#E30613"),
            color("#F2D030"),
            color("#00AA00"),
            color("#28D0DC"),
        ];
        assert_eq!(referee_kit(&kits), referee_kit(&kits));
    }

    #[test]
    fn any_four_kits_from_the_palette_still_leave_a_contrasting_shirt() {
        // Garantía fuerte: aun con los peores cuatro kits posibles (todos los
        // colores de la propia paleta, con repetición) siempre hay una camiseta
        // de árbitro suficientemente distinta.
        let mut worst = f32::INFINITY;
        for a in REFEREE_KITS {
            for b in REFEREE_KITS {
                for c in REFEREE_KITS {
                    for d in REFEREE_KITS {
                        let kits = [a, b, c, d];
                        let shirt = referee_kit(&kits);
                        worst = worst.min(referee_contrast(shirt, &kits));
                    }
                }
            }
        }
        assert!(
            worst >= MIN_REFEREE_CONTRAST,
            "peor contraste posible: {worst}"
        );
    }

    #[test]
    fn on_pitch_kits_reads_the_four_team_colors() {
        let colors = [
            TeamColors {
                primary: "#E30613".into(),
                goalkeeper: "#00AA00".into(),
                ..TeamColors::default()
            },
            TeamColors {
                primary: "#0055A4".into(),
                goalkeeper: "#FF8800".into(),
                ..TeamColors::default()
            },
        ];
        assert_eq!(
            on_pitch_kits(&colors),
            vec![
                color("#E30613"),
                color("#0055A4"),
                color("#00AA00"),
                color("#FF8800")
            ]
        );
        // Un color inválido no rompe: se ignora.
        let broken = [
            TeamColors {
                primary: "no-es-color".into(),
                goalkeeper: "#00AA00".into(),
                ..TeamColors::default()
            },
            TeamColors::default(),
        ];
        assert_eq!(on_pitch_kits(&broken).len(), 3);
    }

    #[test]
    fn ciede2000_matches_the_sharma_reference_pairs() {
        // Pares de referencia publicados por Sharma, Wu y Dalal (2005).
        let pairs = [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 3.1571, -77.2803], [50.0, 0.0, -82.7485], 2.8615),
            ([50.0, 2.8361, -74.0200], [50.0, 0.0, -82.7485], 3.4412),
            ([50.0, -1.3802, -84.2814], [50.0, 0.0, -82.7485], 1.0000),
            ([50.0, -1.1848, -84.8006], [50.0, 0.0, -82.7485], 1.0000),
            ([50.0, -0.9009, -85.5211], [50.0, 0.0, -82.7485], 1.0000),
        ];
        for (a, b, expected) in pairs {
            let got = delta_e2000_lab(a, b);
            assert!(
                (got - expected).abs() < 0.0002,
                "{a:?} vs {b:?}: esperado {expected}, obtenido {got}"
            );
            // Simétrica.
            assert!((delta_e2000_lab(b, a) - got).abs() < 0.0002);
        }
        // Mismo color: distancia cero.
        assert!(delta_e2000_lab([50.0, 10.0, -20.0], [50.0, 10.0, -20.0]).abs() < 1e-5);
    }

    /// Equipos reales con sus colores aproximados de camiseta titular y
    /// suplente: una mezcla de ligas y de familias cromáticas.
    fn real_teams() -> Vec<TeamColors> {
        let teams: [(&str, &str); 20] = [
            ("#0033A0", "#FFD700"), // Boca
            ("#FFFFFF", "#E30613"), // River
            ("#75AADB", "#FFFFFF"), // Racing
            ("#E30613", "#FFFFFF"), // Independiente
            ("#0033A0", "#E30613"), // San Lorenzo
            ("#A50044", "#004D98"), // Barcelona
            ("#FFFFFF", "#FEBE10"), // Real Madrid
            ("#000000", "#FFFFFF"), // Juventus
            ("#E30613", "#000000"), // Milan
            ("#0068A8", "#000000"), // Inter
            ("#6CABDD", "#1C2C5B"), // Manchester City
            ("#C8102E", "#00B2A9"), // Liverpool
            ("#EF0107", "#FFFFFF"), // Arsenal
            ("#034694", "#FFFFFF"), // Chelsea
            ("#004170", "#DA291C"), // PSG
            ("#DC052D", "#0066B2"), // Bayern
            ("#FDE100", "#000000"), // Dortmund
            ("#FFFFFF", "#D2122E"), // Ajax
            ("#E30613", "#000000"), // Flamengo
            ("#006437", "#FFFFFF"), // Palmeiras
        ];
        // Arqueros clásicos rotando: verde, naranja, amarillo, negro, gris,
        // cian, magenta... así también se prueban choques entre arqueros.
        let keeper_colors = [
            "#00AA00", "#FF8800", "#F2D030", "#202024", "#9A9AA0", "#28D0DC", "#E840A0",
            "#7A1FA2",
        ];
        teams
            .iter()
            .enumerate()
            .map(|(index, (primary, secondary))| TeamColors {
                primary: (*primary).into(),
                secondary: (*secondary).into(),
                goalkeeper: keeper_colors[index % keeper_colors.len()].into(),
                text: "#FFFFFF".into(),
            })
            .collect()
    }

    #[test]
    fn the_resolved_kits_of_a_real_match_are_all_distinguishable() {
        let teams = real_teams();
        for home in &teams {
            for away in &teams {
                let kits = match_kit_colors(&[home.clone(), away.clone()]);
                for (index, a) in kits.iter().enumerate() {
                    for b in &kits[index + 1..] {
                        assert!(
                            !kits_clash(*a, *b),
                            "{} vs {}: {} choca con {} ({})",
                            home.primary,
                            away.primary,
                            a.to_hex(),
                            b.to_hex(),
                            a.delta_e2000(*b)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_referee_is_never_confusable_with_the_real_kits_of_a_match() {
        // Todos los pares ordenados de equipos reales: el quinto color debe
        // quedar lejos de los cuatro que se ven (campo y arqueros resueltos).
        let teams = real_teams();
        let mut worst = f32::INFINITY;
        let mut worst_case = String::new();
        for home in &teams {
            for away in &teams {
                let kits = match_kit_colors(&[home.clone(), away.clone()]);
                let shirt = referee_kit(&kits);
                let contrast = referee_contrast(shirt, &kits);
                if contrast < worst {
                    worst = contrast;
                    worst_case = format!(
                        "{} ({}) vs {} ({}): árbitro {}",
                        home.primary, home.goalkeeper, away.primary, away.goalkeeper,
                        shirt.to_hex()
                    );
                }
            }
        }
        assert!(
            worst >= MIN_REFEREE_CONTRAST,
            "peor par real: {worst} ({worst_case})"
        );
    }

    #[test]
    fn a_red_referee_shirt_is_replaced_when_the_team_wears_red() {
        // Caso que el usuario vio: el rival de rojo y el árbitro de rojo.
        let kits = [
            color("#C8102E"),
            color("#E30613"),
            color("#00AA00"),
            color("#F2D030"),
        ];
        let shirt = referee_kit(&kits);
        assert!(
            shirt.delta_e2000(color("#C8102E")) >= MIN_REFEREE_CONTRAST,
            "{} se parece al rival rojo",
            shirt.to_hex()
        );
        assert!(shirt.delta_e2000(color("#E30613")) >= MIN_REFEREE_CONTRAST);
    }
}
