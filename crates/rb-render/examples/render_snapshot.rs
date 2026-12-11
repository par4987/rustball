//! Genera un cuadro de ejemplo en formato PPM (P6) para inspeccionar el render
//! sin abrir ventana. Útil para QA visual y para capturas de documentación.
//!
//! El segundo argumento opcional es el tiempo en segundos para animar la
//! tribuna (`0` = cuadro estático) y el tercero el clima (`clear`, `rain` o
//! `snow`): con lluvia se ve la cancha mojada con charcos y brillo.
//!
//! ```text
//! cargo run -p rb-render --example render_snapshot
//! cargo run -p rb-render --example render_snapshot -- salida.ppm
//! cargo run -p rb-render --example render_snapshot -- salida.ppm 5.0
//! cargo run -p rb-render --example render_snapshot -- salida.ppm 5.0 rain
//! ```

use rb_core::math::Vec2;
use rb_core::weather::Weather;
use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::pitch::{
    self, BallSprite, Camera, HudState, PlayerSprite, PITCH_LENGTH, PITCH_WIDTH,
};
use rb_render::stadium::{draw_match_view_full, StadiumStyle};
use rb_render::weather::{surface_for_weather, WeatherStyle};

fn main() -> std::io::Result<()> {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/render_snapshot.ppm".to_string());
    let time_seconds: f32 = std::env::args()
        .nth(2)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0.0);
    let weather = match std::env::args()
        .nth(3)
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "rain" | "lluvia" => Weather::Rain,
        "snow" | "nieve" => Weather::Snow,
        _ => Weather::Clear,
    };

    let mut fb = Framebuffer::new(960, 540);
    let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
    let players = [
        PlayerSprite::new(Vec2::new(52.5, 34.0), 10, Color::rgb(200, 48, 48)),
        PlayerSprite::new(Vec2::new(40.0, 24.0), 7, Color::rgb(48, 96, 200)),
        PlayerSprite::new(Vec2::new(70.0, 44.0), 9, Color::rgb(200, 48, 48)),
        PlayerSprite::new(Vec2::new(62.0, 20.0), 4, Color::rgb(48, 96, 200)),
        PlayerSprite::new(Vec2::new(30.0, 48.0), 2, Color::rgb(200, 48, 48)),
        PlayerSprite::new(Vec2::new(85.0, 28.0), 11, Color::rgb(48, 96, 200)),
    ];
    let ball = BallSprite::new(Vec2::new(62.0, 40.0), 0.5);
    let mut hud = HudState::new("Rustball FC", "Offline United");
    hud.home_score = 1;
    hud.away_score = 0;
    hud.clock_seconds = 12 * 60 + 34;

    draw_match_view_full(
        &mut fb,
        &camera,
        &StadiumStyle::default(),
        &surface_for_weather(weather),
        weather,
        &WeatherStyle::default(),
        time_seconds,
        None,
    );
    pitch::draw_players(&mut fb, &camera, &players);
    pitch::draw_ball(&mut fb, &camera, &ball);
    pitch::draw_hud(&mut fb, &hud, &players, Some(ball.position));

    let mut ppm = Vec::with_capacity(fb.width() * fb.height() * 3 + 32);
    ppm.extend_from_slice(format!("P6\n{} {}\n255\n", fb.width(), fb.height()).as_bytes());
    for pixel in fb.pixels() {
        let color = Color(*pixel);
        ppm.extend_from_slice(&[color.r(), color.g(), color.b()]);
    }
    std::fs::write(&output, ppm)?;
    println!("render_snapshot: {output} ({}x{})", fb.width(), fb.height());
    Ok(())
}
