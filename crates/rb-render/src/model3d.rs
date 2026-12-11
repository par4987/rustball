//! Modelos 3D low-poly desde primitivas: jugador humanoide.
//!
//! Z hacia arriba, origen entre los pies, medidas en metros.

use crate::color::Color;
use crate::pitch::Vec3;
use crate::raster3d::Mesh3;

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
}

impl PlayerPose {
    pub const IDLE: PlayerPose = PlayerPose { stride: 0.0, kick: 0.0, lift: 0.0, dive: 0.0 };

    pub fn running(stride: f32) -> PlayerPose {
        PlayerPose { stride: clamp01(stride), ..PlayerPose::IDLE }
    }

    pub fn normalized(self) -> PlayerPose {
        PlayerPose {
            stride: clamp01(self.stride),
            kick: clamp01(self.kick),
            lift: clamp01(self.lift),
            dive: if self.dive.is_finite() { self.dive.clamp(-1.0, 1.0) } else { 0.0 },
        }
    }

    pub fn is_idle(self) -> bool {
        let p = self.normalized();
        p.stride == 0.0 && p.kick == 0.0 && p.lift == 0.0 && p.dive == 0.0
    }
}

fn shift(mesh: &mut Mesh3, offset: Vec3) {
    for v in mesh.vertices.iter_mut() {
        v.x += offset.x;
        v.y += offset.y;
        v.z += offset.z;
    }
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
        let size = if segment.x.abs() >= segment.z.abs() {
            Vec3::new(segment.x.abs() + thickness, thickness, thickness)
        } else {
            Vec3::new(thickness, thickness, segment.z.abs() + thickness)
        };
        part(mesh, size, center, color);
    }
}

/// Malla del jugador: torso con kit, cabeza, cuello y extremidades con tono de piel.
///
/// El modelo mira hacia `+x` (igual que la convención de [`crate::Transform3`]:
/// el `yaw` de la transformación apunta el eje local `x` hacia la dirección de
/// mirada del jugador), con `z` hacia arriba y el origen entre los pies.
pub fn player_mesh(pose: &PlayerPose, kit: Color, skin: Color) -> Mesh3 {
    let pose = pose.normalized();
    let mut mesh = Mesh3::default();
    let stride = pose.stride;
    let kick = pose.kick;
    let lift = pose.lift;
    let dive = pose.dive;
    let dive_abs = dive.abs();

    // Cadera: el punto de apoyo de la figura.
    let hip_z = 0.94;
    // La estirada corre el cuerpo de costado y lo baja un poco.
    let dive_shift = dive * 0.35;

    // --- Torso ---
    // Shorts.
    part(
        &mut mesh,
        Vec3::new(0.28, 0.32, 0.24),
        Vec3::new(-kick * 0.03, dive_shift * 0.25, hip_z),
        kit.shade(0.62),
    );
    // Camiseta: se inclina hacia atrás en el remate y hacia el lado en la estirada.
    let chest_z = hip_z + 0.25;
    let chest_x = kick * 0.06 - dive_abs * 0.04;
    part(
        &mut mesh,
        Vec3::new(0.30, 0.38, 0.36),
        Vec3::new(chest_x, dive_shift * 0.5, chest_z),
        kit,
    );
    // Mangas.
    for sign in [-1.0f32, 1.0] {
        part(
            &mut mesh,
            Vec3::new(0.20, 0.10, 0.16),
            Vec3::new(chest_x, sign * 0.21 + dive_shift * 0.5, chest_z + 0.09),
            kit.shade(1.08),
        );
    }
    // Cuello.
    part(
        &mut mesh,
        Vec3::new(0.10, 0.10, 0.13),
        Vec3::new(chest_x * 0.8, dive_shift * 0.5, chest_z + 0.24),
        skin.shade(0.9),
    );
    // Cabeza y pelo.
    let head = Vec3::new(
        chest_x * 0.9 + kick * 0.05,
        dive_shift * 0.7,
        chest_z + 0.37,
    );
    mesh.extend_translated(&Mesh3::sphere(0.125, 4, 8, skin), head);
    part(
        &mut mesh,
        Vec3::new(0.16, 0.20, 0.08),
        head + Vec3::new(-0.02, 0.0, 0.085),
        skin.shade(0.30),
    );

    // --- Piernas ---
    for sign in [-1.0f32, 1.0] {
        let hip = Vec3::new(0.0, sign * 0.11, hip_z - 0.12);
        let swing = stride * 0.32 * sign;
        // La pierna derecha remata: se estira hacia adelante y arriba.
        let kick_leg = if sign > 0.0 { kick } else { 0.0 };
        let mut foot = Vec3::new(
            swing + kick_leg * 0.52,
            sign * 0.11,
            (0.06 + kick_leg * 0.28 - stride.abs() * 0.02).max(0.04),
        );
        if dive_abs > 0.05 {
            // Estirada: las piernas se extienden hacia el costado del salto.
            foot = Vec3::new(
                swing * 0.4,
                sign * 0.11 + dive.signum() * (0.30 + dive_abs * 0.45),
                0.12 + dive_abs * 0.18,
            );
        }
        let knee = hip + (foot - hip) * 0.52 + Vec3::new(0.0, 0.0, 0.05);
        // Muslo con short.
        limb(&mut mesh, hip, knee, 2, 0.17, kit.shade(0.72));
        // Canilla (piel) y media del kit.
        let ankle = foot + Vec3::new(-0.02, 0.0, 0.05);
        limb(&mut mesh, knee, ankle, 2, 0.13, skin.shade(0.95));
        limb(
            &mut mesh,
            ankle + (knee - ankle) * 0.30,
            ankle + Vec3::new(0.0, 0.0, 0.02),
            1,
            0.115,
            kit,
        );
        // Botín.
        part(
            &mut mesh,
            Vec3::new(0.20, 0.10, 0.09),
            foot + Vec3::new(0.05, 0.0, 0.02),
            Color::BLACK,
        );
    }

    // --- Brazos ---
    for sign in [-1.0f32, 1.0] {
        let shoulder = Vec3::new(chest_x, sign * 0.24 + dive_shift * 0.5, chest_z + 0.08);
        // Balanceo contrario a la pierna del mismo lado.
        let swing = -stride * 0.20 * sign;
        let hand = if dive_abs > 0.05 {
            // Estirada: brazos abiertos hacia el lado del salto.
            Vec3::new(
                0.0,
                sign * 0.30 + dive.signum() * 0.55,
                chest_z + dive_abs * 0.18,
            )
        } else if lift > 0.05 {
            // Salto: brazos arriba para impulsarse.
            Vec3::new(swing, sign * 0.30, chest_z + 0.22 + lift * 0.28)
        } else {
            Vec3::new(
                swing + kick * 0.04,
                sign * (0.30 + 0.05 * stride),
                chest_z - 0.30 - kick * 0.05,
            )
        };
        let elbow = shoulder + (hand - shoulder) * 0.5 + Vec3::new(0.0, 0.0, 0.05);
        limb(&mut mesh, shoulder, elbow, 1, 0.115, skin);
        limb(&mut mesh, elbow, hand, 1, 0.10, skin.shade(0.95));
        part(
            &mut mesh,
            Vec3::new(0.07, 0.07, 0.07),
            hand,
            skin.shade(1.05),
        );
    }

    if lift > 0.0 {
        shift(&mut mesh, Vec3::new(0.0, 0.0, lift * 0.45));
    }

    mesh
}

/// Malla del arco reglamentario: postes y travesaño, 7.32 x 2.44 m.
pub fn goal_frame_mesh() -> Mesh3 {
    let mut mesh = Mesh3::default();

    let post = Mesh3::cuboid(Vec3::new(0.12, 0.12, 2.44), Color::WHITE);
    mesh.extend_translated(&post, Vec3::new(-3.66, 0.0, 1.22));
    mesh.extend_translated(&post, Vec3::new(3.66, 0.0, 1.22));

    let crossbar = Mesh3::cuboid(Vec3::new(7.56, 0.12, 0.12), Color::WHITE);
    mesh.extend_translated(&crossbar, Vec3::new(0.0, 0.0, 2.38));

    mesh
}

/// Banderín de esquina: asta blanca con bandera de esquina.
pub fn corner_flag_mesh() -> Mesh3 {
    let mut mesh = Mesh3::default();

    let pole = Mesh3::cuboid(Vec3::new(0.04, 0.04, 1.5), Color::WHITE);
    mesh.extend_translated(&pole, Vec3::new(0.0, 0.0, 0.75));

    let flag = Mesh3::cuboid(Vec3::new(0.3, 0.12, 0.02), Color::RED);
    mesh.extend_translated(&flag, Vec3::new(0.16, 0.0, 1.44));

    mesh
}

/// Red del arco: planos simples entre postes y travesaño.
pub fn goal_net_mesh() -> Mesh3 {
    let mut mesh = Mesh3::default();
    let color = Color::WHITE.shade(0.95);

    // Planos verticales cada metro y medio entre postes.
    for x in [-3.66f32, -1.83, 0.0, 1.83, 3.66] {
        mesh.extend_translated(
            &Mesh3::cuboid(Vec3::new(0.03, 0.05, 2.44), color),
            Vec3::new(x, 0.03, 1.22),
        );
    }
    // Planos horizontales cada metro entre travesaño y suelo.
    for z in [0.4f32, 0.8, 1.2, 1.6, 2.0] {
        mesh.extend_translated(
            &Mesh3::cuboid(Vec3::new(7.32, 0.05, 0.03), color),
            Vec3::new(-3.63, 0.03, z),
        );
    }

    mesh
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
    let mut mesh = Mesh3::sphere(radius.max(0.01), 8, 12, Color::WHITE);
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
        // Debe cubrir el ancho y alto del arco con algo de profundidad.
        assert!((max.x - min.x) > 6.0, "ancho {:?}", max.x - min.x);
        assert!((max.z - min.z) > 2.0, "alto {:?}", max.z - min.z);
        assert!(min.y >= -0.1 && max.y <= 0.2, "profundidad {:?} {:?}", min.y, max.y);
    }

    #[test]
    fn stadium_meshes_are_deterministic() {
        assert_eq!(goal_frame_mesh(), goal_frame_mesh());
        assert_eq!(corner_flag_mesh(), corner_flag_mesh());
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
