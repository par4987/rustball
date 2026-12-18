//! Benchmark simple del costo por cuadro del render por software.
//!
//! Mide por separado las capas caras de la vista de partido (estadio +
//! cancha, mallas 3D de jugadores y post-proceso) a 1280x720, que es la
//! resolución de las capturas de QA. Imprime milisegundos por cuadro para
//! poder comparar antes/después de un cambio gráfico.
//!
//! ```text
//! cargo run -p rb-render --example render_bench --offline
//! cargo run -p rb-render --example render_bench --offline -- 60
//! ```

use std::time::Instant;

use rb_core::math::Vec2;
use rb_core::weather::Weather;
use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::model3d::{player_mesh, PlayerPose};
use rb_render::pitch::{Camera, PITCH_LENGTH, PITCH_WIDTH};
use rb_render::post::{apply_edge_aa, apply_edge_aa_in, apply_post, PostStyle};
use rb_render::raster3d::{draw_mesh, DepthBuffer, Lighting, Transform3};
use rb_render::stadium::{draw_match_view_full, draw_stadium_at, StadiumStyle};
use rb_render::weather::{surface_for_weather, WeatherStyle};

fn bench<F: FnMut()>(label: &str, iterations: usize, mut work: F) {
    // Un cuadro de calentamiento: deja listas las cachés y la página.
    work();
    let start = Instant::now();
    for _ in 0..iterations.max(1) {
        work();
    }
    let elapsed = start.elapsed();
    let per_frame = elapsed.as_secs_f64() * 1000.0 / iterations.max(1) as f64;
    println!("{label:<24} {per_frame:8.2} ms/cuadro");
}

fn main() {
    let iterations: usize = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(30);

    let mut fb = Framebuffer::new(1280, 720);
    let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
    let stadium = StadiumStyle::default();
    let weather_style = WeatherStyle::default();

    println!("render_bench: 1280x720, {iterations} iteraciones por capa, perfil dev");

    // Vista completa seca (sin lluvia) y mojada (con charcos), que son los dos
    // casos que usa el partido.
    bench("match_view seco", iterations, || {
        draw_match_view_full(
            &mut fb,
            &camera,
            &stadium,
            &surface_for_weather(Weather::Clear),
            Weather::Clear,
            &weather_style,
            3.2,
            None,
        );
    });
    bench("match_view lluvia", iterations, || {
        draw_match_view_full(
            &mut fb,
            &camera,
            &stadium,
            &surface_for_weather(Weather::Rain),
            Weather::Rain,
            &weather_style,
            3.2,
            None,
        );
    });

    // Desglose: estadio, cancha, detalles y HUD por separado.
    bench("estadio", iterations, || {
        rb_render::stadium::draw_stadium_at(&mut fb, &camera, &stadium, 3.2);
    });
    // Estadio sin caché: `draw_stadium_at` reutiliza la franja dibujada cuando
    // cámara, estilo y tick de animación no cambian, así que la línea de arriba
    // mide el acierto de la caché y no el dibujo. Acá el tiempo avanza en cada
    // llamada para forzar el trazado completo de cielo, tribunas y torres.
    // Se mide con y sin tribunas de fondo para ver el costo de las de fondo.
    let mut frame = 0u32;
    bench("estadio (sin caché)", iterations, || {
        let time = frame as f32 / 18.0 + 0.5;
        frame = frame.wrapping_add(1);
        draw_stadium_at(&mut fb, &camera, &stadium, time);
    });
    let no_ends = StadiumStyle {
        end_stands: false,
        ..stadium
    };
    let mut frame = 0u32;
    bench("estadio (sin fondo)", iterations, || {
        let time = frame as f32 / 18.0 + 0.5;
        frame = frame.wrapping_add(1);
        draw_stadium_at(&mut fb, &camera, &no_ends, time);
    });
    bench("cancha", iterations, || {
        rb_render::pitch::draw_pitch_field_styled(
            &mut fb,
            &camera,
            &surface_for_weather(Weather::Clear),
        );
    });
    bench("detalles", iterations, || {
        rb_render::pitch::draw_pitch_details(&mut fb, &camera);
    });
    let hud = rb_render::HudState::new("Rustball FC", "Offline United");
    let hud_players = [rb_render::PlayerSprite::new(
        Vec2::new(52.5, 34.0),
        9,
        Color::RED,
    )];
    bench("HUD", iterations, || {
        rb_render::pitch::draw_hud(&mut fb, &hud, &hud_players, Some(Vec2::new(52.5, 34.0)));
    });

    // Mallas 3D de 22 jugadores con el mismo z-buffer del partido.
    let mut depth = DepthBuffer::new(fb.width(), fb.height());
    let lighting = Lighting::default();
    let poses = [
        PlayerPose::IDLE,
        PlayerPose::running(1.0),
        PlayerPose {
            kick: 1.0,
            ..PlayerPose::IDLE
        },
        PlayerPose {
            dive: 1.0,
            ..PlayerPose::IDLE
        },
    ];
    let meshes: Vec<_> = (0..22)
        .map(|index| {
            player_mesh(
                &poses[index % poses.len()],
                Color::rgb(200, 48, 48),
                Color::rgb(214, 164, 124),
            )
        })
        .collect();
    let transforms: Vec<_> = (0..22)
        .map(|index| {
            Transform3::at(rb_render::Vec3::new(
                30.0 + (index % 8) as f32 * 6.0,
                20.0 + (index / 8) as f32 * 8.0,
                0.0,
            ))
        })
        .collect();
    bench("22 mallas 3D", iterations, || {
        depth.clear();
        for (mesh, transform) in meshes.iter().zip(transforms.iter()) {
            draw_mesh(&mut fb, &mut depth, &camera, mesh, transform, &lighting);
        }
    });

    // Post-proceso de pantalla completa sobre el cuadro ya compuesto, separado
    // en sus dos mitades para ver dónde se va el costo.
    bench("post: bloom solo", iterations, || {
        apply_post(
            &mut fb,
            &PostStyle {
                contrast: 1.0,
                saturation: 1.0,
                lift: 0.0,
                warmth: 0.0,
                vignette: 0.0,
                bloom: 0.20,
                bloom_threshold: 0.70,
            },
        );
    });
    bench("post: cinematico", iterations, || {
        apply_post(&mut fb, &PostStyle::cinematic());
    });
    bench("post: grado+viñeta", iterations, || {
        apply_post(&mut fb, &PostStyle::graded());
    });
    // Anti-aliasing de borde: pasada sobre el cuadro ya rasterizado. Se mide
    // completa (peor caso) y limitada a la zona que ocupan las figuras 3D, que
    // es como la usa el partido.
    bench("post: AA de borde", iterations, || {
        apply_edge_aa(&mut fb, 0.6);
    });
    bench("post: AA zona figuras", iterations, || {
        apply_edge_aa_in(&mut fb, 0.6, Some((360, 160, 920, 560)));
    });

    // Calibración: costo de referencia de una pasada trivial por píxel, para
    // interpretar los números de arriba.
    bench("calib: clear", iterations, || {
        fb.clear(Color::rgb(10, 20, 30));
    });
    bench("calib: escala 0.9", iterations, || {
        for pixel in fb.pixels_mut() {
            let value = *pixel;
            let r = (((value >> 16) & 0xFF) as u32 * 9) / 10;
            let g = (((value >> 8) & 0xFF) as u32 * 9) / 10;
            let b = ((value & 0xFF) as u32 * 9) / 10;
            *pixel = (r << 16) | (g << 8) | b;
        }
    });
}
