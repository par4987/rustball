//! Elección de kits por partido para que dos equipos nunca salgan con
//! camisetas parecidas.
//!
//! El origen es [`rb_data::TeamColors`] (colores en `#RRGGBB`). Este módulo los
//! pasa a sRGB, mide la diferencia perceptual en CIELAB con ΔE00 (CIEDE2000) y
//! arma las cuatro camisetas del partido: campo y arquero del local y del
//! visitante.
//!
//! Reglas de resolución (deterministas, sin azar):
//!
//! 1. El equipo con prioridad ([`KitPriority`], el local por defecto) conserva
//!    su camiseta titular todo lo posible.
//! 2. Si los titulares chocan, el otro equipo prueba su secundaria y después
//!    una familia de alternativas derivadas (aclarar, oscurecer, girar el tono o
//!    mezclar con anclas).
//! 3. Recién si ninguna alternativa del otro equipo alcanza, el equipo con
//!    prioridad también cambia.
//! 4. Los arqueros se eligen al final: siempre a distancia de conflicto de las
//!    dos camisetas de campo y del otro arquero.
//!
//! Es lógica pura: no dibuja ni depende de la app.

use rb_data::TeamColors;

/// Umbral de conflicto entre dos colores, en ΔE00.
///
/// En la escala CIE un ΔE00 cercano a 10 ya se considera "claramente
/// distinto"; para camisetas se exige el triple porque los equipos se ven
/// chicos, en movimiento y con luz cambiante. Por debajo de este umbral se
/// fuerza a uno de los dos equipos a cambiar.
pub const CLASH_THRESHOLD: f32 = 30.0;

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

/// Prioridad por defecto: el local conserva su camiseta.
pub const DEFAULT_KIT_PRIORITY: KitPriority = KitPriority::Home;

// ---------------------------------------------------------------------------
// Color sRGB y espacio CIELAB
// ---------------------------------------------------------------------------

/// Color sRGB de 8 bits por canal, tal como se guarda en `TeamColors`.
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

    /// Color en CIELAB (iluminante D65), para medir diferencias perceptuales.
    pub fn lab(self) -> Lab {
        fn linear(channel: u8) -> f32 {
            let c = channel as f32 / 255.0;
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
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

/// Distancia perceptual que usa la elección de kits (ΔE00).
pub fn color_distance(a: Rgb, b: Rgb) -> f32 {
    delta_e2000(a, b)
}

/// `true` si dos colores se confunden como camisetas (ΔE00 menor al umbral).
pub fn colors_clash(a: Rgb, b: Rgb) -> bool {
    color_distance(a, b) < CLASH_THRESHOLD
}

// ---------------------------------------------------------------------------
// Alternativas deterministas
// ---------------------------------------------------------------------------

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

#[cfg(test)]
mod tests {
    use super::*;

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
