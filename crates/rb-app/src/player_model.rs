//! Malla 3D del jugador armada desde el rig esquelético.
//!
//! El rig ([`crate::player_rig`]) decide dónde está cada articulación; acá se
//! unen con *lofts*: anillos elípticos encadenados que comparten vértices. Un
//! mismo loft hace de torso (cintura angosta, pecho ancho, hombros caídos),
//! de pierna (muslo, rodilla, gemelo, tobillo) y de brazo (deltoides, bíceps,
//! codo, antebrazo), con los radios variando anillo a anillo: la silueta sale
//! muscular y continua en vez de una pila de bloques.
//!
//! La cabeza también es un loft de anillos horizontales (mentón, mandíbula,
//! pómulos, frente) con la cara agregada encima: nariz en cuña, ojos, cejas,
//! boca y orejas. El pelo y la barba se pintan por zona y por estilo.
//!
//! El modelo mira hacia `+x`, `y` es lateral y `z` arriba, con el origen entre
//! los pies. La contextura ([`PlayerBuild`]) varía por jugador: altura, ancho de
//! hombros, grosor de miembros, tamaño de cabeza, largo de manga y de media,
//! color de pelo, peinado, barba, guantes del arquero y botines. El detalle
//! ([`PlayerDetail`]) recorta la malla para los jugadores lejanos del partido.

use rb_render::{Color, Mesh3, Vec3};

use crate::player_rig::PlayerRig;

/// Colores de la indumentaria de una figura: camiseta, short, medias, cuello,
/// banda de la media y si lleva dorsal en la espalda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerKit {
    pub shirt: Color,
    pub shorts: Color,
    pub socks: Color,
    pub collar: Color,
    /// Banda clara en el borde superior de la media.
    pub sock_band: Color,
    /// Dibuja el panel del dorsal en la espalda (los árbitros no lo llevan).
    pub number: bool,
    /// Patrón de la camiseta (liso, franjas, aros, banda, mitades, canesú).
    pub pattern: KitPattern,
    /// Color secundario del patrón y de los ribetes.
    pub trim: Color,
}

impl PlayerKit {
    /// Kit de un equipo: short, medias y cuello derivan de la camiseta.
    pub fn for_team(shirt: Color) -> Self {
        let pattern = KitPattern::for_shirt(shirt);
        Self {
            shirt,
            shorts: shirt.shade(0.60),
            socks: shirt.shade(1.02),
            collar: shirt.lerp(Color::WHITE, 0.45),
            sock_band: shirt.shade(1.18),
            number: true,
            pattern,
            trim: pattern.accent(shirt),
        }
    }

    /// Kit de árbitro: camiseta contrastante, short y medias negros, cuello
    /// oscuro y sin dorsal.
    pub fn referee(shirt: Color) -> Self {
        Self {
            shirt,
            shorts: REFEREE_SHORTS,
            socks: REFEREE_SHORTS,
            collar: Color::rgb(20, 20, 24),
            sock_band: shirt,
            number: false,
            pattern: KitPattern::Plain,
            trim: shirt.shade(0.8),
        }
    }
}

/// Patrón de la camiseta de un equipo.
///
/// No cambia la geometría: se pinta cara por cara en el loft del torso, así que
/// el costo es cero y cada equipo se distingue desde la tribuna. El patrón sale
/// de un hash del color de la camiseta: determinista y estable entre partidos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KitPattern {
    /// Color liso.
    Plain,
    /// Franjas verticales.
    Stripes,
    /// Aros horizontales.
    Hoops,
    /// Banda diagonal.
    Sash,
    /// Mitad izquierda de un color y mitad derecha de otro.
    Halves,
    /// Canesú: hombros y parte alta con el color secundario.
    Shoulders,
}

impl KitPattern {
    /// Patrón determinista para un color de camiseta.
    pub fn for_shirt(shirt: Color) -> Self {
        let hash = (shirt.r() as u32).wrapping_mul(73_856_093)
            ^ (shirt.g() as u32).wrapping_mul(19_349_663)
            ^ (shirt.b() as u32).wrapping_mul(83_492_791);
        // Se recorren los seis patrones: la banda diagonal también tiene que
        // poder salir, si no queda un diseño escrito que nunca se ve.
        match (hash >> 4) % 6 {
            0 => Self::Plain,
            1 => Self::Stripes,
            2 => Self::Hoops,
            3 => Self::Sash,
            4 => Self::Halves,
            _ => Self::Shoulders,
        }
    }

    /// Color secundario: blanco o negro legible sobre la camiseta, apenas
    /// mezclado con el color base para que no corte como un sticker.
    pub fn accent(self, shirt: Color) -> Color {
        if self == Self::Plain {
            return shirt.shade(0.82);
        }
        rb_render::contrast_color(shirt).lerp(shirt, 0.18)
    }

    /// Color de una cara del torso según el patrón.
    fn on_shirt(
        self,
        base: Color,
        trim: Color,
        segment: usize,
        band: usize,
        segments: usize,
        bands: usize,
    ) -> Color {
        let segments = segments.max(1);
        let bands = bands.max(1);
        // Coordenada lateral del segmento (-1 izquierda, 1 derecha): los
        // patrones se definen sobre ella para no depender del número de lados.
        let lateral = (std::f32::consts::TAU * segment as f32 / segments as f32).sin();
        match self {
            Self::Plain => base,
            Self::Stripes => {
                // Franjas verticales alternadas: se decide por el índice del
                // segmento, así se ven igual con 6 lados (LOD bajo) que con 12
                // (LOD alto) en vez de depender de la resolución del torso.
                if segment.is_multiple_of(2) { base } else { trim }
            }
            Self::Hoops => {
                if band.is_multiple_of(2) {
                    base
                } else {
                    trim
                }
            }
            Self::Sash => {
                let t = (lateral * 2.5 + band as f32 * 0.9).floor() as i32;
                if t.rem_euclid(3) == 0 {
                    trim
                } else {
                    base
                }
            }
            Self::Halves => {
                if lateral < 0.0 {
                    trim
                } else {
                    base
                }
            }
            Self::Shoulders => {
                if band + 2 >= bands {
                    trim
                } else {
                    base
                }
            }
        }
    }
}

/// Short, medias y cuello del árbitro: negro reglamentario.
pub const REFEREE_SHORTS: Color = Color::rgb(22, 22, 26);

/// Color del brazalete de capitán (el clásico amarillo vivo).
pub const CAPTAIN_BAND: Color = Color::rgb(244, 196, 32);

/// Color de la venda y la tobillera (tela adhesiva clara).
pub const KIT_TAPE: Color = Color::rgb(232, 226, 210);

/// Arquetipo de contextura: agrupa las medidas que en una persona real van
/// juntas, para que un jugador no sea una combinación al azar de altura,
/// hombros, cuello, cabeza y piernas.
///
/// Es determinista a partir de los atributos: el mismo jugador cae siempre en
/// el mismo arquetipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Physique {
    /// Delgado y alto: hombros angostos, cuello largo y fino, piernas largas,
    /// cabeza chica. El velocista liviano.
    Ectomorph,
    /// Atlético: hombros anchos, cintura angosta, cuello medio. El jugador
    /// promedio de campo.
    Mesomorph,
    /// Corpulento: tronco y cuello anchos, cabeza y piernas macizas. El
    /// jugador pesado.
    Endomorph,
}

impl Physique {
    #[cfg(test)] // catálogo para recorrer los arquetipos en los tests.
    pub const ALL: [Physique; 3] = [
        Physique::Ectomorph,
        Physique::Mesomorph,
        Physique::Endomorph,
    ];

    /// Arquetipo que corresponde a los atributos normalizados 0..1 de físico y
    /// ritmo: el pesado lento tiende a endomorfo, el liviano rápido a
    /// ectomorfo y el resto queda mesomorfo.
    pub fn for_attributes(physical: f32, pace: f32) -> Self {
        let physical = if physical.is_finite() {
            physical.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let pace = if pace.is_finite() {
            pace.clamp(0.0, 1.0)
        } else {
            0.5
        };
        // Masa relativa al ritmo: mucho físico con poco ritmo es corpulencia;
        // poco físico con mucho ritmo es complexión delgada.
        let mass = physical - pace * 0.45;
        if mass > 0.52 {
            Physique::Endomorph
        } else if mass < 0.18 {
            Physique::Ectomorph
        } else {
            Physique::Mesomorph
        }
    }

    #[cfg(test)] // nombre legible que sólo usan los tests.
    pub fn label(self) -> &'static str {
        match self {
            Physique::Ectomorph => "ectomorfo",
            Physique::Mesomorph => "mesomorfo",
            Physique::Endomorph => "endomorfo",
        }
    }

    /// Enganche de hombros sobre el ancho base del torso.
    fn shoulders(self) -> f32 {
        match self {
            Physique::Ectomorph => 0.94,
            Physique::Mesomorph => 1.05,
            Physique::Endomorph => 1.03,
        }
    }

    /// Grosor del cuello y de la base del trapecio.
    fn neck(self) -> f32 {
        match self {
            Physique::Ectomorph => 0.88,
            Physique::Mesomorph => 1.0,
            Physique::Endomorph => 1.12,
        }
    }

    /// Masa de las piernas (muslo y gemelo).
    fn legs(self) -> f32 {
        match self {
            Physique::Ectomorph => 0.94,
            Physique::Mesomorph => 1.0,
            Physique::Endomorph => 1.06,
        }
    }

    /// Apertura de la mandíbula: el endomorfo tiene la cara más ancha abajo.
    fn jaw(self) -> f32 {
        match self {
            Physique::Ectomorph => -0.03,
            Physique::Mesomorph => 0.0,
            Physique::Endomorph => 0.05,
        }
    }
}

/// Expresión facial momentánea. Es un estado del jugador, no de su anatomía:
/// cambia la ceja, el párpado y la boca sin agregar geometría (los mismos
/// parches se dibujan en otra posición).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Expression {
    #[default]
    Neutral,
    /// Ceja fruncida y boca apretada tras un error o una pérdida.
    Error,
    /// Sonrisa abierta y cejas altas después del gol.
    Goal,
    /// Párpados caídos y boca abierta por el cansancio.
    Tired,
}

impl Expression {
    pub const ALL: [Expression; 4] = [
        Expression::Neutral,
        Expression::Error,
        Expression::Goal,
        Expression::Tired,
    ];

    /// Expresión que corresponde al estado del jugador en el partido: festeja
    /// el gol, se le cae la cara cuando se cansa y queda neutro el resto.
    pub fn for_player(stamina: f32, celebrating: bool) -> Self {
        if celebrating {
            return Expression::Goal;
        }
        let stamina = if stamina.is_finite() {
            stamina.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if stamina < 0.25 {
            Expression::Tired
        } else {
            Expression::Neutral
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Expression::Neutral => "neutro",
            Expression::Error => "error",
            Expression::Goal => "gol",
            Expression::Tired => "cansancio",
        }
    }

    /// Desplazamiento de la curva de la boca: positivo sonríe, negativo aprieta.
    fn mouth_curve(self) -> f32 {
        match self {
            Expression::Neutral => 0.0,
            Expression::Error => -0.8,
            Expression::Goal => 1.1,
            Expression::Tired => -0.25,
        }
    }

    /// Apertura vertical de la boca (0 = labios cerrados).
    fn mouth_open(self) -> f32 {
        match self {
            Expression::Neutral => 0.0,
            Expression::Error => 0.10,
            Expression::Goal => 0.85,
            Expression::Tired => 0.65,
        }
    }

    /// Apertura del ojo: >1 levanta el párpado, <1 lo baja.
    fn eye_open(self) -> f32 {
        match self {
            Expression::Neutral => 1.0,
            Expression::Error => 0.78,
            Expression::Goal => 1.12,
            Expression::Tired => 0.62,
        }
    }

    /// Tensión de la ceja: positivo la sube, negativo la frunce.
    fn brow_tilt(self) -> f32 {
        match self {
            Expression::Neutral => 0.0,
            Expression::Error => -0.55,
            Expression::Goal => 0.45,
            Expression::Tired => 0.15,
        }
    }

    /// Grosor relativo de la ceja (el enojo la engorda en el entrecejo).
    fn brow_scale(self) -> f32 {
        match self {
            Expression::Neutral => 1.0,
            Expression::Error => 1.30,
            Expression::Goal => 0.95,
            Expression::Tired => 1.05,
        }
    }
}

/// Parpadeo determinista 0..1 (1 = ojos cerrados) de un jugador en un instante.
///
/// Cada dorsal tiene su propio período y desfase, así los 22 jugadores no
/// parpadean al unísono, pero con el mismo tiempo y la misma semilla el
/// resultado es idéntico: las capturas y los tests son reproducibles. El ojo se
/// cierra y se abre con una joroba suave en una ventana corta.
pub fn blink_at(time: f32, seed: u32) -> f32 {
    if !time.is_finite() {
        return 0.0;
    }
    const BLINK_SECONDS: f32 = 0.16;
    let period = 3.1 + (seed % 5) as f32 * 0.37;
    let offset = (seed % 17) as f32 * 0.23;
    let phase = (time + offset).rem_euclid(period);
    if phase >= BLINK_SECONDS {
        return 0.0;
    }
    (phase / BLINK_SECONDS * std::f32::consts::PI).sin()
}

/// Nombre en la espalda de la camiseta, acotado a lo que se lee a distancia.
///
/// Es un valor fijo y `Copy` (no un `String`) porque [`PlayerBuild`] viaja
/// copiado en cada figura del cuadro: el nombre se normaliza una vez a
/// mayúsculas ASCII sin acentos y se guarda en un arreglo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShirtName {
    chars: [u8; Self::CAPACITY],
    len: u8,
}

impl ShirtName {
    /// Caracteres que entran: los nombres de camiseta reales rondan 6-9.
    pub const CAPACITY: usize = 10;
    /// Nombre vacío.
    pub const EMPTY: ShirtName = ShirtName {
        chars: [b' '; Self::CAPACITY],
        len: 0,
    };

    /// Normaliza un nombre: mayúsculas, sin acentos y sólo los signos que la
    /// fuente 3x5 sabe dibujar. Se recorta a [`ShirtName::CAPACITY`].
    pub fn new(name: &str) -> Self {
        let mut chars = [b' '; Self::CAPACITY];
        let mut len = 0;
        for ch in name.chars() {
            let Some(glyph) = name_char(ch) else {
                continue;
            };
            if len == Self::CAPACITY {
                break;
            }
            chars[len] = glyph;
            len += 1;
        }
        while len > 0 && chars[len - 1] == b' ' {
            len -= 1;
        }
        Self {
            chars,
            len: len as u8,
        }
    }

    /// Caracteres ya normalizados.
    pub fn as_bytes(&self) -> &[u8] {
        &self.chars[..self.len as usize]
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }
}

impl Default for ShirtName {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Carácter normalizado del nombre, o `None` si no tiene glifo.
fn name_char(ch: char) -> Option<u8> {
    // Se compara en minúscula para cubrir también las mayúsculas acentuadas
    // (Ñ, Ü...): `to_ascii_uppercase` no las toca y quedarían sin glifo.
    let lowered = ch.to_lowercase().next().unwrap_or(ch);
    let plain = match lowered {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        other => other,
    };
    let upper = plain.to_ascii_uppercase();
    if upper.is_ascii_uppercase() || upper.is_ascii_digit() {
        Some(upper as u8)
    } else {
        match upper {
            ' ' | '.' | '\'' | '-' => Some(upper as u8),
            _ => None,
        }
    }
}

/// Contextura y kit de un jugador, derivados de sus datos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerBuild {
    /// Escala vertical del cuerpo (altura).
    pub height: f32,
    /// Escala del ancho del torso y los hombros.
    pub width: f32,
    /// Escala del grosor de brazos y piernas.
    pub limbs: f32,
    /// Escala del tamaño de la cabeza.
    pub head: f32,
    /// Forma de la cara 0..1: mandíbula ancha y nariz grande en un extremo,
    /// cara fina en el otro.
    pub face: f32,
    /// Es arquero: guantes y manga larga.
    pub keeper: bool,
    /// Largo de la manga 0..1 (0 = manga corta, 1 = manga larga).
    pub sleeve: f32,
    /// Cobertura de la media sobre la canilla (0.7..0.95): la media de fútbol
    /// llega casi hasta la rodilla.
    pub socks: f32,
    /// Color del pelo.
    pub hair: Color,
    /// Peinado: 0 corto, 1 alto, 2 rapado, 3 largo atrás, 4 raya al costado,
    /// 5 afro, 6 pelado, 7 rodete, 8 rapado parcial, 9 moño, 10 trenzas
    /// cortas, 11 tupé.
    pub hair_style: u8,
    /// Barba: 0 sin barba, 1 incipiente, 2 completa, 3 bigote y perilla,
    /// 4 bigote solo, 5 perilla, 6 candado.
    pub beard: u8,
    /// Arquetipo de contextura que correlaciona las medidas del cuerpo.
    pub physique: Physique,
    /// Expresión facial del momento (cambia con el estado del partido).
    pub expression: Expression,
    /// Parpadeo 0..1 (1 = ojos cerrados): lo anima la presentación con un
    /// reloj determinista por jugador, no la simulación.
    pub blink: f32,
    /// Color de los guantes (arquero).
    pub glove: Color,
    /// Color de los botines.
    pub boot: Color,
    /// Dorsal del jugador (0 = sin dorsal): se dibuja en la espalda cuando el
    /// kit lo permite.
    pub dorsal: u8,
    /// Nombre en la espalda (arriba del dorsal).
    pub name: ShirtName,
    /// Es capitán: brazalete en el brazo izquierdo.
    pub captain: bool,
    /// Parche de competición en la manga.
    pub patch: bool,
    /// Venda en la muñeca/antebrazo.
    pub bandage: bool,
    /// Tobillera sobre el botín.
    pub ankle_tape: bool,
    /// Suciedad 0..1: manchas de barro en short y medias.
    pub dirt: f32,
    /// Sudor 0..1: brillo en piel y tela mojada.
    pub sweat: f32,
}

impl Default for PlayerBuild {
    fn default() -> Self {
        Self::neutral()
    }
}

impl PlayerBuild {
    /// Contextura promedio: la que usan las capturas y los tests.
    pub fn neutral() -> Self {
        Self {
            height: 1.0,
            width: 1.0,
            limbs: 1.0,
            head: 1.0,
            face: 0.5,
            keeper: false,
            sleeve: 0.2,
            socks: 0.82,
            hair: Color::rgb(40, 28, 20),
            hair_style: 0,
            beard: 0,
            physique: Physique::Mesomorph,
            expression: Expression::Neutral,
            blink: 0.0,
            glove: Color::rgb(232, 232, 238),
            boot: Color::rgb(24, 24, 28),
            dorsal: 0,
            name: ShirtName::EMPTY,
            captain: false,
            patch: false,
            bandage: false,
            ankle_tape: false,
            dirt: 0.0,
            sweat: 0.0,
        }
    }

    /// Contextura determinista a partir del dorsal, la contextura física y la
    /// velocidad del jugador: dos jugadores distintos se ven distintos, pero
    /// el mismo jugador se ve igual en cada cuadro.
    pub fn for_player(number: u8, physical: u8, pace: u8, keeper: bool) -> Self {
        let hash = (number as u32)
            .wrapping_mul(2_654_435_761)
            .wrapping_add(1_013_904_223);
        let unit = |shift: u32| ((hash >> shift) & 7) as f32 / 7.0;
        let physical = physical.min(99) as f32 / 99.0;
        let pace = pace.min(99) as f32 / 99.0;
        // El arquetipo se elige primero y sesga todas las medidas juntas: un
        // ectomorfo es alto y angosto, un endomorfo bajo y macizo, en vez de
        // sortear cada medida por separado.
        let physique = Physique::for_attributes(physical, pace);
        let (height_bias, width_bias, limb_bias, head_bias) = match physique {
            Physique::Ectomorph => (0.030, -0.015, -0.025, -0.015),
            Physique::Mesomorph => (0.005, 0.015, 0.005, 0.0),
            Physique::Endomorph => (-0.020, 0.030, 0.030, 0.015),
        };
        let hair_palette = [
            Color::rgb(36, 24, 18),
            Color::rgb(64, 44, 26),
            Color::rgb(120, 88, 48),
            Color::rgb(18, 16, 16),
            Color::rgb(150, 108, 60),
            Color::rgb(96, 88, 84),
        ];
        let boot_palette = [
            Color::rgb(24, 24, 28),
            Color::rgb(230, 230, 235),
            Color::rgb(220, 60, 48),
            Color::rgb(40, 70, 140),
            Color::rgb(240, 190, 40),
        ];
        let glove_palette = [
            Color::rgb(240, 240, 80),
            Color::rgb(235, 235, 240),
            Color::rgb(60, 200, 220),
            Color::rgb(230, 90, 60),
            Color::rgb(120, 220, 120),
        ];
        let mut build = Self {
            height: 0.95 + 0.06 * unit(0) + 0.05 * physical + height_bias,
            // Hombros/pecho: la contextura pesada ensancha el torso y el
            // arquetipo lo confirma (el mesomorfo es el más ancho de hombros).
            width: 0.93 + 0.13 * physical + width_bias,
            // Masa de brazos y piernas: pesado y potente suma volumen, el
            // velocista queda más fibroso.
            limbs: 0.88 + 0.14 * physical + 0.04 * (1.0 - pace) + limb_bias,
            head: 0.93 + 0.09 * unit(4) + head_bias,
            face: unit(3),
            keeper,
            sleeve: if keeper {
                1.0
            } else if unit(6) > 0.55 {
                0.45
            } else {
                0.1
            },
            socks: 0.72 + 0.20 * unit(7),
            hair: hair_palette[((hash >> 12) % hair_palette.len() as u32) as usize],
            // 12 peinados y 7 barbas: se combinan libremente.
            hair_style: ((hash >> 9) % 12) as u8,
            beard: ((hash >> 21) % 7) as u8,
            physique,
            expression: Expression::Neutral,
            blink: 0.0,
            glove: glove_palette[((hash >> 15) % glove_palette.len() as u32) as usize],
            boot: boot_palette[((hash >> 18) % boot_palette.len() as u32) as usize],
            dorsal: number,
            name: ShirtName::EMPTY,
            captain: false,
            patch: false,
            bandage: false,
            ankle_tape: false,
            dirt: 0.0,
            sweat: 0.0,
        };
        if keeper {
            // Arqueros típicamente más altos y con guantes bien visibles.
            build.height = build.height.max(1.02);
            build.width = build.width.max(1.02);
        }
        build
    }
}

/// Tono de piel determinista por jugador: variedad de contexturas sin datos
/// biométricos. `index` distingue jugadores que comparten dorsal.
pub fn skin_tone(number: u8, index: u32) -> Color {
    let palette = [
        Color::rgb(244, 206, 178),
        Color::rgb(228, 180, 144),
        Color::rgb(214, 164, 124),
        Color::rgb(190, 138, 98),
        Color::rgb(162, 112, 76),
        Color::rgb(128, 86, 58),
        Color::rgb(104, 66, 42),
        Color::rgb(82, 52, 34),
    ];
    palette[((number as u32)
        .wrapping_mul(13)
        .wrapping_add(index.wrapping_mul(7))) as usize
        % palette.len()]
}

/// Nivel de detalle de la malla del jugador.
///
/// El partido dibuja 22 jugadores por cuadro: los que están lejos usan la malla
/// liviana y solo los que ocupan muchos píxeles en pantalla reciben la completa
/// (cara, manos, bandas del kit, articulaciones redondeadas). Las dos variantes
/// comparten rig y silueta, así que el cambio de nivel no salta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerDetail {
    Low,
    High,
    /// Primer plano: la figura ocupa cientos de píxeles y la cabeza se mira de
    /// cerca (repetición, festejo, hoja de caras). Suma anillos al cráneo, un
    /// juego de rasgos faciales fino y más volumen de pelo y barba.
    CloseUp,
}

impl PlayerDetail {
    /// Alto en píxeles a partir del cual se justifica el detalle completo.
    pub const HIGH_DETAIL_THRESHOLD: f32 = 60.0;

    /// Ancho de la banda de transición (píxeles) alrededor del umbral: dentro de
    /// ella se dibujan los dos niveles mezclados en vez de cortar en seco.
    pub const FADE_BAND: f32 = 8.0;

    /// Alto en píxeles de la figura entera a partir del cual se usa el nivel de
    /// close-up. La cabeza mide ~1/5 de la figura, así que a 200 px el rostro
    /// ocupa ~35 px y rasgos de pocos milímetros (párpado, fosa nasal, labio)
    /// empiezan a verse. No hay fundido en este umbral: el close-up es un
    /// superconjunto del nivel alto, comparte todos sus rasgos y sólo agrega.
    pub const CLOSEUP_THRESHOLD: f32 = 200.0;

    /// Elige el nivel dominante según el alto proyectado en pantalla.
    #[cfg(test)] // el juego usa LodFade (fundido cruzado); esto es el nivel seco.
    pub fn for_screen_height(pixels: f32) -> Self {
        LodFade::for_screen_height(pixels).dominant()
    }

    /// `true` si el alto proyectado justifica el nivel de close-up.
    pub fn closeup_for_screen_height(pixels: f32) -> bool {
        pixels.is_finite() && pixels >= Self::CLOSEUP_THRESHOLD
    }

    fn is_closeup(self) -> bool {
        self == PlayerDetail::CloseUp
    }

    fn is_high(self) -> bool {
        matches!(self, PlayerDetail::High | PlayerDetail::CloseUp)
    }

    /// Lados de los tubos de brazos y piernas.
    fn limb_segments(self) -> usize {
        if self.is_high() {
            6
        } else {
            4
        }
    }

    /// Lados del torso y de la pelvis.
    fn torso_segments(self) -> usize {
        if self.is_high() {
            // 12 lados: las franjas verticales del kit necesitan resolución
            // para no quedar como dos manchones.
            12
        } else {
            6
        }
    }

    /// Lados de la cabeza y del pelo.
    fn head_segments(self) -> usize {
        if self.is_closeup() {
            // 16 lados: a distancia de retrato la faceta del cráneo se leería
            // como un polígono y los rasgos quedarían flotando sobre ella.
            16
        } else if self.is_high() {
            8
        } else {
            6
        }
    }
}

/// Mezcla de los dos niveles de detalle alrededor del umbral.
///
/// Antes el nivel cambiaba de golpe a 60 px y la malla "saltaba" de golpe al
/// cruzar esa altura. Ahora hay una banda de 8 px: el nivel alto se dibuja
/// primero y encima el liviano con opacidad decreciente, así la transición es
/// un fundido cruzado. `low + high` siempre suma 1 y el peso del alto crece de
/// forma monótona con el tamaño en pantalla.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodFade {
    /// Peso del nivel liviano (0..1).
    pub low: f32,
    /// Peso del nivel completo (0..1).
    pub high: f32,
}

impl LodFade {
    #[cfg(test)] // extremos que sólo comparan los tests.
    pub const LOW: LodFade = LodFade {
        low: 1.0,
        high: 0.0,
    };
    #[cfg(test)] // extremos que sólo comparan los tests.
    pub const HIGH: LodFade = LodFade {
        low: 0.0,
        high: 1.0,
    };

    /// Pesos según el alto proyectado del jugador en píxeles.
    pub fn for_screen_height(pixels: f32) -> Self {
        let pixels = if pixels.is_finite() {
            pixels.max(0.0)
        } else {
            0.0
        };
        let start = PlayerDetail::HIGH_DETAIL_THRESHOLD - PlayerDetail::FADE_BAND * 0.5;
        let t = ((pixels - start) / PlayerDetail::FADE_BAND).clamp(0.0, 1.0);
        Self {
            low: 1.0 - t,
            high: t,
        }
    }

    /// Nivel con más peso: el que se usa cuando sólo se puede dibujar uno.
    pub fn dominant(self) -> PlayerDetail {
        if self.high >= self.low {
            PlayerDetail::High
        } else {
            PlayerDetail::Low
        }
    }

    /// `true` si está dentro de la banda y conviene dibujar los dos niveles.
    pub fn is_transition(self) -> bool {
        self.low > 0.0 && self.high > 0.0
    }
}

/// Balón 3D con nivel de detalle según su tamaño proyectado en pantalla.
///
/// De cerca (festejo, repetición, primer plano) la esfera tiene más anillos y
/// segmentos para que el patrón de paneles se redondee; de lejos alcanza la
/// esfera liviana del partido. El costo es de un solo balón por cuadro.
pub fn ball_mesh_radius(radius: f32, projected_scale: f32) -> Mesh3 {
    let scale = if projected_scale.is_finite() {
        projected_scale.max(0.0)
    } else {
        0.0
    };
    if scale > 40.0 {
        rb_render::model3d::ball_mesh_lod(radius, 12, 20)
    } else if scale > 16.0 {
        rb_render::model3d::ball_mesh_lod(radius, 10, 14)
    } else {
        rb_render::model3d::ball_mesh(radius)
    }
}

// ---------------------------------------------------------------------------
// Lofts: anillos encadenados con vértices compartidos
// ---------------------------------------------------------------------------

/// Anillo de un loft: centro, ejes locales del plano y radios en cada eje.
#[derive(Debug, Clone, Copy)]
struct Ring {
    center: Vec3,
    /// Eje del radio `ru` (adelante/atrás en el torso, frontal en los miembros).
    u: Vec3,
    /// Eje del radio `rv` (lateral en el torso, el otro lado del miembro).
    v: Vec3,
    ru: f32,
    rv: f32,
}

impl Ring {
    /// Anillo horizontal (torso, cadera, cabeza): profundidad en `x`, ancho en `y`.
    fn vertical(center: Vec3, depth: f32, width: f32) -> Self {
        Self {
            center,
            u: Vec3::new(1.0, 0.0, 0.0),
            v: Vec3::new(0.0, 1.0, 0.0),
            ru: depth,
            rv: width,
        }
    }

    fn point(&self, angle: f32) -> Vec3 {
        self.center + self.u * (self.ru * angle.cos()) + self.v * (self.rv * angle.sin())
    }
}

/// Anillos a lo largo de una polilínea de miembros: `(centro, radio u, radio v)`.
///
/// El marco de cada anillo se propaga desde el anterior (sin girar de golpe),
/// así un brazo que se dobla no retuerce el tubo.
fn path_rings(points: &[(Vec3, f32, f32)]) -> Vec<Ring> {
    let mut rings = Vec::with_capacity(points.len());
    let mut u = Vec3::new(1.0, 0.0, 0.0);
    for (index, (center, ru, rv)) in points.iter().enumerate() {
        let previous = if index == 0 {
            *center
        } else {
            points[index - 1].0
        };
        let next = if index + 1 == points.len() {
            *center
        } else {
            points[index + 1].0
        };
        let mut axis = next - previous;
        if axis.length() < 1e-5 {
            axis = if index > 0 {
                *center - points[index - 1].0
            } else {
                Vec3::new(0.0, 0.0, -1.0)
            };
        }
        let axis = axis.normalized_or(Vec3::new(0.0, 0.0, -1.0));
        let projected = u - axis * u.dot(axis);
        u = projected.normalized_or({
            let helper = if axis.z.abs() < 0.9 {
                Vec3::new(0.0, 0.0, 1.0)
            } else {
                Vec3::new(0.0, 1.0, 0.0)
            };
            axis.cross(helper).normalized_or(Vec3::new(1.0, 0.0, 0.0))
        });
        let v = axis.cross(u).normalized_or(Vec3::new(0.0, 1.0, 0.0));
        rings.push(Ring {
            center: *center,
            u,
            v,
            ru: *ru,
            rv: *rv,
        });
    }
    rings
}

/// Malla de un loft cerrado: cada anillo comparte sus vértices con el vecino,
/// así el sombreado suave del rasterizador redondea el miembro entero.
///
/// `color(lado, tramo)` decide el color de cada cara: el tramo es el intervalo
/// entre dos anillos (sirve para pintar la media sobre la canilla o el bigote
/// sobre la mandíbula). Las tapas son opcionales.
fn loft(
    rings: &[Ring],
    segments: usize,
    color: impl Fn(usize, usize) -> Color,
    cap_start: Option<Color>,
    cap_end: Option<Color>,
) -> Mesh3 {
    let segments = segments.max(3);
    let mut mesh = Mesh3::default();
    if rings.len() < 2 {
        return mesh;
    }
    for ring in rings {
        for segment in 0..segments {
            let angle = std::f32::consts::TAU * segment as f32 / segments as f32;
            mesh.vertices.push(ring.point(angle));
        }
    }
    let row = segments as u32;
    for band in 0..rings.len() as u32 - 1 {
        for segment in 0..segments as u32 {
            let next = (segment + 1) % row;
            let a = band * row + segment;
            let b = band * row + next;
            let c = (band + 1) * row + segment;
            let d = (band + 1) * row + next;
            let face = color(segment as usize, band as usize);
            // Winding (a, b, d) / (a, d, c): normal hacia afuera con los
            // anillos ordenados de abajo hacia arriba.
            mesh.triangles.push([a, b, d]);
            mesh.colors.push(face);
            mesh.triangles.push([a, d, c]);
            mesh.colors.push(face);
        }
    }
    if let Some(cap) = cap_start {
        let center = mesh.vertices.len() as u32;
        mesh.vertices.push(rings[0].center);
        for segment in 0..segments as u32 {
            let next = (segment + 1) % segments as u32;
            mesh.triangles.push([center, next, segment]);
            mesh.colors.push(cap);
        }
    }
    if let Some(cap) = cap_end {
        let last = rings.len() as u32 - 1;
        let base = last * row;
        let center = mesh.vertices.len() as u32;
        mesh.vertices.push(rings[last as usize].center);
        for segment in 0..segments as u32 {
            let next = (segment + 1) % segments as u32;
            mesh.triangles.push([center, base + segment, base + next]);
            mesh.colors.push(cap);
        }
    }
    mesh
}

/// Cuadrilátero de dos triángulos, en el orden dado.
fn quad(mesh: &mut Mesh3, a: Vec3, b: Vec3, c: Vec3, d: Vec3, color: Color) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.extend([a, b, c, d]);
    mesh.triangles.push([base, base + 1, base + 2]);
    mesh.colors.push(color);
    mesh.triangles.push([base, base + 2, base + 3]);
    mesh.colors.push(color);
}

/// Triángulo suelto.
fn triangle(mesh: &mut Mesh3, a: Vec3, b: Vec3, c: Vec3, color: Color) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.extend([a, b, c]);
    mesh.triangles.push([base, base + 1, base + 2]);
    mesh.colors.push(color);
}

/// Un dígito de siete segmentos dibujado plano sobre la espalda (plano y-z,
/// mirando hacia -x). `origin` es el centro, `half_width`/`half_height` el
/// tamaño de medio dígito. Cada segmento encendido son dos triángulos.
fn draw_dorsal_digit(
    mesh: &mut Mesh3,
    origin: Vec3,
    half_width: f32,
    half_height: f32,
    digit: u8,
    color: Color,
) {
    // Segmentos encendidos por dígito, en el orden a, b, c, d, e, f, g:
    // a = arriba, b = derecha-arriba, c = derecha-abajo, d = abajo,
    // e = izquierda-abajo, f = izquierda-arriba, g = medio.
    const SEGMENTS: [u8; 10] = [
        0b011_1111, // 0: a b c d e f
        0b000_0110, // 1: b c
        0b101_1011, // 2: a b g e d
        0b100_1111, // 3: a b g c d
        0b110_0110, // 4: f g b c
        0b110_1101, // 5: a f g c d
        0b111_1101, // 6: a f g e c d
        0b000_0111, // 7: a b c
        0b111_1111, // 8: todos
        0b110_1111, // 9: a b c d f g
    ];
    let lit = SEGMENTS[digit as usize % 10];
    // Coordenadas de cada segmento en el espacio del dígito (s horizontal
    // -1..1, t vertical -1..1).
    let segments: [(f32, f32, f32, f32, bool); 7] = [
        (-0.75, 1.0, 0.75, 1.0, true),    // a
        (0.75, 1.0, 0.75, 0.0, false),    // b
        (0.75, 0.0, 0.75, -1.0, false),   // c
        (-0.75, -1.0, 0.75, -1.0, true),  // d
        (-0.75, 0.0, -0.75, -1.0, false), // e
        (-0.75, 1.0, -0.75, 0.0, false),  // f
        (-0.75, 0.0, 0.75, 0.0, true),    // g
    ];
    const THICKNESS: f32 = 0.20;
    // Visto desde atrás, la horizontal del dígito corre hacia -y para que el
    // número se lea sin espejarse.
    let place = |s: f32, t: f32| origin + Vec3::new(0.0, -s * half_width, t * half_height);
    for (index, (s0, t0, s1, t1, horizontal)) in segments.into_iter().enumerate() {
        if lit & (1 << index) == 0 {
            continue;
        }
        // Marco del segmento: a lo largo del segmento y el espesor al costado.
        let (s0, s1, t0, t1) = if horizontal {
            (s0, s1, t0 - THICKNESS, t1 + THICKNESS)
        } else {
            // En los segmentos verticales t0 > t1: se ordenan para que el
            // cuadrilátero quede con la normal hacia -x y no se descarte.
            (
                s0 - THICKNESS * 0.8,
                s1 + THICKNESS * 0.8,
                t0.min(t1),
                t0.max(t1),
            )
        };
        // Orden que deja la normal hacia -x.
        quad(
            mesh,
            place(s0, t0),
            place(s1, t0),
            place(s1, t1),
            place(s0, t1),
            color,
        );
    }
}

/// Glifo 3x5 del nombre en la camiseta: cinco filas de arriba abajo y el bit 2
/// como columna izquierda. Es una fuente mínima propia (no la 5x7 de la UI)
/// para que el nombre entre en la espalda con pocos triángulos.
fn name_glyph(c: u8) -> Option<[u8; 5]> {
    Some(match c {
        b'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
        b'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
        b'C' => [0b011, 0b100, 0b100, 0b100, 0b011],
        b'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        b'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
        b'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        b'G' => [0b011, 0b100, 0b101, 0b101, 0b011],
        b'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        b'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
        b'J' => [0b001, 0b001, 0b001, 0b101, 0b010],
        b'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        b'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
        b'M' => [0b101, 0b111, 0b111, 0b101, 0b101],
        b'N' => [0b101, 0b111, 0b111, 0b111, 0b101],
        b'O' => [0b010, 0b101, 0b101, 0b101, 0b010],
        b'P' => [0b110, 0b101, 0b110, 0b100, 0b100],
        b'Q' => [0b010, 0b101, 0b101, 0b111, 0b011],
        b'R' => [0b110, 0b101, 0b110, 0b101, 0b101],
        b'S' => [0b011, 0b100, 0b010, 0b001, 0b110],
        b'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
        b'U' => [0b101, 0b101, 0b101, 0b101, 0b011],
        b'V' => [0b101, 0b101, 0b101, 0b101, 0b010],
        b'W' => [0b101, 0b101, 0b111, 0b111, 0b101],
        b'X' => [0b101, 0b101, 0b010, 0b101, 0b101],
        b'Y' => [0b101, 0b101, 0b010, 0b010, 0b010],
        b'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        b'0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        b'1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        b'2' => [0b110, 0b001, 0b010, 0b100, 0b111],
        b'3' => [0b110, 0b001, 0b010, 0b001, 0b110],
        b'4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        b'5' => [0b111, 0b100, 0b110, 0b001, 0b110],
        b'6' => [0b011, 0b100, 0b111, 0b101, 0b111],
        b'7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        b'8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        b'9' => [0b111, 0b101, 0b111, 0b001, 0b110],
        b'.' => [0b000, 0b000, 0b000, 0b000, 0b010],
        b'\'' => [0b010, 0b010, 0b000, 0b000, 0b000],
        b'-' => [0b000, 0b000, 0b111, 0b000, 0b000],
        _ => return None,
    })
}

/// Dibuja el nombre en la espalda con la fuente 3x5.
///
/// Cada tramo encendido de cada fila es un cuadrilátero (dos triángulos), no un
/// cuadrilátero por píxel: un nombre de diez letras cuesta decenas de
/// triángulos en vez de cientos y entra en el presupuesto del LOD alto.
/// `origin` es el centro del texto sobre el plano de la espalda y `pixel` el
/// lado de un píxel de la fuente.
fn draw_shirt_name(mesh: &mut Mesh3, origin: Vec3, pixel: f32, name: ShirtName, color: Color) {
    if name.is_empty() || !pixel.is_finite() || pixel <= 0.0 {
        return;
    }
    let advance = 4.0 * pixel;
    let total = name.len() as f32 * advance - pixel;
    // Visto desde atrás, la pantalla avanza hacia -y: el texto se centra y se
    // escribe hacia ese lado para leerse de izquierda a derecha.
    let start_y = origin.y + total * 0.5;
    let top_z = origin.z + 2.5 * pixel;
    for (index, glyph) in name.as_bytes().iter().enumerate() {
        let Some(rows) = name_glyph(*glyph) else {
            continue;
        };
        let glyph_y = start_y - index as f32 * advance;
        for (row, bits) in rows.into_iter().enumerate() {
            let z1 = top_z - row as f32 * pixel;
            let z0 = z1 - pixel;
            let mut column = 0usize;
            while column < 3 {
                if bits & (1 << (2 - column)) == 0 {
                    column += 1;
                    continue;
                }
                let start = column;
                while column < 3 && bits & (1 << (2 - column)) != 0 {
                    column += 1;
                }
                let y0 = glyph_y - start as f32 * pixel;
                let y1 = glyph_y - column as f32 * pixel;
                quad(
                    mesh,
                    Vec3::new(origin.x, y0, z0),
                    Vec3::new(origin.x, y1, z0),
                    Vec3::new(origin.x, y1, z1),
                    Vec3::new(origin.x, y0, z1),
                    color,
                );
            }
        }
    }
}

/// Mancha de barro 0..1 de una cara del kit.
///
/// Hash estable por jugador (dorsal) y por celda (segmento, banda): la mayoría
/// de las celdas quedan limpias y unas pocas se manchan, siempre las mismas
/// para el mismo jugador. Sin estado ni RNG, como el resto del modelo.
fn mud_spot(seed: u32, a: u32, b: u32) -> f32 {
    let hash = seed
        .wrapping_mul(2_654_435_761)
        ^ a.wrapping_mul(73_856_093)
        ^ b.wrapping_mul(19_349_663);
    let unit = (hash % 1000) as f32 / 1000.0;
    if unit > 0.58 {
        (unit - 0.58) / 0.42
    } else {
        0.0
    }
}

// ---------------------------------------------------------------------------
// Malla del jugador
// ---------------------------------------------------------------------------

/// Apertura de la mano 0..1 a partir de la altura de la mano respecto del codo:
/// colgando va relajada (dedos recogidos) y levantada se abre (festejo, atajada).
fn hand_openness(hand: Vec3, elbow: Vec3) -> f32 {
    let raw = ((hand.z - elbow.z) / 0.30) + 0.55;
    if raw.is_finite() {
        raw.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Punta de un dedo de la mano.
///
/// Con la mano abierta el dedo se estira en la dirección del antebrazo; con la
/// mano relajada se recoge hacia la palma y se junta con sus vecinos. El dedo
/// relajado queda más corto (medido desde la base) que el extendido, como una
/// mano que descansa.
// Los argumentos son la geometría de un dedo, uno por dato: una struct no
// haría la llamada más clara y sólo agregaría un armado en cada uso.
#[allow(clippy::too_many_arguments)]
fn finger_tip(
    base: Vec3,
    forward: Vec3,
    lateral: Vec3,
    palm_normal: Vec3,
    offset: f32,
    length: f32,
    openness: f32,
    curl: f32,
) -> Vec3 {
    let openness = if openness.is_finite() {
        openness.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let curl = if curl.is_finite() {
        curl.clamp(0.0, 1.0)
    } else {
        1.0
    };
    base + forward * (length * (0.72 + 0.28 * openness))
        + lateral * (offset * 0.18 * (0.5 + openness))
        - palm_normal * (0.004 + 0.011 * curl)
}

/// Malla del jugador: kit, cabeza con pelo y cara, medias, botines y miembros
/// articulados según el rig y la contextura.
pub fn player_mesh(
    rig: &PlayerRig,
    kit: Color,
    skin: Color,
    build: &PlayerBuild,
    detail: PlayerDetail,
) -> Mesh3 {
    player_mesh_with_kit(rig, &PlayerKit::for_team(kit), skin, build, detail)
}

/// Igual que [`player_mesh`], pero con la indumentaria completa (camiseta,
/// short, medias y cuello por separado): la usan los equipos y el árbitro.
pub fn player_mesh_with_kit(
    rig: &PlayerRig,
    kit: &PlayerKit,
    skin: Color,
    build: &PlayerBuild,
    detail: PlayerDetail,
) -> Mesh3 {
    let mut mesh = Mesh3::default();
    player_mesh_with_kit_into(&mut mesh, rig, kit, skin, build, detail);
    mesh
}

/// Igual que [`player_mesh_with_kit`] pero rearmando una malla existente.
///
/// La malla se vacía (conservando su memoria) antes de construir: es el camino
/// del cuadro a cuadro, donde cada figura se dibuja una vez y se descarta, así
/// que reservar de nuevo por figura y por cuadro se evita reusando el buffer.
pub fn player_mesh_with_kit_into(
    mesh: &mut Mesh3,
    rig: &PlayerRig,
    kit: &PlayerKit,
    skin: Color,
    build: &PlayerBuild,
    detail: PlayerDetail,
) {
    mesh.clear();
    build_player_mesh(mesh, rig, kit, skin, build, detail);
}

fn build_player_mesh(
    mesh: &mut Mesh3,
    rig: &PlayerRig,
    kit: &PlayerKit,
    skin: Color,
    build: &PlayerBuild,
    detail: PlayerDetail,
) {
    let b = *build;
    let high = detail.is_high();
    let limb_seg = detail.limb_segments();
    let torso_seg = detail.torso_segments();
    let head_seg = detail.head_segments();

    // Suciedad y sudor: se resuelven como color, no como geometría, salvo unas
    // pocas manchas de barro. El barro va al short y a las medias; el sudor
    // aclara la piel y oscurece la tela mojada.
    let dirt = if b.dirt.is_finite() {
        b.dirt.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let sweat = if b.sweat.is_finite() {
        b.sweat.clamp(0.0, 1.0)
    } else {
        0.0
    };
    const MUD: Color = Color::rgb(76, 58, 38);
    let shorts = kit.shorts.lerp(MUD, 0.48 * dirt);
    let sock = kit.socks.lerp(MUD, 0.40 * dirt);
    let sock_trim = kit.sock_band.lerp(MUD, 0.20 * dirt);
    let collar = kit.collar;
    let skin = skin.lerp(Color::WHITE, 0.10 * sweat);
    let skin_leg = skin.shade(0.97);
    let hair = b.hair;
    let boot = b.boot;
    let sole = boot.shade(0.55);
    let width = b.width;
    let limbs = b.limbs;
    let h = b.head;
    let shirt = kit.shirt.lerp(kit.shirt.shade(0.84), 0.30 * sweat);

    // --- Torso: cintura angosta, pecho ancho, hombros caídos hacia el cuello ---
    let spine = rig.chest - rig.pelvis;
    let shoulder_mid = (rig.shoulders[0] + rig.shoulders[1]) * 0.5;
    let upper = shoulder_mid - rig.chest;
    // Perfil del torso: cintura angosta, pecho ancho, dorsales que abren hacia
    // los hombros y una pendiente de trapecio que baja hasta el cuello en vez
    // de cortar en una repisa plana.
    let torso_profile = [
        (rig.pelvis - Vec3::new(0.0, 0.0, 0.06), 0.100, 0.140),
        (rig.pelvis + spine * 0.25, 0.092, 0.126),
        (rig.pelvis + spine * 0.55, 0.102, 0.142),
        (rig.chest, 0.112, 0.170),
        (rig.chest + upper * 0.50, 0.112, 0.192),
        (rig.chest + upper * 0.82, 0.104, 0.186),
        (rig.chest + upper * 0.97, 0.090, 0.170),
        (rig.chest + upper * 1.04, 0.070, 0.120),
    ];
    let torso_indices: &[usize] = if high {
        &[0, 1, 2, 3, 4, 5, 6, 7]
    } else {
        &[0, 2, 4, 5, 7]
    };
    // Los anillos del torso se orientan según la columna real: de pie quedan
    // horizontales (igual que antes) y en poses reclinadas (barrida, estirada)
    // el torso sigue siendo un tubo en vez de una pila de discos aplastados.
    let torso_rings: Vec<Ring> = path_rings(
        &torso_indices
            .iter()
            .map(|index| {
                let (center, depth, torso_width) = torso_profile[*index];
                // El arquetipo abre los hombros y el pecho sin tocar la
                // cintura: el mesomorfo queda en V y el endomorfo macizo.
                let gain = 1.0
                    + (b.physique.shoulders() - 1.0)
                        * (*index as f32 / (torso_profile.len() - 1) as f32);
                (center, depth, torso_width * width * gain)
            })
            .collect::<Vec<_>>(),
    );
    let torso_segments = torso_seg;
    mesh.extend(&loft(
        &torso_rings,
        torso_segments,
        |segment, band| {
            let base = if band == 0 {
                shirt.shade(0.92)
            } else if band + 1 >= torso_rings.len() - 1 {
                shirt.shade(1.03)
            } else {
                shirt
            };
            kit.pattern.on_shirt(
                base,
                kit.trim,
                segment,
                band,
                torso_segments,
                torso_rings.len(),
            )
        },
        Some(shirt.shade(0.80)),
        Some(shirt.shade(0.94)),
    ));
    // Pectorales y abdomen: el volumen sale del perfil del torso y de una
    // sombra suave bajo el pecho, no de bultos pegados que se ven como parches.

    // Dorsal en la espalda: panel fino y dígitos de siete segmentos legibles.
    if kit.number {
        let panel_center = rig.chest + Vec3::new(-0.108, 0.0, 0.012);
        mesh.extend_translated(
            &Mesh3::cuboid(Vec3::new(0.010, 0.090, 0.104), shirt.shade(0.88)),
            panel_center,
        );
        // Los dígitos van apenas detrás del panel (la cámara mira desde -x) y
        // en el color que contrasta con la camiseta.
        let face_x = panel_center.x - 0.006;
        let digit_color = rb_render::contrast_color(shirt);
        let dorsal = b.dorsal;
        // El dorsal se dibuja en los dos niveles: la cámara de transmisión usa
        // el LOD bajo y ahí el número es lo único que identifica al jugador.
        // El costo es de pocos triángulos por dígito (cada segmento es un
        // cuadrilátero plano) y el panel ya se dibujaba igual.
        if dorsal > 0 {
            let tens = dorsal / 10;
            let units = dorsal % 10;
            let (half_width, half_height) = if high {
                (0.011, 0.024)
            } else {
                // Un poco más grande en el LOD bajo para que se lea a lo lejos.
                (0.0135, 0.028)
            };
            if tens > 0 {
                // Vistos desde atrás, +y queda a la izquierda de la pantalla:
                // las decenas van en +y para leerse "27" y no "72".
                draw_dorsal_digit(
                    mesh,
                    Vec3::new(face_x, panel_center.y + 0.026, panel_center.z),
                    half_width,
                    half_height,
                    tens,
                    digit_color,
                );
                draw_dorsal_digit(
                    mesh,
                    Vec3::new(face_x, panel_center.y - 0.026, panel_center.z),
                    half_width,
                    half_height,
                    units,
                    digit_color,
                );
            } else {
                draw_dorsal_digit(
                    mesh,
                    Vec3::new(face_x, panel_center.y, panel_center.z),
                    half_width * 1.18,
                    half_height * 1.12,
                    units,
                    digit_color,
                );
            }
        }
        // Nombre en la espalda, arriba del dorsal. Sólo en el LOD alto: en la
        // cámara de transmisión el texto mide un par de píxeles y no se lee;
        // ahí el que identifica es el dorsal, que se dibuja en los dos niveles.
        if high {
            draw_shirt_name(
                mesh,
                Vec3::new(face_x, panel_center.y, panel_center.z + 0.052),
                0.0030,
                b.name,
                digit_color,
            );
        }
    }

    // --- Shorts: pelvis y dos piernas de short que acompañan el muslo ---
    let shorts_profile = [
        (rig.pelvis + Vec3::new(0.0, 0.0, 0.07), 0.096, 0.126),
        (rig.pelvis + Vec3::new(0.0, 0.0, 0.01), 0.106, 0.150),
        (rig.pelvis - Vec3::new(0.0, 0.0, 0.03), 0.104, 0.148),
    ];
    let shorts_indices: &[usize] = &[0, 1, 2];
    let shorts_rings: Vec<Ring> = path_rings(
        &shorts_indices
            .iter()
            .map(|index| {
                let (center, depth, short_width) = shorts_profile[*index];
                (center, depth, short_width * width)
            })
            .collect::<Vec<_>>(),
    );
    mesh.extend(&loft(
        &shorts_rings,
        torso_seg,
        |segment, band| {
            // Franja lateral del short en el color del ribete del kit.
            let lateral = (std::f32::consts::TAU * segment as f32 / torso_seg as f32).sin();
            // El vivo lateral del short es sólo color: se pinta igual en los
            // dos niveles de detalle, sin sumar triángulos.
            let base = if lateral.abs() > 0.9 {
                kit.trim
            } else {
                shorts
            };
            // Manchas de barro tras barridas y minutos: no suman geometría, se
            // pintan cara por cara con un hash estable del dorsal. Pegan más
            // abajo (ruedo del short) que en la cintura.
            if dirt > 0.02 {
                let bias = 0.35 + 0.65 * band as f32 / 2.0;
                base.lerp(
                    MUD,
                    0.72 * dirt * bias * mud_spot(b.dorsal as u32, segment as u32, band as u32),
                )
            } else {
                base
            }
        },
        None,
        Some(shorts.shade(0.97)),
    ));
    for index in 0..2 {
        let hip = rig.hips[index];
        let knee = rig.knees[index];
        let thigh = (knee - hip).normalized_or(Vec3::new(0.0, 0.0, -1.0));
        let short_points = if high {
            vec![
                (hip + thigh * 0.01, 0.108 * limbs, 0.108 * limbs),
                (hip + thigh * 0.12, 0.104 * limbs, 0.104 * limbs),
                (hip + thigh * 0.21, 0.100 * limbs, 0.100 * limbs),
            ]
        } else {
            vec![
                (hip + thigh * 0.01, 0.107 * limbs, 0.107 * limbs),
                (hip + thigh * 0.21, 0.101 * limbs, 0.101 * limbs),
            ]
        };
        mesh.extend(&loft(
            &path_rings(&short_points),
            limb_seg,
            // Tela pareja: el ruedo lo marca la tapa final, no una banda oscura
            // que parecía una liga en el muslo.
            |_, _| shorts,
            // Tapa superior: cierra el tubo del short contra la pelvis (si no,
            // se ve el fondo hueco entre las piernas).
            Some(shorts),
            Some(shorts.shade(0.94)),
        ));
    }

    // --- Cuello y cuello de la camiseta ---
    // El cuello arranca ancho en la base (trapecio que baja hacia los hombros)
    // y se afina hacia la nuca: la silueta del hombro se lee como una pendiente
    // y no como un tubo clavado en el pecho.
    let neck_base = rig.chest + upper * 1.0;
    // El cuello sigue al arquetipo: fino y largo en el ectomorfo, ancho en el
    // endomorfo.
    let neck_girth = b.physique.neck();
    let neck_points = if high {
        vec![
            (
                neck_base - Vec3::new(0.0, 0.0, 0.022),
                0.072 * neck_girth,
                0.100 * neck_girth,
            ),
            (
                neck_base + Vec3::new(0.0, 0.0, 0.016),
                0.058 * neck_girth,
                0.070 * neck_girth,
            ),
            (
                rig.head + Vec3::new(0.0, 0.0, -0.082 * h),
                0.052 * neck_girth,
                0.051 * neck_girth,
            ),
        ]
    } else {
        vec![
            (
                neck_base - Vec3::new(0.0, 0.0, 0.018),
                0.068 * neck_girth,
                0.092 * neck_girth,
            ),
            (
                rig.head + Vec3::new(0.0, 0.0, -0.082 * h),
                0.052 * neck_girth,
                0.051 * neck_girth,
            ),
        ]
    };
    mesh.extend(&loft(
        &path_rings(&neck_points),
        limb_seg,
        |_, band| {
            // Sombra bajo la mandíbula y en la base del cuello: el pliegue del
            // trapecio oscurece sin geometría extra.
            if band == 0 {
                skin.shade(0.90)
            } else {
                skin.shade(0.97)
            }
        },
        None,
        None,
    ));
    if high {
        let collar_rings = [
            Ring::vertical(
                neck_base + Vec3::new(0.0, 0.0, -0.004),
                0.070 * neck_girth,
                0.090 * neck_girth,
            ),
            Ring::vertical(
                neck_base + Vec3::new(0.0, 0.0, 0.006),
                0.060 * neck_girth,
                0.070 * neck_girth,
            ),
            Ring::vertical(
                neck_base + Vec3::new(0.0, 0.0, 0.016),
                0.052 * neck_girth,
                0.056 * neck_girth,
            ),
        ];
        mesh.extend(&loft(&collar_rings, limb_seg, |_, _| collar, None, None));
    }

    // --- Cabeza: cráneo, cara, pelo y barba ---
    let head = rig.head;
    let jaw = 0.94 + 0.12 * b.face + b.physique.jaw();
    let closeup = detail.is_closeup();
    let head_indices: &[usize] = if high {
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
    } else {
        &[0, 3, 6, 9, 12]
    };
    let head_rings: Vec<Ring> = if closeup {
        // Primer plano: se muestrea el perfil entre los anillos base. La
        // frente, los pómulos y la mandíbula son curvas; con 13 anillos y una
        // cámara de retrato se ven las facetas (la cara de bloque).
        let samples = 25;
        let first = HEAD_PROFILE[0].0;
        let last = HEAD_PROFILE[HEAD_PROFILE.len() - 1].0;
        (0..samples)
            .map(|index| {
                let t = index as f32 / (samples - 1) as f32;
                let z = first + (last - first) * t;
                // `head_profile_at` ya aplica el factor de mandíbula, así que
                // el anillo interpolado coincide con la superficie que usan
                // los rasgos de la cara (`head_surface`).
                let (depth, head_width) = head_profile_at(z, jaw);
                Ring::vertical(
                    head + Vec3::new(0.0, 0.0, z * h),
                    depth * h * HEAD_DEPTH_SCALE,
                    head_width * h * HEAD_WIDTH_SCALE,
                )
            })
            .collect()
    } else {
        head_indices
            .iter()
            .map(|index| {
                let (z, depth, head_width) = HEAD_PROFILE[*index];
                // La mandíbula se abre o se afina sólo en la mitad inferior.
                let lower = (-z / 0.11).clamp(0.0, 1.0);
                let factor = 1.0 + (jaw - 1.0) * lower;
                Ring::vertical(
                    head + Vec3::new(0.0, 0.0, z * h),
                    depth * factor * h * HEAD_DEPTH_SCALE,
                    head_width * factor * h * HEAD_WIDTH_SCALE,
                )
            })
            .collect()
    };
    mesh.extend(&loft(
        &head_rings,
        head_seg,
        |segment, band| {
            let front = (std::f32::consts::TAU * segment as f32 / head_seg as f32).cos();
            let z = (head_rings[band].center.z - head.z) / h.max(1e-4);
            // Estilos que cubren la mandíbula: sombra de barba sobre la piel.
            // El bigote solo no oscurece el mentón.
            let beard_covers_jaw = matches!(b.beard, 1 | 2 | 3 | 6);
            if beard_covers_jaw && z < -0.025 && front > 0.15 {
                // Sombra de barba sobre la piel: la barba incipiente es sólo
                // sombra y la completa suma la cáscara del mentón.
                skin.lerp(hair, if b.beard == 1 { 0.42 } else { 0.30 })
            } else if closeup {
                // Sombreado suave del rostro (no plano): el cráneo se aclara
                // donde mira a cámara y cae hacia los costados; la frente es
                // más clara que la mandíbula y los pómulos llevan un tono
                // cálido. Cada tramo del loft es de un solo color, así que la
                // variación por segmento y por anillo es la que redondea.
                let facing = front.max(0.0);
                let lateral = 1.0 - 0.12 * (1.0 - facing) * (1.0 - facing);
                // De la mandíbula a la coronilla, continuo: un escalón por
                // anillo se leería como una banda horizontal en la cara.
                let vertical = 0.93 + 0.10 * ((z + 0.108) / 0.208).clamp(0.0, 1.0);
                // Pómulos cálidos: campana suave a la altura del ojo.
                let cheek = (-((z + 0.030) / 0.030).powi(2)).exp();
                let warm = 1.0 + 0.022 * cheek * facing;
                skin.shade((0.92 + 0.12 * facing) * lateral * vertical * warm)
            } else {
                skin.shade(if z < -0.06 {
                    0.96
                } else if z > 0.03 {
                    1.02
                } else {
                    1.0
                })
            }
        },
        Some(skin.shade(0.92)),
        Some(skin),
    ));
    if high {
        let params = FaceParams::from_build(&b);
        face_features(mesh, head, h, jaw, skin, hair, &params, head_seg);
        if closeup {
            face_closeup_details(
                mesh,
                head,
                h,
                jaw,
                skin,
                &params,
                head_seg,
            );
        }
    } else {
        // A lo lejos alcanza con ojos oscuros, pero el parpadeo también se ve:
        // el ojo se achata y se aclara hacia la piel.
        let blink = if b.blink.is_finite() {
            b.blink.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let half = 0.006 * h * (1.0 - blink * 0.9);
        let eye_color = Color::rgb(32, 26, 24).lerp(skin, blink * 0.8);
        for side in [-1.0f32, 1.0] {
            let y = side * 0.030 * h;
            let x = head.x + 0.084 * h;
            let z = head.z + 0.002 * h;
            quad(
                mesh,
                Vec3::new(x, head.y + y - 0.012 * h, z - half),
                Vec3::new(x, head.y + y + 0.012 * h, z - half),
                Vec3::new(x, head.y + y + 0.012 * h, z + half),
                Vec3::new(x, head.y + y - 0.012 * h, z + half),
                eye_color,
            );
        }
    }

    // Pelo y barba como volúmenes sobre el cráneo.
    hair_volume(mesh, head, h, &b, detail);
    beard_volume(mesh, head, h, jaw, hair, &b, detail);

    // --- Brazos: deltoides, bíceps, codo, antebrazo y mano con dedos ---
    let long_sleeve = b.sleeve >= 0.9;
    for index in 0..2 {
        let side = side_of(index);
        let shoulder = rig.shoulders[index];
        let elbow = rig.elbows[index];
        let hand = rig.hands[index];
        let arm_dir = (elbow - shoulder).normalized_or(Vec3::new(0.0, 0.0, -1.0));
        let fore_dir = (hand - elbow).normalized_or(arm_dir);
        let upper_arm = elbow - shoulder;
        let fore_arm = hand - elbow;
        let upper_len = upper_arm.length();
        let fore_len = fore_arm.length();
        let arm_len = (upper_len + fore_len).max(0.1);
        let sleeve_len = (0.08 + 0.50 * b.sleeve).min(arm_len * 0.95);
        let sleeve_fraction = sleeve_len / arm_len;

        // Deltoides: cáscara redondeada sobre la unión con el torso. Hecha de
        // anillos (no de esfera de dos anillos, que degenera en cono) para que
        // el hombro sea una curva suave.
        if high {
            let deltoid = [
                Ring::vertical(shoulder + Vec3::new(0.0, 0.0, -0.048), 0.032, 0.034),
                Ring::vertical(shoulder + Vec3::new(0.0, 0.0, -0.014), 0.048, 0.052),
                Ring::vertical(shoulder + Vec3::new(0.0, 0.0, 0.016), 0.026, 0.032),
            ];
            mesh.extend(&loft(
                &deltoid,
                5,
                |_, band| {
                    if band == 0 {
                        shirt.shade(0.94)
                    } else {
                        shirt.shade(1.01)
                    }
                },
                Some(shirt.shade(0.9)),
                Some(shirt.shade(1.02)),
            ));
        }

        let arm_points: Vec<(Vec3, f32, f32)> = if high {
            vec![
                // El tubo arranca dentro del deltoides y se ensancha en el
                // bíceps: el hombro es una curva, no un cono.
                (shoulder + arm_dir * 0.010, 0.044, 0.045),
                (shoulder + upper_arm * 0.30, 0.052, 0.051),
                (shoulder + upper_arm * 0.55, 0.050, 0.048),
                (shoulder + upper_arm * 0.80, 0.044, 0.043),
                // Rodeo del codo: un anillo a cada lado evita el pellizco cuando
                // el brazo se dobla al máximo (remate, estirada).
                (elbow - arm_dir * 0.022, 0.043, 0.042),
                (elbow, 0.041, 0.040),
                (elbow + fore_dir * 0.024, 0.044, 0.042),
                (elbow + fore_arm * 0.50, 0.045, 0.042),
                (hand - fore_dir * 0.042, 0.030, 0.027),
            ]
        } else {
            vec![
                (shoulder + arm_dir * 0.010, 0.042, 0.043),
                (shoulder + upper_arm * 0.60, 0.047, 0.045),
                (elbow, 0.041, 0.040),
                (elbow + fore_arm * 0.50, 0.043, 0.041),
                (hand - fore_dir * 0.042, 0.031, 0.028),
            ]
        };
        let arm_rings = path_rings(
            &arm_points
                .iter()
                .map(|(center, ru, rv)| (*center, ru * limbs, rv * limbs))
                .collect::<Vec<_>>(),
        );
        // Distancia acumulada de cada anillo para saber dónde termina la manga.
        let mut distances = vec![0.0f32; arm_rings.len()];
        for ring in 1..arm_rings.len() {
            distances[ring] = distances[ring - 1]
                + (arm_rings[ring].center - arm_rings[ring - 1].center).length();
        }
        let sleeve_band = |band: usize| -> bool {
            let midpoint = (distances[band] + distances[band + 1]) * 0.5 / arm_len;
            midpoint < sleeve_fraction
        };
        let arm_color = |band: usize| -> Color {
            let midpoint = (distances[band] + distances[band + 1]) * 0.5 / arm_len;
            if sleeve_band(band) {
                // Sombra bajo la axila en el primer tramo de la manga.
                if band == 0 {
                    shirt.shade(0.93)
                } else {
                    shirt.shade(1.02)
                }
            } else if long_sleeve && midpoint < 0.92 {
                shirt.shade(0.98)
            } else {
                skin
            }
        };
        mesh.extend(&loft(
            &arm_rings,
            limb_seg,
            |_, band| arm_color(band),
            Some(shirt.shade(1.05)),
            Some(skin.shade(0.95)),
        ));
        // Puño de la manga: una banda fina al final del tramo de tela.
        if high {
            let cuff_band = (0..arm_rings.len() - 1).rfind(|band| sleeve_band(*band));
            if let Some(band) = cuff_band {
                let ring = arm_rings[band + 1];
                let ring_before = arm_rings[band];
                let cuff_rings = [
                    Ring {
                        center: ring_before.center,
                        ..ring_before
                    },
                    Ring {
                        center: ring.center,
                        ru: ring.ru * 1.04,
                        rv: ring.rv * 1.04,
                        ..ring
                    },
                ];
                mesh.extend(&loft(
                    &cuff_rings,
                    limb_seg,
                    |_, _| shirt.shade(0.88),
                    None,
                    None,
                ));
            }
        }

        // --- Mano ---
        // Marco propio de la mano: adelante a lo largo del antebrazo, lateral
        // hacia los costados y normal de la palma.
        let forward = fore_dir;
        let lateral = (Vec3::new(0.0, 1.0, 0.0) - forward * forward.y)
            .normalized_or(Vec3::new(0.0, 1.0, 0.0));
        let palm_normal = forward
            .cross(lateral)
            .normalized_or(Vec3::new(0.0, 0.0, 1.0));
        // Guante del arquero con paleta propia: el color del guante más un
        // acento derivado que contrasta, distinto de la piel del jugador.
        let glove_accent = if b.keeper {
            b.glove.lerp(rb_render::contrast_color(b.glove), 0.45)
        } else {
            skin
        };
        let (hand_color, cuff_color) = if b.keeper {
            (b.glove, b.glove.shade(0.82))
        } else {
            (skin.shade(1.04), skin.shade(0.96))
        };
        if high && !b.keeper {
            // Palma: anillo ancho y chato que se angosta en la muñeca.
            let palm_rings = [
                Ring {
                    center: hand - forward * 0.024,
                    u: lateral,
                    v: palm_normal,
                    ru: 0.024,
                    rv: 0.014,
                },
                Ring {
                    center: hand + forward * 0.020,
                    u: lateral,
                    v: palm_normal,
                    ru: 0.029,
                    rv: 0.015,
                },
                Ring {
                    center: hand + forward * 0.058,
                    u: lateral,
                    v: palm_normal,
                    ru: 0.027,
                    rv: 0.012,
                },
            ];
            mesh.extend(&loft(
                &palm_rings,
                5,
                |_, band| {
                    if band == 0 {
                        cuff_color
                    } else {
                        hand_color
                    }
                },
                Some(cuff_color),
                Some(hand_color.shade(0.94)),
            ));
            // La mano no es la misma colgando que levantada: relajada los dedos
            // se recogen hacia la palma y levantada se abren (festejo, atajada).
            let openness = hand_openness(hand, elbow);
            let curl = 1.0 - openness;
            // Cuatro dedos: tubos cortos con largo y apertura distintos, del
            // índice al meñique.
            let finger_offsets = [-0.0150f32, -0.0050, 0.0050, 0.0150];
            for (finger, offset) in finger_offsets.iter().enumerate() {
                // Índice y mayor más largos que anular y meñique, como la mano
                // real, y pegados entre sí: se leen como dedos, no como rastrillo.
                let spread = 1.0 + 0.08 * (finger as f32 - 1.5).abs();
                let length = 0.030 - 0.003 * finger as f32 + 0.004 * (1.0 - b.face);
                let base = hand + forward * 0.052 + lateral * *offset;
                let tip = finger_tip(
                    base,
                    forward,
                    lateral,
                    palm_normal,
                    *offset,
                    length * spread,
                    openness,
                    curl,
                );
                mesh.extend(&Mesh3::tube(base, tip, 0.0082, 0.0058, 3, hand_color));
            }
            // Pulgar: nace al costado interno de la palma, se opone a los dedos
            // (cruza hacia el centro) y se recoge con la mano relajada.
            let thumb_base =
                hand + forward * 0.010 + lateral * (-side * 0.026) + palm_normal * 0.002;
            let thumb_tip = thumb_base
                + forward * (0.024 + 0.004 * openness)
                + lateral * (side * 0.012 - side * 0.006 * curl)
                - palm_normal * (0.003 + 0.009 * curl);
            mesh.extend(&Mesh3::tube(
                thumb_base,
                thumb_tip,
                0.0090,
                0.0060,
                3,
                hand_color.shade(0.97),
            ));
        } else {
            // Lejos (o arquero con guante): manopla simple con surcos pintados.
            let hand_points: Vec<(Vec3, f32, f32)> = if b.keeper {
                vec![
                    (hand - fore_dir * 0.030, 0.030, 0.038),
                    (hand + fore_dir * 0.045, 0.038, 0.055),
                    (hand + fore_dir * 0.105, 0.030, 0.044),
                ]
            } else {
                vec![
                    (hand - fore_dir * 0.030, 0.024, 0.026),
                    (hand + fore_dir * 0.080, 0.022, 0.032),
                ]
            };
            let hand_rings = path_rings(&hand_points);
            mesh.extend(&loft(
                &hand_rings,
                if high { 5 } else { 4 },
                |segment, band| {
                    if band == 0 {
                        cuff_color
                    } else if b.keeper && high && segment == 0 {
                        // Dorso del guante: acento propio del arquero.
                        hand_color.lerp(glove_accent, 0.35)
                    } else if high && segment % 2 == 1 {
                        // Surco entre dedos: una sombra suave, no geometría extra.
                        hand_color.shade(0.84)
                    } else {
                        hand_color
                    }
                },
                Some(cuff_color),
                Some(hand_color.shade(0.94)),
            ));
            // Muñequera del guante: cierra la bocamanga con el acento.
            if b.keeper {
                let strap = path_rings(&[
                    (hand - fore_dir * 0.032, 0.033, 0.041),
                    (hand - fore_dir * 0.018, 0.034, 0.042),
                ]);
                mesh.extend(&loft(&strap, limb_seg, |_, _| glove_accent, None, None));
            }
            if high {
                let thumb_from =
                    hand + fore_dir * 0.025 + Vec3::new(0.010, -side_of(index) * 0.024, 0.0);
                let thumb_to = thumb_from
                    + Vec3::new(0.024, -side_of(index) * 0.006, -0.034)
                    + fore_dir * 0.020;
                mesh.extend(&Mesh3::tube(
                    thumb_from,
                    thumb_to,
                    0.011,
                    0.007,
                    3,
                    hand_color.shade(0.98),
                ));
            }
        }
        // Brazalete de capitán: doble banda en el bíceps izquierdo, visible
        // desde la tribuna por el color fuerte.
        if b.captain && index == 0 {
            let center = shoulder + arm_dir * (upper_len * 0.52);
            let band = |offset: f32, radius: f32, color: Color| {
                let rings = path_rings(&[
                    (center + arm_dir * offset - arm_dir * 0.010, radius, radius),
                    (center + arm_dir * offset + arm_dir * 0.010, radius, radius),
                ]);
                (rings, color)
            };
            for (rings, color) in [
                band(0.0, 0.055 * limbs, CAPTAIN_BAND),
                band(0.012, 0.056 * limbs, Color::rgb(28, 28, 34)),
            ] {
                mesh.extend(&loft(
                    &rings,
                    limb_seg,
                    |_, _| color,
                    None,
                    None,
                ));
            }
        }
        // Parche de competición en la manga: una placa chica sobre el hombro.
        if b.patch {
            let center = shoulder
                + arm_dir * (0.075 + 0.06 * b.sleeve)
                + Vec3::new(0.0, side * 0.050, 0.0);
            mesh.extend_translated(
                &Mesh3::cuboid(Vec3::new(0.014, 0.010, 0.020), Color::rgb(214, 178, 64)),
                center,
            );
        }
        // Venda en la muñeca: se enrolla sobre el final del antebrazo.
        if b.bandage {
            let tape = KIT_TAPE;
            let from = elbow + fore_dir * (fore_len * 0.70);
            let to = elbow + fore_dir * (fore_len * 0.86);
            let rings = path_rings(&[
                (from, 0.047 * limbs, 0.044 * limbs),
                (to, 0.045 * limbs, 0.042 * limbs),
            ]);
            mesh.extend(&loft(
                &rings,
                limb_seg,
                |_, band| {
                    if band == 0 {
                        tape
                    } else {
                        tape.shade(0.93)
                    }
                },
                None,
                None,
            ));
        }
    }

    // --- Piernas: muslo, rodilla, gemelo, media y botín ---
    for index in 0..2 {
        let hip = rig.hips[index];
        let knee = rig.knees[index];
        let foot = rig.feet[index];
        let shin = (foot - knee).normalized_or(Vec3::new(0.0, 0.0, -1.0));
        let shin_len = (foot - knee).length().max(0.1);
        let sock_top = knee + shin * (shin_len * (1.0 - b.socks.clamp(0.6, 0.95)));
        let sock_band = sock_top + shin * 0.020;
        let calf = knee + shin * (shin_len * 0.52);
        let ankle = foot + Vec3::new(0.0, 0.0, 0.045);
        // Masa de la pierna: la contextura del arquetipo se suma a la de los
        // miembros (piernas más macizas en el endomorfo, más finas en el
        // ectomorfo).
        let leg_girth = limbs * b.physique.legs();
        let leg_points: Vec<(Vec3, f32, f32)> = if high {
            vec![
                (hip, 0.090 * leg_girth, 0.088 * leg_girth),
                (
                    hip + (knee - hip) * 0.35,
                    0.098 * leg_girth,
                    0.094 * leg_girth,
                ),
                (
                    hip + (knee - hip) * 0.85,
                    0.076 * leg_girth,
                    0.074 * leg_girth,
                ),
                (knee, 0.072 * leg_girth, 0.070 * leg_girth),
                (sock_top, 0.070 * leg_girth, 0.068 * leg_girth),
                (sock_band, 0.069 * leg_girth, 0.067 * leg_girth),
                (
                    calf + Vec3::new(-0.014, 0.0, 0.0),
                    0.074 * leg_girth,
                    0.067 * leg_girth,
                ),
                (
                    knee + shin * (shin_len * 0.85),
                    0.050 * leg_girth,
                    0.048 * leg_girth,
                ),
                (ankle, 0.038 * leg_girth, 0.036 * leg_girth),
            ]
        } else {
            vec![
                (hip, 0.090 * leg_girth, 0.088 * leg_girth),
                (
                    hip + (knee - hip) * 0.55,
                    0.092 * leg_girth,
                    0.088 * leg_girth,
                ),
                (knee, 0.072 * leg_girth, 0.070 * leg_girth),
                (sock_top, 0.068 * leg_girth, 0.066 * leg_girth),
                (ankle, 0.038 * leg_girth, 0.036 * leg_girth),
            ]
        };
        let sock_band_start = if high { 4 } else { 3 };
        mesh.extend(&loft(
            &path_rings(&leg_points),
            limb_seg,
            |segment, band| {
                let base = if band < sock_band_start {
                    skin_leg
                } else if band == sock_band_start {
                    sock_trim
                } else {
                    sock
                };
                if dirt > 0.02 && band >= sock_band_start {
                    base.lerp(
                        MUD,
                        0.66 * dirt * mud_spot(b.dorsal as u32 + 7, segment as u32, band as u32),
                    )
                } else {
                    base
                }
            },
            // La tapa de arriba queda bajo el short: si asoma, debe ser tela.
            Some(shorts),
            Some(sock.shade(0.9)),
        ));
        // Tobillera: venda sobre la caña del botín, en los dos niveles de
        // detalle (una banda de pocos triángulos).
        if b.ankle_tape {
            let tape = KIT_TAPE;
            let from = ankle - shin * 0.034;
            let to = ankle + shin * 0.016;
            let rings = path_rings(&[
                (from, 0.041 * leg_girth, 0.039 * leg_girth),
                (to, 0.040 * leg_girth, 0.038 * leg_girth),
            ]);
            mesh.extend(&loft(
                &rings,
                limb_seg,
                |_, band| {
                    if band == 0 {
                        tape
                    } else {
                        tape.shade(0.94)
                    }
                },
                None,
                None,
            ));
        }
        // Botín: cuerpo alargado hacia la punta y suela plana.
        let boot_points: Vec<(Vec3, f32, f32)> = if high {
            vec![
                (foot + Vec3::new(-0.035, 0.0, 0.048), 0.036, 0.040),
                (foot + Vec3::new(0.025, 0.0, 0.045), 0.044, 0.048),
                (foot + Vec3::new(0.105, 0.0, 0.032), 0.036, 0.034),
            ]
        } else {
            vec![
                (foot + Vec3::new(-0.030, 0.0, 0.048), 0.038, 0.042),
                (foot + Vec3::new(0.100, 0.0, 0.034), 0.038, 0.036),
            ]
        };
        mesh.extend(&loft(
            &path_rings(&boot_points),
            if high { 5 } else { 4 },
            |_, band| {
                if band == 0 {
                    boot
                } else {
                    boot.shade(1.10)
                }
            },
            Some(boot.shade(0.9)),
            Some(boot.shade(0.95)),
        ));
        mesh.extend_translated(
            &Mesh3::cuboid(Vec3::new(0.188, 0.074, 0.014), sole),
            foot + Vec3::new(0.040, 0.0, 0.007),
        );
        if high {
            // Tacón: bloque más alto bajo el talón.
            mesh.extend_translated(
                &Mesh3::cuboid(Vec3::new(0.060, 0.072, 0.020), sole.shade(0.85)),
                foot + Vec3::new(-0.018, 0.0, 0.010),
            );
        }
    }

    // Altura: escala vertical alrededor de los pies (el origen está en el
    // suelo), así un jugador alto se ve alto sin despegar los pies.
    for vertex in &mut mesh.vertices {
        vertex.z *= b.height;
    }
}

// ---------------------------------------------------------------------------
// Árbitro: mismo cuerpo de jugador con indumentaria de árbitro
// ---------------------------------------------------------------------------

/// Tono de piel del árbitro (fijo: es el mismo en cada partido y captura).
pub const REFEREE_SKIN: Color = Color::rgb(206, 154, 114);

/// Contextura del árbitro: más alto y delgado que el jugador promedio, manga
/// corta y botín negro. La silueta propia lo distingue de los 22 jugadores
/// incluso en la tribuna.
pub fn referee_build() -> PlayerBuild {
    PlayerBuild {
        height: 1.06,
        width: 0.96,
        limbs: 0.92,
        head: 0.99,
        face: 0.55,
        keeper: false,
        sleeve: 0.2,
        socks: 0.86,
        hair: Color::rgb(38, 26, 18),
        hair_style: 0,
        beard: 0,
        physique: Physique::Ectomorph,
        expression: Expression::Neutral,
        blink: 0.0,
        glove: Color::rgb(232, 232, 238),
        boot: Color::rgb(18, 18, 22),
        dorsal: 0,
        ..PlayerBuild::neutral()
    }
}

/// Malla del árbitro: el mismo cuerpo low-poly de los jugadores con camiseta
/// contrastante, short y medias negros, sin dorsal, más los distintivos del
/// juez: silbato con cordón, brazalete en la muñeca y bolsillo del short.
pub fn referee_mesh(rig: &PlayerRig, shirt: Color, detail: PlayerDetail) -> Mesh3 {
    let mut mesh = Mesh3::default();
    referee_mesh_into(&mut mesh, rig, shirt, detail);
    mesh
}

/// Igual que [`referee_mesh`] pero rearmando una malla existente (mismo buffer
/// reusado entre figuras y cuadros).
pub fn referee_mesh_into(
    mesh: &mut Mesh3,
    rig: &PlayerRig,
    shirt: Color,
    detail: PlayerDetail,
) {
    let build = referee_build();
    player_mesh_with_kit_into(
        mesh,
        rig,
        &PlayerKit::referee(shirt),
        REFEREE_SKIN,
        &build,
        detail,
    );
    let lift = |point: Vec3| Vec3::new(point.x, point.y, point.z * build.height);
    // Brazalete negro en la muñeca izquierda: un tubo corto alrededor del
    // antebrazo, del lado de la mano.
    let elbow = rig.elbows[0];
    let hand = rig.hands[0];
    let forearm = (hand - elbow).normalized_or(Vec3::new(0.0, 0.0, -1.0));
    let wrist = hand - forearm * 0.060;
    mesh.extend(&Mesh3::tube(
        lift(wrist - forearm * 0.014),
        lift(wrist + forearm * 0.014),
        0.043,
        0.041,
        5,
        Color::rgb(26, 26, 30),
    ));
    // Silbato colgado al pecho con su cordón: el árbitro se reconoce por el
    // silbato incluso de lejos.
    let chest = rig.chest;
    let whistle = lift(chest + Vec3::new(0.105, 0.030, -0.045));
    mesh.extend(&Mesh3::tube(
        lift(rig.neck + Vec3::new(0.02, 0.0, -0.02)),
        whistle + Vec3::new(-0.004, 0.0, 0.012),
        0.0035,
        0.0035,
        3,
        Color::rgb(30, 28, 26),
    ));
    mesh.extend_translated(
        &Mesh3::cuboid(Vec3::new(0.020, 0.016, 0.024), Color::rgb(232, 200, 58)),
        whistle,
    );
    mesh.extend_translated(
        &Mesh3::cuboid(Vec3::new(0.014, 0.010, 0.008), Color::rgb(40, 40, 44)),
        whistle + Vec3::new(0.004, 0.0, -0.014),
    );
    // Bolsillo del short (tarjetas): un panel oscuro apenas hundido.
    mesh.extend_translated(
        &Mesh3::cuboid(Vec3::new(0.014, 0.052, 0.058), REFEREE_SHORTS.shade(0.72)),
        lift(rig.pelvis + Vec3::new(0.088, 0.118, 0.035)),
    );
}

/// Signo lateral del miembro `index` (0 = un lado, 1 = el otro).
fn side_of(index: usize) -> f32 {
    if index == 0 {
        -1.0
    } else {
        1.0
    }
}

// ---------------------------------------------------------------------------
// Cabeza: perfil, rasgos de la cara, pelo y barba
// ---------------------------------------------------------------------------

/// Perfil del cráneo en el espacio local de la cabeza: `(z, profundidad, ancho)`
/// del mentón a la coronilla. Los anillos bajos son la mandíbula y los pómulos;
/// los altos, la frente y el parietal.
/// El cráneo humano es más profundo que ancho: se estira en el eje de la
/// mirada y se angosta a los costados. Se aplica a cráneo, pelo y barba para
/// que la cara no quede chata.
const HEAD_DEPTH_SCALE: f32 = 1.07;
const HEAD_WIDTH_SCALE: f32 = 0.93;

const HEAD_PROFILE: [(f32, f32, f32); 13] = [
    (-0.108, 0.024, 0.030),
    (-0.100, 0.038, 0.042),
    (-0.088, 0.052, 0.054),
    (-0.072, 0.064, 0.064),
    (-0.054, 0.074, 0.072),
    (-0.034, 0.081, 0.078),
    (-0.014, 0.085, 0.081),
    (0.006, 0.087, 0.083),
    (0.028, 0.086, 0.082),
    (0.050, 0.081, 0.078),
    (0.072, 0.070, 0.069),
    (0.090, 0.048, 0.050),
    (0.100, 0.020, 0.024),
];

/// Perfil del cráneo a una altura `z` (en unidades de cabeza, relativa al
/// centro): interpola entre anillos y aplica el factor de mandíbula a la mitad
/// inferior para que cada jugador tenga su forma de cara.
fn head_profile_at(z: f32, jaw: f32) -> (f32, f32) {
    let first = HEAD_PROFILE[0].0;
    let last = HEAD_PROFILE[HEAD_PROFILE.len() - 1].0;
    let z = z.clamp(first, last);
    let mut previous = HEAD_PROFILE[0];
    for &ring in &HEAD_PROFILE[1..] {
        if z <= ring.0 {
            let span = (ring.0 - previous.0).max(1e-6);
            let t = ((z - previous.0) / span).clamp(0.0, 1.0);
            let depth = previous.1 + (ring.1 - previous.1) * t;
            let width = previous.2 + (ring.2 - previous.2) * t;
            // Mandíbula: se afina o ensancha la mitad inferior de la cara.
            let lower = (-z / 0.11).clamp(0.0, 1.0);
            let factor = 1.0 + (jaw - 1.0) * lower;
            return (depth * factor, width * factor);
        }
        previous = ring;
    }
    (previous.1, previous.2)
}

/// Rasgos faciales de un jugador: medidas que varían por contextura para que
/// dos caras no sean la misma calcomanía.
#[derive(Debug, Clone, Copy)]
struct FaceParams {
    /// Separación de los ojos desde el centro, en metros.
    eye_spacing: f32,
    eye_width: f32,
    eye_height: f32,
    brow_thickness: f32,
    /// Inclinación de la ceja: positivo la sube hacia afuera.
    brow_tilt: f32,
    nose_width: f32,
    /// Cuánto sobresale la punta de la nariz.
    nose_protrusion: f32,
    mouth_width: f32,
    /// Curva de la boca: positivo sonrisa, negativo seriedad.
    mouth_curve: f32,
    ear_size: f32,
    /// Asimetría natural de la cara -1..1: ningún rostro humano es simétrico,
    /// un ojo va algo más abierto y una ceja algo más alta que la otra.
    asymmetry: f32,
    /// Expresión del momento: modula ceja, párpado y boca.
    expression: Expression,
    /// Parpadeo 0..1 (1 = ojos cerrados).
    blink: f32,
    /// Color del iris.
    iris: Color,
}

impl FaceParams {
    fn from_build(build: &PlayerBuild) -> Self {
        let hash = (build.face * 997.0) as u32
            ^ ((build.hair_style as u32) << 5)
            ^ ((build.beard as u32) << 9)
            ^ ((build.head * 100.0) as u32) << 13;
        let unit = |shift: u32| ((hash >> shift) & 15) as f32 / 15.0;
        let iris_palette = [
            Color::rgb(62, 42, 28),
            Color::rgb(86, 56, 30),
            Color::rgb(70, 82, 48),
            Color::rgb(66, 84, 96),
            Color::rgb(40, 44, 40),
        ];
        let expression = build.expression;
        Self {
            eye_spacing: (0.027 + 0.006 * build.face) * build.head,
            eye_width: (0.0110 + 0.0030 * (1.0 - build.face)) * build.head,
            // El cansancio baja el párpado y la sorpresa del gol lo sube.
            eye_height: (0.0055 + 0.0015 * unit(2)) * build.head * expression.eye_open(),
            brow_thickness: (0.0040 + 0.0022 * unit(4)) * build.head * expression.brow_scale(),
            brow_tilt: unit(6) * 2.0 - 1.0 + expression.brow_tilt(),
            nose_width: (0.011 + 0.006 * build.face) * build.head,
            nose_protrusion: (0.016 + 0.008 * unit(8)) * build.head,
            mouth_width: (0.022 + 0.010 * build.face) * build.head,
            // La mayoría de las caras quedan neutras y algunas sonríen o se
            // ponen serias: no todos los jugadores tienen la misma expresión,
            // y el estado del partido (gol, error, cansancio) la cambia.
            mouth_curve: (unit(10) - 0.45) * 1.4 + expression.mouth_curve(),
            ear_size: (0.9 + 0.3 * unit(12)) * build.head,
            asymmetry: unit(14) * 2.0 - 1.0,
            expression,
            blink: if build.blink.is_finite() {
                build.blink.clamp(0.0, 1.0)
            } else {
                0.0
            },
            iris: iris_palette[(hash >> 3) as usize % iris_palette.len()],
        }
    }
}

/// Punto sobre la piel de la cara para un desplazamiento `(y, z)` respecto del
/// centro de la cabeza (en metros): resuelve la faceta real del anillo del
/// cráneo a esa altura. El cráneo es un polígono inscripto en la elipse, así que
/// usar la elipse ideal dejaría los rasgos flotando o escondidos; acá se
/// interpola sobre la faceta.
fn head_surface(
    head: Vec3,
    h: f32,
    jaw: f32,
    y: f32,
    z: f32,
    forward: f32,
    segments: usize,
) -> Vec3 {
    let (depth, width) = head_profile_at(z / h.max(1e-4), jaw);
    let depth = depth * HEAD_DEPTH_SCALE;
    let width = width * HEAD_WIDTH_SCALE;
    let half = (width * h).max(1e-4);
    let ratio = (y / half).clamp(-0.999, 0.999);
    let segments = segments.max(3);
    let step = std::f32::consts::TAU / segments as f32;
    // Vértice i del anillo: (x, y) = (cos θᵢ, sin θᵢ) escalado por la elipse.
    let mut x = (1.0 - ratio * ratio).max(0.0).sqrt();
    for index in 0..segments {
        let (sa, ca) = ((index as f32 * step).sin(), (index as f32 * step).cos());
        let (sb, cb) = (
            ((index + 1) as f32 * step).sin(),
            ((index + 1) as f32 * step).cos(),
        );
        let (lo, hi) = if sa <= sb { (sa, sb) } else { (sb, sa) };
        if ratio >= lo && ratio <= hi {
            let t = (ratio - lo) / (hi - lo).max(1e-6);
            let (xa, xb) = if sa <= sb { (ca, cb) } else { (cb, ca) };
            x = xa + (xb - xa) * t;
            break;
        }
    }
    head + Vec3::new(depth * h * x + forward, y, z)
}

/// Rasgos de la cara para el nivel de detalle alto: ojos con mirada, cejas
/// inclinadas, nariz con fosa, boca con labios y expresión, pómulos, mentón y
/// orejas.
// Firma de dibujo: malla, anclaje y parámetros de la cara van explícitos.
#[allow(clippy::too_many_arguments)]
fn face_features(
    mesh: &mut Mesh3,
    head: Vec3,
    h: f32,
    jaw: f32,
    skin: Color,
    hair: Color,
    p: &FaceParams,
    segments: usize,
) {
    let surface =
        |y: f32, z: f32, forward: f32| head_surface(head, h, jaw, y, z, forward, segments);
    // Parche que sigue la cara: las esquinas se proyectan una por una, así
    // ninguna queda escondida detrás de la faceta del cráneo.
    let patch =
        |mesh: &mut Mesh3, y0: f32, y1: f32, z0: f32, z1: f32, forward: f32, color: Color| {
            let (y0, y1) = (y0.min(y1), y0.max(y1));
            let (z0, z1) = (z0.min(z1), z0.max(z1));
            quad(
                mesh,
                surface(y0, z0, forward),
                surface(y1, z0, forward),
                surface(y1, z1, forward),
                surface(y0, z1, forward),
                color,
            );
        };
    // Franja entre dos columnas con borde inferior y superior propios en cada
    // una: sirve para labios y cejas inclinadas.
    let strip = |mesh: &mut Mesh3,
                 y0: f32,
                 y1: f32,
                 bottom: (f32, f32),
                 top: (f32, f32),
                 forward: f32,
                 color: Color| {
        quad(
            mesh,
            surface(y0, bottom.0, forward),
            surface(y1, bottom.1, forward),
            surface(y1, top.1, forward),
            surface(y0, top.0, forward),
            color,
        );
    };

    let eye_z = -0.010 * h;
    let sclera = Color::rgb(244, 242, 238);
    let socket = skin.shade(0.80);
    let lid = skin.shade(0.88);
    let lip = skin.lerp(Color::rgb(198, 116, 104), 0.24);

    for side in [-1.0f32, 1.0] {
        let y = side * p.eye_spacing;
        let w = p.eye_width;
        // La asimetría abre un ojo un poco más que el otro, siempre la misma
        // en cada jugador.
        let ht = p.eye_height * (1.0 + side * 0.08 * p.asymmetry);
        // Parpadeo: el ojo se cierra sin cambiar la cantidad de parches (el
        // mismo presupuesto de triángulos), encogiendo el alto y llevando los
        // colores al del párpado.
        let open = (1.0 - p.blink).clamp(0.0, 1.0);
        let slit = 0.10 * (1.0 - open);
        // Cuenca: mancha más oscura que hunde el ojo.
        patch(
            mesh,
            y - w * 1.5,
            y + w * 1.5,
            eye_z - ht * 1.9,
            eye_z + ht * 2.0,
            0.0006,
            socket,
        );
        // Esclerótica.
        patch(
            mesh,
            y - w,
            y + w,
            eye_z - ht * (0.65 * open + slit),
            eye_z + ht * (0.75 * open + slit),
            0.0012,
            sclera.lerp(lid, p.blink),
        );
        // Iris, pupila y brillo: la mirada.
        patch(
            mesh,
            y - w * 0.48,
            y + w * 0.48,
            eye_z - ht * 0.55 * open,
            eye_z + ht * 0.65 * open,
            0.0018,
            p.iris.lerp(lid, p.blink),
        );
        patch(
            mesh,
            y - w * 0.20,
            y + w * 0.20,
            eye_z - ht * 0.30 * open,
            eye_z + ht * 0.40 * open,
            0.0024,
            Color::rgb(14, 11, 9).lerp(lid, p.blink),
        );
        patch(
            mesh,
            y - w * 0.34,
            y - w * 0.06,
            eye_z + ht * 0.22 * open,
            eye_z + ht * 0.52 * open,
            0.0030,
            Color::rgb(250, 250, 250).lerp(lid, p.blink),
        );
        // Pestañas: línea oscura sobre la esclerótica que define el ojo a
        // cualquier distancia.
        patch(
            mesh,
            y - w * 1.0,
            y + w * 1.0,
            eye_z + ht * 0.62,
            eye_z + ht * 0.95,
            0.0022,
            Color::rgb(28, 20, 16),
        );
        // Párpado superior y ojera.
        patch(
            mesh,
            y - w * 1.02,
            y + w * 1.02,
            eye_z + ht * (0.95 - p.blink * 1.15),
            eye_z + ht * 1.55,
            0.0014,
            lid,
        );
        // Pliegue del párpado: la línea suave de la cuenca arriba del ojo.
        patch(
            mesh,
            y - w * 0.9,
            y + w * 0.9,
            eye_z + ht * 1.55,
            eye_z + ht * 1.85,
            0.0010,
            skin.shade(0.87),
        );
        patch(
            mesh,
            y - w * 0.9,
            y + w * 0.9,
            eye_z - ht * 1.45,
            eye_z - ht * 0.7,
            0.0014,
            skin.shade(0.92),
        );
        // Párpado inferior: línea fina que cierra el ojo por abajo.
        patch(
            mesh,
            y - w * 0.95,
            y + w * 0.95,
            eye_z - ht * 0.74,
            eye_z - ht * 0.54,
            0.0013,
            lid.shade(0.94),
        );
        // Párpado caído: con cansancio el superior baja sobre el iris.
        let droop = (1.0 - p.expression.eye_open()).max(0.0);
        if droop > 0.05 {
            patch(
                mesh,
                y - w,
                y + w,
                eye_z + ht * 0.55,
                eye_z + ht * (0.75 + droop * 0.40),
                0.0026,
                lid,
            );
        }
        // Pestañas del ángulo externo: dos hebras cortas que abren la mirada.
        let lash = Color::rgb(24, 18, 14);
        let lash_y = y + side * w * 0.85;
        patch(
            mesh,
            lash_y,
            lash_y + side * w * 0.45,
            eye_z + ht * 0.55,
            eye_z + ht * 0.95,
            0.0021,
            lash,
        );
        patch(
            mesh,
            lash_y + side * w * 0.10,
            lash_y + side * w * 0.40,
            eye_z + ht * 0.95,
            eye_z + ht * 1.25,
            0.0018,
            lash.shade(0.9),
        );
        // Ceja inclinada: arranca cerca del entrecejo y sube hacia la sien.
        // El grosor no es parejo: la punta interna (gesto) es la más gruesa y
        // se afina hacia fuera.
        let brow_z = eye_z + ht * 2.5;
        let tilt = (p.brow_tilt + side * 0.25 * p.asymmetry) * h * 0.003;
        let inner_y = y - side * w * 0.5;
        let outer_y = y + side * w * 1.3;
        let inner_z = brow_z - tilt;
        let outer_z = brow_z + tilt;
        let inner_thick = p.brow_thickness * 1.25;
        let outer_thick = p.brow_thickness * 0.60;
        let brow_color = hair.shade(0.86);
        if inner_y <= outer_y {
            strip(
                mesh,
                inner_y,
                outer_y,
                (inner_z - inner_thick, outer_z - outer_thick),
                (inner_z + inner_thick * 0.8, outer_z + outer_thick * 0.8),
                0.0014,
                brow_color,
            );
        } else {
            strip(
                mesh,
                outer_y,
                inner_y,
                (outer_z - outer_thick, inner_z - inner_thick),
                (outer_z + outer_thick * 0.8, inner_z + inner_thick * 0.8),
                0.0014,
                brow_color,
            );
        }
    }

    // Arrugas de expresión: entrecejo fruncido tras el error, frente
    // levantada en el gol, ojeras marcadas por el cansancio. Son parches
    // finos: cero triángulos de más, sólo cambia dónde se pintan.
    let ht = p.eye_height;
    match p.expression {
        Expression::Error => {
            // Surco vertical del entrecejo.
            patch(
                mesh,
                -0.005 * h,
                0.005 * h,
                eye_z + ht * 2.7,
                eye_z + ht * 3.7,
                0.0010,
                skin.shade(0.78),
            );
            for side in [-1.0f32, 1.0] {
                patch(
                    mesh,
                    side * 0.006 * h,
                    side * 0.030 * h,
                    eye_z + ht * 2.2,
                    eye_z + ht * 2.5,
                    0.0008,
                    skin.shade(0.86),
                );
            }
        }
        Expression::Goal => {
            // Frente levantada: dos líneas horizontales.
            patch(
                mesh,
                -0.030 * h,
                0.030 * h,
                eye_z + ht * 3.2,
                eye_z + ht * 3.45,
                0.0008,
                skin.shade(0.88),
            );
            patch(
                mesh,
                -0.026 * h,
                0.026 * h,
                eye_z + ht * 3.7,
                eye_z + ht * 3.85,
                0.0008,
                skin.shade(0.91),
            );
            // Patas de gallo al costado del ojo.
            for side in [-1.0f32, 1.0] {
                patch(
                    mesh,
                    side * 0.052 * h,
                    side * 0.062 * h,
                    eye_z - ht * 0.2,
                    eye_z + ht * 0.6,
                    0.0008,
                    skin.shade(0.86),
                );
            }
        }
        Expression::Tired => {
            // Ojera profunda bajo cada ojo.
            for side in [-1.0f32, 1.0] {
                patch(
                    mesh,
                    side * 0.020 * h,
                    side * 0.040 * h,
                    eye_z - ht * 1.9,
                    eye_z - ht * 1.1,
                    0.0006,
                    skin.shade(0.82),
                );
            }
        }
        Expression::Neutral => {}
    }

    // Pómulos: luz arriba y sombra abajo en vez de bultos que se hunden.
    for side in [-1.0f32, 1.0] {
        let y = side * 0.050 * h;
        patch(
            mesh,
            y - 0.015 * h,
            y + 0.015 * h,
            -0.038 * h,
            -0.024 * h,
            0.0006,
            skin.shade(1.04),
        );
        patch(
            mesh,
            y - 0.013 * h,
            y + 0.013 * h,
            -0.054 * h,
            -0.040 * h,
            0.0006,
            skin.shade(0.93),
        );
    }

    // Nariz: dorso largo desde el entrecejo, punta que sobresale y fosas.
    let bridge = surface(0.0, 0.012 * h, 0.0015);
    let mid = surface(0.0, -0.012 * h, 0.006);
    let tip = surface(0.0, -0.030 * h, p.nose_protrusion);
    let left = surface(-p.nose_width, -0.031 * h, 0.0015);
    let right = surface(p.nose_width, -0.031 * h, 0.0015);
    let nose = skin.shade(0.98);
    triangle(mesh, bridge, left, mid, nose.shade(0.94));
    triangle(mesh, bridge, mid, right, nose.shade(0.94));
    triangle(mesh, left, tip, mid, nose);
    triangle(mesh, mid, tip, right, nose);
    triangle(mesh, left, right, tip, nose.shade(0.86));
    for side in [-1.0f32, 1.0] {
        let wing = surface(side * p.nose_width * 0.85, -0.032 * h, 0.0025);
        let inner = surface(side * p.nose_width * 0.25, -0.033 * h, 0.0055);
        triangle(
            mesh,
            wing,
            inner,
            tip + Vec3::new(0.0, 0.0, -0.0035 * h),
            skin.shade(0.62),
        );
    }

    // Boca: interior (si la expresión la abre), labios con expresión y línea
    // de cierre.
    let mouth_z = -0.060 * h;
    let w = p.mouth_width;
    let curve = p.mouth_curve * h * 0.0045;
    let corner_z = mouth_z + curve;
    let lip_height = 0.0045 * h;
    let open = p.expression.mouth_open();
    if open > 0.05 {
        let half = lip_height * (0.25 + open * 1.35);
        let inner = Color::rgb(96, 34, 34);
        for (y0, y1) in [(-w * 0.85, 0.0f32), (0.0, w * 0.85)] {
            strip(
                mesh,
                y0,
                y1,
                (mouth_z - half, corner_z - half * 0.55),
                (mouth_z + half, corner_z + half * 0.55),
                0.0012,
                inner,
            );
        }
        if p.expression == Expression::Goal {
            // Dientes: banda clara en el borde superior de la boca abierta.
            patch(
                mesh,
                -w * 0.62,
                w * 0.62,
                mouth_z + half * 0.30,
                mouth_z + half * 0.78,
                0.0016,
                Color::rgb(238, 232, 220),
            );
        }
    }
    for (y0, y1, z0, z1) in [(-w, 0.0f32, corner_z, mouth_z), (0.0, w, mouth_z, corner_z)] {
        strip(
            mesh,
            y0,
            y1,
            (z0 + 0.0008 * h, z1 + 0.0008 * h),
            (z0 + lip_height, z1 + lip_height * 0.8),
            0.0014,
            lip.shade(0.95),
        );
        strip(
            mesh,
            y0,
            y1,
            (z0 - lip_height * 1.1, z1 - lip_height * 1.1),
            (z0 - 0.0008 * h, z1 - 0.0008 * h),
            0.0014,
            lip,
        );
        strip(
            mesh,
            y0,
            y1,
            (z0 - 0.0008 * h, z1 - 0.0008 * h),
            (z0 + 0.0008 * h, z1 + 0.0008 * h),
            0.0020,
            skin.shade(0.55),
        );
    }
    // Surcos nasogenianos: la sonrisa y el gesto de error los marcan.
    if matches!(p.expression, Expression::Goal | Expression::Error) {
        let shade = if p.expression == Expression::Goal {
            0.88
        } else {
            0.84
        };
        for side in [-1.0f32, 1.0] {
            patch(
                mesh,
                side * 0.016 * h,
                side * 0.024 * h,
                -0.040 * h,
                -0.058 * h,
                0.0008,
                skin.shade(shade),
            );
        }
    }
    // Filtrum y mentón.
    patch(
        mesh,
        -0.0035 * h,
        0.0035 * h,
        mouth_z + 0.008 * h,
        mouth_z + 0.016 * h,
        0.0008,
        skin.shade(0.92),
    );
    patch(
        mesh,
        -0.013 * h,
        0.013 * h,
        -0.096 * h,
        -0.084 * h,
        0.0006,
        skin.shade(1.03),
    );

    // Orejas.
    for side in [-1.0f32, 1.0] {
        let size = p.ear_size;
        mesh.extend_translated(
            &Mesh3::sphere(1.0, 2, 4, skin.shade(0.96)).scaled(Vec3::new(
                0.008 * h * size,
                0.006 * h * size,
                0.018 * h * size,
            )),
            head + Vec3::new(-0.010 * h, side * 0.080 * h, -0.004 * h),
        );
        let ear = head + Vec3::new(-0.004 * h, side * 0.083 * h, -0.004 * h);
        let top = ear + Vec3::new(0.0, 0.0, 0.010 * h);
        let bottom = ear + Vec3::new(0.0, 0.0, -0.008 * h);
        let inner = ear + Vec3::new(-0.006 * h, 0.0, 0.0);
        if side > 0.0 {
            triangle(mesh, top, bottom, inner, skin.shade(0.80));
        } else {
            triangle(mesh, top, inner, bottom, skin.shade(0.80));
        }
    }
}

/// Rasgos finos de primer plano: la segunda capa de la cara, la que sólo se
/// distingue a distancia de retrato.
///
/// [`face_features`] dibuja lo grueso con parches de dos triángulos. Acá se
/// suma, sobre el mismo cráneo facetado, una capa de rasgos a escala legible:
/// ojos redondeados con esclerótica, anillo del iris, iris y pupila, párpados
/// con espesor, fosas nasales con alas, labios con arco de cupido, concha de la
/// oreja y sombras suaves de pómulo, mandíbula y mentón. La línea de pelo la
/// dibuja el casco de [`hair_volume`], que en close-up suma anillos.
///
/// Orden de profundidad: cada capa lleva un `forward` mayor que la que debe
/// tapar (cuenca < esclerótica < anillo < iris < pupila < brillo). Ese orden es
/// lo que evita el ojo saliente y el polígono invertido.
fn face_closeup_details(
    mesh: &mut Mesh3,
    head: Vec3,
    h: f32,
    jaw: f32,
    skin: Color,
    p: &FaceParams,
    segments: usize,
) {
    let surface =
        |y: f32, z: f32, forward: f32| head_surface(head, h, jaw, y, z, forward, segments);
    // Columnas de un parche: la cara es convexa, así que el interior de un
    // cuadrilátero ancho es una cuerda por debajo de la superficie y el cráneo
    // lo tapa a parches (manchas). Partirlo en columnas angostas reduce esa
    // flecha con el cuadrado del ancho.
    let columns = |width: f32| ((width / (0.006 * h)).ceil() as usize).clamp(1, 10);
    // Parche rectangular que sigue la cara, con las esquinas proyectadas una
    // por una y el tono variando apenas entre columnas (sombreado suave).
    let patch =
        |mesh: &mut Mesh3, y0: f32, y1: f32, z0: f32, z1: f32, forward: f32, color: Color| {
            let (ya, yb) = (y0.min(y1), y0.max(y1));
            let (za, zb) = (z0.min(z1), z0.max(z1));
            let count = columns(yb - ya);
            for index in 0..count {
                let t0 = index as f32 / count as f32;
                let t1 = (index + 1) as f32 / count as f32;
                let left = ya + (yb - ya) * t0;
                let right = ya + (yb - ya) * t1;
                let shade = 1.0 + 0.02 * ((t0 + t1) * 0.5 - 0.5);
                quad(
                    mesh,
                    surface(left, za, forward),
                    surface(right, za, forward),
                    surface(right, zb, forward),
                    surface(left, zb, forward),
                    color.shade(shade),
                );
            }
        };
    // Franja entre dos columnas con borde inferior y superior propios en cada
    // una. Ordena las columnas para que el cuadrilátero nunca quede invertido
    // (lado negativo) y la parte en tramos angostos como el parche.
    let strip = |mesh: &mut Mesh3,
                 y0: f32,
                 y1: f32,
                 bottom: (f32, f32),
                 top: (f32, f32),
                 forward: f32,
                 color: Color| {
        let (ya, yb, ba, bb, ta, tb) = if y0 <= y1 {
            (y0, y1, bottom.0, bottom.1, top.0, top.1)
        } else {
            (y1, y0, bottom.1, bottom.0, top.1, top.0)
        };
        let count = columns(yb - ya);
        for index in 0..count {
            let t0 = index as f32 / count as f32;
            let t1 = (index + 1) as f32 / count as f32;
            let left = ya + (yb - ya) * t0;
            let right = ya + (yb - ya) * t1;
            quad(
                mesh,
                surface(left, ba + (bb - ba) * t0, forward),
                surface(right, ba + (bb - ba) * t1, forward),
                surface(right, ta + (tb - ta) * t1, forward),
                surface(left, ta + (tb - ta) * t0, forward),
                color,
            );
        }
    };
    // Disco elíptico facetado (iris, pupila, fosa): columnas cuyo alto sigue la
    // elipse, así un ojo redondo no queda como un rectángulo.
    let disc = |mesh: &mut Mesh3,
                center: (f32, f32),
                radius: (f32, f32),
                forward: f32,
                color: Color,
                steps: usize| {
        let steps = steps.max(2);
        let half = |f: f32| radius.1 * (1.0 - f * f).max(0.0).sqrt();
        for index in 0..steps {
            let f0 = -1.0 + 2.0 * index as f32 / steps as f32;
            let f1 = -1.0 + 2.0 * (index + 1) as f32 / steps as f32;
            strip(
                mesh,
                center.0 + radius.0 * f0,
                center.0 + radius.0 * f1,
                (center.1 - half(f0), center.1 - half(f1)),
                (center.1 + half(f0), center.1 + half(f1)),
                forward,
                color,
            );
        }
    };

    let eye_z = -0.010 * h;
    let lid = skin.shade(0.88);
    let lip = skin.lerp(Color::rgb(198, 116, 104), 0.34);
    let open = (1.0 - p.blink).clamp(0.0, 1.0);
    // Con el ojo cerrado los rasgos se tiñen de párpado en vez de desaparecer:
    // el parpadeo no cambia la cantidad de triángulos.
    let lid_of = |color: Color| color.lerp(lid, p.blink);

    // --- Ojos ---
    // Se redibuja el ojo completo por encima del de `face_features` (que queda
    // tapado por profundidad): así esclerótica, iris y pupila tienen forma
    // redondeada y los párpados espesor visible.
    for side in [-1.0f32, 1.0] {
        let y = side * p.eye_spacing;
        let w = p.eye_width;
        let ht = p.eye_height * (1.0 + side * 0.08 * p.asymmetry);
        // Contorno del ojo abierto: óvalo ancho, más plano abajo.
        let top = |f: f32| eye_z + ht * (0.95 - 0.30 * f * f) * open;
        // Párpado superior con espesor: arranca por encima de la línea de
        // pestañas que ya dibujó `face_features`, nunca encima del ojo.
        for index in 0..3 {
            let f0 = -1.0 + 2.0 * index as f32 / 3.0;
            let f1 = -1.0 + 2.0 * (index + 1) as f32 / 3.0;
            let thick = |f: f32| ht * (0.42 + 0.20 * (1.0 - f.abs()));
            strip(
                mesh,
                y + f0 * w,
                y + f1 * w,
                (top(f0), top(f1)),
                (top(f0) + thick(f0), top(f1) + thick(f1)),
                0.0016,
                lid_of(lid),
            );
        }
        // Párpado inferior: bolsa fina debajo del ojo.
        for index in 0..2 {
            let f0 = if index == 0 { -1.0 } else { 0.0 };
            let f1 = if index == 0 { 0.0 } else { 1.0 };
            let bottom = |f: f32| eye_z - ht * (0.70 + 0.10 * (1.0 - f * f)) * open;
            strip(
                mesh,
                y + f0 * w,
                y + f1 * w,
                (bottom(f0) - ht * 0.24, bottom(f1) - ht * 0.24),
                (bottom(f0), bottom(f1)),
                0.0014,
                lid_of(lid.shade(0.97)),
            );
        }
        // Anillo límbico y luz baja del iris: van detrás del iris que ya está
        // dibujado, así sólo asoma el contorno.
        disc(
            mesh,
            (y, eye_z),
            (w * 0.56, ht * 0.72 * open),
            0.0016,
            lid_of(p.iris.shade(0.45)),
            3,
        );
        disc(
            mesh,
            (y, eye_z - ht * 0.25 * open),
            (w * 0.36, ht * 0.18 * open),
            0.0020,
            lid_of(p.iris.lerp(Color::rgb(190, 176, 140), 0.30)),
            2,
        );
    }

    // --- Nariz ---
    let nose_w = p.nose_width;
    // Dorso iluminado: más cerca de la cámara abajo, donde la nariz sobresale.
    patch(
        mesh,
        -nose_w * 0.22,
        nose_w * 0.22,
        -0.004 * h,
        0.012 * h,
        0.0025,
        skin.shade(1.04),
    );
    patch(
        mesh,
        -nose_w * 0.28,
        nose_w * 0.28,
        -0.024 * h,
        -0.004 * h,
        0.0060,
        skin.shade(1.06),
    );
    for side in [-1.0f32, 1.0] {
        // Fosa nasal: óvalo oscuro debajo de la punta.
        disc(
            mesh,
            (side * nose_w * 0.40, -0.0345 * h),
            (nose_w * 0.22, 0.0028 * h),
            0.0068,
            skin.shade(0.40),
            3,
        );
        // Ala: luz arriba y sombra en el pliegue alar.
        patch(
            mesh,
            side * nose_w * 0.62,
            side * nose_w * 0.95,
            -0.033 * h,
            -0.027 * h,
            0.0046,
            skin.shade(0.99),
        );
        strip(
            mesh,
            side * nose_w * 0.60,
            side * nose_w * 0.98,
            (-0.039 * h, -0.034 * h),
            (-0.033 * h, -0.028 * h),
            0.0052,
            skin.shade(0.82),
        );
    }
    // Tabique y base de la nariz.
    patch(
        mesh,
        -nose_w * 0.14,
        nose_w * 0.14,
        -0.0375 * h,
        -0.031 * h,
        0.0072,
        skin.shade(0.62),
    );
    patch(
        mesh,
        -nose_w,
        nose_w,
        -0.043 * h,
        -0.040 * h,
        0.0035,
        skin.shade(0.84),
    );

    // --- Boca ---
    let mouth_z = -0.060 * h;
    let mw = p.mouth_width;
    let curve = p.mouth_curve * h * 0.0045;
    let line = |f: f32| mouth_z + curve * f * f;
    let lip_h = 0.0045 * h;
    for index in 0..4 {
        let f0 = -1.0 + 2.0 * index as f32 / 4.0;
        let f1 = -1.0 + 2.0 * (index + 1) as f32 / 4.0;
        // Labio superior: el centro sube (arco de cupido) y los extremos bajan.
        let upper0 = line(f0) + lip_h * (0.70 + 0.30 * (1.0 - f0.abs()));
        let upper1 = line(f1) + lip_h * (0.70 + 0.30 * (1.0 - f1.abs()));
        strip(mesh, f0 * mw, f1 * mw, (line(f0), line(f1)), (upper0, upper1), 0.0030, lip.shade(0.92));
        // Labio inferior: más lleno en el centro.
        let lower0 = line(f0) - lip_h * (0.80 + 0.50 * (1.0 - f0.abs()));
        let lower1 = line(f1) - lip_h * (0.80 + 0.50 * (1.0 - f1.abs()));
        strip(mesh, f0 * mw, f1 * mw, (lower0, lower1), (line(f0), line(f1)), 0.0030, lip.shade(1.04));
        // Línea de cierre de la boca.
        strip(
            mesh,
            f0 * mw,
            f1 * mw,
            (line(f0) - 0.0007 * h, line(f1) - 0.0007 * h),
            (line(f0) + 0.0007 * h, line(f1) + 0.0007 * h),
            0.0036,
            skin.shade(0.50),
        );
    }
    // Brillito del labio inferior y sombras de las comisuras.
    disc(
        mesh,
        (0.0, line(0.0) - lip_h * 0.55),
        (mw * 0.30, lip_h * 0.22),
        0.0038,
        lip.shade(1.16),
        3,
    );
    for side in [-1.0f32, 1.0] {
        patch(
            mesh,
            side * mw * 0.94,
            side * mw * 1.08,
            line(1.0) - lip_h * 0.45,
            line(1.0) + lip_h * 0.35,
            0.0032,
            skin.shade(0.60),
        );
    }

    // --- Pómulos, sien, ojeras, mandíbula y mentón ---
    for side in [-1.0f32, 1.0] {
        let y = side * 0.050 * h;
        // Luz del pómulo y hueco debajo, sin bultos que se hunden y con
        // contraste bajo: un escalón de tono se ve como un rectángulo.
        patch(
            mesh,
            y - 0.018 * h,
            y + 0.018 * h,
            -0.030 * h,
            -0.018 * h,
            0.0014,
            skin.shade(1.012),
        );
        patch(
            mesh,
            y - 0.014 * h,
            y + 0.014 * h,
            -0.050 * h,
            -0.034 * h,
            0.0012,
            skin.shade(0.985),
        );
        // Ojera suave justo debajo del ojo.
        patch(
            mesh,
            y - 0.012 * h,
            y + 0.012 * h,
            -0.026 * h,
            -0.018 * h,
            0.0010,
            skin.shade(0.965),
        );
        // Mandíbula: sombra que sigue el borde inferior del cráneo desde la
        // oreja al mentón.
        for (t0, t1, edge) in
            [(0.0f32, 0.35, -0.058f32), (0.35, 0.7, -0.078), (0.7, 1.0, -0.094)]
        {
            let y0 = side * (0.064 - 0.048 * t0) * h;
            let y1 = side * (0.064 - 0.048 * t1) * h;
            patch(
                mesh,
                y0,
                y1,
                edge * h,
                (edge + 0.007) * h,
                0.0012,
                skin.shade(0.98),
            );
        }
    }
    // Mentón con su surco.
    patch(
        mesh,
        -0.012 * h,
        0.012 * h,
        -0.092 * h,
        -0.082 * h,
        0.0014,
        skin.shade(1.012),
    );
    patch(
        mesh,
        -0.014 * h,
        0.014 * h,
        -0.070 * h,
        -0.064 * h,
        0.0010,
        skin.shade(0.98),
    );

    // --- Orejas: concha, hélice y trago ---
    // Esferas chatas en vez de parches: la oreja mira de costado y un parche
    // frontal quedaría de canto (polígono invertido).
    for side in [-1.0f32, 1.0] {
        let size = p.ear_size;
        // Concha: cuenco interno más oscuro.
        mesh.extend_translated(
            &Mesh3::sphere(1.0, 2, 4, skin.shade(0.78)).scaled(Vec3::new(
                0.006 * h * size,
                0.004 * h * size,
                0.011 * h * size,
            )),
            head + Vec3::new(-0.006 * h, side * 0.084 * h, -0.004 * h),
        );
        // Hélice: borde del pabellón, un anillo fino más claro por detrás.
        mesh.extend_translated(
            &Mesh3::sphere(1.0, 2, 4, skin.shade(1.02)).scaled(Vec3::new(
                0.004 * h * size,
                0.003 * h * size,
                0.014 * h * size,
            )),
            head + Vec3::new(-0.011 * h, side * 0.079 * h, -0.002 * h),
        );
        // Trago: bulto delante del conducto auditivo.
        mesh.extend_translated(
            &Mesh3::sphere(1.0, 2, 3, skin.shade(0.94)).scaled(Vec3::new(
                0.004 * h * size,
                0.004 * h * size,
                0.005 * h * size,
            )),
            head + Vec3::new(-0.004 * h, side * 0.082 * h, -0.008 * h),
        );
    }
}

/// Casco corto parejo: la base de varios peinados (corto, moño, trenzas,
/// rapado parcial).
fn short_cap(head: Vec3, h: f32) -> Vec<Ring> {
    vec![
        Ring::vertical(
            head + Vec3::new(-0.026 * h, 0.0, 0.006 * h),
            0.062 * h,
            0.088 * h,
        ),
        Ring::vertical(
            head + Vec3::new(-0.006 * h, 0.0, 0.048 * h),
            0.086 * h,
            0.083 * h,
        ),
        Ring::vertical(
            head + Vec3::new(-0.010 * h, 0.0, 0.088 * h),
            0.058 * h,
            0.061 * h,
        ),
        Ring::vertical(
            head + Vec3::new(-0.014 * h, 0.0, 0.110 * h),
            0.022 * h,
            0.026 * h,
        ),
    ]
}

/// Volumen de pelo según el peinado.
///
/// El anillo base va corrido hacia atrás: en la frente queda escondido dentro
/// del cráneo, pero a los costados y en la nuca sobresale y dibuja la línea de
/// pelo con espesor real, en vez de un casco flotante sobre la coronilla.
fn hair_volume(mesh: &mut Mesh3, head: Vec3, h: f32, build: &PlayerBuild, detail: PlayerDetail) {
    let hair = build.hair;
    let high = detail.is_high();
    let closeup = detail.is_closeup();
    let mut rings: Vec<Ring> = Vec::new();
    match build.hair_style {
        6 => return, // pelado
        2 => {
            // Rapado: casco fino y pegado, con la línea de pelo baja.
            rings.push(Ring::vertical(
                head + Vec3::new(-0.024 * h, 0.0, 0.008 * h),
                0.060 * h,
                0.086 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.0, 0.052 * h),
                0.084 * h,
                0.081 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.008 * h, 0.0, 0.086 * h),
                0.056 * h,
                0.059 * h,
            ));
        }
        1 => {
            // Alto con volumen: mechones que se levantan en la coronilla.
            rings.push(Ring::vertical(
                head + Vec3::new(-0.026 * h, 0.0, 0.006 * h),
                0.062 * h,
                0.088 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.0, 0.050 * h),
                0.088 * h,
                0.084 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.010 * h, 0.0, 0.100 * h),
                0.066 * h,
                0.070 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.016 * h, 0.0, 0.126 * h),
                0.028 * h,
                0.032 * h,
            ));
        }
        3 => {
            // Largo atrás: baja por la nuca hasta el cuello.
            rings.push(Ring::vertical(
                head + Vec3::new(-0.034 * h, 0.0, -0.050 * h),
                0.058 * h,
                0.070 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.030 * h, 0.0, -0.012 * h),
                0.068 * h,
                0.080 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.008 * h, 0.0, 0.044 * h),
                0.088 * h,
                0.084 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.014 * h, 0.0, 0.086 * h),
                0.070 * h,
                0.072 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.020 * h, 0.0, 0.108 * h),
                0.034 * h,
                0.040 * h,
            ));
        }
        4 => {
            // Raya al costado: el casco se corre de un lado.
            rings.push(Ring::vertical(
                head + Vec3::new(-0.026 * h, 0.004 * h, 0.006 * h),
                0.062 * h,
                0.088 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.004 * h, 0.006 * h, 0.050 * h),
                0.086 * h,
                0.083 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.008 * h, 0.010 * h, 0.094 * h),
                0.062 * h,
                0.066 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.012 * h, 0.014 * h, 0.112 * h),
                0.026 * h,
                0.030 * h,
            ));
        }
        5 => {
            // Afro: volumen parejo alrededor.
            rings.push(Ring::vertical(
                head + Vec3::new(-0.028 * h, 0.0, 0.004 * h),
                0.066 * h,
                0.092 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.010 * h, 0.0, 0.054 * h),
                0.098 * h,
                0.095 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.014 * h, 0.0, 0.104 * h),
                0.082 * h,
                0.086 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.018 * h, 0.0, 0.138 * h),
                0.036 * h,
                0.040 * h,
            ));
        }
        7 => {
            // Rodete: casco corto con un moño atrás.
            rings.push(Ring::vertical(
                head + Vec3::new(-0.026 * h, 0.0, 0.006 * h),
                0.062 * h,
                0.088 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.0, 0.050 * h),
                0.086 * h,
                0.083 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.010 * h, 0.0, 0.092 * h),
                0.058 * h,
                0.061 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.036 * h, 0.0, 0.098 * h),
                0.018 * h,
                0.016 * h,
            ));
        }
        8 => {
            // Rapado parcial: casco fino y pegado a los costados; el parche de
            // arriba se agrega después del loft.
            rings.push(Ring::vertical(
                head + Vec3::new(-0.024 * h, 0.0, 0.008 * h),
                0.060 * h,
                0.086 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.0, 0.052 * h),
                0.084 * h,
                0.081 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.008 * h, 0.0, 0.086 * h),
                0.056 * h,
                0.059 * h,
            ));
        }
        9 => {
            // Moño: casco corto y el rodete se agrega atrás.
            rings.extend(short_cap(head, h));
        }
        10 => {
            // Trenzas cortas: casco corto y las trenzas caen de la nuca.
            rings.extend(short_cap(head, h));
        }
        11 => {
            // Tupé: el volumen se inclina adelante sobre la frente.
            rings.push(Ring::vertical(
                head + Vec3::new(-0.026 * h, 0.0, 0.006 * h),
                0.062 * h,
                0.088 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.004 * h, 0.0, 0.052 * h),
                0.084 * h,
                0.080 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(0.020 * h, 0.0, 0.094 * h),
                0.056 * h,
                0.058 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(0.046 * h, 0.0, 0.116 * h),
                0.024 * h,
                0.026 * h,
            ));
        }
        _ => {
            // Corto parejo.
            rings.extend(short_cap(head, h));
        }
    }
    if high {
        // Un anillo intermedio en la línea de pelo redondea la silueta.
        if rings.len() >= 2 {
            let a = rings[0];
            let b = rings[1];
            rings.insert(
                1,
                Ring {
                    center: (a.center + b.center) * 0.5 + Vec3::new(-0.002 * h, 0.0, 0.0),
                    u: a.u,
                    v: a.v,
                    ru: (a.ru + b.ru) * 0.5 * 1.02,
                    rv: (a.rv + b.rv) * 0.5 * 1.02,
                },
            );
        }
    }
    if closeup {
        // Primer plano: se subdividen los anillos y se abomba cada tramo. El
        // casco deja de tener facetas horizontales y gana el volumen irregular
        // de los mechones en vez de una calota lisa pegada al cráneo.
        let mut dense: Vec<Ring> = Vec::with_capacity(rings.len() * 3);
        for (pair_index, pair) in rings.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            dense.push(a);
            for step in 1..3 {
                let t = step as f32 / 3.0;
                // El primer tramo es la línea de pelo, escondida dentro del
                // cráneo en la frente: ahí no se abomba o el pelo asomaría
                // como motas oscuras sobre la piel.
                let bulge = if pair_index == 0 {
                    1.0
                } else {
                    1.0 + 0.02 * (std::f32::consts::PI * t).sin()
                };
                dense.push(Ring {
                    center: a.center + (b.center - a.center) * t,
                    u: a.u,
                    v: a.v,
                    ru: (a.ru + (b.ru - a.ru) * t) * bulge,
                    rv: (a.rv + (b.rv - a.rv) * t) * bulge,
                });
            }
        }
        if let Some(last) = rings.last() {
            dense.push(*last);
        }
        if dense.len() >= 2 {
            rings = dense;
        }
    }
    // El pelo acompaña la forma real del cráneo (más profundo que ancho).
    for ring in &mut rings {
        ring.ru *= HEAD_DEPTH_SCALE;
        ring.rv *= HEAD_WIDTH_SCALE;
    }
    let last = rings.len().saturating_sub(1);
    mesh.extend(&loft(
        &rings,
        if closeup {
            12
        } else if high {
            8
        } else {
            6
        },
        |segment, band| {
            // Raíz oscura abajo y mechones más claros arriba: el degradé da
            // volumen sin geometría extra.
            let t = band as f32 / last.max(1) as f32;
            if closeup {
                // Variación por mechón: el pelo nunca es un plano de un solo
                // tono y es lo que rompe el efecto casco de cerca.
                let strand = ((segment * 3 + band * 5) % 4) as f32 / 3.0 - 0.5;
                hair.shade(0.86 + 0.18 * t + 0.07 * strand)
            } else {
                hair.shade(0.90 + 0.14 * t)
            }
        },
        None,
        Some(hair.shade(0.86)),
    ));
    // Piezas extra de los peinados que no son un simple casco. Sólo en el
    // nivel alto: a lo lejos se ven pocos píxeles de cabeza y el presupuesto
    // de la malla liviana manda.
    if high {
        match build.hair_style {
            8 => {
                // Parche de pelo arriba, corrido a un costado: el resto rapado.
                let tuft = [
                    Ring::vertical(
                        head + Vec3::new(-0.022 * h, 0.026 * h, 0.072 * h),
                        0.042 * h,
                        0.036 * h,
                    ),
                    Ring::vertical(
                        head + Vec3::new(-0.018 * h, 0.028 * h, 0.090 * h),
                        0.038 * h,
                        0.030 * h,
                    ),
                    Ring::vertical(
                        head + Vec3::new(-0.026 * h, 0.024 * h, 0.102 * h),
                        0.018 * h,
                        0.014 * h,
                    ),
                ];
                mesh.extend(&loft(
                    &tuft,
                    if high { 8 } else { 6 },
                    |_, band| hair.shade(1.04 - band as f32 * 0.06),
                    None,
                    Some(hair.shade(0.82)),
                ));
            }
            9 => {
                // Rodete: bola de pelo atrás del casco.
                let bun = [
                    Ring::vertical(
                        head + Vec3::new(-0.048 * h, 0.0, 0.070 * h),
                        0.020 * h,
                        0.018 * h,
                    ),
                    Ring::vertical(
                        head + Vec3::new(-0.056 * h, 0.0, 0.084 * h),
                        0.028 * h,
                        0.026 * h,
                    ),
                    Ring::vertical(
                        head + Vec3::new(-0.050 * h, 0.0, 0.098 * h),
                        0.016 * h,
                        0.015 * h,
                    ),
                ];
                mesh.extend(&loft(
                    &bun,
                    if high { 8 } else { 6 },
                    |_, _| hair.shade(0.94),
                    Some(hair.shade(0.84)),
                    Some(hair.shade(0.88)),
                ));
            }
            10 => {
                // Trenzas cortas: tres tubos gruesos que caen de la nuca.
                for side in [-1.0f32, 0.0, 1.0] {
                    let from = head + Vec3::new(-0.028 * h, side * 0.034 * h, -0.052 * h);
                    let to = head + Vec3::new(-0.040 * h, side * 0.046 * h, -0.118 * h);
                    mesh.extend(&Mesh3::tube(
                        from,
                        to,
                        0.011 * h,
                        0.006 * h,
                        4,
                        hair.shade(0.92),
                    ));
                    mesh.extend(&Mesh3::tube(
                        to,
                        to + Vec3::new(-0.006 * h, side * 0.006 * h, -0.022 * h),
                        0.006 * h,
                        0.003 * h,
                        3,
                        hair.shade(0.88),
                    ));
                }
            }
            _ => {}
        }
    }
    // Patillas: pelo corto delante de la oreja, del color del peinado.
    for side in [-1.0f32, 1.0] {
        mesh.extend_translated(
            &Mesh3::cuboid(Vec3::new(0.016 * h, 0.009 * h, 0.052 * h), hair.shade(0.93)),
            head + Vec3::new(-0.008 * h, side * 0.081 * h, 0.010 * h),
        );
    }
}

/// Barba con volumen real: una cáscara que rodea la mandíbula, corrida hacia
/// adelante para esconderse en la nuca y abrirse en la cara. Deja libres los
/// labios para que la boca se siga viendo.
fn beard_volume(
    mesh: &mut Mesh3,
    head: Vec3,
    h: f32,
    jaw: f32,
    hair: Color,
    build: &PlayerBuild,
    detail: PlayerDetail,
) {
    let beard = build.beard;
    // 0 sin barba y 1 incipiente (sólo la sombra que pinta el cráneo).
    if beard == 0 || beard == 1 {
        return;
    }
    let high = detail.is_high();
    let closeup = detail.is_closeup();
    let segments = if closeup {
        12
    } else if high {
        8
    } else {
        6
    };
    // Los anillos quedan siempre por debajo de la boca: la barba cubre el
    // mentón y la mandíbula y deja los labios a la vista. Cada estilo combina
    // una cáscara distinta con el bigote.
    let base_heights: &[f32] = match beard {
        // Bigote y perilla: cáscara corta sobre el mentón.
        3 => &[-0.106, -0.094, -0.080],
        // Bigote solo: sin cáscara.
        4 => &[],
        // Perilla: barba corta y angosta del mentón.
        5 => &[-0.108, -0.098, -0.086],
        // Candado: barba que sigue la mandíbula sin subir a las mejillas.
        6 => &[-0.108, -0.096, -0.082],
        _ if high => &[-0.108, -0.098, -0.088, -0.078],
        _ => &[-0.108, -0.092, -0.076],
    };
    // Primer plano: un anillo intermedio por tramo para que la barba sea una
    // cáscara curva y no tres discos apilados.
    let heights: Vec<f32> = if closeup && base_heights.len() >= 2 {
        let mut dense = Vec::with_capacity(base_heights.len() * 2);
        for pair in base_heights.windows(2) {
            dense.push(pair[0]);
            dense.push((pair[0] + pair[1]) * 0.5);
        }
        dense.push(*base_heights.last().unwrap_or(&-0.08));
        dense
    } else {
        base_heights.to_vec()
    };
    if !heights.is_empty() {
        let rings: Vec<Ring> = heights
            .iter()
            .map(|z| {
                let (depth, width) = head_profile_at(*z, jaw);
                // La perilla y el candado son más angostos que la barba plena.
                let narrow = if matches!(beard, 5 | 6) { 0.88 } else { 1.0 };
                Ring::vertical(
                    head + Vec3::new(0.008 * h, 0.0, z * h),
                    depth * h * 1.03 * HEAD_DEPTH_SCALE,
                    width * h * 1.06 * narrow * HEAD_WIDTH_SCALE,
                )
            })
            .collect();
        mesh.extend(&loft(
            &rings,
            segments,
            |segment, band| {
                if closeup {
                    // Mechones: variación por anillo y por lado, más oscura en
                    // la raíz y más clara en la punta.
                    let t = band as f32 / (rings.len() - 1).max(1) as f32;
                    let strand = ((segment * 5 + band * 3) % 4) as f32 / 3.0 - 0.5;
                    hair.shade(0.84 + 0.14 * t + 0.06 * strand)
                } else {
                    hair.shade(if band == 0 { 0.84 } else { 0.95 })
                }
            },
            None,
            Some(hair.shade(0.80)),
        ));
    }
    // Bigote sobre el labio superior (en la perilla pura no va).
    if beard != 5 {
        let moustache = head_surface(head, h, jaw, 0.0, -0.050 * h, 0.004, segments);
        // El bigote solo se dibuja más ancho y más bajo, como un bigote real.
        let half_width = if beard == 4 { 0.019 } else { 0.014 } * h;
        let drop = if beard == 4 { 0.004 } else { 0.003 } * h;
        quad(
            mesh,
            Vec3::new(moustache.x, moustache.y - half_width, moustache.z - drop),
            Vec3::new(moustache.x, moustache.y + half_width, moustache.z - drop),
            Vec3::new(
                moustache.x,
                moustache.y + half_width * 0.86,
                moustache.z + 0.005 * h,
            ),
            Vec3::new(
                moustache.x,
                moustache.y - half_width * 0.86,
                moustache.z + 0.005 * h,
            ),
            hair.shade(0.90),
        );
        if closeup {
            // Dos mitades con brillo distinto y una línea de sombra debajo:
            // de cerca el bigote deja de ser un rectángulo.
            for side in [-1.0f32, 1.0] {
                let inner = moustache.y + side * half_width * 0.08;
                let outer = moustache.y + side * half_width * 0.95;
                quad(
                    mesh,
                    Vec3::new(moustache.x, inner, moustache.z - drop * 0.7),
                    Vec3::new(moustache.x, outer, moustache.z - drop),
                    Vec3::new(moustache.x, outer * 0.98, moustache.z + 0.004 * h),
                    Vec3::new(moustache.x, inner, moustache.z + 0.0055 * h),
                    hair.shade(0.94).lerp(hair.shade(0.82), 0.35),
                );
            }
            quad(
                mesh,
                Vec3::new(
                    moustache.x + 0.0015 * h,
                    moustache.y - half_width * 0.80,
                    moustache.z - drop - 0.0015 * h,
                ),
                Vec3::new(
                    moustache.x + 0.0015 * h,
                    moustache.y + half_width * 0.80,
                    moustache.z - drop - 0.0015 * h,
                ),
                Vec3::new(
                    moustache.x + 0.0015 * h,
                    moustache.y + half_width * 0.80,
                    moustache.z - drop,
                ),
                Vec3::new(
                    moustache.x + 0.0015 * h,
                    moustache.y - half_width * 0.80,
                    moustache.z - drop,
                ),
                hair.shade(0.45),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_rig::{rig_for, GaitInput};
    use rb_sim::PlayerPose as SimPose;

    const SKIN: Color = Color::rgb(214, 164, 124);
    const DETAILS: [PlayerDetail; 2] = [PlayerDetail::Low, PlayerDetail::High];

    /// Amarillo clásico de árbitro: el color de presentación del motor.
    fn classic_referee_shirt() -> Color {
        crate::match_wire::render_color(rb_sim::kits::CLASSIC_REFEREE_YELLOW)
    }

    const POSES: [SimPose; 10] = [
        SimPose::Idle,
        SimPose::Jog,
        SimPose::Run,
        SimPose::Sprint,
        SimPose::Brake,
        SimPose::Turn,
        SimPose::Kick,
        SimPose::Header,
        SimPose::Slide,
        SimPose::Dive,
    ];

    fn bounds(mesh: &Mesh3) -> (Vec3, Vec3) {
        let mut min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for v in &mesh.vertices {
            min.x = min.x.min(v.x);
            min.y = min.y.min(v.y);
            min.z = min.z.min(v.z);
            max.x = max.x.max(v.x);
            max.y = max.y.max(v.y);
            max.z = max.z.max(v.z);
        }
        (min, max)
    }

    #[test]
    fn every_gait_pose_builds_a_valid_mesh() {
        for detail in DETAILS {
            for pose in POSES {
                for speed in [0.0f32, 1.2, 4.0, 7.5] {
                    for phase in [0.0f32, 1.3, 2.7, 4.1] {
                        let gait = GaitInput {
                            speed,
                            action: 0.9,
                            action_weight: 1.0,
                            dive_side: 0.8,
                            keeper: pose == SimPose::Dive,
                            phase,
                            ..GaitInput::default()
                        };
                        let rig = rig_for(pose, &gait);
                        let mesh =
                            player_mesh(&rig, Color::RED, SKIN, &PlayerBuild::neutral(), detail);
                        assert!(
                            !mesh.is_empty(),
                            "{detail:?} {pose:?} {speed} {phase} sin malla"
                        );
                        assert!(
                            mesh.is_valid(),
                            "{detail:?} {pose:?} {speed} {phase} malla inválida"
                        );
                        let (min, max) = bounds(&mesh);
                        let height = max.z - min.z;
                        // Barrida y estirada van con el cuerpo bajo: su altura
                        // es menor a la de un jugador parado.
                        let min_height = if matches!(pose, SimPose::Slide | SimPose::Dive) {
                            0.8
                        } else {
                            1.3
                        };
                        assert!(
                            height > min_height && height < 2.4,
                            "{detail:?} {pose:?} alto {height}"
                        );
                        assert!(min.z > -0.05, "{pose:?} bajo el suelo: {}", min.z);
                        assert!(max.x - min.x < 2.6 && max.y - min.y < 2.6, "{pose:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn loft_faces_outward() {
        // Un loft vertical simple: cada triángulo debe mirar lejos del eje.
        let rings = [
            Ring::vertical(Vec3::new(0.0, 0.0, 0.0), 0.5, 1.0),
            Ring::vertical(Vec3::new(0.0, 0.0, 1.0), 0.6, 1.2),
        ];
        let mesh = loft(
            &rings,
            8,
            |_, _| Color::WHITE,
            Some(Color::WHITE),
            Some(Color::WHITE),
        );
        assert!(mesh.is_valid());
        // Solo las caras laterales: las tapas miran a lo largo del eje.
        for triangle in mesh.triangles.iter().take(8 * 2) {
            let a = mesh.vertices[triangle[0] as usize];
            let b = mesh.vertices[triangle[1] as usize];
            let c = mesh.vertices[triangle[2] as usize];
            let normal = (b - a).cross(c - a);
            let centroid = (a + b + c) * (1.0 / 3.0);
            let radial = Vec3::new(centroid.x, centroid.y, 0.0);
            assert!(
                normal.dot(radial) > 0.0,
                "cara invertida: normal {normal:?} radial {radial:?}"
            );
        }
    }

    #[test]
    fn planted_feet_touch_the_ground_and_swing_feet_lift() {
        let gait = GaitInput {
            speed: 5.0,
            ..GaitInput::default()
        };
        let mut saw_planted = false;
        let mut saw_swing = false;
        for step in 0..120 {
            let mut frame = gait;
            frame.phase = step as f32 / 120.0 * std::f32::consts::TAU;
            let rig = rig_for(SimPose::Run, &frame);
            let mesh = player_mesh(
                &rig,
                Color::BLUE,
                SKIN,
                &PlayerBuild::neutral(),
                PlayerDetail::High,
            );
            let (min, _) = bounds(&mesh);
            assert!(
                min.z > -0.05,
                "fase {}: malla bajo el suelo {}",
                frame.phase,
                min.z
            );
            for index in 0..2 {
                if rig.is_planted(index) {
                    saw_planted = true;
                    assert!(rig.feet[index].z <= 0.001);
                } else if rig.feet[index].z > 0.05 {
                    saw_swing = true;
                }
            }
        }
        assert!(saw_planted && saw_swing);
    }

    /// Los anillos de un loft siguen la dirección del tramo: verticales de pie
    /// (como antes) y perpendiculares al eje cuando el torso va reclinado.
    #[test]
    fn path_rings_follow_the_path_without_collapsing() {
        // Columna vertical: anillos horizontales, igual que `Ring::vertical`.
        let standing = path_rings(&[
            (Vec3::new(0.0, 0.0, 1.0), 0.16, 0.20),
            (Vec3::new(0.0, 0.0, 1.2), 0.17, 0.22),
            (Vec3::new(0.0, 0.0, 1.4), 0.18, 0.24),
        ]);
        for ring in &standing {
            assert!(ring.u.z.abs() < 1e-3, "u no horizontal: {:?}", ring.u);
            assert!(ring.v.z.abs() < 1e-3, "v no horizontal: {:?}", ring.v);
            assert!((ring.u - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-3);
            assert!((ring.v - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-3);
        }
        // Torso reclinado (barrida, estirada): cada anillo queda perpendicular
        // al tramo local en vez de apilar discos aplastados.
        let points = [
            (Vec3::new(0.0, 0.0, 0.5), 0.16, 0.20),
            (Vec3::new(-0.25, 0.0, 0.6), 0.17, 0.22),
            (Vec3::new(-0.5, 0.0, 0.8), 0.18, 0.24),
        ];
        let reclined = path_rings(&points);
        for (index, ring) in reclined.iter().enumerate() {
            let previous = points[index.saturating_sub(1)].0;
            let next = points[(index + 1).min(points.len() - 1)].0;
            let axis = (next - previous).normalized_or(Vec3::new(0.0, 0.0, -1.0));
            assert!(
                ring.u.dot(axis).abs() < 1e-3,
                "anillo {index}: u fuera del plano"
            );
            assert!(
                ring.v.dot(axis).abs() < 1e-3,
                "anillo {index}: v fuera del plano"
            );
            assert!((ring.u.length() - 1.0).abs() < 1e-3);
            assert!((ring.v.length() - 1.0).abs() < 1e-3);
            assert!(
                ring.u.dot(ring.v).abs() < 1e-3,
                "anillo {index}: ejes no ortogonales"
            );
        }
        // Los radios pedidos se conservan en ambos ejes.
        assert!((reclined[1].ru - 0.17).abs() < 1e-6);
        assert!((reclined[1].rv - 0.22).abs() < 1e-6);
    }

    #[test]
    fn kicking_leg_extends_forward() {
        let idle = rig_for(
            SimPose::Idle,
            &GaitInput {
                speed: 0.2,
                ..GaitInput::default()
            },
        );
        let kick = rig_for(
            SimPose::Kick,
            &GaitInput {
                speed: 0.2,
                // Fase de golpe del remate (action es el tiempo restante: 1 al
                // empezar, 0 al terminar), no la anticipación.
                action: 0.75,
                action_weight: 1.0,
                ..GaitInput::default()
            },
        );
        let idle_max = bounds(&player_mesh(
            &idle,
            Color::RED,
            SKIN,
            &PlayerBuild::neutral(),
            PlayerDetail::High,
        ))
        .1;
        let kick_max = bounds(&player_mesh(
            &kick,
            Color::RED,
            SKIN,
            &PlayerBuild::neutral(),
            PlayerDetail::High,
        ))
        .1;
        assert!(
            kick_max.x > idle_max.x + 0.2,
            "remate {:?} vs quieto {:?}",
            kick_max,
            idle_max
        );
    }

    #[test]
    fn mesh_is_deterministic() {
        let gait = GaitInput {
            speed: 3.0,
            phase: 1.7,
            ..GaitInput::default()
        };
        let rig = rig_for(SimPose::Jog, &gait);
        for detail in DETAILS {
            assert_eq!(
                player_mesh(&rig, Color::GREEN, SKIN, &PlayerBuild::neutral(), detail),
                player_mesh(&rig, Color::GREEN, SKIN, &PlayerBuild::neutral(), detail)
            );
        }
    }

    #[test]
    fn builds_vary_per_player_but_repeat_for_the_same_one() {
        let a = PlayerBuild::for_player(7, 72, 65, false);
        let b = PlayerBuild::for_player(7, 72, 65, false);
        let c = PlayerBuild::for_player(9, 72, 65, false);
        let keeper = PlayerBuild::for_player(1, 50, 55, true);
        assert_eq!(a, b, "el mismo jugador se ve igual siempre");
        assert_ne!(a, c, "dos dorsales distintos no comparten contextura");
        // Toda contextura queda en rangos humanos.
        for build in [a, c, keeper] {
            assert!((0.9..=1.2).contains(&build.height), "alto {}", build.height);
            assert!((0.9..=1.1).contains(&build.width), "ancho {}", build.width);
            assert!(
                (0.85..=1.1).contains(&build.limbs),
                "miembros {}",
                build.limbs
            );
            assert!((0.9..=1.1).contains(&build.head), "cabeza {}", build.head);
            assert!((0.0..=1.0).contains(&build.face), "cara {}", build.face);
            assert!(
                (0.0..=1.0).contains(&build.sleeve),
                "manga {}",
                build.sleeve
            );
            assert!(
                (0.7..=0.95).contains(&build.socks),
                "medias {}",
                build.socks
            );
            assert!(build.hair_style < 12, "peinado {}", build.hair_style);
            assert!(build.beard < 7, "barba {}", build.beard);
            assert!(Physique::ALL.contains(&build.physique));
        }
        assert!(
            (keeper.sleeve - 1.0).abs() < 1e-6,
            "el arquero va de manga larga"
        );
        assert!(
            keeper.height >= 1.02,
            "el arquero es alto: {}",
            keeper.height
        );
    }

    #[test]
    fn keeper_gets_gloves() {
        let field = rig_for(
            SimPose::Idle,
            &GaitInput {
                speed: 0.3,
                ..GaitInput::default()
            },
        );
        let keeper = rig_for(
            SimPose::Idle,
            &GaitInput {
                speed: 0.3,
                keeper: true,
                ..GaitInput::default()
            },
        );
        let field_build = PlayerBuild::for_player(1, 50, 55, false);
        let keeper_build = PlayerBuild::for_player(1, 50, 55, true);
        assert!(!field_build.keeper && keeper_build.keeper);
        // La malla del arquero incluye el color de guante; la del jugador no.
        let keeper_mesh = player_mesh(
            &keeper,
            Color::GREEN,
            SKIN,
            &keeper_build,
            PlayerDetail::High,
        );
        assert!(keeper_mesh.is_valid());
        assert!(
            keeper_mesh.colors.contains(&keeper_build.glove),
            "el arquero debe verse con guantes"
        );
        let field_mesh = player_mesh(&field, Color::GREEN, SKIN, &field_build, PlayerDetail::High);
        assert!(!field_mesh.colors.contains(&field_build.glove));
    }

    #[test]
    fn hands_open_when_raised_and_relax_when_they_hang() {
        // Colgando (mano debajo del codo) la mano va cerrada; levantada se abre.
        let hanging = hand_openness(Vec3::new(0.0, 0.0, 0.70), Vec3::new(0.0, 0.0, 0.95));
        let raised = hand_openness(Vec3::new(0.0, 0.0, 1.85), Vec3::new(0.0, 0.0, 1.55));
        assert_eq!(hanging, 0.0);
        assert!(raised > 0.8, "{raised}");
        // Un valor no finito no rompe la apertura: cae a mano relajada.
        assert_eq!(
            hand_openness(Vec3::new(0.0, 0.0, f32::NAN), Vec3::new(0.0, 0.0, 0.0)),
            0.0
        );

        let forward = Vec3::new(0.0, 0.0, -1.0);
        let lateral = Vec3::new(0.0, 1.0, 0.0);
        let palm = forward.cross(lateral);
        let base = Vec3::new(0.0, 0.0, 0.0);
        let open = finger_tip(base, forward, lateral, palm, 0.01, 0.03, 1.0, 0.0);
        let curled = finger_tip(base, forward, lateral, palm, 0.01, 0.03, 0.0, 1.0);
        // El dedo relajado se recoge: queda más corto y más cerca de la palma.
        assert!((curled - base).length() < (open - base).length());
        assert!(
            curled.dot(palm) < open.dot(palm),
            "no se recoge hacia la palma"
        );
        // Los dedos relajados quedan más juntos entre sí que los abiertos.
        let neighbor_open = finger_tip(base, forward, lateral, palm, 0.015, 0.03, 1.0, 0.0);
        let neighbor_curled = finger_tip(base, forward, lateral, palm, 0.015, 0.03, 0.0, 1.0);
        assert!((open - neighbor_open).length() > (curled - neighbor_curled).length());
    }

    #[test]
    fn mesh_stays_low_poly_for_the_match_render() {
        // Presupuesto de triángulos por jugador: el partido dibuja 22 mallas
        // por cuadro y el render por software tiene que seguir siendo rápido.
        let rig = rig_for(
            SimPose::Run,
            &GaitInput {
                speed: 6.0,
                phase: 1.1,
                ..GaitInput::default()
            },
        );
        let low = player_mesh(
            &rig,
            Color::RED,
            SKIN,
            &PlayerBuild::neutral(),
            PlayerDetail::Low,
        );
        let high = player_mesh(
            &rig,
            Color::RED,
            SKIN,
            &PlayerBuild::neutral(),
            PlayerDetail::High,
        );
        assert!(low.triangle_count() > 180, "muy poca silueta: {low:?}");
        assert!(
            // Subió de 520 a 620 en la segunda ola de realismo (manos, cara y
            // pelo con más anillos): la malla lejana sigue siendo la liviana y
            // el costo medido por cuadro no cambia de orden.
            low.triangle_count() <= 620,
            "la malla lejana es cara: {}",
            low.triangle_count()
        );
        assert!(
            // Techo de la malla cercana: dedos, rasgos faciales y volúmenes de
            // pelo y barba suman triángulos, pero el LOD sólo la elige para los
            // jugadores grandes en pantalla.
            high.triangle_count() <= 1800,
            "la malla cercana es cara: {}",
            high.triangle_count()
        );
        assert!(high.triangle_count() > low.triangle_count());
    }

    #[test]
    fn every_style_fits_the_triangle_budget() {
        // Peinados y barbas agregan anillos: ninguno puede romper el techo.
        let rig = rig_for(
            SimPose::Run,
            &GaitInput {
                speed: 6.0,
                phase: 0.7,
                ..GaitInput::default()
            },
        );
        for hair_style in 0..12u8 {
            for beard in 0..7u8 {
                for detail in DETAILS {
                    let build = PlayerBuild {
                        hair_style,
                        beard,
                        ..PlayerBuild::neutral()
                    };
                    let mesh = player_mesh(&rig, Color::RED, SKIN, &build, detail);
                    assert!(mesh.is_valid(), "estilo {hair_style} barba {beard}");
                    let limit = if detail == PlayerDetail::High {
                        1800
                    } else {
                        620
                    };
                    assert!(
                        mesh.triangle_count() <= limit,
                        "{detail:?} peinado {hair_style} barba {beard}: {} triángulos",
                        mesh.triangle_count()
                    );
                }
            }
        }
    }

    #[test]
    fn detail_level_follows_screen_size() {
        assert_eq!(PlayerDetail::for_screen_height(12.0), PlayerDetail::Low);
        assert_eq!(PlayerDetail::for_screen_height(59.0), PlayerDetail::Low);
        assert_eq!(PlayerDetail::for_screen_height(60.0), PlayerDetail::High);
        assert_eq!(PlayerDetail::for_screen_height(180.0), PlayerDetail::High);
        assert_eq!(PlayerDetail::for_screen_height(f32::NAN), PlayerDetail::Low);
    }

    /// El close-up se pide por tamaño en pantalla, conserva todo lo del nivel
    /// alto y no altera la elección del LOD normal (que sigue en 60 px).
    #[test]
    fn closeup_level_follows_screen_size() {
        assert!(!PlayerDetail::closeup_for_screen_height(199.0));
        assert!(PlayerDetail::closeup_for_screen_height(200.0));
        assert!(PlayerDetail::closeup_for_screen_height(900.0));
        assert!(!PlayerDetail::closeup_for_screen_height(f32::NAN));
        assert!(PlayerDetail::CloseUp.is_high());
        assert!(PlayerDetail::CloseUp.is_closeup());
        assert!(!PlayerDetail::High.is_closeup());
        assert_eq!(PlayerDetail::CloseUp.head_segments(), 16);
        assert_eq!(PlayerDetail::High.head_segments(), 8);
        // El LOD de siempre no se mueve: a 180 px sigue siendo alto.
        assert_eq!(PlayerDetail::for_screen_height(180.0), PlayerDetail::High);
    }

    /// El close-up tiene presupuesto propio, aparte del del partido: sólo se
    /// elige para figuras grandes en pantalla (repetición, festejo, primer
    /// plano), así que puede costar más que el nivel alto sin tocar los techos
    /// de Low/High que verifican los otros tests.
    #[test]
    fn closeup_has_its_own_triangle_budget() {
        let rig = rig_for(
            SimPose::Run,
            &GaitInput {
                speed: 6.0,
                phase: 0.4,
                ..GaitInput::default()
            },
        );
        // Peor caso razonable: pelo con volumen, barba completa, nombre y
        // accesorios.
        let dressed = PlayerBuild {
            dorsal: 88,
            name: ShirtName::new("RODRIGUEZ"),
            captain: true,
            patch: true,
            bandage: true,
            ankle_tape: true,
            dirt: 0.8,
            sweat: 0.8,
            hair_style: 5,
            beard: 2,
            ..PlayerBuild::neutral()
        };
        let high = player_mesh(&rig, Color::RED, SKIN, &dressed, PlayerDetail::High);
        let closeup = player_mesh(&rig, Color::RED, SKIN, &dressed, PlayerDetail::CloseUp);
        assert!(closeup.is_valid(), "malla de close-up inválida");
        assert!(
            closeup.triangle_count() > high.triangle_count(),
            "el close-up no agrega detalle: {} vs {}",
            closeup.triangle_count(),
            high.triangle_count()
        );
        // Presupuesto documentado del close-up: una repetición dibuja pocas
        // figuras de este tamaño, no las 22 del partido.
        assert!(
            closeup.triangle_count() <= 6000,
            "close-up demasiado caro: {} triángulos",
            closeup.triangle_count()
        );
        // Todos los peinados y barbas entran en el mismo techo.
        for hair_style in 0..12u8 {
            for beard in 0..7u8 {
                let build = PlayerBuild {
                    hair_style,
                    beard,
                    ..PlayerBuild::neutral()
                };
                let mesh = player_mesh(&rig, Color::RED, SKIN, &build, PlayerDetail::CloseUp);
                assert!(
                    mesh.is_valid(),
                    "peinado {hair_style} barba {beard}: malla inválida"
                );
                assert!(
                    mesh.triangle_count() <= 6000,
                    "peinado {hair_style} barba {beard}: {} triángulos",
                    mesh.triangle_count()
                );
            }
        }
    }

    /// El fade de LOD cruza suavemente: el peso del nivel alto nunca baja al
    /// crecer el jugador en pantalla, los dos pesos suman 1 y en los extremos
    /// queda un solo nivel (sin doble dibujo fuera de la banda).
    #[test]
    fn lod_fade_is_monotonic_and_sums_to_one() {
        let mut previous = 0.0f32;
        for step in 0..=240 {
            let pixels = step as f32;
            let fade = LodFade::for_screen_height(pixels);
            assert!(
                (fade.low + fade.high - 1.0).abs() < 1e-5,
                "{pixels}: {} + {}",
                fade.low,
                fade.high
            );
            assert!(
                fade.high >= previous - 1e-6,
                "{pixels}: el peso del alto bajó"
            );
            assert!((0.0..=1.0).contains(&fade.low) && (0.0..=1.0).contains(&fade.high));
            assert_eq!(fade.dominant(), PlayerDetail::for_screen_height(pixels));
            previous = fade.high;
        }
        assert_eq!(LodFade::for_screen_height(0.0), LodFade::LOW);
        assert_eq!(LodFade::for_screen_height(200.0), LodFade::HIGH);
        // En el umbral la banda mezcla los dos niveles en partes iguales.
        let crossing = LodFade::for_screen_height(PlayerDetail::HIGH_DETAIL_THRESHOLD);
        assert!(crossing.is_transition());
        assert!((crossing.low - crossing.high).abs() < 1e-6);
        // Justo afuera de la banda ya hay un solo nivel: no se paga doble.
        let below = PlayerDetail::HIGH_DETAIL_THRESHOLD - PlayerDetail::FADE_BAND * 0.5 - 0.1;
        let above = PlayerDetail::HIGH_DETAIL_THRESHOLD + PlayerDetail::FADE_BAND * 0.5 + 0.1;
        assert!(!LodFade::for_screen_height(below).is_transition());
        assert!(!LodFade::for_screen_height(above).is_transition());
        assert_eq!(LodFade::for_screen_height(f32::NAN), LodFade::LOW);
    }

    /// Los arquetipos salen de los atributos y correlacionan las medidas: el
    /// mismo jugador siempre cae en el mismo arquetipo y las mallas difieren.
    #[test]
    fn physique_archetypes_correlate_the_body() {
        assert_eq!(Physique::for_attributes(0.20, 0.90), Physique::Ectomorph);
        assert_eq!(Physique::for_attributes(0.95, 0.20), Physique::Endomorph);
        assert_eq!(Physique::for_attributes(0.60, 0.60), Physique::Mesomorph);
        for physique in Physique::ALL {
            assert!(!physique.label().is_empty());
        }
        // `for_player` usa el mismo criterio y es determinista.
        let build = PlayerBuild::for_player(7, 80, 40, false);
        assert_eq!(build, PlayerBuild::for_player(7, 80, 40, false));
        assert_eq!(
            build.physique,
            Physique::for_attributes(80.0 / 99.0, 40.0 / 99.0)
        );
        let rig = rig_for(SimPose::Idle, &GaitInput::default());
        let mesh = |physique| {
            player_mesh(
                &rig,
                Color::RED,
                SKIN,
                &PlayerBuild {
                    physique,
                    ..PlayerBuild::neutral()
                },
                PlayerDetail::High,
            )
        };
        let (ecto, meso, endo) = (
            mesh(Physique::Ectomorph),
            mesh(Physique::Mesomorph),
            mesh(Physique::Endomorph),
        );
        // La complexión no cambia la topología, sólo las medidas.
        assert_eq!(ecto.triangle_count(), endo.triangle_count());
        assert_eq!(meso.triangle_count(), endo.triangle_count());
        assert_ne!(ecto, endo);
        assert_ne!(meso, endo);
        // El endomorfo tiene más superficie de cuerpo (torso y piernas más
        // macizos) que el ectomorfo, que es el más fino.
        let surface = |mesh: &Mesh3| {
            mesh.triangles
                .iter()
                .map(|triangle| {
                    let [a, b, c] = triangle.map(|index| mesh.vertices[index as usize]);
                    (b - a).cross(c - a).length() * 0.5
                })
                .sum::<f32>()
        };
        assert!(
            surface(&endo) > surface(&ecto),
            "el endomorfo no es más macizo: {} vs {}",
            surface(&endo),
            surface(&ecto)
        );
    }

    /// Las expresiones son deterministas, no agregan triángulos y mueven los
    /// rasgos en la dirección esperada.
    #[test]
    fn expressions_are_deterministic_and_move_the_face() {
        let rig = rig_for(SimPose::Idle, &GaitInput::default());
        let base = PlayerBuild::neutral();
        let mesh = |expression| {
            player_mesh(
                &rig,
                Color::RED,
                SKIN,
                &PlayerBuild { expression, ..base },
                PlayerDetail::High,
            )
        };
        let neutral = mesh(Expression::Neutral);
        assert_eq!(neutral, mesh(Expression::Neutral));
        let goal = mesh(Expression::Goal);
        let error = mesh(Expression::Error);
        let tired = mesh(Expression::Tired);
        for (a, b) in [(&neutral, &goal), (&neutral, &error), (&neutral, &tired)] {
            assert_ne!(a, b, "la expresión no cambia la malla");
            // Morphs mínimos: la expresión puede sumar algún parche (boca
            // abierta, arruga) pero no cambia el orden de la malla.
            let delta = a.triangle_count().abs_diff(b.triangle_count());
            assert!(
                delta <= 40,
                "la expresión agrega demasiada geometría: {delta}"
            );
            assert!(a.triangle_count() <= 1800 && b.triangle_count() <= 1800);
            assert!(a.is_valid() && b.is_valid());
        }
        let params = |expression| FaceParams::from_build(&PlayerBuild { expression, ..base });
        assert!(params(Expression::Goal).mouth_curve > params(Expression::Neutral).mouth_curve);
        assert!(params(Expression::Error).mouth_curve < params(Expression::Neutral).mouth_curve);
        assert!(
            params(Expression::Error).brow_thickness > params(Expression::Neutral).brow_thickness
        );
        assert!(params(Expression::Tired).eye_height < params(Expression::Neutral).eye_height);
        assert!(params(Expression::Goal).eye_height > params(Expression::Neutral).eye_height);
        // Expresión según estado del partido.
        assert_eq!(Expression::for_player(0.90, false), Expression::Neutral);
        assert_eq!(Expression::for_player(0.10, false), Expression::Tired);
        assert_eq!(Expression::for_player(0.10, true), Expression::Goal);
        assert_eq!(Expression::for_player(f32::NAN, false), Expression::Neutral);
    }

    /// El LOD bajo conserva el dorsal (la cámara de transmisión usa ese nivel)
    /// y la silueta de pelo y barba, con el mismo techo de triángulos.
    #[test]
    fn low_detail_keeps_dorsal_and_hair_silhouette() {
        let rig = rig_for(
            SimPose::Run,
            &GaitInput {
                speed: 6.0,
                phase: 0.9,
                ..GaitInput::default()
            },
        );
        let plain = PlayerBuild::neutral();
        for detail in DETAILS {
            let without = player_mesh(&rig, Color::RED, SKIN, &plain, detail);
            let numbered = player_mesh(
                &rig,
                Color::RED,
                SKIN,
                &PlayerBuild {
                    dorsal: 23,
                    ..plain
                },
                detail,
            );
            assert!(
                numbered.triangle_count() > without.triangle_count(),
                "{detail:?}: el dorsal no se dibuja"
            );
        }
        // Pelo con volumen y barba completa suman geometría también en Low.
        let hairy = PlayerBuild {
            hair_style: 5,
            beard: 2,
            ..plain
        };
        let bald = PlayerBuild {
            hair_style: 6,
            beard: 0,
            ..plain
        };
        let low_hairy = player_mesh(&rig, Color::RED, SKIN, &hairy, PlayerDetail::Low);
        let low_bald = player_mesh(&rig, Color::RED, SKIN, &bald, PlayerDetail::Low);
        assert!(
            low_hairy.triangle_count() > low_bald.triangle_count(),
            "la silueta de pelo/barba se pierde en el LOD bajo: {} vs {}",
            low_hairy.triangle_count(),
            low_bald.triangle_count()
        );
        assert!(low_hairy.triangle_count() <= 620);
    }

    /// El nombre de camiseta se normaliza, se recorta y es determinista.
    #[test]
    fn shirt_name_normalizes_and_fits_the_back() {
        assert_eq!(ShirtName::default(), ShirtName::EMPTY);
        assert!(ShirtName::new("").is_empty());
        // Mayúsculas sin acentos.
        assert_eq!(ShirtName::new("Güemes").as_bytes(), b"GUEMES");
        assert_eq!(ShirtName::new("Ñáñez").as_bytes(), b"NANEZ");
        assert_eq!(ShirtName::new("de la cruz").as_bytes(), b"DE LA CRUZ");
        // Sólo los signos que la fuente 3x5 dibuja; el resto se descarta.
        assert_eq!(ShirtName::new("A/B_C#").as_bytes(), b"ABC");
        // Recorte a la capacidad y estabilidad.
        let long = ShirtName::new("ABCDEFGHIJKLMNOP");
        assert_eq!(long.len(), ShirtName::CAPACITY);
        assert_eq!(long, ShirtName::new("ABCDEFGHIJKLMNOP"));
    }

    /// El nombre es un detalle del LOD alto: en el bajo no suma triángulos (ahí
    /// manda el dorsal, que se agranda) y el alto sigue dentro de presupuesto.
    #[test]
    fn shirt_name_is_high_lod_only_and_within_budget() {
        let rig = rig_for(
            SimPose::Run,
            &GaitInput {
                speed: 6.0,
                phase: 0.8,
                ..GaitInput::default()
            },
        );
        let plain = PlayerBuild::neutral();
        let named = PlayerBuild {
            name: ShirtName::new("RODRIGUEZ"),
            ..plain
        };
        let mesh = |build: PlayerBuild, detail| player_mesh(&rig, Color::RED, SKIN, &build, detail);
        let low_plain = mesh(plain, PlayerDetail::Low);
        let low_named = mesh(named, PlayerDetail::Low);
        assert_eq!(
            low_named.triangle_count(),
            low_plain.triangle_count(),
            "el nombre no debe costar en el LOD bajo"
        );
        let high_plain = mesh(plain, PlayerDetail::High);
        let high_named = mesh(named, PlayerDetail::High);
        assert!(
            high_named.triangle_count() > high_plain.triangle_count(),
            "el nombre no se dibuja en el LOD alto"
        );
        assert!(
            high_named.triangle_count() <= 1800,
            "nombre caro: {} triángulos",
            high_named.triangle_count()
        );
        assert_ne!(high_named, high_plain);
        assert_eq!(high_named, mesh(named, PlayerDetail::High));
    }

    /// Accesorios: poca geometría en los dos niveles, determinista y con los
    /// colores propios del brazalete y la venda.
    #[test]
    fn accessories_add_small_deterministic_geometry() {
        let rig = rig_for(
            SimPose::Idle,
            &GaitInput {
                speed: 0.4,
                ..GaitInput::default()
            },
        );
        let plain = PlayerBuild::neutral();
        let dressed = PlayerBuild {
            captain: true,
            patch: true,
            bandage: true,
            ankle_tape: true,
            ..plain
        };
        let mesh = |build: PlayerBuild, detail| player_mesh(&rig, Color::RED, SKIN, &build, detail);
        for detail in DETAILS {
            let base = mesh(plain, detail);
            let full = mesh(dressed, detail);
            assert!(full.is_valid(), "{detail:?}: malla inválida");
            assert!(
                full.triangle_count() > base.triangle_count(),
                "{detail:?}: los accesorios no se dibujan"
            );
            let extra = full.triangle_count() - base.triangle_count();
            assert!(
                extra <= 100,
                "{detail:?}: accesorios caros ({extra} triángulos)"
            );
            assert_eq!(full, mesh(dressed, detail), "{detail:?}: no determinista");
        }
        let high = mesh(dressed, PlayerDetail::High);
        assert!(high.colors.contains(&CAPTAIN_BAND), "falta el brazalete");
        assert!(high.colors.contains(&KIT_TAPE), "faltan venda/tobillera");
        assert!(!mesh(plain, PlayerDetail::High).colors.contains(&CAPTAIN_BAND));
    }

    /// Suciedad y sudor: sólo cambian colores (mismos triángulos), de forma
    /// determinista, y los valores rotos se sanean.
    #[test]
    fn dirt_and_sweat_tint_without_adding_geometry() {
        let rig = rig_for(
            SimPose::Run,
            &GaitInput {
                speed: 6.0,
                phase: 0.3,
                ..GaitInput::default()
            },
        );
        let plain = PlayerBuild::neutral();
        let mesh = |build: PlayerBuild| player_mesh(&rig, Color::RED, SKIN, &build, PlayerDetail::High);
        let clean = mesh(plain);
        let dirty = mesh(PlayerBuild { dirt: 0.9, ..plain });
        let sweaty = mesh(PlayerBuild { sweat: 0.9, ..plain });
        assert_eq!(clean.triangle_count(), dirty.triangle_count());
        assert_eq!(clean.triangle_count(), sweaty.triangle_count());
        assert_ne!(clean, dirty, "el barro no cambia el color");
        assert_ne!(clean, sweaty, "el sudor no cambia el color");
        assert_ne!(dirty, sweaty);
        assert_eq!(dirty, mesh(PlayerBuild { dirt: 0.9, ..plain }));
        // Valores no finitos o fuera de rango no rompen la malla.
        let odd = mesh(PlayerBuild {
            dirt: f32::NAN,
            sweat: f32::INFINITY,
            ..plain
        });
        assert_eq!(odd, clean);
        let extreme = mesh(PlayerBuild {
            dirt: 5.0,
            sweat: -3.0,
            ..plain
        });
        assert!(extreme.is_valid());
        assert_eq!(extreme, mesh(PlayerBuild { dirt: 1.0, sweat: 0.0, ..plain }));
    }

    /// Los guantes del arquero tienen paleta propia (guante + acento), distinta
    /// de la piel de un jugador de campo.
    #[test]
    fn keeper_gloves_use_their_own_palette() {
        let rig = rig_for(
            SimPose::Dive,
            &GaitInput {
                speed: 2.0,
                keeper: true,
                ..GaitInput::default()
            },
        );
        let glove = Color::rgb(240, 240, 80);
        let keeper = PlayerBuild {
            keeper: true,
            glove,
            ..PlayerBuild::neutral()
        };
        let keeper_mesh = player_mesh(&rig, Color::GREEN, SKIN, &keeper, PlayerDetail::High);
        assert!(keeper_mesh.colors.contains(&glove), "falta el guante");
        let accent = glove.lerp(rb_render::contrast_color(glove), 0.45);
        assert!(
            keeper_mesh.colors.contains(&accent),
            "falta el acento del guante"
        );
        // Un jugador de campo no lleva guantes ni ese acento.
        let field = player_mesh(&rig, Color::GREEN, SKIN, &PlayerBuild::neutral(), PlayerDetail::High);
        assert!(!field.colors.contains(&glove));
        assert!(!field.colors.contains(&accent));
    }

    /// El parpadeo es determinista, se desfasa por jugador y cierra el ojo sin
    /// cambiar el presupuesto de triángulos.
    #[test]
    fn blink_is_deterministic_and_closes_the_eye() {
        // Mismo tiempo y semilla: mismo valor.
        assert_eq!(blink_at(1.234, 7), blink_at(1.234, 7));
        // Se mantiene en 0..1 y los tiempos rotos no parpadean.
        for step in 0..400 {
            let value = blink_at(step as f32 * 0.05, step as u32 % 11);
            assert!((0.0..=1.0).contains(&value), "{value}");
        }
        assert_eq!(blink_at(f32::NAN, 3), 0.0);
        // En algún momento cierra el ojo, pero la mayor parte del tiempo está
        // abierto (un parpadeo breve cada pocos segundos).
        let samples: Vec<f32> = (0..2000).map(|i| blink_at(i as f32 * 0.01, 3)).collect();
        let peak = samples.iter().copied().fold(0.0f32, f32::max);
        assert!(peak > 0.9, "nunca cierra el ojo: {peak}");
        let open = samples.iter().filter(|value| **value == 0.0).count();
        assert!(open > 1500, "parpadea demasiado: {open} de 2000 abiertos");
        // Dos jugadores distintos no parpadean al unísono.
        let a: Vec<f32> = (0..200).map(|i| blink_at(i as f32 * 0.02, 1)).collect();
        let b: Vec<f32> = (0..200).map(|i| blink_at(i as f32 * 0.02, 2)).collect();
        assert_ne!(a, b);
        // La malla parpadeando conserva la cantidad de triángulos: mismos
        // parches, sólo se encogen y cambian de color.
        let rig = rig_for(SimPose::Idle, &GaitInput::default());
        let open = player_mesh(
            &rig,
            Color::RED,
            SKIN,
            &PlayerBuild::neutral(),
            PlayerDetail::High,
        );
        let shut = player_mesh(
            &rig,
            Color::RED,
            SKIN,
            &PlayerBuild {
                blink: 1.0,
                ..PlayerBuild::neutral()
            },
            PlayerDetail::High,
        );
        assert_eq!(open.triangle_count(), shut.triangle_count());
        assert_ne!(open, shut, "el parpadeo no cambia la cara");
    }

    /// Peor caso del LOD bajo: pelo con volumen, barba completa y dorsal de
    /// dos dígitos (el más caro). La cámara de transmisión dibuja 22 de estos
    /// por cuadro, así que el techo se documenta acá.
    #[test]
    fn worst_case_low_detail_stays_cheap() {
        let rig = rig_for(
            SimPose::Run,
            &GaitInput {
                speed: 6.0,
                phase: 0.4,
                ..GaitInput::default()
            },
        );
        let build = PlayerBuild {
            hair_style: 5,
            beard: 2,
            dorsal: 88,
            ..PlayerBuild::neutral()
        };
        let mesh = player_mesh(&rig, Color::RED, SKIN, &build, PlayerDetail::Low);
        assert!(
            mesh.triangle_count() <= 700,
            "peor caso del LOD bajo: {} triángulos",
            mesh.triangle_count()
        );
    }

    /// Peor caso con la indumentaria completa del partido: nombre en la
    /// espalda, accesorios, suciedad, sudor, pelo y barba con volumen y dorsal
    /// de dos dígitos.
    ///
    /// El LOD bajo mantiene el techo de 720 (22 figuras por cuadro en la cámara
    /// de transmisión, sin nombre). El alto sube a 2000 porque sólo se elige
    /// para jugadores grandes en pantalla (festejo, repetición, primer plano):
    /// pocas figuras por cuadro pagan el detalle completo.
    #[test]
    fn worst_case_full_dress_stays_cheap() {
        let rig = rig_for(
            SimPose::Run,
            &GaitInput {
                speed: 6.0,
                phase: 0.4,
                ..GaitInput::default()
            },
        );
        let dressed = PlayerBuild {
            dorsal: 88,
            name: ShirtName::new("RODRIGUEZ"),
            captain: true,
            patch: true,
            bandage: true,
            ankle_tape: true,
            dirt: 0.8,
            sweat: 0.8,
            hair_style: 5,
            beard: 2,
            ..PlayerBuild::neutral()
        };
        for (detail, limit) in [
            (PlayerDetail::Low, 720),
            (PlayerDetail::High, 2000),
        ] {
            let mesh = player_mesh(&rig, Color::RED, SKIN, &dressed, detail);
            assert!(mesh.is_valid(), "{detail:?}: malla inválida");
            assert!(
                mesh.triangle_count() <= limit,
                "{detail:?} con indumentaria completa: {} > {limit} triángulos",
                mesh.triangle_count()
            );
        }
    }

    #[test]
    fn taller_build_makes_a_taller_mesh() {
        let rig = rig_for(SimPose::Idle, &GaitInput::default());
        let short = PlayerBuild {
            height: 0.94,
            ..PlayerBuild::neutral()
        };
        let tall = PlayerBuild {
            height: 1.10,
            ..PlayerBuild::neutral()
        };
        let short_max = bounds(&player_mesh(
            &rig,
            Color::RED,
            SKIN,
            &short,
            PlayerDetail::High,
        ))
        .1
        .z;
        let tall_max = bounds(&player_mesh(
            &rig,
            Color::RED,
            SKIN,
            &tall,
            PlayerDetail::High,
        ))
        .1
        .z;
        assert!(tall_max > short_max + 0.15, "{tall_max} vs {short_max}");
    }

    #[test]
    fn skin_tones_are_varied_and_deterministic() {
        let mut tones = Vec::new();
        for number in 0..12u8 {
            let tone = skin_tone(number, 1);
            assert_eq!(tone, skin_tone(number, 1));
            if !tones.contains(&tone) {
                tones.push(tone);
            }
        }
        assert!(tones.len() >= 6, "pocos tonos de piel: {}", tones.len());
    }

    #[test]
    fn faces_are_asymmetric_within_a_human_range() {
        for face in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let build = PlayerBuild {
                face,
                ..PlayerBuild::neutral()
            };
            let params = FaceParams::from_build(&build);
            assert!(
                (-1.0..=1.0).contains(&params.asymmetry),
                "asimetría {}",
                params.asymmetry
            );
            // Determinista: la misma contextura da siempre la misma cara.
            assert_eq!(params.asymmetry, FaceParams::from_build(&build).asymmetry);
            assert!(params.eye_height > 0.0 && params.brow_thickness > 0.0);
        }
    }

    #[test]
    fn head_hands_and_feet_are_in_human_proportion() {
        // Un jugador parado mide ~1.8 m con la cabeza ~1/8 de su altura, y las
        // manos quedan a la altura de la cadera, no colgando hasta la rodilla.
        let rig = rig_for(
            SimPose::Idle,
            &GaitInput {
                speed: 0.2,
                ..GaitInput::default()
            },
        );
        let mesh = player_mesh(
            &rig,
            Color::RED,
            SKIN,
            &PlayerBuild::neutral(),
            PlayerDetail::High,
        );
        let (min, max) = bounds(&mesh);
        let height = max.z - min.z;
        assert!((1.6..=1.9).contains(&height), "alto total {height}");
        // La cabeza (lo más alto) sobresale por encima del pecho.
        assert!(
            max.z > rig.chest.z + 0.3,
            "sin cabeza: {} {}",
            max.z,
            rig.chest.z
        );
        // Las manos cuelgan cerca de la cadera.
        for hand in rig.hands {
            assert!(
                (hand.z - rig.pelvis.z).abs() < 0.25,
                "mano {hand:?} lejos de la cadera {:?}",
                rig.pelvis
            );
        }
    }

    #[test]
    fn referee_mesh_is_a_valid_figure_with_black_shorts() {
        let rig = rig_for(
            SimPose::Jog,
            &GaitInput {
                speed: 4.0,
                phase: 1.1,
                ..GaitInput::default()
            },
        );
        for detail in DETAILS {
            let shirt = classic_referee_shirt();
            let mesh = referee_mesh(&rig, shirt, detail);
            assert!(!mesh.is_empty(), "{detail:?} sin malla de árbitro");
            assert!(mesh.is_valid(), "{detail:?} malla de árbitro inválida");
            let (min, max) = bounds(&mesh);
            let height = max.z - min.z;
            assert!(
                (1.3..2.4).contains(&height),
                "{detail:?} alto del árbitro {height}"
            );
            assert!(min.z > -0.05, "el árbitro se hunde: {}", min.z);
            // Camiseta contrastante y short/medias negros bien presentes.
            assert!(mesh.colors.contains(&shirt), "falta la camiseta");
            assert!(
                mesh.colors.contains(&REFEREE_SHORTS),
                "faltan short y medias negros"
            );
            assert!(
                mesh.colors.contains(&REFEREE_SKIN),
                "la cabeza del árbitro no tiene tono de piel"
            );
            // Distintivos del juez: silbato amarillo y brazalete oscuro.
            assert!(
                mesh.colors.contains(&Color::rgb(232, 200, 58)),
                "{detail:?} falta el silbato"
            );
            assert!(
                mesh.colors.contains(&Color::rgb(26, 26, 30)),
                "{detail:?} falta el brazalete"
            );
        }
        // El árbitro tiene silueta propia: más alto que un jugador promedio.
        let referee_max = bounds(&referee_mesh(
            &rig,
            classic_referee_shirt(),
            PlayerDetail::High,
        ))
        .1;
        let player_max = bounds(&player_mesh(
            &rig,
            Color::RED,
            SKIN,
            &PlayerBuild::neutral(),
            PlayerDetail::High,
        ))
        .1;
        assert!(
            referee_max.z > player_max.z,
            "el árbitro no es más alto: {} vs {}",
            referee_max.z,
            player_max.z
        );
    }

    #[test]
    fn referee_mesh_has_no_number_panel() {
        let rig = rig_for(
            SimPose::Idle,
            &GaitInput {
                speed: 0.4,
                ..GaitInput::default()
            },
        );
        let shirt = classic_referee_shirt();
        let referee = referee_mesh(&rig, shirt, PlayerDetail::High);
        // Mismo cuerpo de árbitro sin dorsal: la diferencia son sólo los
        // distintivos del juez (silbato, brazalete y bolsillo).
        let plain = player_mesh_with_kit(
            &rig,
            &PlayerKit {
                number: false,
                ..PlayerKit::for_team(shirt)
            },
            REFEREE_SKIN,
            &referee_build(),
            PlayerDetail::High,
        );
        // Un jugador con dorsal sí suma el panel y los dígitos.
        let numbered = player_mesh_with_kit(
            &rig,
            &PlayerKit::for_team(shirt),
            REFEREE_SKIN,
            &PlayerBuild {
                dorsal: 9,
                ..referee_build()
            },
            PlayerDetail::High,
        );
        assert!(
            numbered.triangle_count() > plain.triangle_count(),
            "el dorsal debe sumar geometría: {} vs {}",
            numbered.triangle_count(),
            plain.triangle_count()
        );
        assert!(
            referee.triangle_count() > plain.triangle_count(),
            "el árbitro debe llevar sus distintivos: {} vs {}",
            referee.triangle_count(),
            plain.triangle_count()
        );
    }

    /// Test de costo, a demanda: `cargo test -p rb-app --offline mesh_cost_report
    /// -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn mesh_cost_report() {
        let rig = rig_for(
            SimPose::Run,
            &GaitInput {
                speed: 6.0,
                phase: 1.1,
                ..GaitInput::default()
            },
        );
        let all_details = [
            PlayerDetail::Low,
            PlayerDetail::High,
            PlayerDetail::CloseUp,
        ];
        for detail in all_details {
            let mesh = player_mesh(&rig, Color::RED, SKIN, &PlayerBuild::neutral(), detail);
            println!(
                "{detail:?}: {} triángulos, {} vértices",
                mesh.triangle_count(),
                mesh.vertices.len()
            );
        }
        // Peor caso del partido: nombre, accesorios, suciedad y sudor.
        let dressed = PlayerBuild {
            dorsal: 88,
            name: ShirtName::new("RODRIGUEZ"),
            captain: true,
            patch: true,
            bandage: true,
            ankle_tape: true,
            dirt: 0.8,
            sweat: 0.8,
            hair_style: 5,
            beard: 2,
            ..PlayerBuild::neutral()
        };
        for detail in all_details {
            let mesh = player_mesh(&rig, Color::RED, SKIN, &dressed, detail);
            println!(
                "Partido {detail:?} (nombre + accesorios + suciedad): {} triángulos",
                mesh.triangle_count()
            );
        }
        let start = std::time::Instant::now();
        let frames = 300;
        for frame in 0..frames {
            let gait = GaitInput {
                speed: 6.0,
                phase: frame as f32 * 0.1,
                ..GaitInput::default()
            };
            let rig = rig_for(SimPose::Run, &gait);
            for _ in 0..22 {
                let _ = player_mesh(
                    &rig,
                    Color::RED,
                    SKIN,
                    &PlayerBuild::neutral(),
                    PlayerDetail::High,
                );
            }
        }
        let per_frame = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        println!("22 jugadores High: {per_frame:.2} ms/cuadro");

        // Close-up: una repetición dibuja pocas figuras a este nivel (la que se
        // enfoca y como mucho un par más), no las 22 del partido. Se mide el
        // costo de armar 3 mallas de close-up por cuadro para comparar.
        let frames = 300;
        let start = std::time::Instant::now();
        for frame in 0..frames {
            let gait = GaitInput {
                speed: 6.0,
                phase: frame as f32 * 0.1,
                ..GaitInput::default()
            };
            let rig = rig_for(SimPose::Run, &gait);
            for _ in 0..3 {
                let _ = player_mesh(
                    &rig,
                    Color::RED,
                    SKIN,
                    &dressed,
                    PlayerDetail::CloseUp,
                );
            }
        }
        let per_frame = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        println!("3 jugadores CloseUp: {per_frame:.2} ms/cuadro");

        // Fundido de LOD: dentro de la banda se dibujan las dos mallas (la
        // completa opaca y la liviana mezclada encima). Se mide el costo del par
        // por jugador para saber cuánto cuesta la transición.
        let camera = rb_render::Camera::broadcast(rb_core::math::Vec2::new(52.5, 34.0));
        let mut fb = rb_render::Framebuffer::new(1280, 720);
        let mut depth = rb_render::DepthBuffer::new(1280, 720);
        let fade = LodFade::for_screen_height(PlayerDetail::HIGH_DETAIL_THRESHOLD);
        let low_mesh = player_mesh(
            &rig,
            Color::RED,
            SKIN,
            &PlayerBuild::neutral(),
            PlayerDetail::Low,
        );
        let high_mesh = player_mesh(
            &rig,
            Color::RED,
            SKIN,
            &PlayerBuild::neutral(),
            PlayerDetail::High,
        );
        let transform = rb_render::Transform3::at(Vec3::new(52.5, 34.0, 0.0));
        println!(
            "Fade en el umbral: liviano {:.2} / completo {:.2} · {} triángulos por jugador",
            fade.low,
            fade.high,
            low_mesh.triangle_count() + high_mesh.triangle_count()
        );
        let frames = 100;
        let start = std::time::Instant::now();
        for _ in 0..frames {
            rb_render::draw_mesh(
                &mut fb,
                &mut depth,
                &camera,
                &high_mesh,
                &transform,
                &rb_render::Lighting::default(),
            );
            rb_render::draw_mesh_blended(
                &mut fb,
                &mut depth,
                &camera,
                &low_mesh,
                &transform,
                &rb_render::Lighting::default(),
                fade.low,
            );
        }
        let per_fade = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        println!("fade por jugador: {per_fade:.3} ms/cuadro");
    }
}
