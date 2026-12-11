//! Escudos de club procedurales y deterministas.
//!
//! El escudo de un club sale entero de un hash estable de su nombre: forma,
//! patrón, acento metálico e iniciales. No hay azar ni estado global, así que el
//! mismo club tiene siempre el mismo escudo entre partidas y entre ejecuciones.
//!
//! El dibujo es puro framebuffer: cada píxel se evalúa contra la máscara de la
//! forma ([`CrestShape`]), se pinta con el patrón de dos colores
//! ([`CrestPattern`]) y cerca del contorno se reemplaza por el borde. Las
//! iniciales se escriben con la fuente bitmap de [`crate::text`].
//!
//! El hash ignora mayúsculas, acentos, espacios y puntuación: `"Boca Juniors"`,
//! `"boca-juniors"` y `"BOCA JUNIORS"` producen el mismo escudo.

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::text;

/// Tamaño máximo que se dibuja, en píxeles por lado.
///
/// Un pedido más grande se acota: dibujar `i32::MAX` de lado no tendría sentido
/// sobre un framebuffer y colgaría el proceso.
pub const MAX_CREST_SIZE: i32 = 512;

/// Grosor mínimo del borde, en píxeles (a tamaños grandes crece con el escudo).
const MIN_BORDER: i32 = 1;

/// Debajo de este tamaño las iniciales no se intentan (no entrarían legibles).
const MIN_INITIALS_SIZE: i32 = 12;

/// Forma del contorno del escudo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrestShape {
    /// Escudo clásico: arriba recto con esquinas redondeadas y punta abajo.
    Shield,
    /// Círculo (estilo emblema redondo).
    Circle,
    /// Rombo (estilo diamante).
    Diamond,
}

impl CrestShape {
    /// Todas las formas, para recorrerlas en tests o en un editor.
    pub const ALL: [CrestShape; 3] = [CrestShape::Shield, CrestShape::Circle, CrestShape::Diamond];
}

/// Patrón de relleno del interior del escudo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrestPattern {
    /// Franjas verticales alternadas.
    VerticalStripes,
    /// Franjas horizontales alternadas.
    HorizontalStripes,
    /// Mitad y mitad (izquierda el primario, derecha el secundario).
    Halves,
    /// Banda diagonal sobre el color primario.
    DiagonalBand,
    /// Aros concéntricos alternados.
    Rings,
}

impl CrestPattern {
    /// Todos los patrones, para recorrerlos en tests o en un editor.
    pub const ALL: [CrestPattern; 5] = [
        CrestPattern::VerticalStripes,
        CrestPattern::HorizontalStripes,
        CrestPattern::Halves,
        CrestPattern::DiagonalBand,
        CrestPattern::Rings,
    ];
}

/// Palabras que no aportan identidad a las iniciales: sufijos de club,
/// artículos y conectores.
const FILLER_WORDS: [&str; 29] = [
    "FC", "CF", "AC", "AFC", "SC", "CD", "CA", "SD", "UD", "RC", "FK", "BK", "IF", "SV", "THE",
    "DE", "DEL", "LA", "EL", "LOS", "LAS", "Y", "AND", "OF", "CLUB", "CLUBE", "FUTBOL", "ATLETIC",
    "ATHLETIC",
];

/// Iniciales de un club: hasta 3 letras ASCII en mayúscula.
///
/// Se derivan del nombre ignorando palabras vacías ([`FILLER_WORDS`]) y
/// puntuación: `"FC Barcelona"` -> `BAR`, `"Boca Juniors"` -> `BJ`,
/// `"San Lorenzo de Almagro"` -> `SLA`. Con una sola palabra significativa se
/// usan sus primeras 3 letras; con varias, la inicial de cada una.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Initials {
    letters: [char; 3],
    len: u8,
}

impl Initials {
    /// Cantidad máxima de letras que guarda.
    pub const MAX_LEN: usize = 3;

    /// Iniciales vacías (un estilo genérico no escribe texto).
    pub const fn empty() -> Self {
        Self {
            letters: [' '; 3],
            len: 0,
        }
    }

    /// Deriva las iniciales del nombre del club.
    pub fn from_name(name: &str) -> Self {
        // Palabras normalizadas a mayúscula ASCII y sin puntuación.
        let words: Vec<String> = name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(|word| {
                word.chars()
                    .map(|c| text::normalize_char(c).to_ascii_uppercase())
                    .filter(|c| c.is_ascii_alphanumeric())
                    .collect::<String>()
            })
            .filter(|word| !word.is_empty())
            .collect();

        let significant: Vec<&str> = words
            .iter()
            .map(String::as_str)
            .filter(|word| {
                word.starts_with(|c: char| c.is_ascii_alphabetic()) && !is_filler_word(word)
            })
            .collect();

        let mut initials = Initials::empty();
        match significant.len() {
            // Sin palabras significativas (por ejemplo "FC" solo): se usan las
            // letras del nombre tal cual, en orden.
            0 => {
                for word in &words {
                    for ch in word.chars().filter(|c| c.is_ascii_alphabetic()) {
                        initials.push(ch);
                        if initials.len() == Self::MAX_LEN {
                            return initials;
                        }
                    }
                }
            }
            // Una sola palabra ("Barcelona"): sus primeras letras.
            1 => {
                for ch in significant[0].chars().filter(|c| c.is_ascii_alphabetic()) {
                    initials.push(ch);
                    if initials.len() == Self::MAX_LEN {
                        break;
                    }
                }
            }
            // Varias palabras: la inicial de cada una, hasta tres.
            _ => {
                for word in significant.iter().take(Self::MAX_LEN) {
                    if let Some(ch) = word.chars().find(|c| c.is_ascii_alphabetic()) {
                        initials.push(ch);
                    }
                }
            }
        }
        initials
    }

    /// Cantidad de letras guardadas.
    pub fn len(&self) -> usize {
        self.len as usize
    }

    /// Si no hay ninguna letra.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Letras guardadas, en orden.
    pub fn chars(&self) -> &[char] {
        &self.letters[..self.len as usize]
    }

    fn push(&mut self, ch: char) {
        let index = self.len as usize;
        if index < Self::MAX_LEN {
            self.letters[index] = ch;
            self.len += 1;
        }
    }
}

impl std::fmt::Display for Initials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for ch in self.chars() {
            write!(f, "{ch}")?;
        }
        Ok(())
    }
}

fn is_filler_word(word: &str) -> bool {
    FILLER_WORDS.contains(&word)
}

/// Paleta de acentos metálicos: oro, plata, bronce y platino.
const METALS: [Color; 4] = [
    Color::rgb(226, 192, 92),
    Color::rgb(206, 210, 218),
    Color::rgb(196, 138, 74),
    Color::rgb(236, 238, 242),
];

/// Estilo completo de un escudo: forma, patrón, colores, iniciales y borde.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrestStyle {
    /// Forma del contorno.
    pub shape: CrestShape,
    /// Patrón del interior.
    pub pattern: CrestPattern,
    /// Color dominante del club.
    pub primary: Color,
    /// Segundo color del patrón.
    pub secondary: Color,
    /// Color del borde y de los detalles (en la paleta metálica si aplica).
    pub accent: Color,
    /// Iniciales que se escriben en el centro.
    pub initials: Initials,
    /// Si el borde usa un degradé metálico en vez de un color plano.
    pub metallic_border: bool,
}

impl CrestStyle {
    /// Estilo determinista de un club a partir de su nombre y sus colores.
    ///
    /// El hash del nombre elige forma, patrón, acento y tipo de borde; las
    /// iniciales salen del propio nombre. `secondary` igual a `primary` se
    /// aclara para que el patrón siempre se vea.
    pub fn for_team(name: &str, primary: Color, secondary: Color) -> Self {
        let hash = stable_hash(name);
        Self {
            shape: CrestShape::ALL[(hash & 0xFF) as usize % CrestShape::ALL.len()],
            pattern: CrestPattern::ALL[((hash >> 8) & 0xFF) as usize % CrestPattern::ALL.len()],
            primary,
            secondary: distinct_from(primary, secondary),
            accent: METALS[((hash >> 16) & 0xFF) as usize % METALS.len()],
            initials: Initials::from_name(name),
            metallic_border: ((hash >> 24) & 1) == 0,
        }
    }

    /// Estilo genérico a partir de dos colores, sin nombre de club.
    ///
    /// Es el que usa el [`crate::pitch::draw_crest`] histórico del HUD, que no
    /// recibe nombre: mantiene el aspecto de escudo con banda diagonal y borde.
    pub fn from_colors(primary: Color, secondary: Color) -> Self {
        Self {
            shape: CrestShape::Shield,
            pattern: CrestPattern::DiagonalBand,
            primary,
            secondary: distinct_from(primary, secondary),
            accent: secondary,
            initials: Initials::empty(),
            metallic_border: false,
        }
    }

    /// Iniciales como texto (`"BAR"`), listas para dibujar con [`text`].
    pub fn initials_text(&self) -> String {
        self.initials.to_string()
    }
}

/// Hash FNV-1a de 32 bits sobre las letras y dígitos del nombre, en mayúscula.
///
/// Es chico, rápido y estable entre plataformas y versiones (a diferencia de
/// `std::hash::RandomState`, que cambia por ejecución). Ignora espacios,
/// puntuación y acentos para que las variantes de escritura de un club
/// coincidan.
fn stable_hash(name: &str) -> u32 {
    let mut hash: u32 = 0x811C_9DC5;
    for ch in name.chars() {
        let ch = text::normalize_char(ch).to_ascii_uppercase();
        if !ch.is_ascii_alphanumeric() {
            continue;
        }
        hash ^= ch as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// Aclara `secondary` si es idéntico a `primary`: un patrón de un solo color no
/// se leería.
fn distinct_from(primary: Color, secondary: Color) -> Color {
    if primary == secondary {
        primary.lerp(Color::WHITE, 0.45)
    } else {
        secondary
    }
}

/// Media-ancho del escudo clásico en coordenadas normalizadas.
///
/// `v` va de -1 (arriba) a 1 (abajo): arriba las esquinas se redondean y abajo
/// el ancho cae como una elipse hasta la punta.
fn shield_half_width(v: f32) -> f32 {
    let v = v.clamp(-1.0, 1.0);
    if v < -0.8 {
        let t = (-0.8 - v) / 0.2;
        (1.0 - t * t).max(0.0).sqrt()
    } else if v <= 0.15 {
        1.0
    } else {
        let t = (v - 0.15) / 0.85;
        (1.0 - t * t).max(0.0).sqrt()
    }
}

/// Si el punto normalizado (`u` horizontal, `v` vertical) cae dentro de la forma.
fn inside_shape(shape: CrestShape, u: f32, v: f32) -> bool {
    match shape {
        CrestShape::Shield => u.abs() <= shield_half_width(v),
        CrestShape::Circle => u * u + v * v <= 1.0,
        CrestShape::Diamond => u.abs() + v.abs() <= 1.0,
    }
}

/// Coordenada normalizada (-1..1) del centro de un píxel.
fn normalized(px: i32, size: i32) -> f32 {
    ((px as f32 + 0.5) / size as f32) * 2.0 - 1.0
}

/// Si el píxel `(px, py)` de un escudo de lado `size` cae dentro de la forma.
fn inside_at(shape: CrestShape, px: i32, py: i32, size: i32) -> bool {
    if px < 0 || py < 0 || px >= size || py >= size {
        return false;
    }
    inside_shape(shape, normalized(px, size), normalized(py, size))
}

/// Si el píxel está a menos de `thickness` del contorno (mirando 4 vecinos).
fn is_border(shape: CrestShape, px: i32, py: i32, size: i32, thickness: i32) -> bool {
    let t = thickness.max(1);
    [(t, 0), (-t, 0), (0, t), (0, -t)]
        .iter()
        .any(|&(dx, dy)| !inside_at(shape, px.saturating_add(dx), py.saturating_add(dy), size))
}

/// Color del interior según el patrón del estilo.
fn pattern_color(style: &CrestStyle, px: i32, py: i32, size: i32) -> Color {
    let nx = (px as f32 + 0.5) / size as f32;
    let ny = (py as f32 + 0.5) / size as f32;
    let primary = style.primary;
    let secondary = style.secondary;
    match style.pattern {
        // Siete franjas: se leen igual a tamaño de HUD que a tamaño de editor.
        CrestPattern::VerticalStripes => {
            if ((nx * 7.0) as i32) % 2 == 0 {
                primary
            } else {
                secondary
            }
        }
        CrestPattern::HorizontalStripes => {
            if ((ny * 7.0) as i32) % 2 == 0 {
                primary
            } else {
                secondary
            }
        }
        CrestPattern::Halves => {
            if nx < 0.5 {
                primary
            } else {
                secondary
            }
        }
        CrestPattern::DiagonalBand => {
            if (nx - ny).abs() < 0.18 {
                secondary
            } else {
                primary
            }
        }
        CrestPattern::Rings => {
            let dx = nx - 0.5;
            let dy = ny - 0.5;
            let radius = (dx * dx + dy * dy).sqrt() * 2.0;
            if ((radius * 4.0) as i32) % 2 == 0 {
                primary
            } else {
                secondary
            }
        }
    }
}

/// Color del borde: plano o con degradé metálico según el estilo.
fn border_color(style: &CrestStyle, u: f32, v: f32) -> Color {
    if !style.metallic_border {
        return style.accent;
    }
    // Luz desde arriba-izquierda, sombra hacia abajo-derecha.
    let t = ((u + v + 2.0) * 0.25).clamp(0.0, 1.0);
    let base = style.accent.shade(1.45 - 0.9 * t);
    // Reflejo especular en el arco superior izquierdo.
    if u + v < -1.1 {
        base.lerp(Color::WHITE, 0.4)
    } else {
        base
    }
}

/// Color legible (negro o blanco) sobre `background`.
fn readable_on(background: Color) -> Color {
    let luminance = 0.299 * background.r() as f32
        + 0.587 * background.g() as f32
        + 0.114 * background.b() as f32;
    if luminance > 140.0 {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// Dibuja las iniciales centradas, con sombra, sobre el escudo ya pintado.
fn draw_initials(fb: &mut Framebuffer, x: i32, y: i32, size: i32, style: &CrestStyle) {
    if style.initials.is_empty() || size < MIN_INITIALS_SIZE {
        return;
    }
    let value = style.initials.to_string();
    // Mayor escala que entre en el 75% del ancho y el 40% del alto. Si ni la
    // escala 1 entra, no se escribe nada: es preferible un escudo limpio a
    // letras que se salgan de la forma.
    let max_width = (size * 3) / 4;
    let max_height = (size * 2) / 5;
    let mut scale = 0;
    while scale < 8 {
        let next = scale + 1;
        if text::text_width(&value, next) > max_width || text::text_height(next) > max_height {
            break;
        }
        scale = next;
    }
    if scale == 0 {
        return;
    }
    let text_height = text::text_height(scale);
    let cx = x.saturating_add(size / 2);
    let ty = y.saturating_add((size - text_height) / 2);
    // Color legible sobre lo que ya se pintó justo debajo del texto.
    let background = fb
        .get_pixel(cx, ty.saturating_add(text_height / 2))
        .unwrap_or(style.primary);
    let foreground = readable_on(background);
    // Contorno del color opuesto: las letras se leen sobre cualquier patrón,
    // claro u oscuro, sin tapar el escudo con un panel.
    let outline = if foreground == Color::BLACK {
        Color::WHITE
    } else {
        Color::BLACK
    };
    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        text::draw_text_centered(
            fb,
            cx.saturating_add(dx),
            ty.saturating_add(dy),
            &value,
            outline,
            scale,
        );
    }
    text::draw_text_centered(fb, cx, ty, &value, foreground, scale);
}

/// Dibuja un escudo completo en `(x, y)` con lado `size`.
///
/// Un `size` menor o igual a 0 no pinta nada; uno enorme se acota a
/// [`MAX_CREST_SIZE`]. El escudo puede quedar total o parcialmente fuera del
/// framebuffer: cada píxel se recorta sin desbordar.
pub fn draw_crest_at(fb: &mut Framebuffer, x: i32, y: i32, size: i32, style: &CrestStyle) {
    if size <= 0 {
        return;
    }
    let size = size.min(MAX_CREST_SIZE);
    let thickness = (size / 16).max(MIN_BORDER);
    for py in 0..size {
        for px in 0..size {
            let u = normalized(px, size);
            let v = normalized(py, size);
            if !inside_shape(style.shape, u, v) {
                continue;
            }
            let color = if is_border(style.shape, px, py, size, thickness) {
                border_color(style, u, v)
            } else {
                pattern_color(style, px, py, size)
            };
            fb.put_pixel(x.saturating_add(px), y.saturating_add(py), color);
        }
    }
    draw_initials(fb, x, y, size, style);
}

/// Atajo: deriva el estilo del club y lo dibuja.
pub fn draw_team_crest(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    size: i32,
    name: &str,
    primary: Color,
    secondary: Color,
) {
    let style = CrestStyle::for_team(name, primary, secondary);
    draw_crest_at(fb, x, y, size, &style);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn club_style(name: &str) -> CrestStyle {
        CrestStyle::for_team(name, Color::rgb(200, 40, 40), Color::rgb(30, 60, 160))
    }

    fn count_color(fb: &Framebuffer, color: Color) -> usize {
        fb.pixels()
            .iter()
            .filter(|pixel| **pixel == color.0)
            .count()
    }

    fn test_style(pattern: CrestPattern) -> CrestStyle {
        CrestStyle {
            shape: CrestShape::Shield,
            pattern,
            primary: Color::rgb(210, 40, 50),
            secondary: Color::rgb(30, 70, 180),
            accent: Color::rgb(220, 200, 100),
            initials: Initials::empty(),
            metallic_border: false,
        }
    }

    #[test]
    fn initials_come_from_the_name() {
        assert_eq!(Initials::from_name("FC Barcelona").to_string(), "BAR");
        assert_eq!(Initials::from_name("Boca Juniors").to_string(), "BJ");
        assert_eq!(Initials::from_name("ac milan").to_string(), "MIL");
        assert_eq!(Initials::from_name("Real Madrid CF").to_string(), "RM");
        assert_eq!(
            Initials::from_name("San Lorenzo de Almagro").to_string(),
            "SLA"
        );
        assert_eq!(
            Initials::from_name("Club Atlético River Plate").to_string(),
            "ARP"
        );
        // Los acentos se normalizan a la letra base.
        assert_eq!(Initials::from_name("Peñarol").to_string(), "PEN");
        // Sin palabras significativas se usan las letras que haya.
        assert_eq!(Initials::from_name("FC").to_string(), "FC");
        assert!(Initials::from_name("").is_empty());
        assert!(Initials::from_name("   ").is_empty());
        // Nunca más de tres letras, siempre mayúsculas.
        for name in ["Manchester United Football Club", "a b c d e", "1. FC Köln"] {
            let initials = Initials::from_name(name);
            assert!(initials.len() <= Initials::MAX_LEN, "{name}: {initials}");
            assert!(
                initials.chars().iter().all(|c| c.is_ascii_uppercase()),
                "{name}: {initials}"
            );
        }
    }

    #[test]
    fn style_is_deterministic_per_club() {
        let first = club_style("Boca Juniors");
        let second = club_style("Boca Juniors");
        assert_eq!(first, second);
        // El hash normaliza mayúsculas, espacios, puntuación y acentos.
        assert_eq!(first, club_style("  boca-juniors  "));
        assert_eq!(club_style("Peñarol"), club_style("PENAROL"));
        assert_eq!(first.initials.to_string(), "BJ");
        assert_eq!(first.initials_text(), "BJ");
    }

    #[test]
    fn different_clubs_tend_to_get_different_styles() {
        let clubs = [
            "Boca Juniors",
            "River Plate",
            "Racing Club",
            "Independiente",
            "San Lorenzo",
            "Huracán",
            "Vélez Sarsfield",
            "Estudiantes",
            "Manchester United",
            "Liverpool",
            "Arsenal",
            "Chelsea",
            "Real Madrid",
            "Barcelona",
            "Milan",
            "Juventus",
        ];
        let mut combos = std::collections::HashSet::new();
        let mut shapes = std::collections::HashSet::new();
        let mut patterns = std::collections::HashSet::new();
        for name in clubs {
            let style = club_style(name);
            combos.insert((style.shape, style.pattern));
            shapes.insert(style.shape);
            patterns.insert(style.pattern);
        }
        // "Tienden" a distintos: no se exige unicidad total, sí variedad.
        assert!(
            combos.len() >= 8,
            "combinaciones forma/patrón distintas: {}",
            combos.len()
        );
        assert!(shapes.len() >= 2, "formas usadas: {}", shapes.len());
        assert!(patterns.len() >= 3, "patrones usados: {}", patterns.len());
    }

    #[test]
    fn every_pattern_paints_both_club_colors() {
        for pattern in CrestPattern::ALL {
            let style = test_style(pattern);
            let mut fb = Framebuffer::new(96, 96);
            draw_crest_at(&mut fb, 0, 0, 96, &style);
            let primary = count_color(&fb, style.primary);
            let secondary = count_color(&fb, style.secondary);
            assert!(
                primary > 0 && secondary > 0,
                "{pattern:?}: primary={primary} secondary={secondary}"
            );
        }
    }

    #[test]
    fn shapes_paint_distinct_silhouettes() {
        let mut painted = Vec::new();
        for shape in CrestShape::ALL {
            let style = CrestStyle {
                shape,
                ..test_style(CrestPattern::Halves)
            };
            let mut fb = Framebuffer::new(48, 48);
            draw_crest_at(&mut fb, 0, 0, 48, &style);
            // El centro siempre está pintado.
            assert_ne!(fb.get_pixel(24, 24), Some(Color(0)), "{shape:?}");
            painted.push(fb.pixels().iter().filter(|pixel| **pixel != 0).count());
        }
        // Rombo (menos área) < escudo y círculo; escudo y círculo difieren.
        assert!(painted[1] > painted[2], "círculo vs rombo: {painted:?}");
        assert!(painted[0] > painted[2], "escudo vs rombo: {painted:?}");
        assert_ne!(painted[0], painted[1], "escudo vs círculo: {painted:?}");
    }

    #[test]
    fn metallic_border_is_deterministic_and_differs_from_flat() {
        let base = CrestStyle {
            metallic_border: true,
            ..test_style(CrestPattern::Halves)
        };
        let flat = CrestStyle {
            metallic_border: false,
            ..base
        };
        let mut a = Framebuffer::new(64, 64);
        let mut b = Framebuffer::new(64, 64);
        let mut c = Framebuffer::new(64, 64);
        draw_crest_at(&mut a, 0, 0, 64, &base);
        draw_crest_at(&mut b, 0, 0, 64, &base);
        draw_crest_at(&mut c, 0, 0, 64, &flat);
        assert_eq!(a.pixels(), b.pixels(), "el borde metálico debe ser estable");
        assert_ne!(a.pixels(), c.pixels(), "metálico y plano deben diferir");
        // El degradé metálico usa más de un tono en el contorno.
        let border_colors: std::collections::HashSet<u32> = a
            .pixels()
            .iter()
            .copied()
            .filter(|pixel| *pixel != 0 && *pixel != base.primary.0 && *pixel != base.secondary.0)
            .collect();
        assert!(border_colors.len() > 1, "tonos de borde: {border_colors:?}");
    }

    #[test]
    fn initials_stay_inside_the_crest_box() {
        let style = CrestStyle {
            initials: Initials::from_name("FC Barcelona"),
            ..test_style(CrestPattern::Halves)
        };
        for size in [12, 16, 24, 32, 48, 96] {
            let margin = 4;
            let mut fb =
                Framebuffer::new((size + margin * 2) as usize, (size + margin * 2) as usize);
            draw_crest_at(&mut fb, margin, margin, size, &style);
            for py in 0..fb.height() as i32 {
                for px in 0..fb.width() as i32 {
                    let outside =
                        px < margin || py < margin || px >= margin + size || py >= margin + size;
                    if outside {
                        assert_eq!(
                            fb.get_pixel(px, py),
                            Some(Color(0)),
                            "size {size}: píxel fuera del escudo en ({px}, {py})"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn drawing_handles_extreme_sizes_and_positions() {
        let style = club_style("Boca Juniors");
        for size in [0, -1, -10_000, i32::MIN, 1, 2, 3, i32::MAX] {
            let mut fb = Framebuffer::new(32, 32);
            draw_crest_at(&mut fb, 5, 5, size, &style);
        }
        // Tamaño nulo o negativo: no pinta nada.
        let mut fb = Framebuffer::new(16, 16);
        let before = fb.pixels().to_vec();
        draw_crest_at(&mut fb, 0, 0, 0, &style);
        draw_crest_at(&mut fb, 0, 0, -8, &style);
        assert_eq!(fb.pixels(), before.as_slice());
        // i32::MAX se acota a MAX_CREST_SIZE: mismo dibujo que el tamaño tope
        // y sin colgarse. Se centra el escudo en el framebuffer para que algo
        // quede visible sea cual sea la forma.
        let mut capped = Framebuffer::new(64, 64);
        draw_crest_at(&mut capped, -224, -224, i32::MAX, &style);
        assert!(capped.pixels().iter().any(|pixel| *pixel != 0));
        let mut exactly_max = Framebuffer::new(64, 64);
        draw_crest_at(&mut exactly_max, -224, -224, MAX_CREST_SIZE, &style);
        assert_eq!(capped.pixels(), exactly_max.pixels());
        // Coordenadas extremas: se recortan, no desbordan.
        let mut fb = Framebuffer::new(8, 8);
        draw_crest_at(&mut fb, i32::MAX, i32::MAX, 8, &style);
        draw_crest_at(&mut fb, i32::MIN, i32::MIN, 8, &style);
    }

    #[test]
    fn generic_style_keeps_the_primary_color() {
        let style = CrestStyle::from_colors(Color::RED, Color::WHITE);
        assert_eq!(style.primary, Color::RED);
        assert_eq!(style.shape, CrestShape::Shield);
        assert!(style.initials.is_empty());
        let mut fb = Framebuffer::new(32, 32);
        draw_crest_at(&mut fb, 0, 0, 32, &style);
        assert!(fb.pixels().contains(&Color::RED.0));
    }
}
