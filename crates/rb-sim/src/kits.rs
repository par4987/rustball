//! Colores de los kits en cancha y elección del kit del árbitro.
//!
//! `rb-sim` no depende de `rb-ui`, así que acá vive la lógica equivalente a
//! `rb_ui::select_match_kits` en lo que el árbitro necesita: los cuatro kits
//! que se ven en cancha (camiseta de cada equipo y de cada arquero) y una
//! paleta de árbitro de la que se elige el color **más contrastante** contra
//! todos ellos.
//!
//! El motor expone el resultado a la capa de render con
//! [`crate::MatchEngine::referee_kit_color`] y
//! [`crate::MatchEngine::on_pitch_kit_colors`]: `rb-render`/`rb-app` pueden
//! dibujar al árbitro con ese color en vez de elegirlo por su cuenta.
//!
//! `rb-sim` no puede depender de `rb-ui` (es la capa de arriba), así que acá no
//! se aplica la resolución de choques de `rb_ui::select_match_kits`: se parte de
//! los colores crudos de [`TeamColors`] (titular y arquero de cada equipo). La
//! app, que sí tiene `rb-ui`, puede recalcular la camiseta del árbitro con los
//! kits ya resueltos llamando a [`referee_kit`]/[`referee_contrast`] con esos
//! colores; el motor expone su propia elección como respaldo determinista.
//!
//! La distancia entre colores se mide en CIELAB (ΔE76), que se corresponde
//! mejor con lo que el ojo distingue que la distancia euclídea en RGB: dos
//! colores pueden estar lejos en RGB y verse casi iguales (y al revés).

use rb_data::TeamColors;

/// Color RGB de 8 bits por canal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Color a partir de un texto `#RRGGBB` (o `RRGGBB`). Devuelve `None` si
    /// el texto no tiene seis dígitos hexadecimales.
    pub fn from_hex(text: &str) -> Option<Self> {
        let hex = text.trim().trim_start_matches('#');
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    /// Texto `#RRGGBB` equivalente.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Luminancia relativa (0 = negro, 1 = blanco), con la corrección gamma
    /// del estándar sRGB.
    pub fn luminance(self) -> f32 {
        let channel = |value: u8| {
            let c = value as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }

    /// Coordenadas CIELAB (D65) del color.
    pub fn lab(self) -> [f32; 3] {
        let channel = |value: u8| {
            let c = value as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let r = channel(self.r);
        let g = channel(self.g);
        let b = channel(self.b);
        // sRGB -> XYZ (D65).
        let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
        let f = |t: f32| {
            if t > 0.008_856 {
                t.cbrt()
            } else {
                7.787 * t + 16.0 / 116.0
            }
        };
        let (fx, fy, fz) = (f(x), f(y), f(z));
        [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
    }

    /// Distancia perceptual ΔE76 entre dos colores (0 = iguales).
    pub fn delta_e(self, other: Rgb) -> f32 {
        let a = self.lab();
        let b = other.lab();
        let dl = a[0] - b[0];
        let da = a[1] - b[1];
        let db = a[2] - b[2];
        (dl * dl + da * da + db * db).sqrt()
    }
}

/// Contraste mínimo (ΔE76) que se le exige al árbitro contra cada camiseta en
/// cancha para considerarlo claramente distinguible.
pub const MIN_REFEREE_CONTRAST: f32 = 30.0;

/// Paleta de camisetas de árbitro, en orden de preferencia ante un empate.
///
/// Arranca con el amarillo clásico y suma tonos muy separados entre sí en el
/// círculo cromático (y también en luminancia: negro y blanco) para que, sea
/// cual sea la combinación de los cuatro kits, haya siempre una opción lejos
/// de todos. No hay verde: el árbitro se perdería contra el césped.
pub const REFEREE_KITS: [Rgb; 8] = [
    Rgb::new(242, 208, 48),  // amarillo clásico
    Rgb::new(18, 18, 22),    // negro
    Rgb::new(240, 240, 244), // blanco
    Rgb::new(40, 208, 220),  // cian
    Rgb::new(232, 64, 160),  // magenta
    Rgb::new(250, 130, 40),  // naranja
    Rgb::new(122, 60, 224),  // violeta
    Rgb::new(220, 40, 48),   // rojo
];

/// Camisetas base que se ven en cancha: la titular de cada equipo y la de cada
/// arquero (local, visitante, arquero local y arquero visitante).
///
/// Son los colores crudos de `TeamColors`, no los que resuelve `rb-ui` cuando
/// hay choque entre equipos: ver la nota del módulo.
pub fn on_pitch_kits(colors: &[TeamColors; 2]) -> Vec<Rgb> {
    [
        &colors[0].primary,
        &colors[1].primary,
        &colors[0].goalkeeper,
        &colors[1].goalkeeper,
    ]
    .into_iter()
    .filter_map(|hex| Rgb::from_hex(hex))
    .collect()
}

/// Camiseta de árbitro que más se diferencia de **todos** los kits en cancha.
///
/// Maximiza la distancia mínima (ΔE76) contra los kits; a igualdad (o ante un
/// empate dentro de un margen) gana la primera de [`REFEREE_KITS`]. Sin kits
/// válidos devuelve el amarillo clásico.
pub fn referee_kit(kits: &[Rgb]) -> Rgb {
    let mut best = REFEREE_KITS[0];
    if kits.is_empty() {
        return best;
    }
    let mut best_distance = f32::NEG_INFINITY;
    for shirt in REFEREE_KITS {
        let distance = kits
            .iter()
            .map(|kit| shirt.delta_e(*kit))
            .fold(f32::INFINITY, f32::min);
        if distance > best_distance + 0.5 {
            best = shirt;
            best_distance = distance;
        }
    }
    best
}

/// Contraste (ΔE76) mínimo del kit de árbitro contra cada kit en cancha.
pub fn referee_contrast(referee: Rgb, kits: &[Rgb]) -> f32 {
    kits.iter()
        .map(|kit| referee.delta_e(*kit))
        .fold(f32::INFINITY, f32::min)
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
        assert_eq!(Rgb::from_hex("#FFF"), None);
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
    fn classic_yellow_wins_when_no_kit_is_yellow() {
        let kits = [
            color("#E30613"),
            color("#0055A4"),
            color("#0B6E4F"),
            color("#7A1FA2"),
        ];
        let shirt = referee_kit(&kits);
        assert_eq!(shirt, REFEREE_KITS[0], "sin amarillos gana el clásico");
        assert!(referee_contrast(shirt, &kits) >= MIN_REFEREE_CONTRAST);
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
}
