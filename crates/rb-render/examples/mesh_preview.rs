//! Primer plano de las mallas 3D (jugador y balón) en formato PPM (P6).
//!
//! Sirve para QA visual del rasterizador y del modelo del jugador sin abrir
//! ventana ni compilar la app: cada pose se dibuja lado a lado sobre una franja
//! de césped con el mismo z-buffer que usa el partido.
//!
//! ```text
//! cargo run -p rb-render --example mesh_preview
//! cargo run -p rb-render --example mesh_preview -- salida.ppm
//! ```

use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::model3d::{ball_mesh, player_mesh, PlayerPose};
use rb_render::pitch::{Camera, Vec3, PITCH_LENGTH};
use rb_render::raster3d::{draw_mesh, DepthBuffer, Lighting, Transform3};

fn main() -> std::io::Result<()> {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/mesh_preview.ppm".to_string());
    let mut fb = Framebuffer::new(960, 540);
    let mut depth = DepthBuffer::new(fb.width(), fb.height());

    // Fondo de césped simple, para juzgar el contraste de las figuras.
    for y in 0..fb.height() as i32 {
        let t = y as f32 / fb.height() as f32;
        let color = Color::rgb(46, 132, 60).lerp(Color::rgb(24, 82, 40), t);
        fb.fill_rect(0, y, fb.width() as i32, 1, color);
    }
    let horizon = (fb.height() as f32 * 0.28) as i32;
    fb.fill_rect(0, 0, fb.width() as i32, horizon, Color::rgb(16, 22, 34));

    let camera = Camera::new(
        Vec3::new(PITCH_LENGTH * 0.5, 20.0, 4.5),
        Vec3::new(PITCH_LENGTH * 0.5, 30.0, 1.0),
        50f32.to_radians(),
    );
    let lighting = Lighting::default();

    let poses = [
        ("idle", PlayerPose::IDLE, Color::rgb(200, 48, 48)),
        ("run", PlayerPose::running(1.0), Color::rgb(48, 96, 200)),
        (
            "kick",
            PlayerPose {
                kick: 1.0,
                ..PlayerPose::IDLE
            },
            Color::rgb(236, 220, 210),
        ),
        (
            "dive",
            PlayerPose {
                dive: 1.0,
                ..PlayerPose::IDLE
            },
            Color::rgb(0, 170, 0),
        ),
        (
            "jump",
            PlayerPose {
                lift: 1.0,
                ..PlayerPose::IDLE
            },
            Color::rgb(240, 192, 72),
        ),
    ];
    for (i, (_, pose, kit)) in poses.iter().enumerate() {
        let x = 46.0 + i as f32 * 3.4;
        let mesh = player_mesh(pose, *kit, Color::rgb(214, 164, 124));
        let transform = Transform3::new(Vec3::new(x, 30.0, 0.0), -std::f32::consts::FRAC_PI_2, 1.0);
        draw_mesh(&mut fb, &mut depth, &camera, &mesh, &transform, &lighting);
    }

    // Balón grande al costado, para juzgar los paneles.
    let ball = ball_mesh(0.6);
    draw_mesh(
        &mut fb,
        &mut depth,
        &camera,
        &ball,
        &Transform3::at(Vec3::new(46.5, 27.0, 0.6)),
        &lighting,
    );

    let mut ppm = Vec::with_capacity(fb.width() * fb.height() * 3 + 32);
    ppm.extend_from_slice(format!("P6\n{} {}\n255\n", fb.width(), fb.height()).as_bytes());
    for pixel in fb.pixels() {
        let color = Color(*pixel);
        ppm.extend_from_slice(&[color.r(), color.g(), color.b()]);
    }
    std::fs::write(&output, ppm)?;
    println!(
        "mesh_preview: {output} ({}x{})",
        fb.width(),
        fb.height()
    );
    Ok(())
}
