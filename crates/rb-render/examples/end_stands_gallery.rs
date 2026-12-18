//! Capturas antes/después de las tribunas de fondo, en formato PPM (P6).
//!
//! Cada escena se renderiza dos veces con la misma cámara y el mismo tiempo:
//! una con `end_stands: false` (antes) y otra con el estilo por defecto, que
//! las incluye (después). Sirve para revisar el cambio visual sin abrir
//! ventana y sin depender de una máquina en particular.
//!
//! ```text
//! cargo run -p rb-render --example end_stands_gallery --offline
//! cargo run -p rb-render --example end_stands_gallery --offline -- target\shots_endstands
//! ```

use std::path::Path;

use rb_core::math::Vec2;
use rb_core::weather::Weather;
use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::pitch::{self, Camera, PITCH_LENGTH, PITCH_WIDTH};
use rb_render::stadium::{draw_match_view_full, draw_stadium_at, StadiumStyle};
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
    println!("end_stands_gallery: {}", path.display());
    Ok(())
}

fn main() -> std::io::Result<()> {
    let dir = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target/shots_endstands"));
    std::fs::create_dir_all(&dir)?;

    let with_ends = StadiumStyle::default();
    let without_ends = StadiumStyle {
        end_stands: false,
        ..with_ends
    };
    let weather_style = WeatherStyle::default();

    // Escenas: nombre, tamaño, cámara y si compone cancha o sólo estadio.
    let broadcast = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
    let toward_left_goal = Camera::new(
        Vec3::new(30.0, -10.0, 7.0),
        Vec3::new(0.0, PITCH_WIDTH * 0.55, 1.0),
        48f32.to_radians(),
    );
    let toward_right_goal = Camera::new(
        Vec3::new(PITCH_LENGTH - 30.0, -10.0, 7.0),
        Vec3::new(PITCH_LENGTH, PITCH_WIDTH * 0.55, 1.0),
        48f32.to_radians(),
    );
    let end_crowd = Camera::new(
        Vec3::new(20.0, -20.0, 10.0),
        Vec3::new(-5.0, 40.0, 12.0),
        55f32.to_radians(),
    );
    let corner = Camera::new(
        Vec3::new(PITCH_LENGTH + 12.0, -14.0, 7.0),
        Vec3::new(PITCH_LENGTH * 0.55, PITCH_WIDTH * 0.55, 0.0),
        52f32.to_radians(),
    );

    let scenes: [(&str, usize, usize, Camera, bool); 5] = [
        ("broadcast", 1280, 720, broadcast, true),
        ("goal_left", 960, 540, toward_left_goal, true),
        ("goal_right", 960, 540, toward_right_goal, true),
        ("end_crowd_close", 960, 540, end_crowd, false),
        ("corner", 960, 540, corner, false),
    ];

    for (name, w, h, camera, compose) in scenes {
        for (suffix, style) in [("before", &without_ends), ("after", &with_ends)] {
            let mut fb = Framebuffer::new(w, h);
            if compose {
                draw_match_view_full(
                    &mut fb,
                    &camera,
                    style,
                    &surface_for_weather(Weather::Clear),
                    Weather::Clear,
                    &weather_style,
                    4.0,
                    None,
                );
            } else {
                draw_stadium_at(&mut fb, &camera, style, 4.0);
                // Césped de referencia en la mitad inferior: deja ver dónde
                // termina la franja del estadio.
                pitch::draw_pitch_field_styled(
                    &mut fb,
                    &camera,
                    &surface_for_weather(Weather::Clear),
                );
            }
            write_ppm(&dir, &format!("{name}_{suffix}.ppm"), &fb)?;
        }
    }

    Ok(())
}
