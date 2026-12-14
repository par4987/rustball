//! Malla 3D del jugador armada desde el rig esquelético.
//!
//! El rig ([`crate::player_rig`]) decide dónde está cada articulación; acá solo
//! se unen con primitivas low-poly: tubos cónicos orientados para los miembros
//! (brazos, piernas, cuello), esferas achatadas para el torso y la cabeza y
//! cajas finas para el número, la suela y la nariz. El modelo mira hacia `+x`,
//! `y` es lateral y `z` arriba, con el origen entre los pies.
//!
//! La contextura ([`PlayerBuild`]) varía por jugador: altura, ancho de hombros,
//! grosor de miembros, tamaño de cabeza, largo de manga y de media, color de
//! pelo, guantes del arquero y botines. El detalle ([`PlayerDetail`]) recorta la
//! malla para los jugadores lejanos del partido.

use rb_render::{Color, Mesh3, Vec3};

use crate::player_rig::PlayerRig;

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
    /// Es arquero: guantes y manga larga.
    pub keeper: bool,
    /// Largo de la manga 0..1 (0 = manga corta, 1 = manga larga).
    pub sleeve: f32,
    /// Altura de la media como fracción de la canilla.
    pub socks: f32,
    /// Color del pelo.
    pub hair: Color,
    /// Peinado: 0 corto, 1 alto, 2 rapado, 3 largo atrás.
    pub hair_style: u8,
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
            keeper: false,
            sleeve: 0.2,
            socks: 0.45,
            hair: Color::rgb(40, 28, 20),
            hair_style: 0,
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
        ];
        let boot_palette = [
            Color::rgb(24, 24, 28),
            Color::rgb(230, 230, 235),
            Color::rgb(220, 60, 48),
            Color::rgb(40, 70, 140),
        ];
        let glove_palette = [
            Color::rgb(240, 240, 80),
            Color::rgb(235, 235, 240),
            Color::rgb(60, 200, 220),
            Color::rgb(230, 90, 60),
        ];
        let mut build = Self {
            height: 0.95 + 0.06 * unit(0) + 0.05 * physical,
            // Hombros/pecho: la contextura pesada ensancha el torso.
            width: 0.93 + 0.13 * physical,
            // Masa de brazos y piernas: pesado y potente suma volumen, el
            // velocista queda más fibroso.
            limbs: 0.88 + 0.14 * physical + 0.04 * (1.0 - pace),
            head: 0.93 + 0.09 * unit(4),
            keeper,
            sleeve: if keeper {
                1.0
            } else if unit(6) > 0.55 {
                0.45
            } else {
                0.1
            },
            socks: 0.38 + 0.16 * unit(7),
            hair: hair_palette[((hash >> 12) & 3) as usize],
            hair_style: ((hash >> 9) & 3) as u8,
            glove: glove_palette[((hash >> 15) & 3) as usize],
            boot: boot_palette[((hash >> 18) & 3) as usize],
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
        Color::rgb(214, 164, 124),
        Color::rgb(160, 110, 74),
        Color::rgb(110, 72, 46),
        Color::rgb(240, 200, 170),
        Color::rgb(188, 136, 96),
        Color::rgb(84, 54, 36),
    ];
    palette[((number as u32).wrapping_mul(7).wrapping_add(index)) as usize % palette.len()]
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

    /// Segmentos de un tubo según el nivel.
    fn segments(self) -> usize {
        if self.is_high() {
            6
        } else {
            4
        }
    }
}

fn part(mesh: &mut Mesh3, size: Vec3, center: Vec3, color: Color) {
    mesh.extend_translated(&Mesh3::cuboid(size, color), center);
}

/// Elipsoide: esfera unitaria escalada por eje y trasladada.
fn ellipsoid(
    mesh: &mut Mesh3,
    center: Vec3,
    radii: Vec3,
    rings: usize,
    segments: usize,
    color: Color,
) {
    mesh.extend_translated(&Mesh3::sphere(1.0, rings, segments, color).scaled(radii), center);
}

/// Tramo de miembro: tubo cónico orientado de `from` a `to`.
fn limb(
    mesh: &mut Mesh3,
    from: Vec3,
    to: Vec3,
    radius_from: f32,
    radius_to: f32,
    segments: usize,
    color: Color,
) {
    mesh.extend(&Mesh3::tube(from, to, radius_from, radius_to, segments, color));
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
    let mut mesh = Mesh3::default();
    let b = *build;
    let high = detail.is_high();
    let seg = detail.segments();
    let skin_leg = skin.shade(0.97);
    let sock = kit.shade(1.02);
    let boot = b.boot;
    let sole = boot.shade(0.55);
    let hair = b.hair;
    let shorts = kit.shade(0.60);
    let trim = kit.lerp(Color::WHITE, 0.55);
    let collar = kit.lerp(Color::WHITE, 0.72);

    // --- Cadera, cintura y pecho ---
    // Cadera angosta y profunda: el futbolista tiene la pelvis más chica que
    // el pecho. El short se abre por el muslo, no por la cadera.
    ellipsoid(
        &mut mesh,
        rig.pelvis + Vec3::new(0.0, 0.0, -0.035),
        Vec3::new(0.128, 0.118 * b.width, 0.100),
        2,
        8,
        shorts,
    );
    // Piernas del short: acompañan el muslo en cada paso.
    for index in 0..2 {
        let hip = rig.hips[index];
        let knee = rig.knees[index];
        let thigh_mid = hip + (knee - hip) * 0.46;
        limb(
            &mut mesh,
            hip,
            thigh_mid,
            0.098 * b.limbs,
            0.086 * b.limbs,
            seg,
            shorts.shade(0.94),
        );
        if high {
            // Dobladillo del short.
            limb(
                &mut mesh,
                thigh_mid,
                thigh_mid + (knee - hip).normalized_or(Vec3::new(0.0, 0.0, -1.0)) * 0.02,
                0.098,
                0.096,
                seg,
                trim,
            );
        }
    }
    // Torso en V: cintura angosta abajo que se abre hacia el pecho.
    let hem_top = rig.pelvis + (rig.chest - rig.pelvis) * 0.78;
    let hem_bottom = rig.pelvis + (rig.chest - rig.pelvis) * 0.05;
    limb(
        &mut mesh,
        hem_bottom,
        hem_top,
        0.118 * b.width,
        0.150 * b.width,
        seg,
        kit,
    );
    // Parrilla costal: ancha en `y`, plana en `x` (pecho de hombre, no
    // redondeado) y alta, para que los hombros ganen peso.
    ellipsoid(
        &mut mesh,
        rig.chest + Vec3::new(0.0, 0.0, 0.050),
        Vec3::new(0.113, 0.205 * b.width, 0.145),
        if high { 3 } else { 2 },
        if high { 8 } else { 6 },
        kit,
    );
    if high {
        // Antepecho plano: dos placas pectorales apenas marcadas, sin forma
        // redondeada.
        for side in [-1.0f32, 1.0] {
            ellipsoid(
                &mut mesh,
                rig.chest + Vec3::new(0.085, side * 0.083 * b.width, 0.070),
                Vec3::new(0.038, 0.092 * b.width, 0.062),
                1,
                3,
                kit.shade(1.05),
            );
        }
    }
    // Número en la espalda: panel fino de color contrastante.
    part(
        &mut mesh,
        Vec3::new(0.012, 0.10, 0.12),
        rig.chest + Vec3::new(-0.118, 0.0, 0.0),
        rb_render::contrast_color(kit).shade(0.85),
    );

    // --- Cuello ---
    // Cuello grueso y corto de futbolista.
    let neck_top = rig.head + Vec3::new(-0.005, 0.0, -0.062 * b.head);
    limb(
        &mut mesh,
        rig.neck,
        neck_top,
        0.061,
        0.053,
        seg,
        skin.shade(0.94),
    );
    if high {
        // Cuello de la camiseta.
        limb(
            &mut mesh,
            rig.neck + Vec3::new(0.0, 0.0, -0.018),
            rig.neck + Vec3::new(0.0, 0.0, 0.022),
            0.070,
            0.066,
            seg,
            collar,
        );
    }

    // --- Cabeza, cara y pelo ---
    let head = rig.head;
    let head_r = 0.097 * b.head;
    // Cráneo más profundo que ancho y algo alargado: cabeza de hombre.
    ellipsoid(
        &mut mesh,
        head,
        Vec3::new(head_r * 1.04, head_r * 0.86, head_r * 1.05),
        if high { 3 } else { 2 },
        if high { 8 } else { 6 },
        skin,
    );
    if high {
        // Mandíbula ancha y plana y mentón marcado: la cara baja no es una
        // esfera, es un bloque.
        ellipsoid(
            &mut mesh,
            head + Vec3::new(0.020, 0.0, -0.046),
            Vec3::new(head_r * 0.86, head_r * 0.76, head_r * 0.42),
            2,
            6,
            skin.shade(0.98),
        );
        ellipsoid(
            &mut mesh,
            head + Vec3::new(0.075, 0.0, -0.066),
            Vec3::new(head_r * 0.34, head_r * 0.40, head_r * 0.28),
            1,
            4,
            skin.shade(0.96),
        );
        // Nariz y arcos superciliares.
        part(
            &mut mesh,
            Vec3::new(0.034, 0.026, 0.032),
            head + Vec3::new(head_r * 0.98, 0.0, -0.010),
            skin.shade(0.93),
        );
        part(
            &mut mesh,
            Vec3::new(0.028, 0.105, 0.014),
            head + Vec3::new(head_r * 0.94, 0.0, head_r * 0.30),
            skin.shade(0.88),
        );
        for side in [-1.0f32, 1.0] {
            part(
                &mut mesh,
                Vec3::new(0.012, 0.019, 0.012),
                head + Vec3::new(head_r * 0.99, side * head_r * 0.30, head_r * 0.12),
                Color::rgb(28, 22, 20),
            );
            // Orejas pegadas al cráneo.
            ellipsoid(
                &mut mesh,
                head + Vec3::new(-0.008, side * head_r * 0.86, -0.012),
                Vec3::new(0.014, 0.010, 0.026),
                1,
                3,
                skin.shade(0.95),
            );
        }
    }
    // Peinado corto de jugador: casco sobre nuca y coronilla, sin tapar la
    // cara ni caer sobre los hombros.
    let (cap_offset, cap_radii) = match b.hair_style {
        1 => (
            // Alto con volumen arriba.
            Vec3::new(-0.012, 0.0, 0.068),
            Vec3::new(head_r * 0.92, head_r * 0.86, head_r * 0.72),
        ),
        2 => (
            // Rapado: casco fino y plano sobre la coronilla.
            Vec3::new(-0.024, 0.0, 0.080),
            Vec3::new(head_r * 0.92, head_r * 0.88, head_r * 0.30),
        ),
        3 => (
            // Rayado al costado: casco corrido a un lado.
            Vec3::new(-0.028, 0.012, 0.052),
            Vec3::new(head_r * 0.97, head_r * 0.87, head_r * 0.58),
        ),
        _ => (
            // Corto parejo.
            Vec3::new(-0.022, 0.0, 0.050),
            Vec3::new(head_r * 0.98, head_r * 0.89, head_r * 0.62),
        ),
    };
    ellipsoid(&mut mesh, head + cap_offset, cap_radii, 1, 6, hair);

    // Trapecios: unen el cuello con los hombros y cierran la línea del torso.
    if high {
        for index in 0..2 {
            limb(
                &mut mesh,
                rig.neck + Vec3::new(-0.01, 0.0, -0.028),
                rig.shoulders[index] + Vec3::new(-0.01, 0.0, 0.008),
                0.052,
                0.040,
                3,
                kit,
            );
        }
    }

    // --- Brazos: hombro, manga, bíceps, codo, antebrazo y mano/guante ---
    let long_sleeve = b.sleeve >= 0.9;
    for index in 0..2 {
        let shoulder = rig.shoulders[index];
        let elbow = rig.elbows[index];
        let hand = rig.hands[index];
        let direction = (elbow - shoulder).normalized_or(Vec3::new(0.0, 0.0, -1.0));
        let sleeve_end = shoulder + direction * (0.10 + 0.14 * b.sleeve);
        // Deltoides: el hombro ancho nace acá.
        ellipsoid(
            &mut mesh,
            shoulder + Vec3::new(0.0, 0.0, -0.015),
            Vec3::new(0.068, 0.068 * b.width, 0.058),
            if high { 2 } else { 1 },
            6,
            kit.shade(1.06),
        );
        limb(
            &mut mesh,
            shoulder,
            sleeve_end,
            0.075,
            0.060,
            seg,
            kit.shade(1.03),
        );

        let arm_color = if long_sleeve { kit.shade(0.98) } else { skin };
        limb(&mut mesh, sleeve_end, elbow, 0.064, 0.052, seg, arm_color);
        if high {
            // Bíceps.
            ellipsoid(
                &mut mesh,
                sleeve_end + (elbow - sleeve_end) * 0.35,
                Vec3::new(0.056, 0.052, 0.064),
                1,
                4,
                arm_color.shade(1.03),
            );
            // Codo.
            ellipsoid(
                &mut mesh,
                elbow,
                Vec3::new(0.046, 0.046, 0.046),
                1,
                4,
                skin.shade(0.97),
            );
        }
        limb(
            &mut mesh,
            elbow,
            hand,
            0.056,
            0.042,
            seg,
            if long_sleeve {
                arm_color
            } else {
                skin.shade(0.99)
            },
        );
        let (hand_radii, hand_color) = if b.keeper {
            (Vec3::new(0.062, 0.050, 0.068), b.glove)
        } else {
            (Vec3::new(0.052, 0.034, 0.056), skin.shade(1.05))
        };
        ellipsoid(
            &mut mesh,
            hand,
            hand_radii,
            if high { 2 } else { 1 },
            if high { 6 } else { 4 },
            hand_color,
        );
    }

    // --- Piernas: muslo, rodilla, canilla, media, botín ---
    for index in 0..2 {
        let hip = rig.hips[index];
        let knee = rig.knees[index];
        let foot = rig.feet[index];
        let thigh_mid = hip + (knee - hip) * 0.48;
        let shin = (foot - knee).normalized_or(Vec3::new(0.0, 0.0, -1.0));
        // Muslo con masa: el cuádriceps es la parte más gruesa del cuerpo.
        limb(
            &mut mesh,
            thigh_mid,
            knee,
            0.100 * b.limbs,
            0.072 * b.limbs,
            seg,
            skin_leg,
        );
        if high {
            ellipsoid(
                &mut mesh,
                knee,
                Vec3::new(0.062, 0.058, 0.062),
                1,
                4,
                skin_leg,
            );
        }
        let sock_top = knee + (foot - knee) * b.socks;
        limb(
            &mut mesh,
            knee,
            sock_top,
            0.072 * b.limbs,
            0.058 * b.limbs,
            seg,
            skin_leg,
        );
        if high {
            // Gemelo: bulto detrás de la canilla.
            ellipsoid(
                &mut mesh,
                knee + (sock_top - knee) * 0.34 + Vec3::new(-0.018, 0.0, 0.0),
                Vec3::new(0.052, 0.050, 0.070),
                1,
                4,
                skin_leg.shade(1.02),
            );
        }
        let ankle = foot + Vec3::new(0.0, 0.0, 0.045);
        limb(
            &mut mesh,
            sock_top,
            ankle,
            0.056 * b.limbs,
            0.040 * b.limbs,
            seg,
            sock,
        );
        if high {
            // Banda de la media.
            limb(
                &mut mesh,
                sock_top,
                sock_top + shin * 0.024,
                0.058,
                0.056,
                seg,
                trim,
            );
        }
        // Botín: cuerpo, puntera y suela.
        ellipsoid(
            &mut mesh,
            foot + Vec3::new(0.05, 0.0, 0.052),
            Vec3::new(0.105, 0.048, 0.050),
            if high { 2 } else { 1 },
            if high { 6 } else { 5 },
            boot,
        );
        if high {
            ellipsoid(
                &mut mesh,
                foot + Vec3::new(0.128, 0.0, 0.030),
                Vec3::new(0.044, 0.038, 0.026),
                2,
                4,
                boot.shade(1.12),
            );
            // Talón.
            ellipsoid(
                &mut mesh,
                foot + Vec3::new(-0.022, 0.0, 0.036),
                Vec3::new(0.032, 0.040, 0.032),
                1,
                5,
                boot.shade(0.9),
            );
        }
        part(
            &mut mesh,
            Vec3::new(0.210, 0.078, 0.014),
            foot + Vec3::new(0.055, 0.0, 0.007),
            sole,
        );
    }

    // Altura: escala vertical alrededor de los pies (el origen está en el
    // suelo), así un jugador alto se ve alto sin despegar los pies.
    for vertex in &mut mesh.vertices {
        vertex.z *= b.height;
    }
    mesh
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
                action: 1.0,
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
            assert!((0.85..=1.1).contains(&build.limbs), "miembros {}", build.limbs);
            assert!((0.9..=1.1).contains(&build.head), "cabeza {}", build.head);
            assert!((0.0..=1.0).contains(&build.sleeve), "manga {}", build.sleeve);
            assert!((0.3..=0.6).contains(&build.socks), "medias {}", build.socks);
        }
        assert!(
            (keeper.sleeve - 1.0).abs() < 1e-6,
            "el arquero va de manga larga"
        );
        assert!(keeper.height >= 1.02, "el arquero es alto: {}", keeper.height);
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
        let field_mesh =
            player_mesh(&field, Color::GREEN, SKIN, &field_build, PlayerDetail::High);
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
}
