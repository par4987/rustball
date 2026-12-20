//! Indumentaria de los equipos: colores, patrón y variantes.
//!
//! [`TeamKits`] junta las tres indumentarias de un equipo: titular (`home`),
//! alternativa (`away`) y arquero (`goalkeeper`). Se puede derivar de los
//! colores históricos con [`TeamKits::for_team`]: el texto siempre queda
//! legible (contraste mínimo WCAG AA), el secundario se separa del primario y
//! el patrón sale de un hash estable del equipo, así dos clubes con el mismo
//! color primario no se ven iguales.
//!
//! Un [`Team`] puede guardar kits editados con `Team::set_kits`; si no los
//! tiene, `Team::kits()` los deriva al vuelo. En JSON el campo `kits` es
//! opcional: un guardado viejo que no lo trae se carga igual y deriva.
//!
//! Además de la indumentaria de un equipo, este módulo es la única fuente de
//! la matemática de color del juego (sRGB, CIELAB y ΔE00), del resolutor de
//! kits de un partido y de la elección del kit del árbitro. `rb-sim` y `rb-ui`
//! lo re-exportan en vez de repetirlo.

use crate::import::hash_str;
use crate::model::{Team, TeamColors};

/// Contraste mínimo (WCAG AA para texto normal) entre camiseta y texto.
pub const MIN_CONTRAST_RATIO: f32 = 4.5;

// ---------------------------------------------------------------------------
// Patrón
// ---------------------------------------------------------------------------

/// Patrón gráfico de una camiseta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KitPattern {
    /// Color liso (con vivos en cuello y mangas).
    Solid,
    /// Franjas verticales.
    VerticalStripes,
    /// Aros horizontales.
    Hoops,
    /// Banda diagonal.
    DiagonalSash,
    /// Mitades (izquierda/derecha).
    Halves,
    /// Canesú: parte superior de otro color.
    Yoke,
}

crate::impl_json_enum!(KitPattern {
    Solid,
    VerticalStripes,
    Hoops,
    DiagonalSash,
    Halves,
    Yoke
});

impl KitPattern {
    pub const ALL: [KitPattern; 6] = [
        KitPattern::Solid,
        KitPattern::VerticalStripes,
        KitPattern::Hoops,
        KitPattern::DiagonalSash,
        KitPattern::Halves,
        KitPattern::Yoke,
    ];

    pub fn index(self) -> u8 {
        match self {
            KitPattern::Solid => 0,
            KitPattern::VerticalStripes => 1,
            KitPattern::Hoops => 2,
            KitPattern::DiagonalSash => 3,
            KitPattern::Halves => 4,
            KitPattern::Yoke => 5,
        }
    }

    pub fn from_index(index: u8) -> Self {
        Self::ALL[(index as usize) % Self::ALL.len()]
    }

    /// Siguiente patrón en el ciclo (útil para que la alternativa no repita).
    pub fn next(self) -> Self {
        Self::from_index(self.index() + 1)
    }

    pub fn label(self) -> &'static str {
        match self {
            KitPattern::Solid => "Liso",
            KitPattern::VerticalStripes => "Franjas verticales",
            KitPattern::Hoops => "Aros",
            KitPattern::DiagonalSash => "Banda diagonal",
            KitPattern::Halves => "Mitades",
            KitPattern::Yoke => "Canesú",
        }
    }

    /// Patrón determinista a partir de una semilla (hash de equipo).
    pub fn from_seed(seed: u64) -> Self {
        Self::from_index((seed % Self::ALL.len() as u64) as u8)
    }
}

// ---------------------------------------------------------------------------
// Kit de un equipo
// ---------------------------------------------------------------------------

/// Colores y patrón de una indumentaria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitSpec {
    /// Camiseta principal.
    pub primary: String,
    /// Color secundario: franjas, vivos, cuello.
    pub secondary: String,
    /// Color del dorsal, nombre y demás texto.
    pub text: String,
    pub shorts: String,
    pub socks: String,
    pub pattern: KitPattern,
}

crate::impl_json_struct!(KitSpec {
    primary,
    secondary,
    text,
    shorts,
    socks,
    pattern
});

impl Default for KitSpec {
    fn default() -> Self {
        Self {
            primary: "#FFFFFF".into(),
            secondary: "#000000".into(),
            text: "#000000".into(),
            shorts: "#000000".into(),
            socks: "#FFFFFF".into(),
            pattern: KitPattern::Solid,
        }
    }
}

impl KitSpec {
    /// Kit liso con los colores dados (normalizados) y texto legible.
    pub fn new(primary: impl Into<String>, secondary: impl Into<String>) -> Self {
        let primary_text = primary.into();
        let secondary_text = secondary.into();
        let primary = normalize_hex(&primary_text, Rgb::WHITE);
        let secondary = ensure_distinct(primary, normalize_hex(&secondary_text, Rgb::BLACK));
        Self {
            primary: primary.to_hex(),
            secondary: secondary.to_hex(),
            text: readable_text(primary, "#000000"),
            shorts: shorts_for(primary, secondary).to_hex(),
            socks: socks_for(primary, secondary).to_hex(),
            pattern: KitPattern::Solid,
        }
    }

    pub fn with_pattern(mut self, pattern: KitPattern) -> Self {
        self.pattern = pattern;
        self
    }

    /// Contraste camiseta/texto; `None` si algún color no es hexadecimal.
    pub fn text_contrast(&self) -> Option<f32> {
        contrast_ratio(&self.primary, &self.text)
    }

    /// ¿El texto se lee sobre la camiseta?
    pub fn has_readable_text(&self) -> bool {
        self.text_contrast()
            .map_or(false, |ratio| ratio >= MIN_CONTRAST_RATIO)
    }

    /// Corrige el texto para que contraste (elige negro o blanco si hace falta).
    pub fn with_readable_text(mut self) -> Self {
        let background = normalize_hex(&self.primary, Rgb::WHITE);
        self.text = readable_text(background, &self.text);
        self
    }

    /// Problemas del kit: colores inválidos o texto con poco contraste.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, color) in [
            ("primario", &self.primary),
            ("secundario", &self.secondary),
            ("texto", &self.text),
            ("short", &self.shorts),
            ("medias", &self.socks),
        ] {
            if Rgb::from_hex(color).is_none() {
                problems.push(format!(
                    "color {name} inválido: '{color}' (se espera #RRGGBB)"
                ));
            }
        }
        match self.text_contrast() {
            Some(ratio) if ratio < MIN_CONTRAST_RATIO => problems.push(format!(
                "contraste camiseta/texto bajo: {ratio:.2} < {MIN_CONTRAST_RATIO}"
            )),
            None => {}
            _ => {}
        }
        problems
    }
}

/// Las indumentarias completas de un equipo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamKits {
    /// Titular.
    pub home: KitSpec,
    /// Alternativa (visitante).
    pub away: KitSpec,
    /// Arquero.
    pub goalkeeper: KitSpec,
}

crate::impl_json_struct!(TeamKits {
    home,
    away,
    goalkeeper
});

impl Default for TeamKits {
    fn default() -> Self {
        Self {
            home: KitSpec::default(),
            away: KitSpec {
                primary: "#000000".into(),
                secondary: "#FFFFFF".into(),
                text: "#FFFFFF".into(),
                shorts: "#FFFFFF".into(),
                socks: "#000000".into(),
                pattern: KitPattern::VerticalStripes,
            },
            goalkeeper: KitSpec {
                primary: "#00AA00".into(),
                secondary: "#000000".into(),
                text: "#000000".into(),
                shorts: "#000000".into(),
                socks: "#00AA00".into(),
                pattern: KitPattern::Solid,
            },
        }
    }
}

impl TeamKits {
    /// Deriva los kits de un equipo desde sus [`TeamColors`].
    ///
    /// - Titular: primario del equipo, secundario separado y texto legible.
    /// - Alternativa: invierte primario/secundario y cambia el patrón.
    /// - Arquero: color de arquero con vivos oscuros.
    /// - Patrón: hash estable de nombre, id y colores.
    pub fn for_team(team: &Team) -> Self {
        let colors = &team.colors;
        let primary = normalize_hex(&colors.primary, Rgb::WHITE);
        let secondary = ensure_distinct(primary, normalize_hex(&colors.secondary, Rgb::BLACK));
        let keeper = ensure_distinct(primary, normalize_hex(&colors.goalkeeper, Rgb::GREEN));

        let seed = team_seed(team);
        let home_pattern = KitPattern::from_seed(seed);
        let away_pattern = different_pattern(home_pattern, seed.rotate_left(29));

        let home = KitSpec {
            primary: primary.to_hex(),
            secondary: secondary.to_hex(),
            text: readable_text(primary, &colors.text),
            shorts: shorts_for(primary, secondary).to_hex(),
            socks: socks_for(primary, secondary).to_hex(),
            pattern: home_pattern,
        };

        let away = KitSpec {
            primary: secondary.to_hex(),
            secondary: ensure_distinct(secondary, primary).to_hex(),
            text: readable_text(secondary, &colors.text),
            shorts: shorts_for(secondary, primary).to_hex(),
            socks: socks_for(secondary, primary).to_hex(),
            pattern: away_pattern,
        };

        let goalkeeper = KitSpec {
            primary: keeper.to_hex(),
            secondary: ensure_distinct(keeper, Rgb::BLACK).to_hex(),
            text: readable_text(keeper, &colors.text),
            shorts: keeper.mix(Rgb::BLACK, 0.55).to_hex(),
            socks: keeper.mix(Rgb::BLACK, 0.30).to_hex(),
            pattern: KitPattern::Solid,
        };

        Self {
            home,
            away,
            goalkeeper,
        }
    }

    /// Kit de campo según se juegue de local o visitante.
    pub fn field(&self, home: bool) -> &KitSpec {
        if home {
            &self.home
        } else {
            &self.away
        }
    }

    /// Kit del arquero.
    pub fn keeper(&self) -> &KitSpec {
        &self.goalkeeper
    }

    /// Camiseta primaria del titular (atajo para consumidores de UI/render).
    pub fn primary(&self) -> &str {
        &self.home.primary
    }

    /// Color secundario del titular.
    pub fn secondary(&self) -> &str {
        &self.home.secondary
    }

    /// Camiseta del arquero.
    pub fn goalkeeper_color(&self) -> &str {
        &self.goalkeeper.primary
    }

    /// Patrón del titular.
    pub fn pattern(&self) -> KitPattern {
        self.home.pattern
    }

    /// Problemas de todas las indumentarias (prefijados por variante).
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, spec) in [
            ("titular", &self.home),
            ("alternativa", &self.away),
            ("arquero", &self.goalkeeper),
        ] {
            for problem in spec.validate() {
                problems.push(format!("{name}: {problem}"));
            }
        }
        problems
    }

    /// ¿Las tres indumentarias tienen texto legible?
    pub fn has_readable_text(&self) -> bool {
        self.home.has_readable_text()
            && self.away.has_readable_text()
            && self.goalkeeper.has_readable_text()
    }
}

impl Team {
    /// Kits del equipo: los guardados o, si no hay, derivados de los colores.
    pub fn kits(&self) -> TeamKits {
        self.kits
            .clone()
            .unwrap_or_else(|| TeamKits::for_team(self))
    }

    /// Kits guardados explícitamente (`None` = se derivan).
    pub fn stored_kits(&self) -> Option<&TeamKits> {
        self.kits.as_ref()
    }

    /// Guarda los kits del equipo.
    pub fn set_kits(&mut self, kits: TeamKits) {
        self.kits = Some(kits);
    }

    /// Vuelve a derivar los kits desde [`TeamColors`].
    pub fn clear_kits(&mut self) {
        self.kits = None;
    }

    /// Problemas de contraste/colores de los kits efectivos.
    pub fn kits_validation(&self) -> Vec<String> {
        self.kits().validate()
    }
}

// ---------------------------------------------------------------------------
// Color sRGB, CIELAB y diferencia perceptual
// ---------------------------------------------------------------------------

/// Color sRGB de 8 bits por canal, tal como se guarda en [`TeamColors`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const WHITE: Rgb = Rgb::new(255, 255, 255);
    pub const BLACK: Rgb = Rgb::new(0, 0, 0);
    pub const GRAY: Rgb = Rgb::new(128, 128, 128);
    pub const RED: Rgb = Rgb::new(255, 0, 0);
    pub const GREEN: Rgb = Rgb::new(0, 170, 0);
    pub const BLUE: Rgb = Rgb::new(0, 0, 255);
    pub const YELLOW: Rgb = Rgb::new(255, 255, 0);
    pub const MAGENTA: Rgb = Rgb::new(255, 0, 255);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Parsea `#RRGGBB`, `RRGGBB`, `#RGB` o `RGB` (mayúsculas o minúsculas).
    ///
    /// Devuelve `None` si el texto no es un color hexadecimal válido.
    pub fn from_hex(text: &str) -> Option<Self> {
        let digits: Vec<char> = text.trim().trim_start_matches('#').chars().collect();
        let value = |c: char| c.to_digit(16).map(|v| v as u8);
        match digits.len() {
            3 => Some(Self::new(
                value(digits[0])? * 17,
                value(digits[1])? * 17,
                value(digits[2])? * 17,
            )),
            6 => Some(Self::new(
                value(digits[0])? * 16 + value(digits[1])?,
                value(digits[2])? * 16 + value(digits[3])?,
                value(digits[4])? * 16 + value(digits[5])?,
            )),
            _ => None,
        }
    }

    /// Texto `#RRGGBB` en mayúsculas, listo para `TeamColors` o la UI.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Luminancia relativa WCAG (0 = negro, 1 = blanco), con la corrección
    /// gamma del estándar sRGB.
    pub fn luminance(self) -> f32 {
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// Color en CIELAB (iluminante D65), para medir diferencias perceptuales.
    pub fn lab(self) -> Lab {
        let r = linear(self.r);
        let g = linear(self.g);
        let b = linear(self.b);
        let x = r * 0.412_456_4 + g * 0.357_576_1 + b * 0.180_437_5;
        let y = r * 0.212_672_9 + g * 0.715_152_2 + b * 0.072_175_0;
        let z = r * 0.019_333_9 + g * 0.119_192 + b * 0.950_304_1;
        let f = |t: f32| {
            if t > 0.008_856 {
                t.cbrt()
            } else {
                t / 0.128_418 + 0.137_931
            }
        };
        let fx = f(x / 0.950_47);
        let fy = f(y);
        let fz = f(z / 1.088_83);
        Lab {
            l: 116.0 * fy - 16.0,
            a: 500.0 * (fx - fy),
            b: 200.0 * (fy - fz),
        }
    }

    /// Mezcla lineal con `other`; `amount` 0 deja este color y 1 da `other`.
    pub fn mix(self, other: Rgb, amount: f32) -> Rgb {
        let t = amount.clamp(0.0, 1.0);
        let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb::new(
            channel(self.r, other.r),
            channel(self.g, other.g),
            channel(self.b, other.b),
        )
    }

    /// Aclara mezclando con blanco.
    pub fn lighten(self, amount: f32) -> Rgb {
        self.mix(Rgb::WHITE, amount)
    }

    /// Oscurece mezclando con negro.
    pub fn darken(self, amount: f32) -> Rgb {
        self.mix(Rgb::BLACK, amount)
    }

    /// Gira el tono `degrees` grados conservando saturación y brillo.
    pub fn rotate_hue(self, degrees: f32) -> Rgb {
        let (h, s, v) = self.to_hsv();
        Rgb::from_hsv(h + degrees, s, v)
    }

    /// Distancia perceptual ΔE76 entre dos colores (0 = iguales).
    pub fn delta_e(self, other: Rgb) -> f32 {
        self.lab().delta_e76(other.lab())
    }

    /// Distancia perceptual CIEDE2000 (ΔE00) entre dos colores.
    pub fn delta_e2000(self, other: Rgb) -> f32 {
        self.lab().delta_e2000(other.lab())
    }

    /// Convierte a (tono en grados, saturación 0..1, brillo 0..1).
    fn to_hsv(self) -> (f32, f32, f32) {
        let r = self.r as f32 / 255.0;
        let g = self.g as f32 / 255.0;
        let b = self.b as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let hue = if delta == 0.0 {
            0.0
        } else if max == r {
            60.0 * (((g - b) / delta) % 6.0)
        } else if max == g {
            60.0 * ((b - r) / delta + 2.0)
        } else {
            60.0 * ((r - g) / delta + 4.0)
        };
        let saturation = if max == 0.0 { 0.0 } else { delta / max };
        (hue.rem_euclid(360.0), saturation, max)
    }

    /// Construye desde (tono en grados, saturación 0..1, brillo 0..1).
    fn from_hsv(hue: f32, saturation: f32, value: f32) -> Rgb {
        let h = hue.rem_euclid(360.0) / 60.0;
        let s = saturation.clamp(0.0, 1.0);
        let v = value.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
        let m = v - c;
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let channel = |value: f32| ((value + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        Rgb::new(channel(r), channel(g), channel(b))
    }
}

/// Corrección gamma sRGB de un canal de 8 bits a espacio lineal.
fn linear(channel: u8) -> f32 {
    let c = channel as f32 / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Color en CIELAB (iluminante D65): luminosidad `l` y dos ejes de cromaticidad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lab {
    pub l: f32,
    pub a: f32,
    pub b: f32,
}

impl Lab {
    /// Diferencia CIE76: distancia euclídea en Lab.
    pub fn delta_e76(self, other: Lab) -> f32 {
        ((self.l - other.l).powi(2) + (self.a - other.a).powi(2) + (self.b - other.b).powi(2))
            .sqrt()
    }

    /// Diferencia CIEDE2000 (ΔE00), la métrica perceptual que usa el juego.
    ///
    /// Implementación de la fórmula de Sharma, Wu y Dalal (2005); se calcula
    /// en `f64` porque los términos de rotación son sensibles al redondeo.
    pub fn delta_e2000(self, other: Lab) -> f32 {
        let (l1, a1, b1) = (self.l as f64, self.a as f64, self.b as f64);
        let (l2, a2, b2) = (other.l as f64, other.a as f64, other.b as f64);
        let c1 = (a1 * a1 + b1 * b1).sqrt();
        let c2 = (a2 * a2 + b2 * b2).sqrt();
        let c_mean = (c1 + c2) / 2.0;
        let c_mean7 = c_mean.powi(7);
        let g = 0.5 * (1.0 - (c_mean7 / (c_mean7 + 25f64.powi(7))).sqrt());
        let a1p = a1 * (1.0 + g);
        let a2p = a2 * (1.0 + g);
        let c1p = (a1p * a1p + b1 * b1).sqrt();
        let c2p = (a2p * a2p + b2 * b2).sqrt();
        let h1p = b1.atan2(a1p).to_degrees().rem_euclid(360.0);
        let h2p = b2.atan2(a2p).to_degrees().rem_euclid(360.0);
        let delta_l = l2 - l1;
        let delta_c = c2p - c1p;
        let delta_h_angle = if c1p * c2p == 0.0 {
            0.0
        } else {
            let mut angle = h2p - h1p;
            if angle > 180.0 {
                angle -= 360.0;
            } else if angle < -180.0 {
                angle += 360.0;
            }
            angle
        };
        let delta_h = 2.0 * (c1p * c2p).sqrt() * (delta_h_angle / 2.0).to_radians().sin();
        let l_mean = (l1 + l2) / 2.0;
        let c_mean_p = (c1p + c2p) / 2.0;
        let h_mean_p = if c1p * c2p == 0.0 {
            h1p + h2p
        } else if (h1p - h2p).abs() <= 180.0 {
            (h1p + h2p) / 2.0
        } else if h1p + h2p < 360.0 {
            (h1p + h2p + 360.0) / 2.0
        } else {
            (h1p + h2p - 360.0) / 2.0
        };
        let t = 1.0 - 0.17 * (h_mean_p - 30.0).to_radians().cos()
            + 0.24 * (2.0 * h_mean_p).to_radians().cos()
            + 0.32 * (3.0 * h_mean_p + 6.0).to_radians().cos()
            - 0.20 * (4.0 * h_mean_p - 63.0).to_radians().cos();
        let delta_theta = 30.0 * (-((h_mean_p - 275.0) / 25.0).powi(2)).exp();
        let c_mean_p7 = c_mean_p.powi(7);
        let rc = 2.0 * (c_mean_p7 / (c_mean_p7 + 25f64.powi(7))).sqrt();
        let sl = 1.0 + 0.015 * (l_mean - 50.0).powi(2) / (20.0 + (l_mean - 50.0).powi(2)).sqrt();
        let sc = 1.0 + 0.045 * c_mean_p;
        let sh = 1.0 + 0.015 * c_mean_p * t;
        let rt = -(2.0 * delta_theta).to_radians().sin() * rc;
        let term_l = delta_l / sl;
        let term_c = delta_c / sc;
        let term_h = delta_h / sh;
        (term_l * term_l + term_c * term_c + term_h * term_h + rt * term_c * term_h)
            .sqrt()
            .max(0.0) as f32
    }
}

/// Diferencia perceptual CIE76 entre dos colores.
pub fn delta_e76(a: Rgb, b: Rgb) -> f32 {
    a.lab().delta_e76(b.lab())
}

/// Diferencia perceptual CIEDE2000 entre dos colores.
pub fn delta_e2000(a: Rgb, b: Rgb) -> f32 {
    a.lab().delta_e2000(b.lab())
}

/// Diferencia CIEDE2000 (ΔE00) entre dos coordenadas CIELAB sueltas.
pub fn delta_e2000_lab(a: [f32; 3], b: [f32; 3]) -> f32 {
    Lab {
        l: a[0],
        a: a[1],
        b: a[2],
    }
    .delta_e2000(Lab {
        l: b[0],
        a: b[1],
        b: b[2],
    })
}

/// Distancia perceptual que usa la elección de kits (ΔE00).
pub fn color_distance(a: Rgb, b: Rgb) -> f32 {
    delta_e2000(a, b)
}

/// Umbral de conflicto entre dos colores, en ΔE00.
///
/// En la escala CIE un ΔE00 cercano a 10 ya se considera "claramente
/// distinto"; para camisetas se exige el triple porque los equipos se ven
/// chicos, en movimiento y con luz cambiante. Por debajo de este umbral se
/// fuerza a uno de los dos equipos a cambiar.
pub const CLASH_THRESHOLD: f32 = 30.0;

/// `true` si dos colores se confunden como camisetas (ΔE00 menor al umbral).
pub fn colors_clash(a: Rgb, b: Rgb) -> bool {
    color_distance(a, b) < CLASH_THRESHOLD
}

// ---------------------------------------------------------------------------
// Contraste WCAG para el texto de la camiseta
// ---------------------------------------------------------------------------

fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (a.luminance(), b.luminance());
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Contraste WCAG entre dos colores `#RRGGBB`; `None` si alguno no parsea.
pub fn contrast_ratio(a: &str, b: &str) -> Option<f32> {
    Some(contrast(Rgb::from_hex(a)?, Rgb::from_hex(b)?))
}

/// ¿El par de colores alcanza el contraste mínimo para texto?
pub fn is_readable_pair(a: &str, b: &str) -> bool {
    contrast_ratio(a, b).map_or(false, |ratio| ratio >= MIN_CONTRAST_RATIO)
}

fn normalize_hex(text: &str, fallback: Rgb) -> Rgb {
    Rgb::from_hex(text).unwrap_or(fallback)
}

/// Texto legible sobre `background`: conserva `preferred` si contrasta y si no
/// elige entre negro y blanco el de mayor contraste (siempre >= 4.58).
fn readable_text(background: Rgb, preferred: &str) -> String {
    if let Some(preferred) = Rgb::from_hex(preferred) {
        if contrast(background, preferred) >= MIN_CONTRAST_RATIO {
            return preferred.to_hex();
        }
    }
    let black = contrast(background, Rgb::BLACK);
    let white = contrast(background, Rgb::WHITE);
    if white >= black {
        Rgb::WHITE.to_hex()
    } else {
        Rgb::BLACK.to_hex()
    }
}

/// Separa `candidate` de `primary` si son casi el mismo color, para que las
/// franjas y vivos se distingan.
fn ensure_distinct(primary: Rgb, candidate: Rgb) -> Rgb {
    let mut color = candidate;
    for _ in 0..8 {
        if contrast(primary, color) >= 1.8 {
            break;
        }
        color = if primary.luminance() > 0.35 {
            color.mix(Rgb::BLACK, 0.35)
        } else {
            color.mix(Rgb::WHITE, 0.35)
        };
    }
    color
}

fn shorts_for(primary: Rgb, secondary: Rgb) -> Rgb {
    if contrast(primary, secondary) >= 2.0 {
        secondary
    } else {
        primary.mix(Rgb::BLACK, 0.45)
    }
}

fn socks_for(primary: Rgb, secondary: Rgb) -> Rgb {
    if contrast(primary, secondary) >= 2.0 {
        primary
    } else {
        secondary.mix(Rgb::WHITE, 0.25)
    }
}

// ---------------------------------------------------------------------------
// Alternativas deterministas
// ---------------------------------------------------------------------------

/// Cantidad de alternativas que genera cada color base.
pub const ALTERNATE_COUNT: usize = 16;

/// Paleta de seguridad fija: últimos colores que se prueban cuando las
/// alternativas derivadas de un equipo no alcanzan para separarse del resto.
pub const SAFETY_COLORS: [Rgb; 10] = [
    Rgb::WHITE,
    Rgb::BLACK,
    Rgb::RED,
    Rgb::new(0, 255, 0),
    Rgb::BLUE,
    Rgb::YELLOW,
    Rgb::new(0, 255, 255),
    Rgb::MAGENTA,
    Rgb::new(255, 136, 0),
    Rgb::new(0, 128, 128),
];

/// Color alternativo determinista para un kit.
///
/// La familia recorre aclarados, oscurecidos, giros del tono y mezclas con
/// anclas, para que cualquier color base (incluso blanco o negro puros) tenga
/// alternativas bien distintas. `index` se cicla sobre [`ALTERNATE_COUNT`].
pub fn alternate_color(base: Rgb, index: usize) -> Rgb {
    match index % ALTERNATE_COUNT {
        0 => base.darken(0.25),
        1 => base.lighten(0.30),
        2 => base.rotate_hue(120.0),
        3 => base.rotate_hue(240.0),
        4 => base.darken(0.50),
        5 => base.lighten(0.55),
        6 => base.rotate_hue(60.0),
        7 => base.rotate_hue(180.0),
        8 => base.rotate_hue(300.0),
        9 => base.mix(Rgb::WHITE, 0.5),
        10 => base.mix(Rgb::BLACK, 0.5),
        11 => base.mix(Rgb::RED, 0.6),
        12 => base.mix(Rgb::GREEN, 0.6),
        13 => base.mix(Rgb::BLUE, 0.6),
        14 => base.mix(Rgb::YELLOW, 0.6),
        _ => base.mix(Rgb::MAGENTA, 0.6),
    }
}

// ---------------------------------------------------------------------------
// Kits del partido
// ---------------------------------------------------------------------------

/// Lado del partido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TeamSide {
    Home,
    Away,
}

impl TeamSide {
    pub const ALL: [TeamSide; 2] = [TeamSide::Home, TeamSide::Away];

    /// Nombre corto para la previa.
    pub fn label(self) -> &'static str {
        match self {
            TeamSide::Home => "Local",
            TeamSide::Away => "Visitante",
        }
    }

    /// El otro lado.
    pub fn other(self) -> TeamSide {
        match self {
            TeamSide::Home => TeamSide::Away,
            TeamSide::Away => TeamSide::Home,
        }
    }
}

/// Quién conserva su camiseta titular cuando hay choque de colores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum KitPriority {
    /// El local mantiene su titular y el visitante cambia (convención).
    #[default]
    Home,
    /// El visitante mantiene su titular y el local cambia.
    Away,
}

impl KitPriority {
    /// Equipo que conserva su kit preferido.
    pub fn preferred(self) -> TeamSide {
        match self {
            KitPriority::Home => TeamSide::Home,
            KitPriority::Away => TeamSide::Away,
        }
    }

    /// Equipo que cambia primero.
    pub fn other(self) -> TeamSide {
        self.preferred().other()
    }

    /// Texto corto para la previa.
    pub fn label(self) -> &'static str {
        match self {
            KitPriority::Home => "prioridad local",
            KitPriority::Away => "prioridad visitante",
        }
    }
}

/// Prioridad por defecto: el local conserva su camiseta.
pub const DEFAULT_KIT_PRIORITY: KitPriority = KitPriority::Home;

/// De dónde salió el color elegido para un kit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KitSource {
    /// Camiseta titular del equipo.
    Primary,
    /// Camiseta secundaria/suplente.
    Secondary,
    /// Alternativa derivada determinísticamente (índice 0-based).
    Alternate(usize),
    /// Color de arquero del equipo.
    Goalkeeper,
    /// Alternativa derivada para el arquero.
    GoalkeeperAlternate(usize),
    /// Color de la paleta de seguridad (índice dentro de [`SAFETY_COLORS`]).
    Safety(usize),
    /// Color de la paleta de seguridad para el arquero.
    GoalkeeperSafety(usize),
}

impl KitSource {
    /// `true` si es el color original del equipo (no hubo que cambiarlo).
    pub fn is_original(self) -> bool {
        matches!(self, KitSource::Primary | KitSource::Goalkeeper)
    }

    /// `true` si corresponde a la camiseta de arquero.
    pub fn is_goalkeeper(self) -> bool {
        matches!(
            self,
            KitSource::Goalkeeper
                | KitSource::GoalkeeperAlternate(_)
                | KitSource::GoalkeeperSafety(_)
        )
    }

    /// Texto corto para mostrar en la previa.
    pub fn label(self) -> String {
        match self {
            KitSource::Primary => "titular".into(),
            KitSource::Secondary => "suplente".into(),
            KitSource::Alternate(index) => format!("alternativa {}", index + 1),
            KitSource::Goalkeeper => "arquero".into(),
            KitSource::GoalkeeperAlternate(index) => format!("arquero alternativa {}", index + 1),
            KitSource::Safety(index) => format!("reserva {}", index + 1),
            KitSource::GoalkeeperSafety(index) => format!("arquero reserva {}", index + 1),
        }
    }
}

/// Color elegido para una camiseta, con su origen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KitChoice {
    pub color: Rgb,
    pub source: KitSource,
}

impl KitChoice {
    /// Hex `#RRGGBB` listo para `TeamColors` o la UI.
    pub fn hex(self) -> String {
        self.color.to_hex()
    }

    /// `true` si hubo que abandonar el color original.
    pub fn changed(self) -> bool {
        !self.source.is_original()
    }
}

/// Camisetas elegidas para un equipo en el partido.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TeamKit {
    pub side: TeamSide,
    /// Camiseta de los jugadores de campo.
    pub outfield: KitChoice,
    /// Camiseta del arquero.
    pub goalkeeper: KitChoice,
}

impl TeamKit {
    /// `true` si cambió alguna de las dos camisetas.
    pub fn changed(self) -> bool {
        self.outfield.changed() || self.goalkeeper.changed()
    }

    /// Hex de la camiseta de campo.
    pub fn outfield_hex(&self) -> String {
        self.outfield.hex()
    }

    /// Hex de la camiseta de arquero.
    pub fn goalkeeper_hex(&self) -> String {
        self.goalkeeper.hex()
    }
}

/// Los cuatro kits de un partido.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchKits {
    pub home: TeamKit,
    pub away: TeamKit,
    pub priority: KitPriority,
}

impl MatchKits {
    /// Kits de un lado.
    pub fn team(&self, side: TeamSide) -> &TeamKit {
        match side {
            TeamSide::Home => &self.home,
            TeamSide::Away => &self.away,
        }
    }

    /// Color de campo de un lado.
    pub fn outfield(&self, side: TeamSide) -> Rgb {
        self.team(side).outfield.color
    }

    /// Color de arquero de un lado.
    pub fn goalkeeper(&self, side: TeamSide) -> Rgb {
        self.team(side).goalkeeper.color
    }

    /// Equipos a los que hubo que cambiarles alguna camiseta.
    pub fn changed_sides(&self) -> Vec<TeamSide> {
        TeamSide::ALL
            .into_iter()
            .filter(|side| self.team(*side).changed())
            .collect()
    }
}

/// Elige los kits del partido con la prioridad por defecto
/// ([`DEFAULT_KIT_PRIORITY`]: el local conserva su camiseta).
pub fn select_match_kits(home: &TeamColors, away: &TeamColors) -> MatchKits {
    select_match_kits_with(home, away, DEFAULT_KIT_PRIORITY)
}

/// Igual que [`select_match_kits`] pero decidiendo qué equipo conserva su
/// camiseta titular cuando los colores chocan.
///
/// Es determinista: los mismos `TeamColors` y la misma prioridad dan siempre el
/// mismo resultado. Si un color no parsea, se usa un gris medio para campo y un
/// verde para arquero, y la resolución sigue garantizando kits distintos.
pub fn select_match_kits_with(
    home: &TeamColors,
    away: &TeamColors,
    priority: KitPriority,
) -> MatchKits {
    let home_palette = palette(home);
    let away_palette = palette(away);
    let (home_outfield, away_outfield) = resolve_outfield(home_palette, away_palette, priority);
    let home_goalkeeper = resolve_goalkeeper(
        home_palette.goalkeeper,
        &[home_outfield.color, away_outfield.color],
    );
    let away_goalkeeper = resolve_goalkeeper(
        away_palette.goalkeeper,
        &[
            home_outfield.color,
            away_outfield.color,
            home_goalkeeper.color,
        ],
    );
    MatchKits {
        home: TeamKit {
            side: TeamSide::Home,
            outfield: home_outfield,
            goalkeeper: home_goalkeeper,
        },
        away: TeamKit {
            side: TeamSide::Away,
            outfield: away_outfield,
            goalkeeper: away_goalkeeper,
        },
        priority,
    }
}

/// Colores ya parseados de un equipo.
#[derive(Debug, Clone, Copy)]
struct Palette {
    primary: Rgb,
    secondary: Rgb,
    goalkeeper: Rgb,
}

fn palette(colors: &TeamColors) -> Palette {
    Palette {
        primary: Rgb::from_hex(&colors.primary).unwrap_or(Rgb::GRAY),
        secondary: Rgb::from_hex(&colors.secondary).unwrap_or(Rgb::GRAY),
        goalkeeper: Rgb::from_hex(&colors.goalkeeper).unwrap_or(Rgb::GREEN),
    }
}

/// Agrega un candidato solo si su color no estaba ya en la lista.
fn push_unique(out: &mut Vec<KitChoice>, color: Rgb, source: KitSource) {
    if !out.iter().any(|choice| choice.color == color) {
        out.push(KitChoice { color, source });
    }
}

/// Candidatos de camiseta de campo, en orden de preferencia.
fn field_candidates(palette: Palette) -> Vec<KitChoice> {
    let mut out = Vec::with_capacity(2 + 2 * ALTERNATE_COUNT + SAFETY_COLORS.len());
    push_unique(&mut out, palette.primary, KitSource::Primary);
    push_unique(&mut out, palette.secondary, KitSource::Secondary);
    for index in 0..ALTERNATE_COUNT {
        push_unique(
            &mut out,
            alternate_color(palette.primary, index),
            KitSource::Alternate(index),
        );
    }
    for index in 0..ALTERNATE_COUNT {
        push_unique(
            &mut out,
            alternate_color(palette.secondary, index),
            KitSource::Alternate(ALTERNATE_COUNT + index),
        );
    }
    for (index, color) in SAFETY_COLORS.into_iter().enumerate() {
        push_unique(&mut out, color, KitSource::Safety(index));
    }
    out
}

/// Candidatos de camiseta de arquero, en orden de preferencia.
fn goalkeeper_candidates(color: Rgb) -> Vec<KitChoice> {
    let mut out = Vec::with_capacity(1 + ALTERNATE_COUNT + SAFETY_COLORS.len());
    push_unique(&mut out, color, KitSource::Goalkeeper);
    for index in 0..ALTERNATE_COUNT {
        push_unique(
            &mut out,
            alternate_color(color, index),
            KitSource::GoalkeeperAlternate(index),
        );
    }
    for (index, color) in SAFETY_COLORS.into_iter().enumerate() {
        push_unique(&mut out, color, KitSource::GoalkeeperSafety(index));
    }
    out
}

/// Par de candidatos con la mayor separación mínima (red de seguridad).
fn best_pair(first: &[KitChoice], second: &[KitChoice]) -> (KitChoice, KitChoice) {
    let mut best = (first[0], second[0]);
    let mut best_distance = f32::NEG_INFINITY;
    for a in first {
        for b in second {
            let distance = color_distance(a.color, b.color);
            if distance > best_distance {
                best_distance = distance;
                best = (*a, *b);
            }
        }
    }
    best
}

/// Elige las camisetas de campo respetando la prioridad.
fn resolve_outfield(home: Palette, away: Palette, priority: KitPriority) -> (KitChoice, KitChoice) {
    let home_candidates = field_candidates(home);
    let away_candidates = field_candidates(away);
    let (priority_candidates, other_candidates) = match priority {
        KitPriority::Home => (&home_candidates, &away_candidates),
        KitPriority::Away => (&away_candidates, &home_candidates),
    };
    let mut found: Option<(KitChoice, KitChoice)> = None;
    for preferred in priority_candidates {
        if let Some(other) = other_candidates
            .iter()
            .find(|candidate| !colors_clash(preferred.color, candidate.color))
        {
            found = Some((*preferred, *other));
            break;
        }
    }
    let (priority_kit, other_kit) =
        found.unwrap_or_else(|| best_pair(priority_candidates, other_candidates));
    match priority {
        KitPriority::Home => (priority_kit, other_kit),
        KitPriority::Away => (other_kit, priority_kit),
    }
}

/// Elige la camiseta de arquero más cercana a la preferida que no choque con
/// ninguno de los colores prohibidos.
fn resolve_goalkeeper(preferred: Rgb, forbidden: &[Rgb]) -> KitChoice {
    let candidates = goalkeeper_candidates(preferred);
    if let Some(found) = candidates.iter().find(|candidate| {
        forbidden
            .iter()
            .all(|color| !colors_clash(candidate.color, *color))
    }) {
        return *found;
    }
    // Red de seguridad: el candidato más lejos del conjunto prohibido.
    let mut best = candidates[0];
    let mut best_distance = f32::NEG_INFINITY;
    for candidate in &candidates {
        let min_distance = forbidden
            .iter()
            .map(|color| color_distance(candidate.color, *color))
            .fold(f32::MAX, f32::min);
        if min_distance > best_distance {
            best_distance = min_distance;
            best = *candidate;
        }
    }
    best
}

// ---------------------------------------------------------------------------
// Árbitro: quinto color en cancha
// ---------------------------------------------------------------------------

/// Contraste mínimo (ΔE00) que se le exige al árbitro contra cada camiseta en
/// cancha para considerarlo claramente distinguible.
///
/// ΔE00 es más severo que ΔE76: un par con ΔE00 = 20 ya se ve claramente
/// distinto, y 30 es la distancia con la que el juego separa dos camisetas.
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
            let color = Rgb::from_hsv(h * 360.0, s, v);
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
/// Son los colores crudos de `TeamColors`, no los que resuelve
/// [`select_match_kits`] cuando hay choque entre equipos.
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

/// Umbral (ΔE00) por debajo del cual dos camisetas se consideran el mismo
/// color en cancha. Es el mismo criterio que [`CLASH_THRESHOLD`].
pub const KIT_CLASH_THRESHOLD: f32 = CLASH_THRESHOLD;

/// ¿Dos colores se confunden como camisetas?
pub fn kits_clash(a: Rgb, b: Rgb) -> bool {
    colors_clash(a, b)
}

/// Camiseta de árbitro que más se diferencia de **todos** los kits en cancha.
///
/// Recorre [`referee_candidates`] y maximiza la distancia mínima (ΔE00) contra
/// los kits; ante un empate dentro de [`NEUTRALITY_BONUS`] gana el color neutro
/// ([`neutrality_bonus`]). Sin kits válidos devuelve el amarillo clásico.
pub fn referee_kit(kits: &[Rgb]) -> Rgb {
    if kits.is_empty() {
        return CLASSIC_REFEREE_YELLOW;
    }
    let kit_labs: Vec<Lab> = kits.iter().map(|kit| kit.lab()).collect();
    let mut best = CLASSIC_REFEREE_YELLOW;
    let mut best_score = f32::NEG_INFINITY;
    for shirt in referee_candidates() {
        let shirt_lab = shirt.lab();
        let contrast = kit_labs
            .iter()
            .map(|kit| shirt_lab.delta_e2000(*kit))
            .fold(f32::INFINITY, f32::min);
        let score = contrast + neutrality_bonus(shirt);
        if score > best_score + 1e-4 {
            best = shirt;
            best_score = score;
        }
    }
    best
}

/// Contraste (ΔE00) mínimo del kit de árbitro contra cada kit en cancha.
pub fn referee_contrast(referee: Rgb, kits: &[Rgb]) -> f32 {
    kits.iter()
        .map(|kit| referee.delta_e2000(*kit))
        .fold(f32::INFINITY, f32::min)
}

fn different_pattern(base: KitPattern, seed: u64) -> KitPattern {
    let candidate = KitPattern::from_seed(seed);
    if candidate == base {
        base.next()
    } else {
        candidate
    }
}

/// Semilla estable del equipo: nombre, id y colores. Dos equipos con el mismo
/// primario pero distinto nombre/id reciben patrones distintos.
fn team_seed(team: &Team) -> u64 {
    let mut hash = hash_str(&team.name);
    hash ^= hash_str(&team.short_name).rotate_left(17);
    hash ^= hash_str(&team.colors.primary).rotate_left(31);
    hash ^= hash_str(&team.colors.secondary).rotate_left(47);
    hash ^= (team.id.0 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    // Mezcla final (murmur3 fmix64).
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    hash ^= hash >> 33;
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonable::Json;
    use crate::jsonable::Jsonable;
    use crate::model::{TeamColors, TeamId};
    use crate::world::World;

    fn team_with(id: u32, name: &str, primary: &str, secondary: &str) -> Team {
        let mut team = Team::empty(TeamId(id));
        team.name = name.into();
        team.colors = TeamColors {
            primary: primary.into(),
            secondary: secondary.into(),
            goalkeeper: "#00AA00".into(),
            text: "#FFFFFF".into(),
        };
        team
    }

    #[test]
    fn kits_derive_from_team_colors() {
        let team = team_with(7, "Deportivo Ribera", "#0055A4", "#FFD700");
        let kits = TeamKits::for_team(&team);
        assert_eq!(kits.home.primary, "#0055A4");
        assert_eq!(kits.home.secondary, "#FFD700");
        assert_eq!(kits.goalkeeper.primary, "#00AA00");
        assert_eq!(kits.away.primary, "#FFD700");
        assert_ne!(kits.home.pattern, kits.away.pattern);
    }

    #[test]
    fn text_contrast_is_valid_for_extreme_and_broken_colors() {
        let samples = [
            ("#FFFFFF", "#000000"),
            ("#FFFFFF", "#FFFFFF"),
            ("#000000", "#000000"),
            ("#777777", "#888888"),
            ("#FFD100", "#00573F"),
            ("", "no-es-color"),
        ];
        for (primary, secondary) in samples {
            let team = team_with(3, "Club de Prueba", primary, secondary);
            let kits = TeamKits::for_team(&team);
            for spec in [&kits.home, &kits.away, &kits.goalkeeper] {
                assert!(
                    spec.has_readable_text(),
                    "texto ilegible para {primary}/{secondary}: {:?}",
                    spec.text_contrast()
                );
                assert!(spec.validate().is_empty(), "{:?}", spec.validate());
            }
            assert_eq!(kits.validate(), Vec::<String>::new());
        }
    }

    #[test]
    fn pattern_is_deterministic_and_distinct_for_same_color() {
        let a = team_with(1, "Atlético del Sur", "#E30613", "#FFFFFF");
        let b = team_with(3, "Racing de la Ría", "#E30613", "#FFFFFF");
        let kits_a = TeamKits::for_team(&a);
        let kits_b = TeamKits::for_team(&b);
        // Mismo equipo, mismo resultado (determinista).
        assert_eq!(kits_a, TeamKits::for_team(&a));
        // Mismo color primario, equipos distintos: no se ven iguales.
        assert_ne!(kits_a.home.pattern, kits_b.home.pattern);
        assert_ne!(kits_a, kits_b);
    }

    #[test]
    fn pattern_covers_every_variant() {
        let patterns: std::collections::BTreeSet<u8> = (0..64)
            .map(|seed| KitPattern::from_seed(seed).index())
            .collect();
        assert_eq!(patterns.len(), KitPattern::ALL.len());
        for (index, pattern) in KitPattern::ALL.iter().enumerate() {
            assert_eq!(pattern.index() as usize, index);
            assert_eq!(KitPattern::from_index(index as u8), *pattern);
            assert!(!pattern.label().is_empty());
        }
    }

    #[test]
    fn same_color_teams_get_pattern_variety() {
        let patterns: std::collections::BTreeSet<u8> = (1..=12)
            .map(|id| {
                let team = team_with(id, &format!("Club {id}"), "#E30613", "#FFFFFF");
                TeamKits::for_team(&team).home.pattern.index()
            })
            .collect();
        assert!(
            patterns.len() >= 4,
            "12 equipos del mismo color deberían repartirse entre varios patrones: {patterns:?}"
        );
    }

    #[test]
    fn kit_pattern_json_roundtrip() {
        for pattern in KitPattern::ALL {
            let back = KitPattern::from_json(&pattern.to_json()).unwrap();
            assert_eq!(back, pattern);
        }
    }

    #[test]
    fn team_kits_json_roundtrip() {
        let mut team = team_with(4, "Club Andino", "#0B6E4F", "#FFFFFF");
        team.set_kits(TeamKits::for_team(&team));
        let json = team.to_json();
        let text = json.to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let back = Team::from_json(&parsed).unwrap();
        assert_eq!(back, team);
        assert_eq!(back.kits(), team.kits());
        assert!(back.stored_kits().is_some());
    }

    #[test]
    fn old_save_without_kits_still_loads_and_derives() {
        let team = team_with(5, "Ferrocarril Central", "#1E1E1E", "#F2C300");
        let mut json = team.to_json();
        if let Json::Obj(fields) = &mut json {
            fields.retain(|(key, _)| key != "kits");
        }
        let back = Team::from_json(&json).unwrap();
        assert_eq!(back, team);
        assert_eq!(back.stored_kits(), None);
        assert_eq!(back.kits(), TeamKits::for_team(&back));
    }

    #[test]
    fn stored_kits_override_derivation_until_cleared() {
        let mut team = team_with(6, "Sportivo Litoral", "#7A1FA2", "#FFFFFF");
        let derived = team.kits();
        let mut custom = derived.clone();
        custom.home.pattern = KitPattern::Halves;
        custom.home.primary = "#123456".into();
        team.set_kits(custom.clone());
        assert_eq!(team.kits(), custom);
        assert_eq!(team.stored_kits(), Some(&custom));
        team.clear_kits();
        assert_eq!(team.kits(), derived);
        assert_eq!(team.stored_kits(), None);
    }

    #[test]
    fn default_kits_are_valid() {
        let kits = TeamKits::default();
        assert!(kits.validate().is_empty(), "{:?}", kits.validate());
        assert!(kits.has_readable_text());
        assert_eq!(
            KitSpec::from_json(&KitSpec::default().to_json()).unwrap(),
            KitSpec::default()
        );
    }

    #[test]
    fn validate_flags_low_contrast_text() {
        let spec = KitSpec {
            primary: "#FFFFFF".into(),
            text: "#FFFFFF".into(),
            ..KitSpec::default()
        };
        assert!(!spec.has_readable_text());
        assert!(spec
            .validate()
            .iter()
            .any(|problem| problem.contains("contraste")));
        let fixed = spec.with_readable_text();
        assert!(fixed.has_readable_text());
    }

    #[test]
    fn founding_clubs_keep_their_ids() {
        let world = World::sample();
        let expected = [
            "Atlético del Sur",
            "Deportivo Ribera",
            "Racing de la Ría",
            "Club Andino",
            "Ferrocarril Central",
            "Sportivo Litoral",
            "Atlético Pampa",
            "Unión Portuaria",
            "Defensores del Oeste",
            "Estudiantes del Valle",
        ];
        for (index, name) in expected.iter().enumerate() {
            let team = world
                .team(TeamId(index as u32 + 1))
                .unwrap_or_else(|| panic!("falta el club fundador {name}"));
            assert_eq!(team.name, *name);
            assert!(team.kits_validation().is_empty());
        }
    }

    #[test]
    fn hex_parsing_round_trips() {
        assert_eq!(Rgb::from_hex("#FF8800"), Some(Rgb::new(255, 136, 0)));
        assert_eq!(Rgb::from_hex("ff8800"), Some(Rgb::new(255, 136, 0)));
        assert_eq!(Rgb::from_hex("#F80"), Some(Rgb::new(255, 136, 0)));
        assert_eq!(Rgb::from_hex("f80"), Some(Rgb::new(255, 136, 0)));
        assert_eq!(Rgb::from_hex("#FFFFFF"), Some(Rgb::WHITE));
        assert_eq!(Rgb::from_hex("#12345"), None);
        assert_eq!(Rgb::from_hex("#GGGGGG"), None);
        assert_eq!(Rgb::from_hex(""), None);
        assert_eq!(Rgb::new(18, 52, 86).to_hex(), "#123456");
        assert_eq!(Rgb::from_hex("#123456").unwrap().to_hex(), "#123456");
    }

    #[test]
    fn lab_conversion_matches_reference() {
        let white = Rgb::WHITE.lab();
        assert!((white.l - 100.0).abs() < 0.01);
        assert!(white.a.abs() < 0.01 && white.b.abs() < 0.01);

        let black = Rgb::BLACK.lab();
        assert!(black.l.abs() < 0.01 && black.a.abs() < 0.01 && black.b.abs() < 0.01);

        let red = Rgb::RED.lab();
        assert!((red.l - 53.24).abs() < 0.05);
        assert!((red.a - 80.09).abs() < 0.05);
        assert!((red.b - 67.20).abs() < 0.05);

        let green = Rgb::new(0, 255, 0).lab();
        assert!((green.l - 87.73).abs() < 0.05);
        assert!((green.a + 86.18).abs() < 0.05);
        assert!((green.b - 83.18).abs() < 0.05);
    }

    #[test]
    fn delta_e2000_matches_reference_data() {
        // Pares de referencia de Sharma, Wu y Dalal (2005).
        let pairs = [
            (
                Lab {
                    l: 50.0,
                    a: 2.6772,
                    b: -79.7751,
                },
                Lab {
                    l: 50.0,
                    a: 0.0,
                    b: -82.7485,
                },
                2.0425,
            ),
            (
                Lab {
                    l: 50.0,
                    a: 3.1571,
                    b: -77.2803,
                },
                Lab {
                    l: 50.0,
                    a: 0.0,
                    b: -82.7485,
                },
                2.8615,
            ),
            (
                Lab {
                    l: 50.0,
                    a: 2.8361,
                    b: -74.0200,
                },
                Lab {
                    l: 50.0,
                    a: 0.0,
                    b: -82.7485,
                },
                3.4412,
            ),
            (
                Lab {
                    l: 50.0,
                    a: -1.3802,
                    b: -84.2814,
                },
                Lab {
                    l: 50.0,
                    a: 0.0,
                    b: -82.7485,
                },
                1.0000,
            ),
        ];
        for (first, second, expected) in pairs {
            let got = first.delta_e2000(second);
            assert!(
                (got - expected).abs() < 0.0002,
                "{first:?} vs {second:?}: esperado {expected}, obtenido {got}"
            );
        }
    }

    #[test]
    fn identical_colors_have_zero_distance() {
        assert_eq!(delta_e76(Rgb::RED, Rgb::RED), 0.0);
        assert!(delta_e2000(Rgb::RED, Rgb::RED).abs() < 0.0001);
        assert!(delta_e2000(Rgb::WHITE, Rgb::WHITE).abs() < 0.0001);
    }

    #[test]
    fn clash_threshold_separates_similar_from_distinct() {
        // Mismo color y variantes casi iguales: chocan.
        assert!(colors_clash(Rgb::RED, Rgb::RED));
        assert!(colors_clash(Rgb::WHITE, Rgb::new(0xEE, 0xEE, 0xEE)));
        assert!(colors_clash(Rgb::RED, Rgb::new(0x80, 0x00, 0x00)));
        assert!(colors_clash(Rgb::BLUE, Rgb::new(0x00, 0x00, 0x80)));
        // Colores bien distintos: no chocan.
        assert!(!colors_clash(Rgb::RED, Rgb::BLUE));
        assert!(!colors_clash(Rgb::WHITE, Rgb::BLACK));
        assert!(!colors_clash(Rgb::GREEN, Rgb::new(0xFF, 0x88, 0x00)));
    }

    fn colors(primary: &str, secondary: &str, goalkeeper: &str) -> TeamColors {
        TeamColors {
            primary: primary.into(),
            secondary: secondary.into(),
            goalkeeper: goalkeeper.into(),
            text: "#FFFFFF".into(),
        }
    }

    /// Los cuatro kits del partido deben estar separados entre sí.
    fn assert_kits_distinct(kits: &MatchKits) {
        assert_kits_distinct_in(kits, "");
    }

    /// Igual que [`assert_kits_distinct`] pero agrega contexto al mensaje.
    fn assert_kits_distinct_in(kits: &MatchKits, context: &str) {
        let all = [
            ("campo local", kits.home.outfield.color),
            ("arquero local", kits.home.goalkeeper.color),
            ("campo visitante", kits.away.outfield.color),
            ("arquero visitante", kits.away.goalkeeper.color),
        ];
        for (index, (name_a, a)) in all.iter().enumerate() {
            for (name_b, b) in &all[index + 1..] {
                assert!(
                    !colors_clash(*a, *b),
                    "{context}{name_a} {} choca con {name_b} {}",
                    a.to_hex(),
                    b.to_hex()
                );
            }
        }
    }

    #[test]
    fn equal_primaries_change_one_team() {
        let kits = select_match_kits(
            &colors("#FF0000", "#0000FF", "#00AA00"),
            &colors("#FF0000", "#00FF00", "#FF8800"),
        );
        assert_eq!(kits.home.outfield.source, KitSource::Primary);
        assert!(kits.away.outfield.changed());
        assert!(!colors_clash(
            kits.home.outfield.color,
            kits.away.outfield.color
        ));
        assert_kits_distinct(&kits);
    }

    #[test]
    fn nearly_equal_red_and_claret_change_one_team() {
        let kits = select_match_kits(
            &colors("#FF0000", "#0000FF", "#00AA00"),
            &colors("#800000", "#00FF00", "#FF8800"),
        );
        assert!(colors_clash(Rgb::RED, Rgb::new(0x80, 0x00, 0x00)));
        assert_eq!(kits.home.outfield.source, KitSource::Primary);
        assert!(kits.away.outfield.changed());
        assert!(!colors_clash(
            kits.home.outfield.color,
            kits.away.outfield.color
        ));
    }

    #[test]
    fn distinct_primaries_keep_both_teams() {
        let kits = select_match_kits(
            &colors("#FF0000", "#00FF00", "#FFFFFF"),
            &colors("#0000FF", "#FFFF00", "#000000"),
        );
        assert_eq!(kits.home.outfield.source, KitSource::Primary);
        assert_eq!(kits.away.outfield.source, KitSource::Primary);
        assert_eq!(kits.home.outfield.color, Rgb::RED);
        assert_eq!(kits.away.outfield.color, Rgb::BLUE);
        assert!(kits.changed_sides().is_empty());
    }

    #[test]
    fn secondary_is_used_when_primary_clashes() {
        let kits = select_match_kits(
            &colors("#FF0000", "#0000FF", "#00AA00"),
            &colors("#800000", "#00FF00", "#FF8800"),
        );
        assert_eq!(kits.away.outfield.source, KitSource::Secondary);
        assert_eq!(kits.away.outfield.color, Rgb::new(0, 255, 0));
    }

    #[test]
    fn alternate_is_used_when_primary_and_secondary_clash() {
        let kits = select_match_kits(
            &colors("#FF0000", "#0000FF", "#00AA00"),
            &colors("#FF0000", "#FF2020", "#FF8800"),
        );
        assert!(matches!(kits.away.outfield.source, KitSource::Alternate(_)));
        assert!(!colors_clash(
            kits.home.outfield.color,
            kits.away.outfield.color
        ));
    }

    #[test]
    fn priority_away_keeps_the_away_kit() {
        let home = colors("#FF0000", "#0000FF", "#00AA00");
        let away = colors("#800000", "#00FF00", "#FF8800");
        let kits = select_match_kits_with(&home, &away, KitPriority::Away);
        assert_eq!(kits.priority, KitPriority::Away);
        assert_eq!(kits.away.outfield.source, KitSource::Primary);
        assert!(kits.home.outfield.changed());
        assert!(!colors_clash(
            kits.home.outfield.color,
            kits.away.outfield.color
        ));
        assert_kits_distinct(&kits);
    }

    #[test]
    fn goalkeepers_are_distinct_from_fields_and_each_other() {
        let matchups = [
            ("#FF0000", "#FFFFFF", "#0000FF", "#FFFFFF"),
            ("#00AA00", "#00AA00", "#00AA00", "#00AA00"),
            ("#FFFFFF", "#FFFFFF", "#FFFFFF", "#FFFFFF"),
            ("#000000", "#000000", "#000000", "#000000"),
            ("#FFFF00", "#FF0000", "#00FFFF", "#0000FF"),
            ("#800080", "#FFC0CB", "#87CEEB", "#008080"),
        ];
        for (home_primary, home_secondary, away_primary, away_secondary) in matchups {
            let kits = select_match_kits(
                &colors(home_primary, home_secondary, "#00AA00"),
                &colors(away_primary, away_secondary, "#FF8800"),
            );
            assert_kits_distinct(&kits);
        }
    }

    #[test]
    fn goalkeeper_leaves_its_own_field_kit() {
        // El arquero local tiene el mismo verde que su camiseta de campo.
        let kits = select_match_kits(
            &colors("#00AA00", "#0000FF", "#00AA00"),
            &colors("#0000FF", "#00AA00", "#FF8800"),
        );
        assert!(kits.home.goalkeeper.changed());
        assert!(!colors_clash(
            kits.home.goalkeeper.color,
            kits.home.outfield.color
        ));
        assert_kits_distinct(&kits);
    }

    #[test]
    fn equal_goalkeeper_colors_are_split() {
        let kits = select_match_kits(
            &colors("#FF0000", "#0000FF", "#00AA00"),
            &colors("#0000FF", "#FF0000", "#00AA00"),
        );
        assert_eq!(kits.home.goalkeeper.source, KitSource::Goalkeeper);
        assert!(kits.away.goalkeeper.changed());
        assert!(!colors_clash(
            kits.home.goalkeeper.color,
            kits.away.goalkeeper.color
        ));
    }

    #[test]
    fn white_against_white_is_resolved() {
        let kits = select_match_kits(
            &colors("#FFFFFF", "#FFFFFF", "#FFFFFF"),
            &colors("#FFFFFF", "#FFFFFF", "#FFFFFF"),
        );
        assert!(!colors_clash(
            kits.home.outfield.color,
            kits.away.outfield.color
        ));
        assert_kits_distinct(&kits);
    }

    #[test]
    fn black_against_black_is_resolved() {
        let kits = select_match_kits(
            &colors("#000000", "#000000", "#000000"),
            &colors("#000000", "#000000", "#000000"),
        );
        assert!(!colors_clash(
            kits.home.outfield.color,
            kits.away.outfield.color
        ));
        assert_kits_distinct(&kits);
    }

    #[test]
    fn selection_is_deterministic() {
        let home = colors("#AA0000", "#FFFFFF", "#00AA00");
        let away = colors("#AA1010", "#000000", "#00AA00");
        let first = select_match_kits(&home, &away);
        let second = select_match_kits(&home, &away);
        assert_eq!(first, second);
        let with_priority = select_match_kits_with(&home, &away, KitPriority::Away);
        assert_eq!(
            with_priority,
            select_match_kits_with(&home, &away, KitPriority::Away)
        );
    }

    #[test]
    fn invalid_hex_still_produces_valid_kits() {
        let kits = select_match_kits(
            &colors("no-es-color", "", "#12345"),
            &colors("#GGGGGG", "#000000", "zzz"),
        );
        assert!(!colors_clash(
            kits.home.outfield.color,
            kits.away.outfield.color
        ));
        assert_kits_distinct(&kits);
    }

    #[test]
    fn never_repeats_colors_across_the_palette() {
        let palette = [
            "#FF0000", "#0000FF", "#FFFFFF", "#000000", "#00AA00", "#FFFF00", "#800000", "#000080",
            "#FF8800", "#800080", "#87CEEB", "#808080",
        ];
        for (home_index, home_primary) in palette.iter().enumerate() {
            for (away_index, away_primary) in palette.iter().enumerate() {
                let home_secondary = palette[(home_index + 3) % palette.len()];
                let away_secondary = palette[(away_index + 5) % palette.len()];
                let home_goalkeeper = palette[(home_index + 7) % palette.len()];
                let away_goalkeeper = palette[(away_index + 11) % palette.len()];
                let kits = select_match_kits(
                    &colors(home_primary, home_secondary, home_goalkeeper),
                    &colors(away_primary, away_secondary, away_goalkeeper),
                );
                let context = format!(
                    "[{home_primary} {home_secondary} {home_goalkeeper}] vs \
                     [{away_primary} {away_secondary} {away_goalkeeper}]: "
                );
                assert_kits_distinct_in(&kits, &context);
            }
        }
    }

    #[test]
    fn alternates_from_extreme_bases_are_varied() {
        for base in [Rgb::WHITE, Rgb::BLACK, Rgb::RED, Rgb::GRAY] {
            let distinct = (0..ALTERNATE_COUNT)
                .map(|index| alternate_color(base, index))
                .filter(|color| *color != base)
                .count();
            assert!(
                distinct >= 4,
                "{base:?} solo generó {distinct} alternativas distintas"
            );
            assert_eq!(
                alternate_color(base, 0),
                alternate_color(base, ALTERNATE_COUNT)
            );
        }
    }

    #[test]
    fn hue_rotation_and_mixing() {
        assert_eq!(Rgb::RED.rotate_hue(120.0), Rgb::new(0, 255, 0));
        assert_eq!(Rgb::RED.rotate_hue(240.0), Rgb::new(0, 0, 255));
        // Un gris no tiene tono: girarlo no lo cambia.
        assert_eq!(Rgb::GRAY.rotate_hue(90.0), Rgb::GRAY);
        assert_eq!(Rgb::BLACK.mix(Rgb::WHITE, 0.5), Rgb::GRAY);
        assert_eq!(Rgb::RED.mix(Rgb::BLUE, 0.0), Rgb::RED);
        assert_eq!(Rgb::RED.mix(Rgb::BLUE, 1.0), Rgb::BLUE);
    }

    #[test]
    fn team_side_and_source_labels() {
        assert_eq!(TeamSide::Home.other(), TeamSide::Away);
        assert_eq!(TeamSide::Away.label(), "Visitante");
        assert_eq!(KitPriority::default(), KitPriority::Home);
        assert_eq!(KitPriority::Home.preferred(), TeamSide::Home);
        assert_eq!(KitPriority::Home.other(), TeamSide::Away);
        assert_eq!(KitPriority::Away.preferred(), TeamSide::Away);
        assert_eq!(KitPriority::Away.label(), "prioridad visitante");
        assert!(KitSource::Primary.is_original());
        assert!(KitSource::Goalkeeper.is_original());
        assert!(!KitSource::Alternate(0).is_original());
        assert!(KitSource::GoalkeeperAlternate(2).is_goalkeeper());
        assert_eq!(KitSource::Alternate(0).label(), "alternativa 1");
        assert_eq!(KitSource::Safety(0).label(), "reserva 1");
        assert!(KitSource::GoalkeeperSafety(0).is_goalkeeper());
    }

    #[test]
    fn accessors_and_hex_output_agree() {
        let kits = select_match_kits(
            &colors("#AA0000", "#FFFFFF", "#00AA00"),
            &colors("#AA1010", "#000000", "#00AA00"),
        );
        for side in TeamSide::ALL {
            let team = kits.team(side);
            assert_eq!(team.outfield_hex(), kits.outfield(side).to_hex());
            assert_eq!(team.goalkeeper_hex(), kits.goalkeeper(side).to_hex());
            assert_eq!(team.outfield.hex(), team.outfield_hex());
            assert_eq!(team.goalkeeper.hex(), team.goalkeeper_hex());
            assert_eq!(team.side, side);
        }
    }
}
