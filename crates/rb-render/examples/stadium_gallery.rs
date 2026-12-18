//! Galería de capturas del estadio y sus elementos en formato PPM (P6).
//!
//! Renderiza una batería de escenas fijas (transmisión seca y lluviosa, tribuna
//! de cerca, torres de luz, red del arco con golpe, banco y cancha mojada) para
//! comparar el antes/después de un cambio visual sin abrir ventana.
//!
//! ```text
//! cargo run -p rb-render --example stadium_gallery --offline
//! cargo run -p rb-render --example stadium_gallery --offline -- target\shots_stadiumq
//! ```
//!
//! Cada escena es determinista: los mismos argumentos producen los mismos
//! píxeles.

use std::path::Path;

use rb_core::math::Vec2;
use rb_core::weather::Weather;
use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::pitch::{self, BallSprite, Camera, NetReaction, PITCH_LENGTH, PITCH_WIDTH};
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
    println!("stadium_gallery: {}", path.display());
    Ok(())
}

fn scene<F: FnOnce(&mut Framebuffer)>(w: usize, h: usize, draw: F) -> Framebuffer {
    let mut fb = Framebuffer::new(w, h);
    draw(&mut fb);
    fb
}

fn main() -> std::io::Result<()> {
    let dir = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target/shots_stadiumq"));
    std::fs::create_dir_all(&dir)?;

    let style = StadiumStyle::default();
    let weather_style = WeatherStyle::default();
    let broadcast = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));

    // 1. Transmisión seca y 2. lluvia: la vista completa del partido.
    for (name, weather) in [
        ("view_clear.ppm", Weather::Clear),
        ("view_rain.ppm", Weather::Rain),
    ] {
        let fb = scene(1280, 720, |fb| {
            draw_match_view_full(
                fb,
                &broadcast,
                &style,
                &surface_for_weather(weather),
                weather,
                &weather_style,
                4.0,
                None,
            );
            let players = [
                pitch::PlayerSprite::new(Vec2::new(52.5, 34.0), 9, Color::rgb(200, 48, 48)),
                pitch::PlayerSprite::new(Vec2::new(40.0, 24.0), 7, Color::rgb(48, 96, 200)),
            ];
            pitch::draw_players(fb, &broadcast, &players);
            pitch::draw_ball(
                fb,
                &broadcast,
                &BallSprite::new(Vec2::new(52.0, 33.0), 0.2).with_rotation(0.7),
            );
        });
        write_ppm(&dir, name, &fb)?;
    }

    // 3. Tribuna de cerca: público, banderas, platea alta y techo.
    let crowd_camera = Camera::new(
        Vec3::new(PITCH_LENGTH * 0.5, 26.0, 2.5),
        Vec3::new(PITCH_LENGTH * 0.5, 96.0, 18.0),
        50f32.to_radians(),
    );
    let fb = scene(960, 540, |fb| {
        draw_stadium_at(fb, &crowd_camera, &style, 4.0);
    });
    write_ppm(&dir, "crowd_close.ppm", &fb)?;

    // 4. Torres de luz y cielo nocturno.
    let light_camera = Camera::new(
        Vec3::new(PITCH_LENGTH * 0.5, 30.0, 1.5),
        Vec3::new(PITCH_LENGTH * 0.5, 170.0, 26.0),
        58f32.to_radians(),
    );
    let fb = scene(1280, 720, |fb| {
        draw_stadium_at(fb, &light_camera, &style, 4.0);
    });
    write_ppm(&dir, "floodlights.ppm", &fb)?;

    // 5. Red del arco con la reacción de un golpe.
    let goal_camera = Camera::new(
        Vec3::new(-7.0, 34.0, 2.6),
        Vec3::new(2.0, 34.0, 1.0),
        52f32.to_radians(),
    );
    let fb = scene(960, 540, |fb| {
        pitch::draw_pitch_field_styled(fb, &goal_camera, &surface_for_weather(Weather::Clear));
        pitch::draw_goal_reacting(
            fb,
            &goal_camera,
            0.0,
            1.0,
            Color::rgb(228, 240, 228),
            1,
            NetReaction::new(1.0, 0.11),
        );
    });
    write_ppm(&dir, "goal_net_reaction.ppm", &fb)?;

    // 6. Banco técnico y carteles, mirado desde adentro de la cancha.
    let bench_camera = Camera::new(
        Vec3::new(30.0, 12.0, 3.2),
        Vec3::new(40.0, -4.0, 1.2),
        58f32.to_radians(),
    );
    let fb = scene(960, 540, |fb| {
        pitch::draw_pitch_details(fb, &bench_camera);
    });
    write_ppm(&dir, "bench_ads.ppm", &fb)?;

    // 7. Césped mojado de cerca: franjas, desgaste y reflejos, con estadio.
    let grass_camera = Camera::new(
        Vec3::new(PITCH_LENGTH * 0.5, -9.0, 2.2),
        Vec3::new(PITCH_LENGTH * 0.5, 34.0, 0.0),
        60f32.to_radians(),
    );
    let fb = scene(960, 540, |fb| {
        draw_match_view_full(
            fb,
            &grass_camera,
            &style,
            &surface_for_weather(Weather::Rain),
            Weather::Rain,
            &weather_style,
            4.0,
            None,
        );
    });
    write_ppm(&dir, "grass_wet.ppm", &fb)?;

    // 8. Balón de cerca: parches, costuras y sombra, en tres tamaños (LOD).
    let ball_camera = Camera::new(
        Vec3::new(PITCH_LENGTH * 0.5, 20.0, 5.0),
        Vec3::new(PITCH_LENGTH * 0.5, 34.0, 0.8),
        50f32.to_radians(),
    );
    let fb = scene(640, 360, |fb| {
        for y in 0..fb.height() as i32 {
            let stripe = ((y / 40) % 2) as f32;
            let color = Color::rgb(46, 132, 60).lerp(Color::rgb(38, 118, 52), stripe);
            fb.fill_rect(0, y, fb.width() as i32, 1, color);
        }
        for (i, x) in [40.0f32, 44.0, 49.0].iter().enumerate() {
            pitch::draw_ball(
                fb,
                &ball_camera,
                &BallSprite::new(Vec2::new(*x, 31.0), 0.4).with_rotation(0.9 + i as f32 * 0.7),
            );
        }
    });
    write_ppm(&dir, "ball_lod.ppm", &fb)?;

    Ok(())
}
