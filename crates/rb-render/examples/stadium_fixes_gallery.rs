//! Capturas de los arreglos visuales del estadio, en formato PPM (P6).
//!
//! Junta las escenas que muestran los dos defectos reportados: el escalón en la
//! esquina entre la tribuna lateral y la de fondo, y el banco de suplentes
//! visto como caja plana con puntos de colores desde la tribuna.
//!
//! ```text
//! cargo run -p rb-render --example stadium_fixes_gallery --offline
//! cargo run -p rb-render --example stadium_fixes_gallery --offline -- target\shots_stadiumfix\before
//! ```
//!
//! Cada escena es determinista: los mismos argumentos producen los mismos
//! píxeles.

use std::path::Path;

use rb_core::math::Vec2;
use rb_core::weather::Weather;
use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::pitch::{Camera, PITCH_LENGTH, PITCH_WIDTH};
use rb_render::stadium::{draw_match_view_full, StadiumStyle};
use rb_render::weather::{surface_for_weather, WeatherStyle};
use rb_render::Vec3;

fn write_ppm(dir: &Path, name: &str, fb: &Framebuffer) -> std::io::Result<()> {
    let mut ppm = Vec::with_capacity(fb.width() * fb.height() * 3 + 32);
    ppm.extend_from_slice(format!("P6\n{} {}\n255\n", fb.width(), fb.height()).as_bytes());
    for pixel in fb.pixels() {
        let color = Color(*pixel);
        ppm.extend_from_slice(&[color.r(), color.g(), color.b()]);
    }
    let path = dir.join(name);
    std::fs::write(&path, ppm)?;
    println!("stadium_fixes_gallery: {}", path.display());
    Ok(())
}

fn main() -> std::io::Result<()> {
    let dir = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target/shots_stadiumfix"));
    std::fs::create_dir_all(&dir)?;

    let style = StadiumStyle::default();
    let weather_style = WeatherStyle::default();
    let surface = surface_for_weather(Weather::Clear);

    // Escenas: nombre, tamaño y cámara.
    let broadcast = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
    // Esquina lejana izquierda desde adentro de la cancha.
    let corner_left = Camera::new(
        Vec3::new(40.0, 26.0, 6.0),
        Vec3::new(-8.0, 80.0, 9.0),
        55f32.to_radians(),
    );
    // Esquina lejana derecha, simétrica.
    let corner_right = Camera::new(
        Vec3::new(65.0, 26.0, 6.0),
        Vec3::new(113.0, 80.0, 9.0),
        55f32.to_radians(),
    );
    // Esquina desde atrás del arco izquierdo.
    let corner_goal = Camera::new(
        Vec3::new(-26.0, 34.0, 8.0),
        Vec3::new(16.0, 74.0, 10.0),
        58f32.to_radians(),
    );
    // Banco de suplentes desde la tribuna (plano "tribuna" del festejo).
    let bench_from_stands = Camera::new(
        Vec3::new(PITCH_LENGTH * 0.5, 16.0, 4.5),
        Vec3::new(PITCH_LENGTH * 0.5, -4.0, 2.0),
        42f32.to_radians(),
    );
    // Banco de cerca: el mismo banco a la distancia de la galería de siempre.
    let bench_close = Camera::new(
        Vec3::new(30.0, 12.0, 3.2),
        Vec3::new(40.0, -4.0, 1.2),
        58f32.to_radians(),
    );

    let scenes: [(&str, usize, usize, Camera); 6] = [
        ("broadcast", 1280, 720, broadcast),
        ("corner_left", 960, 540, corner_left),
        ("corner_right", 960, 540, corner_right),
        ("corner_goal", 960, 540, corner_goal),
        ("bench_stands", 1280, 720, bench_from_stands),
        ("bench_close", 960, 540, bench_close),
    ];

    for (name, w, h, camera) in scenes {
        let mut fb = Framebuffer::new(w, h);
        draw_match_view_full(
            &mut fb,
            &camera,
            &style,
            &surface,
            Weather::Clear,
            &weather_style,
            4.0,
            None,
        );
        write_ppm(&dir, &format!("{name}.ppm"), &fb)?;
    }

    Ok(())
}
