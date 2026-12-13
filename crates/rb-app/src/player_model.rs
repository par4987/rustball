//! Malla 3D del jugador armada desde el rig esquelético.
//!
//! El rig ([`crate::player_rig`]) decide dónde está cada articulación; acá solo
//! se unen con cajas y esferas low-poly (el rasterizador no tiene rotaciones
//! arbitrarias, así que un miembro inclinado se aproxima con tramos cortos
//! alineados al eje dominante de cada tramo).

use rb_render::{Color, Mesh3, Vec3};

use crate::player_rig::PlayerRig;

fn part(mesh: &mut Mesh3, size: Vec3, center: Vec3, color: Color) {
    mesh.extend_translated(&Mesh3::cuboid(size, color), center);
}

/// Agrega un miembro (brazo, pierna) como cadena de cajas cortas.
fn limb(mesh: &mut Mesh3, from: Vec3, to: Vec3, steps: usize, thickness: f32, color: Color) {
    let steps = steps.max(1);
    let delta = to - from;
    for index in 0..steps {
        let t = (index as f32 + 0.5) / steps as f32;
        let center = from + delta * t;
        let segment = delta * (1.0 / steps as f32);
        let (ax, ay, az) = (segment.x.abs(), segment.y.abs(), segment.z.abs());
        let size = if ax >= ay && ax >= az {
            Vec3::new(ax + thickness, thickness, thickness)
        } else if ay >= az {
            Vec3::new(thickness, ay + thickness, thickness)
        } else {
            Vec3::new(thickness, thickness, az + thickness)
        };
        part(mesh, size, center, color);
    }
}

/// Malla del jugador: kit, cabeza con pelo, medias, botines y miembros
/// articulados según el rig.
pub fn player_mesh(rig: &PlayerRig, kit: Color, skin: Color) -> Mesh3 {
    let mut mesh = Mesh3::default();
    let skin_leg = skin.shade(0.96);
    let sock = kit.shade(1.02);
    let boot = Color::rgb(24, 24, 28);
    let sole = Color::rgb(12, 12, 14);
    let hair = Color::rgb(40, 28, 20);
    let shorts = kit.shade(0.58);
    let trim = kit.lerp(Color::WHITE, 0.55);

    // --- Cadera, cintura y pecho ---
    part(
        &mut mesh,
        Vec3::new(0.28, 0.34, 0.20),
        rig.pelvis,
        shorts,
    );
    let waist = rig.pelvis + (rig.chest - rig.pelvis) * 0.45;
    part(&mut mesh, Vec3::new(0.23, 0.28, 0.16), waist, kit.shade(0.96));
    part(
        &mut mesh,
        Vec3::new(0.27, 0.36, 0.22),
        rig.chest,
        kit,
    );
    // Número en la espalda: panel fino de color contrastante.
    part(
        &mut mesh,
        Vec3::new(0.02, 0.13, 0.11),
        rig.chest + Vec3::new(-0.145, 0.0, 0.0),
        rb_render::contrast_color(kit).shade(0.85),
    );
    // Hombros redondeados.
    for shoulder in rig.shoulders {
        part(
            &mut mesh,
            Vec3::new(0.17, 0.13, 0.14),
            shoulder,
            kit.shade(1.08),
        );
    }
    // Cuello corto.
    part(
        &mut mesh,
        Vec3::new(0.09, 0.09, 0.09),
        rig.chest + Vec3::new(0.01, 0.0, 0.15),
        skin.shade(0.86),
    );

    // --- Cabeza y pelo ---
    mesh.extend_translated(&Mesh3::sphere(0.115, 4, 8, skin), rig.head);
    mesh.extend_translated(
        &Mesh3::sphere(1.0, 3, 6, hair).scaled(Vec3::new(0.118, 0.120, 0.085)),
        rig.head + Vec3::new(-0.012, 0.0, 0.045),
    );

    // --- Piernas ---
    for index in 0..2 {
        let hip = rig.hips[index];
        let knee = rig.knees[index];
        let foot = rig.feet[index];
        let thigh_mid = hip + (knee - hip) * 0.45;
        limb(&mut mesh, hip, thigh_mid, 1, 0.155, shorts.shade(0.94));
        limb(&mut mesh, thigh_mid, knee, 1, 0.135, skin_leg);
        // Canilla, media y banda de la media.
        let sock_top = knee + (foot - knee) * 0.40;
        limb(&mut mesh, knee, sock_top, 1, 0.12, skin_leg);
        // La media termina sobre el botín: la caja del último tramo tiene
        // espesor, así que se corta un poco antes de la planta.
        limb(
            &mut mesh,
            sock_top,
            foot + Vec3::new(0.0, 0.0, 0.055),
            2,
            0.11,
            sock,
        );
        part(
            &mut mesh,
            Vec3::new(0.13, 0.13, 0.035),
            sock_top,
            trim,
        );
        // Botín: caña, empeine y suela (la suela queda a la altura del pie).
        part(
            &mut mesh,
            Vec3::new(0.10, 0.10, 0.07),
            foot + Vec3::new(0.0, 0.0, 0.07),
            boot,
        );
        part(
            &mut mesh,
            Vec3::new(0.20, 0.09, 0.055),
            foot + Vec3::new(0.06, 0.0, 0.04),
            boot.shade(1.15),
        );
        part(
            &mut mesh,
            Vec3::new(0.23, 0.10, 0.022),
            foot + Vec3::new(0.055, 0.0, 0.011),
            sole,
        );
    }

    // --- Brazos ---
    for index in 0..2 {
        let shoulder = rig.shoulders[index];
        let elbow = rig.elbows[index];
        let hand = rig.hands[index];
        let sleeve_end = shoulder + (elbow - shoulder) * 0.30;
        limb(&mut mesh, shoulder, sleeve_end, 1, 0.115, kit.shade(1.05));
        limb(&mut mesh, sleeve_end, elbow, 1, 0.10, skin);
        limb(&mut mesh, elbow, hand, 1, 0.09, skin.shade(0.96));
        part(&mut mesh, Vec3::new(0.07, 0.07, 0.07), hand, skin.shade(1.06));
    }

    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_rig::{rig_for, GaitInput};
    use rb_sim::PlayerPose as SimPose;

    const SKIN: Color = Color::rgb(214, 164, 124);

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
                    let mesh = player_mesh(&rig, Color::RED, SKIN);
                    assert!(!mesh.is_empty(), "{pose:?} {speed} {phase} sin malla");
                    assert!(mesh.is_valid(), "{pose:?} {speed} {phase} malla inválida");
                    let (min, max) = bounds(&mesh);
                    let height = max.z - min.z;
                    // Barrida y estirada van con el cuerpo bajo: su altura es
                    // menor a la de un jugador parado.
                    let min_height = if matches!(pose, SimPose::Slide | SimPose::Dive) {
                        0.8
                    } else {
                        1.3
                    };
                    assert!(height > min_height && height < 2.4, "{pose:?} alto {height}");
                    assert!(min.z > -0.05, "{pose:?} bajo el suelo: {}", min.z);
                    assert!(max.x - min.x < 2.6 && max.y - min.y < 2.6, "{pose:?}");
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
            let mesh = player_mesh(&rig, Color::BLUE, SKIN);
            let (min, _) = bounds(&mesh);
            assert!(min.z > -0.05, "fase {}: malla bajo el suelo {}", frame.phase, min.z);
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
        let idle_max = bounds(&player_mesh(&idle, Color::RED, SKIN)).1;
        let kick_max = bounds(&player_mesh(&kick, Color::RED, SKIN)).1;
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
        assert_eq!(
            player_mesh(&rig, Color::GREEN, SKIN),
            player_mesh(&rig, Color::GREEN, SKIN)
        );
    }
}
