//! Prueba manual de la ventana Win32 y del render de cancha.
//!
//! Abre una ventana real durante ~2 segundos (o hasta Escape / cerrar) y dibuja
//! una escena de ejemplo. Sirve para verificar el FFI a mano:
//!
//! ```text
//! cargo run -p rb-render --example window_smoke
//! ```

use std::time::{Duration, Instant};

use rb_core::math::Vec2;
use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::gpu::GpuVertex;
use rb_render::pitch::{
    self, BallSprite, Camera, HudState, PlayerSprite, PITCH_LENGTH, PITCH_WIDTH,
};
use rb_render::window::{InputEvent, Key, Window};

fn main() -> std::io::Result<()> {
    let mut window = Window::open(960, 540, "Rustball · smoke test")?;
    window.enable_gpu();
    let mut fb = Framebuffer::new(960, 540);

    let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
    let players = [
        PlayerSprite::new(Vec2::new(52.5, 34.0), 10, Color::rgb(200, 48, 48)),
        PlayerSprite::new(Vec2::new(40.0, 24.0), 7, Color::rgb(48, 96, 200)),
        PlayerSprite::new(Vec2::new(70.0, 44.0), 9, Color::rgb(200, 48, 48)),
        PlayerSprite::new(Vec2::new(62.0, 20.0), 4, Color::rgb(48, 96, 200)),
    ];
    let ball = BallSprite::new(Vec2::new(52.5, 34.0), 0.0);
    let mut hud = HudState::new("Rustball FC", "Offline United");
    hud.home_score = 1;
    hud.clock_seconds = 12 * 60 + 34;

    let start = Instant::now();
    while window.is_open() && start.elapsed() < Duration::from_secs(2) {
        for event in window.poll_events() {
            match event {
                InputEvent::Close | InputEvent::KeyDown(Key::Escape) => window.close(),
                // El framebuffer mantiene su tamaño lógico: la ventana lo
                // escala con aspecto preservado (F11 alterna pantalla completa).
                InputEvent::Resize { .. } => {}
                _ => {}
            }
        }

        pitch::draw_pitch(&mut fb, &camera);
        pitch::draw_players(&mut fb, &camera, &players);
        pitch::draw_ball(&mut fb, &camera, &ball);
        pitch::draw_hud(&mut fb, &hud, &players, Some(ball.position));
        // Malla 3D que gira: verifica la composición 2D + mallas en un frame.
        let angle = start.elapsed().as_secs_f32() * 2.0;
        let (sin, cos) = angle.sin_cos();
        let vertices: Vec<GpuVertex> = [
            ([0.0, 0.35, 0.2], [0.9, 0.2, 0.2]),
            ([-0.3, -0.25, 0.2], [0.2, 0.8, 0.2]),
            ([0.3, -0.25, 0.2], [0.2, 0.3, 0.9]),
        ]
        .into_iter()
        .map(|(point, color)| {
            let x = point[0] * cos - point[1] * sin;
            let y = point[0] * sin + point[1] * cos;
            GpuVertex::new([x, y, point[2], 1.0], [color[0], color[1], color[2], 1.0])
        })
        .collect();
        window.present_scene(&fb, &vertices);

        std::thread::sleep(Duration::from_millis(16));
    }

    println!("window_smoke: OK ({}x{})", fb.width(), fb.height());
    Ok(())
}
