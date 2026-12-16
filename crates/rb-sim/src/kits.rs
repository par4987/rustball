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
//! # Cómo se elige el quinto color
//!
//! El árbitro no elige de una lista corta: se evalúa una malla densa y
//! determinista de candidatos (círculo cromático en tres tonos más una familia
//! de neutros) y se queda el que **maximiza la distancia mínima** (ΔE76) a los
//! cuatro kits en cancha. Con eso el kit elegido es el quinto color más
//! separado posible de los dos equipos y de sus dos arqueros, no el menos malo
//! de una paleta fija. Ante un empate (o una diferencia imperceptible) se
//! prefiere el color neutro: negro o blanco primero y el amarillo clásico
//! después, como se documenta en [`neutrality_bonus`].
//!
//! Los verdes quedan fuera de la malla: el árbitro se perdería contra el
//! césped (`blends_with_grass`).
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
        delta_e_lab(self.lab(), other.lab())
    }
}

/// Distancia ΔE76 entre dos coordenadas CIELAB ya calculadas.
fn delta_e_lab(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dl = a[0] - b[0];
    let da = a[1] - b[1];
    let db = a[2] - b[2];
    (dl * dl + da * da + db * db).sqrt()
}

/// Contraste mínimo (ΔE76) que se le exige al árbitro contra cada camiseta en
/// cancha para considerarlo claramente distinguible.
pub const MIN_REFEREE_CONTRAST: f32 = 30.0;

/// Amarillo clásico de árbitro: color de referencia cuando no hay datos.
pub const CLASSIC_REFEREE_YELLOW: Rgb = Rgb::new(242, 208, 48);

/// Paleta de camisetas de árbitro, en orden de preferencia ante un empate.
///
/// Arranca con el amarillo clásico y suma tonos muy separados entre sí en el
/// círculo cromático (y también en luminancia: negro y blanco) para que, sea
/// cual sea la combinación de los cuatro kits, haya siempre una opción lejos
/// de todos. No hay verde: el árbitro se perdería contra el césped.
pub const REFEREE_KITS: [Rgb; 8] = [
    CLASSIC_REFEREE_YELLOW, // amarillo clásico
    Rgb::new(18, 18, 22),    // negro
    Rgb::new(240, 240, 244), // blanco
    Rgb::new(40, 208, 220),  // cian
    Rgb::new(232, 64, 160),  // magenta
    Rgb::new(250, 130, 40),  // naranja
    Rgb::new(122, 60, 224),  // violeta
    Rgb::new(220, 40, 48),   // rojo
];

/// Cantidad de tonos del círculo cromático que se prueban.
const REFEREE_HUES: usize = 24;

/// Tono (h, saturación, valor) de cada nivel de la malla: un tono vivo, uno
/// medio y uno oscuro. Entre los tres cubren el espacio donde vive un kit.
const REFEREE_TONES: [(f32, f32); 3] = [(0.92, 0.86), (0.88, 0.55), (1.0, 0.30)];

/// Verdes de referencia del césped (oscuro, medio y claro): un candidato
/// parecido a cualquiera de ellos se descarta.
const GRASS_REFERENCES: [Rgb; 3] = [
    Rgb::new(27, 94, 32),
    Rgb::new(46, 125, 50),
    Rgb::new(76, 175, 80),
];

/// Diferencia mínima (ΔE76) al césped para aceptar un candidato.
const MIN_GRASS_CONTRAST: f32 = 22.0;

/// Ventaja (ΔE76 equivalente) del color neutro ante un empate.
///
/// Es un desempate, no una preferencia que sacrifique contraste: como máximo
/// cambia la elección entre candidatos que ya están a menos de este margen del
/// óptimo, diferencia que el ojo no distingue.
pub const NEUTRALITY_BONUS: f32 = 1.5;

/// Convierte HSV (h en vueltas 0..1, s y v en 0..1) a RGB de 8 bits.
fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let sector = h.floor() as i32;
    let f = h - sector as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match sector.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb::new(channel(r), channel(g), channel(b))
}

/// ¿El color se confunde con el césped?
pub fn blends_with_grass(color: Rgb) -> bool {
    GRASS_REFERENCES
        .iter()
        .any(|grass| color.delta_e(*grass) < MIN_GRASS_CONTRAST)
}

/// Malla determinista de colores candidatos para la camiseta del árbitro.
///
/// Primero los neutros (negro, blanco y grises), después la paleta clásica y al
/// final el círculo cromático en tres tonos, sin verdes. El orden importa: ante
/// un empate exacto gana el primero de la lista.
pub fn referee_candidates() -> Vec<Rgb> {
    let mut out: Vec<Rgb> = Vec::with_capacity(8 + REFEREE_KITS.len() + REFEREE_HUES * 3);
    out.extend([
        Rgb::new(18, 18, 22),    // negro
        Rgb::new(240, 240, 244), // blanco
        Rgb::new(60, 60, 64),    // gris oscuro
        Rgb::new(128, 128, 130), // gris medio
        Rgb::new(196, 196, 198), // gris claro
    ]);
    out.extend(REFEREE_KITS);
    for hue in 0..REFEREE_HUES {
        let h = hue as f32 / REFEREE_HUES as f32;
        // Los verdes ni se prueban: por más que un tono oscuro no se confunda
        // con el césped, un árbitro de verde no se lee como árbitro.
        if (0.18..0.50).contains(&h) {
            continue;
        }
        for (s, v) in REFEREE_TONES {
            let color = hsv_to_rgb(h, s, v);
            if !blends_with_grass(color) {
                out.push(color);
            }
        }
    }
    out
}

/// Ventaja de desempate del color neutro: negro/blanco/gris primero, amarillo
/// clásico después. Se suma a la distancia mínima sólo para romper empates.
pub fn neutrality_bonus(color: Rgb) -> f32 {
    let max = color.r.max(color.g).max(color.b);
    let min = color.r.min(color.g).min(color.b);
    let chroma = (max - min) as f32;
    if chroma <= 14.0 {
        NEUTRALITY_BONUS
    } else if color.delta_e(CLASSIC_REFEREE_YELLOW) < 8.0 {
        NEUTRALITY_BONUS * 0.5
    } else {
        0.0
    }
}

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
/// Recorre [`referee_candidates`] y maximiza la distancia mínima (ΔE76) contra
/// los kits; ante un empate dentro de [`NEUTRALITY_BONUS`] gana el color neutro
/// ([`neutrality_bonus`]). Sin kits válidos devuelve el amarillo clásico.
pub fn referee_kit(kits: &[Rgb]) -> Rgb {
    if kits.is_empty() {
        return CLASSIC_REFEREE_YELLOW;
    }
    let kit_labs: Vec<[f32; 3]> = kits.iter().map(|kit| kit.lab()).collect();
    let mut best = CLASSIC_REFEREE_YELLOW;
    let mut best_score = f32::NEG_INFINITY;
    for shirt in referee_candidates() {
        let shirt_lab = shirt.lab();
        let contrast = kit_labs
            .iter()
            .map(|kit| delta_e_lab(shirt_lab, *kit))
            .fold(f32::INFINITY, f32::min);
        let score = contrast + neutrality_bonus(shirt);
        if score > best_score + 1e-4 {
            best = shirt;
            best_score = score;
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
        // equipos (local y visitante con sus dos arqueros) deben dejar una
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
                let kits = on_pitch_kits(&pair);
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
                // Y no es ninguna de las camisetas en cancha.
                assert!(
                    kits.iter().all(|kit| kit.delta_e(shirt) > 20.0),
                    "el árbitro se parece a un kit en cancha: {worst_case}"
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
}
