//! Benchmark del costo por cuadro del render por software, por capa y por
//! resolución.
//!
//! Mide por separado las capas caras de la vista de partido (estadio +
//! cancha, mallas 3D de jugadores, sombras, anti-aliasing y post-proceso) a
//! 1280x720 y 1920x1080. La segunda resolución es el caso que se siente lento:
//! comparar las dos columnas dice qué capas crecen con los píxeles (pendiente
//! por píxel) y cuáles no.
//!
//! ```text
//! cargo run -p rb-render --example render_bench --offline
//! cargo run -p rb-render --example render_bench --offline -- 30
//! ```

use std::hint::black_box;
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

/// Milisegundos por cuadro de `work`: mínimo de varias corridas.
///
/// El mínimo (y no el promedio) es el costo real de la etapa cuando corre sola;
/// en una máquina con otros builds en paralelo un pico arruina el promedio.
fn bench<F: FnMut()>(iterations: usize, mut work: F) -> f64 {
    work();
    let mut best = f64::INFINITY;
    for _ in 0..iterations.max(1) {
        let start = Instant::now();
        work();
        best = best.min(start.elapsed().as_secs_f64() * 1000.0);
    }
    best
}

/// Una fila de la tabla: nombre de la capa y milisegundos por resolución.
struct Row {
    label: &'static str,
    ms: f64,
}

fn run_resolution(width: usize, height: usize, iterations: usize) -> Vec<Row> {
    let mut fb = Framebuffer::new(width, height);
    let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
    let stadium = StadiumStyle::default();
    let weather_style = WeatherStyle::default();
    let mut rows = Vec::new();

    // Vista completa seca (sin lluvia) y mojada (con charcos), que son los dos
    // casos que usa el partido.
    for (label, weather) in [("match_view seco", Weather::Clear), ("match_view lluvia", Weather::Rain)] {
        let surface = surface_for_weather(weather);
        rows.push(Row {
            label,
            ms: bench(iterations, || {
                draw_match_view_full(
                    &mut fb,
                    &camera,
                    &stadium,
                    &surface,
                    weather,
                    &weather_style,
                    3.2,
                    None,
                );
            }),
        });
    }

    // Desglose: estadio, cancha, detalles y HUD por separado.
    rows.push(Row {
        label: "estadio (caché)",
        ms: bench(iterations, || {
            draw_stadium_at(&mut fb, &camera, &stadium, 3.2);
        }),
    });
    // Estadio sin caché: `draw_stadium_at` reutiliza la franja dibujada cuando
    // cámara, estilo y tick de animación no cambian, así que la línea de arriba
    // mide el acierto de la caché y no el dibujo. Acá el tiempo avanza en cada
    // llamada para forzar el trazado completo de cielo, tribunas y torres.
    let mut frame = 0u32;
    rows.push(Row {
        label: "estadio (sin caché)",
        ms: bench(iterations, || {
            let time = frame as f32 / 18.0 + 0.5;
            frame = frame.wrapping_add(1);
            draw_stadium_at(&mut fb, &camera, &stadium, time);
        }),
    });
    let no_ends = StadiumStyle {
        end_stands: false,
        ..stadium
    };
    let mut frame = 0u32;
    rows.push(Row {
        label: "estadio (sin fondo)",
        ms: bench(iterations, || {
            let time = frame as f32 / 18.0 + 0.5;
            frame = frame.wrapping_add(1);
            draw_stadium_at(&mut fb, &camera, &no_ends, time);
        }),
    });
    rows.push(Row {
        label: "cancha",
        ms: bench(iterations, || {
            rb_render::pitch::draw_pitch_field_styled(
                &mut fb,
                &camera,
                &surface_for_weather(Weather::Clear),
            );
        }),
    });
    rows.push(Row {
        label: "detalles",
        ms: bench(iterations, || {
            rb_render::pitch::draw_pitch_details(&mut fb, &camera);
        }),
    });
    let hud = rb_render::HudState::new("Rustball FC", "Offline United");
    let hud_players = [rb_render::PlayerSprite::new(
        Vec2::new(52.5, 34.0),
        9,
        Color::RED,
    )];
    rows.push(Row {
        label: "HUD",
        ms: bench(iterations, || {
            rb_render::pitch::draw_hud(&mut fb, &hud, &hud_players, Some(Vec2::new(52.5, 34.0)));
        }),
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
    rows.push(Row {
        label: "22 mallas 3D",
        ms: bench(iterations, || {
            depth.clear();
            for (mesh, transform) in meshes.iter().zip(transforms.iter()) {
                draw_mesh(&mut fb, &mut depth, &camera, mesh, transform, &lighting);
            }
        }),
    });
    // Emisión GPU: lo mismo que la escena hace cuando la ventana tiene pipeline
    // (arma el Vec de vértices en vez de rasterizar). Se mide reservando un Vec
    // por malla (camino anterior) y agregando al mismo buffer (camino actual).
    let viewport = (width as u32, height as u32);
    let mut vertices = Vec::new();
    rows.push(Row {
        label: "22 mallas GPU (reserva)",
        ms: bench(iterations, || {
            vertices.clear();
            for (mesh, transform) in meshes.iter().zip(transforms.iter()) {
                vertices.extend(rb_render::gpu::mesh_to_gpu_vertices(
                    mesh,
                    transform,
                    &camera,
                    viewport,
                    &lighting,
                ));
            }
            black_box(&vertices);
        }),
    });
    rows.push(Row {
        label: "22 mallas GPU (reuso)",
        ms: bench(iterations, || {
            vertices.clear();
            for (mesh, transform) in meshes.iter().zip(transforms.iter()) {
                rb_render::gpu::mesh_to_gpu_vertices_into(
                    &mut vertices,
                    mesh,
                    transform,
                    &camera,
                    viewport,
                    &lighting,
                );
            }
            black_box(&vertices);
        }),
    });

    // Post-proceso de pantalla completa sobre el cuadro ya compuesto, separado
    // en sus dos mitades para ver dónde se va el costo.
    rows.push(Row {
        label: "post: default",
        ms: bench(iterations, || {
            apply_post(&mut fb, &PostStyle::default());
        }),
    });
    rows.push(Row {
        label: "post: bloom solo",
        ms: bench(iterations, || {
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
        }),
    });
    rows.push(Row {
        label: "post: cinematico",
        ms: bench(iterations, || {
            apply_post(&mut fb, &PostStyle::cinematic());
        }),
    });
    rows.push(Row {
        label: "post: grado+viñeta",
        ms: bench(iterations, || {
            apply_post(&mut fb, &PostStyle::graded());
        }),
    });
    // Anti-aliasing de borde: pasada sobre el cuadro ya rasterizado. Se mide
    // completa (peor caso) y limitada a la zona que ocupan las figuras 3D, que
    // es como la usa el partido.
    rows.push(Row {
        label: "post: AA de borde",
        ms: bench(iterations, || {
            apply_edge_aa(&mut fb, 0.6);
        }),
    });
    let figure_zone = (
        (width as i32) / 4,
        (height as i32) / 4,
        (width as i32) * 3 / 4,
        (height as i32) * 3 / 4,
    );
    rows.push(Row {
        label: "post: AA zona figuras",
        ms: bench(iterations, || {
            apply_edge_aa_in(&mut fb, 0.6, Some(figure_zone));
        }),
    });

    // Calibración: costo de referencia de una pasada trivial por píxel, para
    // interpretar los números de arriba.
    rows.push(Row {
        label: "calib: clear",
        ms: bench(iterations, || {
            fb.clear(Color::rgb(10, 20, 30));
        }),
    });
    rows.push(Row {
        label: "calib: escala 0.9",
        ms: bench(iterations, || {
            for pixel in fb.pixels_mut() {
                let value = *pixel;
                let r = (((value >> 16) & 0xFF) as u32 * 9) / 10;
                let g = (((value >> 8) & 0xFF) as u32 * 9) / 10;
                let b = ((value & 0xFF) as u32 * 9) / 10;
                *pixel = (r << 16) | (g << 8) | b;
            }
        }),
    });
    rows
}

fn main() {
    let iterations: usize = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(30);
    let resolutions = [(1280usize, 720usize), (1920, 1080)];
    println!(
        "render_bench: {iterations} iteraciones por capa, perfil dev\n\
         (ms/cuadro; la columna ×1080/720 dice cuánto crece con los píxeles)"
    );
    let cases: Vec<Vec<Row>> = resolutions
        .iter()
        .map(|(width, height)| run_resolution(*width, *height, iterations))
        .collect();
    println!(
        "{:<26}{:>10}{:>10}{:>10}{:>14}",
        "capa", "720p", "1080p", "×1080/720", "µs/Mpx 1080p"
    );
    let megapixels = (1920.0 * 1080.0) / 1e6;
    for (index, row) in cases[0].iter().enumerate() {
        let at_720 = row.ms;
        let at_1080 = cases[1][index].ms;
        println!(
            "{:<26}{:>10.2}{:>10.2}{:>10.2}{:>14.1}",
            row.label,
            at_720,
            at_1080,
            at_1080 / at_720.max(1e-6),
            at_1080 * 1000.0 / megapixels,
        );
    }
}
