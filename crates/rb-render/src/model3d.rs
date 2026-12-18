//! Modelos 3D low-poly desde primitivas: jugador humanoide.
//!
//! Z hacia arriba, origen entre los pies, medidas en metros.

use crate::color::Color;
use crate::pitch::{NetReaction, Vec3, GOAL_NET_DEPTH};
use crate::raster3d::Mesh3;
use crate::weather::Wind;
use std::sync::OnceLock;

/// Altura aproximada de un jugador en metros.
pub const PLAYER_HEIGHT: f32 = 1.8;

fn clamp01(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

/// Pose de animacion de un jugador.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlayerPose {
    pub stride: f32,
    pub kick: f32,
    pub lift: f32,
    pub dive: f32,
    /// Inclinación lateral del tren superior (-1 izquierda, 1 derecha).
    pub lean: f32,
    /// Brazos levantados (0 = abajo, 1 = manos sobre la cabeza).
    pub arm_raise: f32,
}

impl PlayerPose {
    pub const IDLE: PlayerPose = PlayerPose {
        stride: 0.0,
        kick: 0.0,
        lift: 0.0,
        dive: 0.0,
        lean: 0.0,
        arm_raise: 0.0,
    };

    pub fn running(stride: f32) -> PlayerPose {
        PlayerPose { stride: clamp01(stride), ..PlayerPose::IDLE }
    }

    pub fn normalized(self) -> PlayerPose {
        PlayerPose {
            stride: clamp01(self.stride),
            kick: clamp01(self.kick),
            lift: clamp01(self.lift),
            dive: if self.dive.is_finite() { self.dive.clamp(-1.0, 1.0) } else { 0.0 },
            lean: if self.lean.is_finite() { self.lean.clamp(-1.0, 1.0) } else { 0.0 },
            arm_raise: clamp01(self.arm_raise),
        }
    }

    pub fn is_idle(self) -> bool {
        let p = self.normalized();
        p.stride == 0.0 && p.kick == 0.0 && p.lift == 0.0 && p.dive == 0.0 && p.lean == 0.0 && p.arm_raise == 0.0
    }
}

fn shift(mesh: &mut Mesh3, offset: Vec3) {
    for v in mesh.vertices.iter_mut() {
        v.x += offset.x;
        v.y += offset.y;
        v.z += offset.z;
    }
}

/// Cuadrilátero de dos triángulos con el orden de vértices dado.
fn quad(mesh: &mut Mesh3, a: Vec3, b: Vec3, c: Vec3, d: Vec3, color: Color) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.extend([a, b, c, d]);
    mesh.triangles.push([base, base + 1, base + 2]);
    mesh.triangles.push([base, base + 2, base + 3]);
    mesh.colors.push(color);
    mesh.colors.push(color);
}

/// Agrega una caja centrada en `center`.
fn part(mesh: &mut Mesh3, size: Vec3, center: Vec3, color: Color) {
    mesh.extend_translated(&Mesh3::cuboid(size, color), center);
}

/// Agrega un miembro (brazo, pierna) aproximándolo con `steps` cajas cortas
/// alineadas al eje dominante de cada tramo.
///
/// El rasterizador no tiene rotaciones arbitrarias, así que un segmento
/// inclinado se arma como una cadena de cajas: a la escala en que se ve un
/// jugador (decenas de píxeles) se lee como un miembro continuo y permite
/// poses expresivas (pierna de remate horizontal, brazos en alto, estirada).
fn limb(mesh: &mut Mesh3, from: Vec3, to: Vec3, steps: usize, thickness: f32, color: Color) {
    let steps = steps.max(1);
    let delta = to - from;
    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        let center = from + delta * t;
        let segment = delta * (1.0 / steps as f32);
        let (ax, ay, az) = (segment.x.abs(), segment.y.abs(), segment.z.abs());
        let size = if ax >= ay && ax >= az {
            Vec3::new(ax + thickness, thickness, thickness)
        } else if ay >= az {
            // Tramo lateral (estirada, brazos abiertos): la caja se estira en y.
            Vec3::new(thickness, ay + thickness, thickness)
        } else {
            Vec3::new(thickness, thickness, az + thickness)
        };
        part(mesh, size, center, color);
    }
}

/// Malla del jugador: silueta humana con kit, cabeza con pelo, medias, botines y
/// extremidades articuladas.
///
/// El modelo mira hacia `+x` (igual que la convención de [`crate::Transform3`]:
/// el `yaw` de la transformación apunta el eje local `x` hacia la dirección de
/// mirada del jugador), con `z` hacia arriba y el origen entre los pies.
///
/// Las proporciones son de jugador adulto (~1.8 m): piernas largas, torso en
/// dos tramos (pecho ancho, cintura angosta), hombros redondeados y cabeza
/// chica. La pose anima cadera, rodillas, brazos y torso a la vez.
pub fn player_mesh(pose: &PlayerPose, kit: Color, skin: Color) -> Mesh3 {
    let pose = pose.normalized();
    let stride = pose.stride;
    let kick = pose.kick;
    let lift = pose.lift;
    let dive = pose.dive;
    let dive_abs = dive.abs();
    let lean = pose.lean;
    let arm_raise = pose.arm_raise;
    let mut mesh = Mesh3::default();

    // Alturas base (metros).
    let hip_z = 0.96;
    let skin_leg = skin.shade(0.96);
    let sock = kit.shade(1.02);
    let boot = Color::rgb(24, 24, 28);
    let sole = Color::rgb(12, 12, 14);
    let hair = Color::rgb(40, 28, 20);
    // Colores derivados del kit: canchas oscuras para el short, vivos claros
    // para cuello y mangas.
    let shorts = kit.shade(0.58);
    let trim = kit.lerp(Color::WHITE, 0.55);

    // Inclinación del torso: lateral por el giro, hacia atrás en el remate.
    let torso_x = -kick * 0.06 + lift * 0.02;
    let torso_side = lean * 0.13;
    let hip_center = Vec3::new(torso_x * 0.35, torso_side * 0.30, hip_z);

    // --- Cadera y short ---
    part(
        &mut mesh,
        Vec3::new(0.27, 0.33, 0.20),
        hip_center,
        shorts,
    );
    for sign in [-1.0f32, 1.0] {
        part(
            &mut mesh,
            Vec3::new(0.23, 0.17, 0.15),
            hip_center + Vec3::new(0.0, sign * 0.09, -0.10),
            shorts.shade(0.92),
        );
    }
    // Cintura y pecho: dos tramos para que la silueta no sea un ladrillo.
    let waist = Vec3::new(
        hip_center.x + torso_x * 0.4,
        hip_center.y + torso_side * 0.55,
        hip_z + 0.17,
    );
    part(&mut mesh, Vec3::new(0.23, 0.28, 0.16), waist, kit.shade(0.96));
    let chest = Vec3::new(
        hip_center.x + torso_x,
        hip_center.y + torso_side,
        hip_z + 0.34,
    );
    part(&mut mesh, Vec3::new(0.26, 0.36, 0.22), chest, kit);
    // Hombros redondeados y mangas cortas.
    let shoulder_z = chest.z + 0.10;
    for sign in [-1.0f32, 1.0] {
        let shoulder = Vec3::new(chest.x, chest.y + sign * 0.175, shoulder_z);
        part(
            &mut mesh,
            Vec3::new(0.16, 0.12, 0.13),
            shoulder,
            kit.shade(1.08),
        );
    }
    // Cuello corto.
    part(
        &mut mesh,
        Vec3::new(0.09, 0.09, 0.09),
        Vec3::new(chest.x * 0.9, chest.y, shoulder_z + 0.05),
        skin.shade(0.86),
    );
    // Número en la espalda: panel fino de color contrastante.
    part(
        &mut mesh,
        Vec3::new(0.02, 0.13, 0.11),
        Vec3::new(chest.x - 0.14, chest.y, chest.z),
        crate::pitch::contrast_color(kit).shade(0.85),
    );

    // --- Cabeza, pelo y cara ---
    let head = Vec3::new(
        chest.x + 0.035 + kick * 0.04,
        chest.y + torso_side * 0.55,
        shoulder_z + 0.17,
    );
    mesh.extend_translated(&Mesh3::sphere(0.115, 4, 8, skin), head);
    // Casco de pelo: esfera achatada y corrida hacia atrás/arriba.
    mesh.extend_translated(
        &Mesh3::sphere(1.0, 3, 6, hair).scaled(Vec3::new(0.118, 0.120, 0.085)),
        head + Vec3::new(-0.012, 0.0, 0.045),
    );

    // --- Piernas ---
    for sign in [-1.0f32, 1.0] {
        let hip = Vec3::new(hip_center.x, hip_center.y + sign * 0.10, hip_z - 0.06);
        // La pierna de signo +1 remata; en la estirada ambas van al costado.
        let kicking = if sign > 0.0 { kick } else { 0.0 };
        let foot = if dive_abs > 0.05 {
            Vec3::new(
                stride * 0.10 * sign,
                hip.y + dive.signum() * (0.34 + 0.42 * dive_abs),
                0.12 + dive_abs * 0.22,
            )
        } else if lift > 0.05 {
            // Salto: rodillas recogidas.
            Vec3::new(
                0.10 + lift * 0.10 + stride * 0.18 * sign,
                hip.y,
                0.20 + lift * 0.30,
            )
        } else if kicking > 0.0 {
            Vec3::new(0.20 + kicking * 0.62, hip.y, 0.08 + kicking * 0.40)
        } else if sign > 0.0 {
            // Pierna de atrás: el talón sube con la zancada.
            Vec3::new(-stride * 0.26, hip.y, 0.08 + stride * 0.16)
        } else {
            Vec3::new(stride * 0.32, hip.y, 0.08)
        };
        // Rodilla: adelantada respecto de la recta cadera-pie cuando la pierna
        // va atrás o remata (la articulación se dobla hacia adelante).
        let bend = if dive_abs > 0.05 {
            0.02
        } else if kicking > 0.0 {
            kicking * 0.10
        } else if sign > 0.0 {
            0.04 + stride * 0.16
        } else {
            0.03 + stride * 0.04
        };
        let knee = hip + (foot - hip) * 0.52 + Vec3::new(bend, 0.0, 0.03);
        // Muslo: short arriba y piel abajo.
        let thigh_mid = hip + (knee - hip) * 0.45;
        limb(&mut mesh, hip, thigh_mid, 1, 0.155, shorts.shade(0.94));
        limb(&mut mesh, thigh_mid, knee, 1, 0.135, skin_leg);
        // Canilla, media y banda de la media.
        let sock_top = knee + (foot - knee) * 0.42;
        limb(&mut mesh, knee, sock_top, 1, 0.125, skin_leg);
        limb(&mut mesh, sock_top, foot, 2, 0.115, sock);
        part(
            &mut mesh,
            Vec3::new(0.13, 0.13, 0.035),
            sock_top,
            trim,
        );
        // Botín: caña, empeine y suela.
        part(
            &mut mesh,
            Vec3::new(0.10, 0.10, 0.07),
            foot + Vec3::new(0.0, 0.0, 0.02),
            boot,
        );
        part(
            &mut mesh,
            Vec3::new(0.20, 0.09, 0.055),
            foot + Vec3::new(0.06, 0.0, -0.015),
            boot.shade(1.15),
        );
        part(
            &mut mesh,
            Vec3::new(0.23, 0.10, 0.022),
            foot + Vec3::new(0.055, 0.0, -0.045),
            sole,
        );
    }

    // --- Brazos ---
    for sign in [-1.0f32, 1.0] {
        let shoulder = Vec3::new(chest.x, chest.y + sign * 0.20, shoulder_z - 0.01);
        // Balanceo contrario a la pierna del mismo lado, o brazos arriba.
        let swing = -stride * 0.22 * sign;
        let hand = if dive_abs > 0.05 {
            // Estirada: las manos van hacia el lado del salto.
            Vec3::new(
                chest.x + 0.05,
                chest.y + sign * 0.26 + dive.signum() * 0.62,
                shoulder_z + 0.02 + dive_abs * 0.16,
            )
        } else if arm_raise > 0.0 {
            // Festejo: manos por encima de la cabeza.
            let raised = Vec3::new(
                chest.x + 0.02,
                chest.y + sign * 0.22,
                shoulder_z + 0.44,
            );
            let down = Vec3::new(swing, chest.y + sign * 0.27, shoulder_z - 0.40);
            down + (raised - down) * arm_raise
        } else if lift > 0.05 {
            // Salto: brazos arriba para impulsarse.
            Vec3::new(swing, chest.y + sign * 0.28, shoulder_z + 0.18 + lift * 0.24)
        } else if kick > 0.05 {
            // Remate: un brazo adelante y el otro atrás para equilibrar.
            Vec3::new(
                swing + kick * 0.16 * sign,
                chest.y + sign * 0.28,
                shoulder_z - 0.26 + kick * 0.10,
            )
        } else {
            Vec3::new(swing, chest.y + sign * 0.27, shoulder_z - 0.40)
        };
        let elbow = shoulder + (hand - shoulder) * 0.5 + Vec3::new(-0.02, 0.0, -0.03);
        limb(&mut mesh, shoulder, elbow, 1, 0.105, skin);
        limb(&mut mesh, elbow, hand, 1, 0.095, skin.shade(0.96));
        part(&mut mesh, Vec3::new(0.07, 0.07, 0.07), hand, skin.shade(1.06));
    }

    if lift > 0.0 {
        shift(&mut mesh, Vec3::new(0.0, 0.0, lift * 0.42));
    }

    mesh
}

/// Malla del arco reglamentario: postes y travesaño, 7.32 x 2.44 m.
pub fn goal_frame_mesh() -> Mesh3 {
    static CACHE: OnceLock<Mesh3> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut mesh = Mesh3::default();

            let post = Mesh3::cuboid(Vec3::new(0.12, 0.12, 2.44), Color::WHITE);
            mesh.extend_translated(&post, Vec3::new(-3.66, 0.0, 1.22));
            mesh.extend_translated(&post, Vec3::new(3.66, 0.0, 1.22));

            let crossbar = Mesh3::cuboid(Vec3::new(7.56, 0.12, 0.12), Color::WHITE);
            mesh.extend_translated(&crossbar, Vec3::new(0.0, 0.0, 2.38));

            mesh
        })
        .clone()
}

/// Banderín de esquina: asta blanca con bandera de esquina.
pub fn corner_flag_mesh() -> Mesh3 {
    static CACHE: OnceLock<Mesh3> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut mesh = Mesh3::default();

            let pole = Mesh3::cuboid(Vec3::new(0.04, 0.04, 1.5), Color::WHITE);
            mesh.extend_translated(&pole, Vec3::new(0.0, 0.0, 0.75));

            let flag = Mesh3::cuboid(Vec3::new(0.3, 0.12, 0.02), Color::RED);
            mesh.extend_translated(&flag, Vec3::new(0.16, 0.0, 1.44));

            mesh
        })
        .clone()
}

/// Banderín de esquina con la tela ondeando con el viento.
///
/// La bandera es una grilla de cuadriláteros de doble cara (se ve desde los dos
/// lados de la cancha) y cada vértice se desplaza con [`Wind::sway`], que es
/// determinista en el tiempo: el mismo cuadro da la misma tela. Con
/// [`Wind::CALM`] queda plana.
pub fn corner_flag_mesh_wind(time: f32, wind: Wind) -> Mesh3 {
    let mut mesh = Mesh3::default();
    let pole = Mesh3::cuboid(Vec3::new(0.04, 0.04, 1.5), Color::WHITE);
    mesh.extend_translated(&pole, Vec3::new(0.0, 0.0, 0.75));
    const COLS: usize = 3;
    const ROWS: usize = 2;
    let width = 0.34f32;
    let height = 0.18f32;
    // La tela cuelga del asta; el borde del asta no se mueve.
    let base = Vec3::new(0.02, 0.0, 1.42);
    let point = |col: usize, row: usize| -> Vec3 {
        let u = col as f32 / COLS as f32;
        let v = row as f32 / ROWS as f32;
        let flutter = wind.sway(time, (col * 7 + row * 13) as u32) * u;
        base + Vec3::new(
            u * width,
            flutter * 0.6,
            (v - 0.5) * height + flutter * 0.25,
        )
    };
    for col in 0..COLS {
        for row in 0..ROWS {
            let color = if (col + row) % 2 == 0 {
                Color::rgb(214, 42, 48)
            } else {
                Color::rgb(188, 30, 38)
            };
            let (a, b, c, d) = (
                point(col, row),
                point(col + 1, row),
                point(col + 1, row + 1),
                point(col, row + 1),
            );
            // Dos caras: la bandera se ve desde los dos lados.
            quad(&mut mesh, a, b, c, d, color);
            quad(&mut mesh, d, c, b, a, color.shade(0.92));
        }
    }
    mesh
}

/// Grosor de cada hilo de la red (metros): fino para que de cerca se lea como
/// malla y no como barrotes.
pub const NET_THREAD: f32 = 0.018;

/// Agrega un tramo de red como un cuboide fino alineado a los ejes.
fn net_thread(mesh: &mut Mesh3, a: Vec3, b: Vec3, color: Color) {
    let center = (a + b) * 0.5;
    let delta = b - a;
    let size = Vec3::new(
        delta.x.abs() + NET_THREAD,
        delta.y.abs() + NET_THREAD,
        delta.z.abs() + NET_THREAD,
    );
    mesh.extend_translated(&Mesh3::cuboid(size, color), center);
}

/// Malla base de la red: fondo, techo y laterales entre los postes, el
/// travesaño y el fondo a [`GOAL_NET_DEPTH`] metros de la línea.
fn build_goal_net() -> Mesh3 {
    let mut mesh = Mesh3::default();
    let color = Color::WHITE.shade(0.95);
    let half = 3.66;
    let front_top = 2.44;
    let back_top = 2.0;
    let depth = GOAL_NET_DEPTH;

    // Fondo: parrilla vertical y horizontal, más densa que antes para que un
    // primer plano no muestre cuatro hilos flotando.
    const BACK_COLS: usize = 12;
    const BACK_ROWS: usize = 5;
    for i in 0..=BACK_COLS {
        let x = -half + 2.0 * half * i as f32 / BACK_COLS as f32;
        net_thread(
            &mut mesh,
            Vec3::new(x, depth, 0.0),
            Vec3::new(x, depth, back_top),
            color,
        );
    }
    for j in 0..=BACK_ROWS {
        let z = back_top * j as f32 / BACK_ROWS as f32;
        net_thread(
            &mut mesh,
            Vec3::new(-half, depth, z),
            Vec3::new(half, depth, z),
            color,
        );
    }

    // Techo en pendiente: cruces horizontales desde el travesaño hasta el fondo.
    const TOP_ROWS: usize = 5;
    for j in 0..=TOP_ROWS {
        let t = j as f32 / TOP_ROWS as f32;
        let y = depth * t;
        let z = front_top + (back_top - front_top) * t;
        net_thread(
            &mut mesh,
            Vec3::new(-half, y, z),
            Vec3::new(half, y, z),
            color,
        );
    }

    // Laterales: verticales a distintas profundidades (siguiendo el techo) y
    // horizontales a distintas alturas.
    const SIDE_ROWS: usize = 5;
    const SIDE_COLS: usize = 4;
    for side in [-1.0f32, 1.0] {
        let x = side * half;
        for j in 0..=SIDE_ROWS {
            let t = j as f32 / SIDE_ROWS as f32;
            let y = depth * t;
            let z_top = front_top + (back_top - front_top) * t;
            net_thread(&mut mesh, Vec3::new(x, y, 0.0), Vec3::new(x, y, z_top), color);
        }
        for j in 0..=SIDE_COLS {
            let z = back_top * j as f32 / SIDE_COLS as f32;
            net_thread(&mut mesh, Vec3::new(x, 0.0, z), Vec3::new(x, depth, z), color);
        }
    }

    mesh
}

/// Red del arco: malla 3D entre postes, travesaño y fondo.
pub fn goal_net_mesh() -> Mesh3 {
    static CACHE: OnceLock<Mesh3> = OnceLock::new();
    CACHE.get_or_init(build_goal_net).clone()
}

/// Red del arco deformada por la reacción de un gol.
///
/// Los vértices se hunden hacia el fondo con la misma fórmula que el dibujo 2D
/// ([`NetReaction::deform`]): el empuje crece con la profundidad y la malla
/// ondula y se abre en abanico mientras la reacción se apaga. Con la red en
/// reposo devuelve exactamente [`goal_net_mesh`].
pub fn goal_net_mesh_reacting(reaction: NetReaction) -> Mesh3 {
    let mut mesh = goal_net_mesh();
    if reaction.is_resting() {
        return mesh;
    }
    for vertex in &mut mesh.vertices {
        let t = (vertex.y / GOAL_NET_DEPTH).clamp(0.0, 1.0);
        let side = if vertex.x >= 0.0 { 1.0 } else { -1.0 };
        let (push, lift, lateral) = reaction.deform(t);
        vertex.y += push;
        vertex.z += lift;
        vertex.x += side * lateral;
    }
    mesh
}

/// Red del arco mecida por el viento (sin reacción al gol).
pub fn goal_net_mesh_wind(time: f32, wind: Wind) -> Mesh3 {
    let mut mesh = goal_net_mesh();
    apply_net_wind(&mut mesh, time, wind);
    mesh
}

/// Red del arco con la reacción al gol y el viento combinados: primero el
/// hundimiento elástico del golpe y después el flameo del viento.
pub fn goal_net_mesh_reacting_wind(reaction: NetReaction, time: f32, wind: Wind) -> Mesh3 {
    let mut mesh = goal_net_mesh_reacting(reaction);
    apply_net_wind(&mut mesh, time, wind);
    mesh
}

/// Deforma los vértices de la red con el viento.
///
/// El desplazamiento es una función de la posición (no del índice del vértice),
/// así los hilos que comparten posición se mueven juntos y la malla no se
/// desarma; no agrega ni quita triángulos.
fn apply_net_wind(mesh: &mut Mesh3, time: f32, wind: Wind) {
    if wind.is_calm() {
        return;
    }
    let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
    let gust = wind.gust(time, 3);
    for vertex in &mut mesh.vertices {
        let depth = (vertex.y / GOAL_NET_DEPTH).clamp(0.0, 1.0);
        // Más movimiento cerca del fondo de la red y arriba.
        let reach = (0.25 + depth) * (0.5 + vertex.z * 0.18);
        let phase = time * 2.2 + vertex.x * 0.7 + vertex.z * 1.3;
        let flutter = wind.strength * gust * reach * (phase.sin() * 0.7 + (phase * 1.9).sin() * 0.3);
        vertex.x += flutter * 0.30;
        vertex.y += flutter * 0.45;
    }
}

/// Direcciones de los 12 vértices de un icosaedro: base del patrón de paneles
/// del balón clásico (12 pentágonos oscuros repartidos sobre la esfera).
fn icosahedron_directions() -> [Vec3; 12] {
    let phi = (1.0 + 5f32.sqrt()) * 0.5;
    let raw = [
        Vec3::new(0.0, 1.0, phi),
        Vec3::new(0.0, -1.0, phi),
        Vec3::new(0.0, 1.0, -phi),
        Vec3::new(0.0, -1.0, -phi),
        Vec3::new(1.0, phi, 0.0),
        Vec3::new(-1.0, phi, 0.0),
        Vec3::new(1.0, -phi, 0.0),
        Vec3::new(-1.0, -phi, 0.0),
        Vec3::new(phi, 0.0, 1.0),
        Vec3::new(-phi, 0.0, 1.0),
        Vec3::new(phi, 0.0, -1.0),
        Vec3::new(-phi, 0.0, -1.0),
    ];
    raw.map(|v| v.normalized_or(Vec3::new(0.0, 0.0, 1.0)))
}

/// Balon de futbol: esfera con paneles tipo icosaedro (pentágonos oscuros).
///
/// La geometría es la de [`Mesh3::sphere`] (vértices compartidos) para que el
/// sombreado suavizado del rasterizador lo redondee; el patrón sale de colorear
/// cada triángulo según su cercanía a las 12 direcciones del icosaedro, sin
/// vértices duplicados.
pub fn ball_mesh(radius: f32) -> Mesh3 {
    ball_mesh_lod(radius, 8, 12)
}

/// Balón con resolución elegible: `rings` y `segments` controlan cuántos
/// triángulos tiene la esfera. De cerca se suben para que no se vea facetado;
/// de lejos se bajan para no gastar en un balón de pocos píxeles.
pub fn ball_mesh_lod(radius: f32, rings: usize, segments: usize) -> Mesh3 {
    let mut mesh = Mesh3::sphere(radius.max(0.01), rings.max(3), segments.max(4), Color::WHITE);
    let panels = icosahedron_directions();
    for (index, triangle) in mesh.triangles.iter().enumerate() {
        let centroid = triangle
            .iter()
            .filter_map(|i| mesh.vertices.get(*i as usize))
            .fold(Vec3::new(0.0, 0.0, 0.0), |acc, v| acc + *v);
        let direction = centroid.normalized_or(Vec3::new(0.0, 0.0, 1.0));
        let nearest = panels
            .iter()
            .map(|panel| panel.dot(direction))
            .fold(-1.0f32, f32::max);
        mesh.colors[index] = if nearest > 0.94 {
            Color::BLACK
        } else if nearest > 0.87 {
            Color::rgb(150, 150, 156)
        } else {
            Color::WHITE
        };
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn goal_frame_is_regulations_size() {
        let mesh = goal_frame_mesh();
        assert!(!mesh.is_empty());
        assert!(mesh.is_valid());
        let (min, max) = bounds(&mesh);
        assert!((max.x - min.x) > 7.0, "ancho {:?}", max.x - min.x);
        assert!((max.z - min.z) > 2.3, "alto {:?}", max.z - min.z);
        assert!(min.z >= -0.01);
    }

    #[test]
    fn corner_flag_is_tiny_and_valid() {
        let mesh = corner_flag_mesh();
        assert!(!mesh.is_empty());
        assert!(mesh.is_valid());
        let (_, max) = bounds(&mesh);
        assert!((max.z - 1.5).abs() < 0.05, "alto {:?}", max.z);
    }

    #[test]
    fn goal_net_has_mesh_between_posts_and_crossbar() {
        let mesh = goal_net_mesh();
        assert!(!mesh.is_empty());
        assert!(mesh.is_valid());
        let (min, max) = bounds(&mesh);
        // Debe cubrir el ancho y alto del arco con profundidad real detrás.
        assert!((max.x - min.x) > 6.0, "ancho {:?}", max.x - min.x);
        assert!((max.z - min.z) > 2.0, "alto {:?}", max.z - min.z);
        assert!(
            (max.y - min.y) > GOAL_NET_DEPTH * 0.9,
            "profundidad {:?} {:?}",
            min.y,
            max.y
        );
        // La malla fina no puede comerse el presupuesto de triángulos.
        assert!(
            mesh.triangle_count() <= 700,
            "red demasiado pesada: {}",
            mesh.triangle_count()
        );
    }

    /// La red reacciona al gol: quieta es idéntica a la base; con el golpe el
    /// fondo se hunde y después vuelve.
    #[test]
    fn goal_net_mesh_reacts_to_the_goal_and_returns() {
        let base = goal_net_mesh();
        assert_eq!(goal_net_mesh_reacting(NetReaction::REST), base);
        let hit = goal_net_mesh_reacting(NetReaction::new(1.0, 0.10));
        let back_of = |mesh: &Mesh3| {
            mesh.vertices
                .iter()
                .map(|v| v.y)
                .fold(f32::NEG_INFINITY, f32::max)
        };
        assert!(
            back_of(&hit) > back_of(&base) + 0.05,
            "el fondo de la red no se hundió: {} vs {}",
            back_of(&hit),
            back_of(&base)
        );
        let later = goal_net_mesh_reacting(NetReaction::new(1.0, 2.5));
        assert!(
            (back_of(&later) - back_of(&base)).abs() < 0.02,
            "la red no volvió: {} vs {}",
            back_of(&later),
            back_of(&base)
        );
        // Determinista y sin valores no finitos con entradas rotas.
        assert_eq!(hit, goal_net_mesh_reacting(NetReaction::new(1.0, 0.10)));
        let odd = goal_net_mesh_reacting(NetReaction::new(f32::NAN, f32::INFINITY));
        assert!(odd.vertices.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
    }

    #[test]
    fn stadium_meshes_are_deterministic() {
        assert_eq!(goal_frame_mesh(), goal_frame_mesh());
        assert_eq!(corner_flag_mesh(), corner_flag_mesh());
    }

    /// El viento mece la red y la bandera de forma determinista, sin sumar
    /// triángulos; en calma las mallas quedan exactamente en reposo.
    #[test]
    fn wind_deforms_net_and_flag_deterministically() {
        assert_eq!(goal_net_mesh_wind(3.0, Wind::CALM), goal_net_mesh());
        let windy = Wind::new(0.8, 0.3);
        let net = goal_net_mesh_wind(3.0, windy);
        assert_eq!(net, goal_net_mesh_wind(3.0, windy));
        assert_ne!(net, goal_net_mesh());
        assert_eq!(
            net.triangle_count(),
            goal_net_mesh().triangle_count(),
            "el viento no debe agregar triángulos"
        );
        assert!(net.is_valid());
        // Cambia con el tiempo pero se mantiene acotado y finito.
        assert_ne!(net, goal_net_mesh_wind(4.0, windy));
        for step in 0..80 {
            let mesh = goal_net_mesh_wind(step as f32 * 0.25, windy);
            assert!(mesh.vertices.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
        }
        // Reacción al gol y viento combinados: malla válida y distinta de cada
        // efecto por separado.
        let reaction = NetReaction::new(1.0, 0.10);
        let both = goal_net_mesh_reacting_wind(reaction, 3.0, windy);
        assert!(both.is_valid());
        assert_ne!(both, goal_net_mesh_reacting(reaction));
        assert_ne!(both, goal_net_mesh_wind(3.0, windy));
        // Banderín: plano en calma, ondeando con viento, siempre barato.
        let calm = corner_flag_mesh_wind(1.0, Wind::CALM);
        assert_eq!(calm, corner_flag_mesh_wind(1.0, Wind::CALM));
        assert!(calm.is_valid());
        let flag = corner_flag_mesh_wind(1.0, Wind::new(0.9, 0.2));
        assert!(flag.is_valid());
        assert_ne!(flag, calm);
        assert!(flag.triangle_count() <= 48, "banderín caro: {}", flag.triangle_count());
        assert_eq!(flag, corner_flag_mesh_wind(1.0, Wind::new(0.9, 0.2)));
    }

    #[test]
    fn ball_mesh_is_sphere_with_patches() {
        let mesh = ball_mesh(0.11);
        assert!(!mesh.is_empty());
        assert!(mesh.is_valid());
        // La esfera genera muchos triangulos con colores alternados.
        assert!(mesh.triangles.len() > 20, "triangulos: {}", mesh.triangles.len());
        assert_eq!(mesh.colors.len(), mesh.triangles.len());
        let has_black = mesh.colors.iter().any(|c| *c == Color::BLACK);
        let has_white = mesh.colors.iter().any(|c| *c == Color::WHITE);
        assert!(has_black && has_white, "debe tener paneles blanco y negro");
    }

    #[test]
    fn ball_mesh_scales_with_radius() {
        let small = ball_mesh(0.05);
        let large = ball_mesh(0.2);
        let sb = bounds(&small);
        let lb = bounds(&large);
        // El balon mas grande debe tener un bounding box mayor.
        assert!((lb.1.x - lb.0.x) > (sb.1.x - sb.0.x), "el balon grande debe ser mas ancho");
    }

    /// Costo a demanda del viento en red y banderines:
    /// `cargo test -p rb-render --offline wind_cost_report -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn wind_cost_report() {
        let wind = Wind::new(0.8, 0.3);
        let frames = 400;
        let measure = |label: &str, mut run: Box<dyn FnMut(f32)>| {
            for frame in 0..20 {
                run(frame as f32 * 0.02);
            }
            let start = std::time::Instant::now();
            for frame in 0..frames {
                run(frame as f32 * 0.02);
            }
            let per = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
            println!("{label}: {per:.4} ms/cuadro");
        };
        measure(
            "Red del arco (2, con viento)",
            Box::new(move |time| {
                let _ = goal_net_mesh_wind(time, wind);
                let _ = goal_net_mesh_wind(time + 0.3, wind);
            }),
        );
        measure(
            "Banderines (4, con viento)",
            Box::new(move |time| {
                for index in 0..4 {
                    let _ = corner_flag_mesh_wind(time + index as f32 * 0.1, wind);
                }
            }),
        );
        measure(
            "Red del arco (2, en calma)",
            Box::new(move |time| {
                let _ = goal_net_mesh_wind(time, Wind::CALM);
                let _ = goal_net_mesh_wind(time + 0.3, Wind::CALM);
            }),
        );
    }

    #[test]
    fn ball_panels_follow_the_icosahedron_pattern() {
        let mesh = ball_mesh(0.11);
        let blacks = mesh.colors.iter().filter(|c| **c == Color::BLACK).count();
        let whites = mesh.colors.iter().filter(|c| **c == Color::WHITE).count();
        // Pentágonos oscuros repartidos sobre una superficie mayormente clara.
        assert!(blacks > 4, "paneles negros: {blacks}");
        assert!(whites > 20, "paneles blancos: {whites}");
        // La esfera comparte vértices: es lo que permite el sombreado suave.
        assert!(mesh.vertices.len() < mesh.triangles.len() * 3);
    }

    const TEST_SKIN: Color = Color::rgb(214, 164, 124);

    #[test]
    fn player_mesh_is_valid_for_every_pose() {
        let poses = [
            PlayerPose::IDLE,
            PlayerPose::running(1.0),
            PlayerPose {
                kick: 1.0,
                ..PlayerPose::IDLE
            },
            PlayerPose {
                lift: 1.0,
                ..PlayerPose::IDLE
            },
            PlayerPose {
                dive: -1.0,
                ..PlayerPose::IDLE
            },
            PlayerPose {
                stride: 0.5,
                kick: 0.7,
                lift: 0.3,
                dive: 0.6,
                lean: -0.5,
                arm_raise: 0.4,
            },
        ];
        for pose in poses {
            let mesh = player_mesh(&pose, Color::RED, TEST_SKIN);
            assert!(!mesh.is_empty(), "{pose:?}");
            assert!(mesh.is_valid(), "{pose:?}");
            let (min, max) = bounds(&mesh);
            let height = max.z - min.z;
            assert!(height > 1.4 && height < 2.6, "{pose:?} alto {height}");
            assert!(max.x - min.x < 2.2 && max.y - min.y < 2.2, "{pose:?}");
        }
        // La pose nula no depende del orden de armado: es determinista.
        assert_eq!(
            player_mesh(&PlayerPose::running(0.6), Color::BLUE, TEST_SKIN),
            player_mesh(&PlayerPose::running(0.6), Color::BLUE, TEST_SKIN)
        );
    }

    #[test]
    fn kick_pose_extends_the_leg_forward() {
        let idle = bounds(&player_mesh(&PlayerPose::IDLE, Color::RED, TEST_SKIN)).1;
        let kick = bounds(&player_mesh(
            &PlayerPose {
                kick: 1.0,
                ..PlayerPose::IDLE
            },
            Color::RED,
            TEST_SKIN,
        ))
        .1;
        assert!(kick.x > idle.x + 0.2, "remate {:?} vs quieto {:?}", kick, idle);
    }

    #[test]
    fn dive_pose_moves_the_body_to_the_dive_side() {
        let center_y = |dive: f32| {
            let (min, max) = bounds(&player_mesh(
                &PlayerPose {
                    dive,
                    ..PlayerPose::IDLE
                },
                Color::GREEN,
                TEST_SKIN,
            ));
            (min.y + max.y) * 0.5
        };
        let right = center_y(1.0);
        let left = center_y(-1.0);
        let standing = center_y(0.0);
        assert!(right > standing && standing > left, "{right} {standing} {left}");
    }
}
