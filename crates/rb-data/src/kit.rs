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

use crate::import::hash_str;
use crate::model::Team;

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
        let primary = normalize_hex(&primary_text, WHITE);
        let secondary = ensure_distinct(primary, normalize_hex(&secondary_text, BLACK));
        Self {
            primary: color_hex(primary),
            secondary: color_hex(secondary),
            text: readable_text(primary, "#000000"),
            shorts: color_hex(shorts_for(primary, secondary)),
            socks: color_hex(socks_for(primary, secondary)),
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
        let background = normalize_hex(&self.primary, WHITE);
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
            if parse_color(color).is_none() {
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
        let primary = normalize_hex(&colors.primary, WHITE);
        let secondary = ensure_distinct(primary, normalize_hex(&colors.secondary, BLACK));
        let keeper = ensure_distinct(primary, normalize_hex(&colors.goalkeeper, (0, 170, 0)));

        let seed = team_seed(team);
        let home_pattern = KitPattern::from_seed(seed);
        let away_pattern = different_pattern(home_pattern, seed.rotate_left(29));

        let home = KitSpec {
            primary: color_hex(primary),
            secondary: color_hex(secondary),
            text: readable_text(primary, &colors.text),
            shorts: color_hex(shorts_for(primary, secondary)),
            socks: color_hex(socks_for(primary, secondary)),
            pattern: home_pattern,
        };

        let away = KitSpec {
            primary: color_hex(secondary),
            secondary: color_hex(ensure_distinct(secondary, primary)),
            text: readable_text(secondary, &colors.text),
            shorts: color_hex(shorts_for(secondary, primary)),
            socks: color_hex(socks_for(secondary, primary)),
            pattern: away_pattern,
        };

        let goalkeeper = KitSpec {
            primary: color_hex(keeper),
            secondary: color_hex(ensure_distinct(keeper, BLACK)),
            text: readable_text(keeper, &colors.text),
            shorts: color_hex(mix(keeper, BLACK, 0.55)),
            socks: color_hex(mix(keeper, BLACK, 0.30)),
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
// Color: parseo, luminancia y contraste
// ---------------------------------------------------------------------------

type Rgb = (u8, u8, u8);

const WHITE: Rgb = (255, 255, 255);
const BLACK: Rgb = (0, 0, 0);

fn parse_color(text: &str) -> Option<Rgb> {
    let digits: Vec<char> = text.trim().trim_start_matches('#').chars().collect();
    let value = |c: char| c.to_digit(16).map(|v| v as u8);
    match digits.len() {
        3 => Some((
            value(digits[0])? * 17,
            value(digits[1])? * 17,
            value(digits[2])? * 17,
        )),
        6 => Some((
            value(digits[0])? * 16 + value(digits[1])?,
            value(digits[2])? * 16 + value(digits[3])?,
            value(digits[4])? * 16 + value(digits[5])?,
        )),
        _ => None,
    }
}

fn normalize_hex(text: &str, fallback: Rgb) -> Rgb {
    parse_color(text).unwrap_or(fallback)
}

fn color_hex(color: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", color.0, color.1, color.2)
}

fn linear(channel: u8) -> f32 {
    let c = channel as f32 / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(color: Rgb) -> f32 {
    0.2126 * linear(color.0) + 0.7152 * linear(color.1) + 0.0722 * linear(color.2)
}

fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Contraste WCAG entre dos colores `#RRGGBB`; `None` si alguno no parsea.
pub fn contrast_ratio(a: &str, b: &str) -> Option<f32> {
    Some(contrast(parse_color(a)?, parse_color(b)?))
}

/// ¿El par de colores alcanza el contraste mínimo para texto?
pub fn is_readable_pair(a: &str, b: &str) -> bool {
    contrast_ratio(a, b).map_or(false, |ratio| ratio >= MIN_CONTRAST_RATIO)
}

fn mix(a: Rgb, b: Rgb, amount: f32) -> Rgb {
    let t = amount.clamp(0.0, 1.0);
    let channel = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    (
        channel(a.0, b.0),
        channel(a.1, b.1),
        channel(a.2, b.2),
    )
}

/// Texto legible sobre `background`: conserva `preferred` si contrasta y si no
/// elige entre negro y blanco el de mayor contraste (siempre >= 4.58).
fn readable_text(background: Rgb, preferred: &str) -> String {
    if let Some(preferred) = parse_color(preferred) {
        if contrast(background, preferred) >= MIN_CONTRAST_RATIO {
            return color_hex(preferred);
        }
    }
    let black = contrast(background, BLACK);
    let white = contrast(background, WHITE);
    color_hex(if white >= black { WHITE } else { BLACK })
}

/// Separa `candidate` de `primary` si son casi el mismo color, para que las
/// franjas y vivos se distingan.
fn ensure_distinct(primary: Rgb, candidate: Rgb) -> Rgb {
    let mut color = candidate;
    for _ in 0..8 {
        if contrast(primary, color) >= 1.8 {
            break;
        }
        color = if luminance(primary) > 0.35 {
            mix(color, BLACK, 0.35)
        } else {
            mix(color, WHITE, 0.35)
        };
    }
    color
}

fn shorts_for(primary: Rgb, secondary: Rgb) -> Rgb {
    if contrast(primary, secondary) >= 2.0 {
        secondary
    } else {
        mix(primary, BLACK, 0.45)
    }
}

fn socks_for(primary: Rgb, secondary: Rgb) -> Rgb {
    if contrast(primary, secondary) >= 2.0 {
        primary
    } else {
        mix(secondary, WHITE, 0.25)
    }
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
}
