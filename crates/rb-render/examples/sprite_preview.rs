//! Primer plano de los sprites 2D del jugador y del balón en formato PPM (P6).
//!
//! QA visual del dibujo de figuras sin abrir ventana: cada pose se dibuja
//! grande, lado a lado, sobre césped, para comparar proporciones y animaciones.
//!
//! ```text
//! cargo run -p rb-render --example sprite_preview --offline
//! cargo run -p rb-render --example sprite_preview --offline -- salida.ppm
//! ```

use rb_core::math::Vec2;
use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::pitch::{self, BallSprite, Camera, PlayerSprite, PITCH_LENGTH, PITCH_WIDTH};

fn main() -> std::io::Result<()> {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/sprite_preview.ppm".to_string());
    let mut fb = Framebuffer::new(960, 540);

    // Césped con franjas simple: sólo el fondo para juzgar la figura.
    for y in 0..fb.height() as i32 {
        let stripe = ((y / 40) % 2) as f32;
        let color = Color::rgb(46, 132, 60).lerp(Color::rgb(38, 118, 52), stripe);
        fb.fill_rect(0, y, fb.width() as i32, 1, color);
    }

    // Cámara de costado y cerca: los sprites salen grandes.
    let camera = Camera::new(
        rb_render::Vec3::new(PITCH_LENGTH * 0.5, 20.0, 5.0),
        rb_render::Vec3::new(PITCH_LENGTH * 0.5, 34.0, 0.8),
        50f32.to_radians(),
    );
    let base = PlayerSprite::new(Vec2::new(PITCH_LENGTH * 0.5, 31.0), 10, Color::rgb(200, 48, 48))
        .with_facing(Vec2::new(0.0, 1.0));
    let poses = [
        ("idle", base),
        ("run", base.with_stride(1.0)),
        ("kick", base.with_kick(1.0)),
        ("jump", base.with_lift(1.0)),
        ("dive", base.with_dive(1.0)),
        ("arms", base.with_arm_raise(1.0)),
    ];
    for (i, (_, player)) in poses.iter().enumerate() {
        let sprite = PlayerSprite {
            position: Vec2::new(PITCH_LENGTH * 0.5 - 9.0 + i as f32 * 3.6, 30.0 + (i % 2) as f32),
            ..*player
        };
        pitch::draw_players(&mut fb, &camera, &[sprite]);
    }
    pitch::draw_ball(
        &mut fb,
        &camera,
        &BallSprite::new(Vec2::new(PITCH_LENGTH * 0.5 + 8.0, 31.0), 0.6).with_rotation(0.8),
    );

    let mut ppm = Vec::with_capacity(fb.width() * fb.height() * 3 + 32);
    ppm.extend_from_slice(format!("P6\n{} {}\n255\n", fb.width(), fb.height()).as_bytes());
    for pixel in fb.pixels() {
        let color = Color(*pixel);
        ppm.extend_from_slice(&[color.r(), color.g(), color.b()]);
    }
    std::fs::write(&output, ppm)?;
    println!("sprite_preview: {output} ({}x{})", fb.width(), fb.height());
    Ok(())
}
