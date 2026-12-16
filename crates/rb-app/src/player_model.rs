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
#[derive(Debug, Clone, Copy, PartialEq)]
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
                let stripe = ((lateral * 3.0).floor() as i32).rem_euclid(2);
                if stripe == 0 {
                    base
                } else {
                    trim
                }
            }
            Self::Hoops => {
                if band % 2 == 0 {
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
    /// 5 afro, 6 pelado, 7 rodete.
    pub hair_style: u8,
    /// Barba: 0 sin barba, 1 incipiente, 2 completa, 3 bigote y perilla.
    pub beard: u8,
    /// Color de los guantes (arquero).
    pub glove: Color,
    /// Color de los botines.
    pub boot: Color,
    /// Dorsal del jugador (0 = sin dorsal): se dibuja en la espalda cuando el
    /// kit lo permite.
    pub dorsal: u8,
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
            glove: Color::rgb(232, 232, 238),
            boot: Color::rgb(24, 24, 28),
            dorsal: 0,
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
            height: 0.95 + 0.06 * unit(0) + 0.05 * physical,
            // Hombros/pecho: la contextura pesada ensancha el torso.
            width: 0.93 + 0.13 * physical,
            // Masa de brazos y piernas: pesado y potente suma volumen, el
            // velocista queda más fibroso.
            limbs: 0.88 + 0.14 * physical + 0.04 * (1.0 - pace),
            head: 0.93 + 0.09 * unit(4),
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
            hair_style: ((hash >> 9) & 7) as u8,
            beard: ((hash >> 21) & 3) as u8,
            glove: glove_palette[((hash >> 15) % glove_palette.len() as u32) as usize],
            boot: boot_palette[((hash >> 18) % boot_palette.len() as u32) as usize],
            dorsal: number,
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
}

impl PlayerDetail {
    /// Alto en píxeles a partir del cual se justifica el detalle completo.
    pub const HIGH_DETAIL_THRESHOLD: f32 = 60.0;

    /// Elige el nivel según el alto proyectado del jugador en pantalla.
    pub fn for_screen_height(pixels: f32) -> Self {
        if pixels.is_finite() && pixels >= Self::HIGH_DETAIL_THRESHOLD {
            Self::High
        } else {
            Self::Low
        }
    }

    fn is_high(self) -> bool {
        self == PlayerDetail::High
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
        if self.is_high() {
            8
        } else {
            6
        }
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
        (-0.75, 1.0, 0.75, 1.0, true),  // a
        (0.75, 1.0, 0.75, 0.0, false),  // b
        (0.75, 0.0, 0.75, -1.0, false), // c
        (-0.75, -1.0, 0.75, -1.0, true), // d
        (-0.75, 0.0, -0.75, -1.0, false), // e
        (-0.75, 1.0, -0.75, 0.0, false), // f
        (-0.75, 0.0, 0.75, 0.0, true),  // g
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
    let b = *build;
    let high = detail.is_high();
    let limb_seg = detail.limb_segments();
    let torso_seg = detail.torso_segments();
    let head_seg = detail.head_segments();

    let shorts = kit.shorts;
    let sock = kit.socks;
    let collar = kit.collar;
    let skin_leg = skin.shade(0.97);
    let hair = b.hair;
    let boot = b.boot;
    let sole = boot.shade(0.55);
    let width = b.width;
    let limbs = b.limbs;
    let h = b.head;
    let shirt = kit.shirt;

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
                (center, depth, torso_width * width)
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
        if high && dorsal > 0 {
            let tens = dorsal / 10;
            let units = dorsal % 10;
            if tens > 0 {
                // Vistos desde atrás, +y queda a la izquierda de la pantalla:
                // las decenas van en +y para leerse "27" y no "72".
                draw_dorsal_digit(
                    &mut mesh,
                    Vec3::new(face_x, panel_center.y + 0.023, panel_center.z),
                    0.011,
                    0.024,
                    tens,
                    digit_color,
                );
                draw_dorsal_digit(
                    &mut mesh,
                    Vec3::new(face_x, panel_center.y - 0.023, panel_center.z),
                    0.011,
                    0.024,
                    units,
                    digit_color,
                );
            } else {
                draw_dorsal_digit(
                    &mut mesh,
                    Vec3::new(face_x, panel_center.y, panel_center.z),
                    0.013,
                    0.027,
                    units,
                    digit_color,
                );
            }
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
        |segment, _| {
            // Franja lateral del short en el color del ribete del kit.
            let lateral = (std::f32::consts::TAU * segment as f32 / torso_seg as f32).sin();
            if high && lateral.abs() > 0.9 {
                kit.trim
            } else {
                shorts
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
    let neck_points = if high {
        vec![
            (neck_base - Vec3::new(0.0, 0.0, 0.022), 0.072, 0.100),
            (neck_base + Vec3::new(0.0, 0.0, 0.016), 0.058, 0.070),
            (rig.head + Vec3::new(0.0, 0.0, -0.082 * h), 0.052, 0.051),
        ]
    } else {
        vec![
            (neck_base - Vec3::new(0.0, 0.0, 0.018), 0.068, 0.092),
            (rig.head + Vec3::new(0.0, 0.0, -0.082 * h), 0.052, 0.051),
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
            Ring::vertical(neck_base + Vec3::new(0.0, 0.0, -0.004), 0.070, 0.090),
            Ring::vertical(neck_base + Vec3::new(0.0, 0.0, 0.006), 0.060, 0.070),
            Ring::vertical(neck_base + Vec3::new(0.0, 0.0, 0.016), 0.052, 0.056),
        ];
        mesh.extend(&loft(&collar_rings, limb_seg, |_, _| collar, None, None));
    }

    // --- Cabeza: cráneo, cara, pelo y barba ---
    let head = rig.head;
    let jaw = 0.94 + 0.12 * b.face;
    let head_indices: &[usize] = if high {
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
    } else {
        &[0, 3, 6, 9, 12]
    };
    let head_rings: Vec<Ring> = head_indices
        .iter()
        .map(|index| {
            let (z, depth, head_width) = HEAD_PROFILE[*index];
            // La mandíbula se abre o se afina sólo en la mitad inferior.
            let lower = (-z / 0.11).clamp(0.0, 1.0);
            let factor = 1.0 + (jaw - 1.0) * lower;            Ring::vertical(
                head + Vec3::new(0.0, 0.0, z * h),
                depth * factor * h * HEAD_DEPTH_SCALE,
                head_width * factor * h * HEAD_WIDTH_SCALE,
            )
        })
        .collect();
    mesh.extend(&loft(
        &head_rings,
        head_seg,
        |segment, band| {
            let front = (std::f32::consts::TAU * segment as f32 / head_seg as f32).cos();
            let z = HEAD_PROFILE[head_indices[band]].0;
            if b.beard >= 1 && z < -0.025 && front > 0.15 {
                // Sombra de barba sobre la piel: la barba incipiente es sólo
                // sombra y la completa suma la cáscara del mentón.
                skin.lerp(hair, if b.beard == 1 { 0.42 } else { 0.30 })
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
        face_features(
            &mut mesh,
            head,
            h,
            jaw,
            skin,
            hair,
            &FaceParams::from_build(&b),
            head_seg,
        );
    } else {
        // A lo lejos alcanza con ojos oscuros.
        for side in [-1.0f32, 1.0] {
            let y = side * 0.030 * h;
            let x = head.x + 0.084 * h;
            let z = head.z + 0.002 * h;
            quad(
                &mut mesh,
                Vec3::new(x, head.y + y - 0.012 * h, z - 0.006 * h),
                Vec3::new(x, head.y + y + 0.012 * h, z - 0.006 * h),
                Vec3::new(x, head.y + y + 0.012 * h, z + 0.006 * h),
                Vec3::new(x, head.y + y - 0.012 * h, z + 0.006 * h),
                Color::rgb(32, 26, 24),
            );
        }
    }

    // Pelo y barba como volúmenes sobre el cráneo.
    hair_volume(&mut mesh, head, h, &b, detail);
    beard_volume(&mut mesh, head, h, jaw, hair, &b, detail);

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
            let cuff_band = (0..arm_rings.len() - 1)
                .filter(|band| sleeve_band(*band))
                .last();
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
        let leg_points: Vec<(Vec3, f32, f32)> = if high {
            vec![
                (hip, 0.090 * limbs, 0.088 * limbs),
                (hip + (knee - hip) * 0.35, 0.098 * limbs, 0.094 * limbs),
                (hip + (knee - hip) * 0.85, 0.076 * limbs, 0.074 * limbs),
                (knee, 0.072 * limbs, 0.070 * limbs),
                (sock_top, 0.070 * limbs, 0.068 * limbs),
                (sock_band, 0.069 * limbs, 0.067 * limbs),
                (
                    calf + Vec3::new(-0.014, 0.0, 0.0),
                    0.074 * limbs,
                    0.067 * limbs,
                ),
                (
                    knee + shin * (shin_len * 0.85),
                    0.050 * limbs,
                    0.048 * limbs,
                ),
                (ankle, 0.038 * limbs, 0.036 * limbs),
            ]
        } else {
            vec![
                (hip, 0.090 * limbs, 0.088 * limbs),
                (hip + (knee - hip) * 0.55, 0.092 * limbs, 0.088 * limbs),
                (knee, 0.072 * limbs, 0.070 * limbs),
                (sock_top, 0.068 * limbs, 0.066 * limbs),
                (ankle, 0.038 * limbs, 0.036 * limbs),
            ]
        };
        let sock_band_start = if high { 4 } else { 3 };
        mesh.extend(&loft(
            &path_rings(&leg_points),
            limb_seg,
            |_, band| {
                if band < sock_band_start {
                    skin_leg
                } else if high && band == sock_band_start {
                    kit.sock_band
                } else {
                    sock
                }
            },
            // La tapa de arriba queda bajo el short: si asoma, debe ser tela.
            Some(shorts),
            Some(sock.shade(0.9)),
        ));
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
    mesh
}

// ---------------------------------------------------------------------------
// Árbitro: mismo cuerpo de jugador con indumentaria de árbitro
// ---------------------------------------------------------------------------

/// Paleta de camisetas de árbitro, en orden de preferencia (el amarillo
/// clásico primero). Se elige la que más contrasta con los kits en cancha.
/// No hay verde: el árbitro se perdería contra el césped.
pub const REFEREE_SHIRTS: [Color; 4] = [
    Color::rgb(242, 208, 48),
    Color::rgb(40, 208, 220),
    Color::rgb(232, 64, 160),
    Color::rgb(250, 130, 40),
];

/// Tono de piel del árbitro (fijo: es el mismo en cada partido y captura).
pub const REFEREE_SKIN: Color = Color::rgb(206, 154, 114);

/// Distancia entre dos colores en RGB: alcanza para elegir el kit de árbitro
/// que no se confunde con el de ningún equipo.
fn color_distance(a: Color, b: Color) -> f32 {
    let dr = a.r() as f32 - b.r() as f32;
    let dg = a.g() as f32 - b.g() as f32;
    let db = a.b() as f32 - b.b() as f32;
    (dr * dr + dg * dg + db * db).sqrt()
}

/// Camiseta de árbitro que más se diferencia de todos los kits en cancha
/// (local, visitante y arqueros). Determinista: ante un empate gana la primera
/// de [`REFEREE_SHIRTS`].
pub fn referee_shirt_color(kits: &[Color]) -> Color {
    let mut best = REFEREE_SHIRTS[0];
    let mut best_distance = f32::NEG_INFINITY;
    for shirt in REFEREE_SHIRTS {
        let mut distance = f32::INFINITY;
        for kit in kits {
            distance = distance.min(color_distance(shirt, *kit));
        }
        if distance > best_distance {
            best = shirt;
            best_distance = distance;
        }
    }
    best
}

/// Contextura del árbitro: promedio, manga corta y botín negro.
pub fn referee_build() -> PlayerBuild {
    PlayerBuild {
        height: 1.0,
        width: 0.98,
        limbs: 0.94,
        head: 1.0,
        face: 0.55,
        keeper: false,
        sleeve: 0.2,
        socks: 0.86,
        hair: Color::rgb(38, 26, 18),
        hair_style: 0,
        beard: 0,
        glove: Color::rgb(232, 232, 238),
        boot: Color::rgb(18, 18, 22),
        dorsal: 0,
    }
}

/// Malla del árbitro: el mismo cuerpo low-poly de los jugadores con camiseta
/// contrastante, short y medias negros, y sin dorsal.
pub fn referee_mesh(rig: &PlayerRig, shirt: Color, detail: PlayerDetail) -> Mesh3 {
    player_mesh_with_kit(
        rig,
        &PlayerKit::referee(shirt),
        REFEREE_SKIN,
        &referee_build(),
        detail,
    )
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
        Self {
            eye_spacing: (0.027 + 0.006 * build.face) * build.head,
            eye_width: (0.0110 + 0.0030 * (1.0 - build.face)) * build.head,
            eye_height: (0.0055 + 0.0015 * unit(2)) * build.head,
            brow_thickness: (0.0040 + 0.0022 * unit(4)) * build.head,
            brow_tilt: unit(6) * 2.0 - 1.0,
            nose_width: (0.011 + 0.006 * build.face) * build.head,
            nose_protrusion: (0.016 + 0.008 * unit(8)) * build.head,
            mouth_width: (0.022 + 0.010 * build.face) * build.head,
            // La mayoría de las caras quedan neutras y algunas sonríen o se
            // ponen serias: no todos los jugadores tienen la misma expresión.
            mouth_curve: (unit(10) - 0.45) * 1.4,
            ear_size: (0.9 + 0.3 * unit(12)) * build.head,
            asymmetry: unit(14) * 2.0 - 1.0,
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
) -> Vec3 {    let (depth, width) = head_profile_at(z / h.max(1e-4), jaw);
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
    let surface = |y: f32, z: f32, forward: f32| {
        head_surface(head, h, jaw, y, z, forward, segments)
    };
    // Parche que sigue la cara: las esquinas se proyectan una por una, así
    // ninguna queda escondida detrás de la faceta del cráneo.
    let patch = |mesh: &mut Mesh3,
                 y0: f32,
                 y1: f32,
                 z0: f32,
                 z1: f32,
                 forward: f32,
                 color: Color| {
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
            eye_z - ht * 0.65,
            eye_z + ht * 0.75,
            0.0012,
            sclera,
        );
        // Iris, pupila y brillo: la mirada.
        patch(
            mesh,
            y - w * 0.48,
            y + w * 0.48,
            eye_z - ht * 0.55,
            eye_z + ht * 0.65,
            0.0018,
            p.iris,
        );
        patch(
            mesh,
            y - w * 0.20,
            y + w * 0.20,
            eye_z - ht * 0.30,
            eye_z + ht * 0.40,
            0.0024,
            Color::rgb(14, 11, 9),
        );
        patch(
            mesh,
            y - w * 0.34,
            y - w * 0.06,
            eye_z + ht * 0.22,
            eye_z + ht * 0.52,
            0.0030,
            Color::rgb(250, 250, 250),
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
            eye_z + ht * 0.95,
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
        // Ceja inclinada: arranca cerca del entrecejo y sube hacia la sien.
        let brow_z = eye_z + ht * 2.5;
        let tilt = (p.brow_tilt + side * 0.25 * p.asymmetry) * h * 0.003;
        let inner_y = y - side * w * 0.5;
        let outer_y = y + side * w * 1.3;
        let (y0, y1, t0, t1) = if inner_y <= outer_y {
            (inner_y, outer_y, -tilt, tilt)
        } else {
            (outer_y, inner_y, tilt, -tilt)
        };
        strip(
            mesh,
            y0,
            y1,
            (
                brow_z + t0 - p.brow_thickness,
                brow_z + t1 - p.brow_thickness,
            ),
            (
                brow_z + t0 + p.brow_thickness,
                brow_z + t1 + p.brow_thickness,
            ),
            0.0014,
            hair.shade(0.86),
        );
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

    // Boca: labios con expresión y línea de cierre.
    let mouth_z = -0.060 * h;
    let w = p.mouth_width;
    let curve = p.mouth_curve * h * 0.0045;
    let corner_z = mouth_z + curve;
    let lip_height = 0.0045 * h;
    for (y0, y1, z0, z1) in [
        (-w, 0.0f32, corner_z, mouth_z),
        (0.0, w, mouth_z, corner_z),
    ] {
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
/// Volumen de pelo según el peinado.
///
/// El anillo base va corrido hacia atrás: en la frente queda escondido dentro
/// del cráneo, pero a los costados y en la nuca sobresale y dibuja la línea de
/// pelo con espesor real, en vez de un casco flotante sobre la coronilla.
fn hair_volume(mesh: &mut Mesh3, head: Vec3, h: f32, build: &PlayerBuild, detail: PlayerDetail) {
    let hair = build.hair;
    let high = detail == PlayerDetail::High;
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
        _ => {
            // Corto parejo.
            rings.push(Ring::vertical(
                head + Vec3::new(-0.026 * h, 0.0, 0.006 * h),
                0.062 * h,
                0.088 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.0, 0.048 * h),
                0.086 * h,
                0.083 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.010 * h, 0.0, 0.088 * h),
                0.058 * h,
                0.061 * h,
            ));
            rings.push(Ring::vertical(
                head + Vec3::new(-0.014 * h, 0.0, 0.110 * h),
                0.022 * h,
                0.026 * h,
            ));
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
    }    // El pelo acompaña la forma real del cráneo (más profundo que ancho).
    for ring in &mut rings {
        ring.ru *= HEAD_DEPTH_SCALE;
        ring.rv *= HEAD_WIDTH_SCALE;
    }
    let last = rings.len().saturating_sub(1);
    mesh.extend(&loft(
        &rings,
        if high { 8 } else { 6 },
        |_, band| {
            // Raíz oscura abajo y mechones más claros arriba: el degradé da
            // volumen sin geometría extra.
            let t = band as f32 / last.max(1) as f32;
            hair.shade(0.90 + 0.14 * t)
        },
        None,
        Some(hair.shade(0.86)),
    ));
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
    if beard < 2 {
        return;
    }
    let high = detail == PlayerDetail::High;
    let segments = if high { 8 } else { 6 };
    // Los anillos quedan siempre por debajo de la boca: la barba cubre el
    // mentón y la mandíbula y deja los labios a la vista.
    let heights: &[f32] = if beard == 3 {
        &[-0.106, -0.094, -0.080]
    } else if high {
        &[-0.108, -0.098, -0.088, -0.078]
    } else {
        &[-0.108, -0.092, -0.076]
    };
    let rings: Vec<Ring> = heights
        .iter()
        .map(|z| {
            let (depth, width) = head_profile_at(*z, jaw);
            Ring::vertical(
                head + Vec3::new(0.008 * h, 0.0, z * h),
                depth * h * 1.03 * HEAD_DEPTH_SCALE,
                width * h * 1.06 * HEAD_WIDTH_SCALE,
            )
        })
        .collect();
    mesh.extend(&loft(
        &rings,
        segments,
        |_, band| hair.shade(if band == 0 { 0.84 } else { 0.95 }),
        None,
        Some(hair.shade(0.80)),
    ));
    // Bigote sobre el labio superior.
    let moustache = head_surface(head, h, jaw, 0.0, -0.050 * h, 0.004, segments);
    quad(
        mesh,
        Vec3::new(moustache.x, moustache.y - 0.014 * h, moustache.z - 0.003 * h),
        Vec3::new(moustache.x, moustache.y + 0.014 * h, moustache.z - 0.003 * h),
        Vec3::new(moustache.x, moustache.y + 0.012 * h, moustache.z + 0.005 * h),
        Vec3::new(moustache.x, moustache.y - 0.012 * h, moustache.z + 0.005 * h),
        hair.shade(0.90),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_rig::{rig_for, GaitInput};
    use rb_sim::PlayerPose as SimPose;

    const SKIN: Color = Color::rgb(214, 164, 124);
    const DETAILS: [PlayerDetail; 2] = [PlayerDetail::Low, PlayerDetail::High];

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
            assert!(ring.u.dot(axis).abs() < 1e-3, "anillo {index}: u fuera del plano");
            assert!(ring.v.dot(axis).abs() < 1e-3, "anillo {index}: v fuera del plano");
            assert!((ring.u.length() - 1.0).abs() < 1e-3);
            assert!((ring.v.length() - 1.0).abs() < 1e-3);
            assert!(ring.u.dot(ring.v).abs() < 1e-3, "anillo {index}: ejes no ortogonales");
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
            assert!(build.hair_style < 8, "peinado {}", build.hair_style);
            assert!(build.beard < 4, "barba {}", build.beard);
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
        for hair_style in 0..8u8 {
            for beard in 0..4u8 {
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
            let shirt = REFEREE_SHIRTS[0];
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
        }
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
        let shirt = REFEREE_SHIRTS[0];
        let referee = referee_mesh(&rig, shirt, PlayerDetail::High);
        let numbered = player_mesh_with_kit(
            &rig,
            &PlayerKit::for_team(shirt),
            REFEREE_SKIN,
            &referee_build(),
            PlayerDetail::High,
        );
        assert!(
            numbered.triangle_count() > referee.triangle_count(),
            "el jugador con dorsal debe sumar geometría: {} vs {}",
            numbered.triangle_count(),
            referee.triangle_count()
        );
    }

    #[test]
    fn referee_shirt_avoids_every_team_kit() {
        let kits = [
            Color::rgb(200, 48, 48),
            Color::rgb(48, 96, 200),
            Color::rgb(0, 170, 0),
            Color::rgb(255, 136, 0),
        ];
        let shirt = referee_shirt_color(&kits);
        for kit in kits {
            assert!(
                color_distance(shirt, kit) > 80.0,
                "el árbitro se confunde con el kit {kit:?}: {shirt:?}"
            );
        }
        // Determinista y sin kits en cancha cae al amarillo clásico.
        assert_eq!(shirt, referee_shirt_color(&kits));
        assert_eq!(referee_shirt_color(&[]), REFEREE_SHIRTS[0]);
        // Un equipo con el amarillo clásico empuja al árbitro a otro color.
        assert_ne!(
            referee_shirt_color(&[REFEREE_SHIRTS[0], REFEREE_SHIRTS[0]]),
            REFEREE_SHIRTS[0]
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
        for detail in DETAILS {
            let mesh = player_mesh(&rig, Color::RED, SKIN, &PlayerBuild::neutral(), detail);
            println!(
                "{detail:?}: {} triángulos, {} vértices",
                mesh.triangle_count(),
                mesh.vertices.len()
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
    }
}
