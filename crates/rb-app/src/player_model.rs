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
}

impl PlayerKit {
    /// Kit de un equipo: short, medias y cuello derivan de la camiseta.
    pub fn for_team(shirt: Color) -> Self {
        Self {
            shirt,
            shorts: shirt.shade(0.60),
            socks: shirt.shade(1.02),
            collar: shirt.lerp(Color::WHITE, 0.45),
            sock_band: shirt.shade(1.18),
            number: true,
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
            8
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

// ---------------------------------------------------------------------------
// Malla del jugador
// ---------------------------------------------------------------------------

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
    // Perfil del torso: cintura angosta, pecho ancho y una pendiente de
    // trapecio que baja hasta el cuello en vez de cortar en una repisa plana.
    let torso_profile = [
        (rig.pelvis - Vec3::new(0.0, 0.0, 0.06), 0.100, 0.140),
        (rig.pelvis + spine * 0.25, 0.092, 0.126),
        (rig.pelvis + spine * 0.55, 0.102, 0.142),
        (rig.chest, 0.112, 0.168),
        (rig.chest + upper * 0.50, 0.112, 0.184),
        (rig.chest + upper * 0.82, 0.102, 0.178),
        (rig.chest + upper * 0.97, 0.088, 0.156),
        (rig.chest + upper * 1.04, 0.068, 0.104),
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
    mesh.extend(&loft(
        &torso_rings,
        torso_seg,
        |_, band| {
            if band == 0 {
                shirt.shade(0.92)
            } else if band + 1 >= torso_rings.len() - 1 {
                shirt.shade(1.03)
            } else {
                shirt
            }
        },
        Some(shirt.shade(0.80)),
        Some(shirt.shade(0.94)),
    ));

    // Número en la espalda: panel fino que sigue la superficie posterior.
    if kit.number {
        mesh.extend_translated(
            &Mesh3::cuboid(
                Vec3::new(0.012, 0.070, 0.092),
                rb_render::contrast_color(shirt).shade(0.88),
            ),
            rig.chest + Vec3::new(-0.108, 0.0, 0.010),
        );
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
        |_, _| shorts,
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
    let neck_base = rig.chest + upper * 1.0;
    let neck_points = if high {
        vec![
            (neck_base - Vec3::new(0.0, 0.0, 0.020), 0.072, 0.068),
            (neck_base + Vec3::new(0.0, 0.0, 0.035), 0.056, 0.053),
            (rig.head + Vec3::new(0.0, 0.0, -0.085 * h), 0.056, 0.053),
        ]
    } else {
        vec![
            (neck_base - Vec3::new(0.0, 0.0, 0.015), 0.068, 0.064),
            (rig.head + Vec3::new(0.0, 0.0, -0.085 * h), 0.056, 0.053),
        ]
    };
    mesh.extend(&loft(
        &path_rings(&neck_points),
        limb_seg,
        |_, _| skin.shade(0.94),
        None,
        None,
    ));
    if high {
        let collar_rings = [
            Ring::vertical(neck_base - Vec3::new(0.0, 0.0, 0.016), 0.066, 0.064),
            Ring::vertical(neck_base + Vec3::new(0.0, 0.0, 0.006), 0.059, 0.057),
            Ring::vertical(neck_base + Vec3::new(0.0, 0.0, 0.020), 0.054, 0.052),
        ];
        mesh.extend(&loft(&collar_rings, limb_seg, |_, _| collar, None, None));
    }

    // --- Cabeza: loft de cráneo con mandíbula, pómulos y frente ---
    let head = rig.head;
    let head_profile = [
        (-0.105, 0.030, 0.034),
        (-0.093, 0.046, 0.050),
        (-0.076, 0.062, 0.065),
        (-0.052, 0.077, 0.077),
        (-0.022, 0.086, 0.083),
        (0.008, 0.090, 0.085),
        (0.038, 0.088, 0.083),
        (0.066, 0.078, 0.076),
        (0.090, 0.050, 0.054),
    ];
    let head_indices: &[usize] = if high {
        &[0, 1, 2, 3, 4, 5, 6, 7, 8]
    } else {
        &[0, 2, 4, 6, 8]
    };
    // La mandíbula varía por jugador: cara ancha y cuadrada o fina y alargada.
    let jaw = 0.94 + 0.12 * b.face;
    let head_rings: Vec<Ring> = head_indices
        .iter()
        .map(|index| {
            let (z, depth, head_width) = head_profile[*index];
            let (depth, head_width) = if *index <= 3 {
                (depth * jaw, head_width * jaw)
            } else {
                (depth, head_width)
            };
            Ring::vertical(head + Vec3::new(0.0, 0.0, z * h), depth * h, head_width * h)
        })
        .collect();
    let beard = b.beard;
    mesh.extend(&loft(
        &head_rings,
        head_seg,
        |segment, band| {
            let front = (std::f32::consts::TAU * segment as f32 / head_seg as f32).cos();
            let facial_hair = match beard {
                1 if band <= 2 && front > 0.2 => Some(skin.lerp(hair, 0.4)),
                2 if band <= 2 && front > 0.0 => Some(hair.shade(0.92)),
                3 if front > 0.2 && (band == 0 || band == 2) => Some(hair.shade(0.92)),
                _ => None,
            };
            facial_hair.unwrap_or_else(|| {
                skin.shade(if band <= 1 {
                    0.97
                } else if band >= 5 {
                    1.02
                } else {
                    1.0
                })
            })
        },
        Some(skin.shade(0.92)),
        Some(skin),
    ));
    if high {
        // Pómulos: dos bultos apenas marcados sobre la cara media.
        for side in [-1.0f32, 1.0] {
            mesh.extend_translated(
                &Mesh3::sphere(1.0, 1, 3, skin.shade(1.01)).scaled(Vec3::new(
                    0.010 * h,
                    0.018 * h,
                    0.010 * h,
                )),
                head + Vec3::new(0.070 * h, side * 0.052 * h, -0.016 * h),
            );
        }
        // Nariz: cuña de tres caras pegada a la cara.
        let x0 = head.x + 0.086 * h;
        let nose_half = (0.015 + 0.005 * b.face) * h;
        let nose_len = (0.026 + 0.008 * b.face) * h;
        let bridge = Vec3::new(x0, head.y, head.z + 0.020 * h);
        let left = Vec3::new(x0 - 0.002 * h, head.y - nose_half, head.z - 0.028 * h);
        let right = Vec3::new(x0 - 0.002 * h, head.y + nose_half, head.z - 0.028 * h);
        let tip = Vec3::new(x0 + nose_len, head.y, head.z - 0.030 * h);
        let nose = skin.shade(0.90);
        triangle(&mut mesh, bridge, left, tip, nose);
        triangle(&mut mesh, bridge, tip, right, nose);
        triangle(&mut mesh, left, right, tip, nose.shade(0.9));
        // Ojos: esclerótica clara y pupila oscura apoyadas sobre la curva real
        // de la cara (si no, quedan como una máscara flotante).
        let surface_x = |y: f32| {
            let half = (0.085 * h).max(1e-4);
            let inside = (1.0 - (y / half).powi(2)).max(0.0);
            0.090 * h * inside.sqrt()
        };
        for side in [-1.0f32, 1.0] {
            let y = side * 0.030 * h;
            let x = head.x + surface_x(y) * 0.995 + 0.001;
            let z = head.z + 0.002 * h;
            quad(
                &mut mesh,
                Vec3::new(x, head.y + y - 0.011 * h, z - 0.005 * h),
                Vec3::new(x, head.y + y + 0.011 * h, z - 0.006 * h),
                Vec3::new(x, head.y + y + 0.011 * h, z + 0.006 * h),
                Vec3::new(x, head.y + y - 0.011 * h, z + 0.005 * h),
                Color::rgb(232, 228, 220),
            );
            quad(
                &mut mesh,
                Vec3::new(x + 0.002 * h, head.y + y - 0.0045 * h, z - 0.0045 * h),
                Vec3::new(x + 0.002 * h, head.y + y + 0.0045 * h, z - 0.0045 * h),
                Vec3::new(x + 0.002 * h, head.y + y + 0.0045 * h, z + 0.0045 * h),
                Vec3::new(x + 0.002 * h, head.y + y - 0.0045 * h, z + 0.0045 * h),
                Color::rgb(30, 24, 22),
            );
            // Párpado: una sombra fina arriba del ojo lo hunde en la cara.
            quad(
                &mut mesh,
                Vec3::new(x + 0.001 * h, head.y + y - 0.011 * h, z + 0.006 * h),
                Vec3::new(x + 0.001 * h, head.y + y + 0.011 * h, z + 0.006 * h),
                Vec3::new(x + 0.001 * h, head.y + y + 0.011 * h, z + 0.009 * h),
                Vec3::new(x + 0.001 * h, head.y + y - 0.011 * h, z + 0.009 * h),
                skin.shade(0.82),
            );
            // Arco superciliar: el hueso de la ceja, apenas salido.
            mesh.extend_translated(
                &Mesh3::cuboid(
                    Vec3::new(0.014 * h, 0.036 * h, 0.010 * h),
                    skin.shade(0.99),
                ),
                head + Vec3::new(0.072 * h, y, 0.032 * h),
            );
            // Ceja: apenas arqueada sobre el ojo.
            quad(
                &mut mesh,
                Vec3::new(x + 0.001 * h, head.y + y - 0.014 * h, z + 0.013 * h),
                Vec3::new(x + 0.001 * h, head.y + y + 0.013 * h, z + 0.014 * h),
                Vec3::new(x + 0.001 * h, head.y + y + 0.013 * h, z + 0.019 * h),
                Vec3::new(x + 0.001 * h, head.y + y - 0.014 * h, z + 0.018 * h),
                hair.shade(0.85),
            );
        }
        // Boca: labio superior, línea oscura y labio inferior sobre la curva.
        let mouth_y = 0.020 * h;
        let mouth_x = head.x + surface_x(mouth_y) * 0.99 + 0.001;
        let mouth_half = (0.022 + 0.008 * b.face) * h;
        quad(
            &mut mesh,
            Vec3::new(mouth_x, head.y - mouth_half, head.z - 0.066 * h),
            Vec3::new(mouth_x, head.y + mouth_half, head.z - 0.066 * h),
            Vec3::new(mouth_x, head.y + mouth_half, head.z - 0.060 * h),
            Vec3::new(mouth_x, head.y - mouth_half, head.z - 0.060 * h),
            skin.shade(0.78),
        );
        quad(
            &mut mesh,
            Vec3::new(mouth_x, head.y - mouth_half * 0.85, head.z - 0.060 * h),
            Vec3::new(mouth_x, head.y + mouth_half * 0.85, head.z - 0.060 * h),
            Vec3::new(mouth_x, head.y + mouth_half * 0.85, head.z - 0.056 * h),
            Vec3::new(mouth_x, head.y - mouth_half * 0.85, head.z - 0.056 * h),
            skin.shade(0.82),
        );
        // Orejas.
        for side in [-1.0f32, 1.0] {
            mesh.extend_translated(
                &Mesh3::sphere(1.0, 1, 3, skin.shade(0.95)).scaled(Vec3::new(
                    0.010 * h,
                    0.008 * h,
                    0.022 * h,
                )),
                head + Vec3::new(-0.010 * h, side * 0.078 * h, -0.004 * h),
            );
            // Patilla: pelo corto delante de la oreja, del color del peinado.
            mesh.extend_translated(
                &Mesh3::cuboid(
                    Vec3::new(0.018 * h, 0.010 * h, 0.050 * h),
                    hair.shade(0.95),
                ),
                head + Vec3::new(-0.006 * h, side * 0.080 * h, 0.008 * h),
            );
        }
    } else {
        // A lo lejos alcanza con ojos oscuros y la boca.
        for side in [-1.0f32, 1.0] {
            let y = side * 0.030 * h;
            let x = head.x + 0.085 * h;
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

    // --- Pelo: casco sobre la coronilla según el peinado ---
    let mut hair_rings: Vec<Ring> = Vec::new();
    match b.hair_style {
        6 => {} // pelado
        2 => {
            // Rapado: casco fino y pegado.
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.004 * h, 0.0, 0.050 * h),
                0.085 * h,
                0.082 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.0, 0.086 * h),
                0.058 * h,
                0.061 * h,
            ));
        }
        1 => {
            // Alto con volumen.
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.004 * h, 0.0, 0.052 * h),
                0.088 * h,
                0.085 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.008 * h, 0.0, 0.100 * h),
                0.066 * h,
                0.070 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.010 * h, 0.0, 0.124 * h),
                0.030 * h,
                0.034 * h,
            ));
        }
        3 => {
            // Largo atrás: el último anillo vive detrás del cráneo.
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.0, 0.048 * h),
                0.086 * h,
                0.083 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.014 * h, 0.0, 0.086 * h),
                0.070 * h,
                0.072 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.030 * h, 0.0, 0.060 * h),
                0.070 * h,
                0.074 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.040 * h, 0.0, 0.010 * h),
                0.055 * h,
                0.070 * h,
            ));
        }
        4 => {
            // Raya al costado: casco corrido.
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.004 * h, 0.006 * h, 0.050 * h),
                0.086 * h,
                0.083 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.010 * h, 0.094 * h),
                0.062 * h,
                0.066 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.008 * h, 0.014 * h, 0.110 * h),
                0.028 * h,
                0.032 * h,
            ));
        }
        5 => {
            // Afro: volumen parejo alrededor.
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.0, 0.056 * h),
                0.096 * h,
                0.093 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.010 * h, 0.0, 0.104 * h),
                0.080 * h,
                0.084 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.012 * h, 0.0, 0.134 * h),
                0.038 * h,
                0.042 * h,
            ));
        }
        7 => {
            // Rodete: casco corto con un moño atrás.
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.004 * h, 0.0, 0.050 * h),
                0.085 * h,
                0.082 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.0, 0.090 * h),
                0.060 * h,
                0.063 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.030 * h, 0.0, 0.096 * h),
                0.020 * h,
                0.018 * h,
            ));
        }
        _ => {
            // Corto parejo.
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.004 * h, 0.0, 0.048 * h),
                0.085 * h,
                0.082 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.006 * h, 0.0, 0.088 * h),
                0.060 * h,
                0.063 * h,
            ));
            hair_rings.push(Ring::vertical(
                head + Vec3::new(-0.008 * h, 0.0, 0.106 * h),
                0.024 * h,
                0.028 * h,
            ));
        }
    }
    if hair_rings.len() >= 2 {
        let last = hair_rings.len() - 1;
        mesh.extend(&loft(
            &hair_rings,
            head_seg,
            |_, band| {
                if band == last - 1 {
                    hair.shade(0.92)
                } else {
                    hair
                }
            },
            None,
            Some(hair.shade(0.88)),
        ));
    }

    // --- Brazos: deltoides, bíceps, codo, antebrazo y mano ---
    let long_sleeve = b.sleeve >= 0.9;
    for index in 0..2 {
        let shoulder = rig.shoulders[index];
        let elbow = rig.elbows[index];
        let hand = rig.hands[index];
        let arm_dir = (elbow - shoulder).normalized_or(Vec3::new(0.0, 0.0, -1.0));
        let fore_dir = (hand - elbow).normalized_or(arm_dir);
        let upper_len = (elbow - shoulder).length();
        let fore_len = (hand - elbow).length();
        let arm_len = (upper_len + fore_len).max(0.1);
        let sleeve_len = (0.08 + 0.50 * b.sleeve).min(arm_len * 0.95);
        let sleeve_fraction = sleeve_len / arm_len;

        let arm_points: Vec<(Vec3, f32, f32)> = if high {
            vec![
                // Anillo deltoides bien ancho: tapa la unión con el torso y da
                // el hombro redondeado sin una costura visible.
                (shoulder + arm_dir * 0.018, 0.067, 0.064),
                (shoulder + (elbow - shoulder) * 0.40, 0.053, 0.051),
                (shoulder + (elbow - shoulder) * 0.80, 0.046, 0.044),
                (elbow, 0.042, 0.041),
                (elbow + (hand - elbow) * 0.55, 0.046, 0.043),
                (hand - fore_dir * 0.030, 0.030, 0.028),
            ]
        } else {
            vec![
                (shoulder + arm_dir * 0.018, 0.064, 0.061),
                (shoulder + (elbow - shoulder) * 0.70, 0.048, 0.046),
                (elbow, 0.042, 0.041),
                (hand - fore_dir * 0.030, 0.032, 0.030),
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
        let arm_color = |band: usize| -> Color {
            let midpoint = (distances[band] + distances[band + 1]) * 0.5 / arm_len;
            if midpoint < sleeve_fraction {
                shirt.shade(1.02)
            } else if long_sleeve {
                if midpoint < 0.92 {
                    shirt.shade(0.98)
                } else {
                    skin
                }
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

        // Mano: palma aplanada (más ancha que profunda) con surcos de dedos
        // pintados por segmento y pulgar aparte.
        let hand_points: Vec<(Vec3, f32, f32)> = if b.keeper {
            vec![
                (hand - fore_dir * 0.030, 0.030, 0.038),
                (hand + fore_dir * 0.045, 0.038, 0.055),
                (hand + fore_dir * 0.105, 0.030, 0.044),
            ]
        } else if high {
            vec![
                (hand - fore_dir * 0.030, 0.022, 0.026),
                (hand + fore_dir * 0.040, 0.026, 0.040),
                (hand + fore_dir * 0.100, 0.019, 0.030),
            ]
        } else {
            vec![
                (hand - fore_dir * 0.030, 0.024, 0.026),
                (hand + fore_dir * 0.080, 0.022, 0.032),
            ]
        };
        let (hand_color, cuff_color) = if b.keeper {
            (b.glove, b.glove.shade(0.82))
        } else {
            (skin.shade(1.04), skin.shade(0.96))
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
            // Pulgar: corto, hacia adentro y algo adelante, del lado del cuerpo.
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
            Some(skin_leg),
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
            low.triangle_count() <= 520,
            "la malla lejana es cara: {}",
            low.triangle_count()
        );
        assert!(
            high.triangle_count() <= 1200,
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
                        1200
                    } else {
                        520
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
