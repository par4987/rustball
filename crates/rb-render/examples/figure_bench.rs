//! Perfil del costo por figura y por resolución del render por software.
//!
//! Desglosa el cuadro de una escena de partido en las etapas que escalan con
//! la cantidad de figuras y con los píxeles de la ventana:
//!
//! - construcción de malla,
//! - sombras (proyectada, de contacto y reflejo),
//! - rasterizado opaco y con fundido (blending),
//! - ordenamiento pintor (proyección + sort de las figuras).
//!
//! Mide cada etapa por separado a 1, 11, 22 y 40 figuras y a 1280x720 y
//! 1920x1080, así se ve qué crece con las figuras y qué crece con los píxeles.
//!
//! ```text
//! cargo run -p rb-render --example figure_bench --offline
//! cargo run -p rb-render --example figure_bench --offline -- 5
//! ```

use std::hint::black_box;
use std::time::Instant;

use rb_core::math::Vec2;
use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::fx::{draw_ground_contact_shadow, draw_ground_reflection, draw_projected_shadow};
use rb_render::model3d::{player_mesh, PlayerPose};
use rb_render::pitch::{Camera, PlayerSprite, PITCH_LENGTH, PITCH_WIDTH};
use rb_render::raster3d::{draw_mesh, draw_mesh_blended, DepthBuffer, Lighting, Transform3};
use rb_render::Vec3;

/// Milisegundos por cuadro de `work`, con un cuadro de calentamiento.
///
/// Devuelve el mínimo de las iteraciones en vez del promedio: en una máquina
/// compartida (otros builds corriendo) un pico de interferencia arruina el
/// promedio, mientras que el mínimo es el costo real cuando la etapa corre
/// sola.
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

/// Posiciones de `count` figuras repartidas alrededor del foco de la cámara.
fn figure_positions(count: usize, focus: Vec2) -> Vec<Vec2> {
    let columns = 8usize;
    (0..count)
        .map(|index| {
            let column = (index % columns) as f32 - (columns as f32 - 1.0) * 0.5;
            let row = (index / columns) as f32;
            Vec2::new(
                (focus.x + column * 6.0).clamp(2.0, PITCH_LENGTH - 2.0),
                (focus.y + (row - 0.5) * 7.0).clamp(2.0, PITCH_WIDTH - 2.0),
            )
        })
        .collect()
}

/// Una fila de la tabla: etapa medida y milisegundos por cuadro.
struct Row {
    label: &'static str,
    ms: f64,
}

fn run_case(width: usize, height: usize, count: usize, iterations: usize) -> Vec<Row> {
    let mut fb = Framebuffer::new(width, height);
    let mut depth = DepthBuffer::new(width, height);
    let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
    let lighting = Lighting::default();
    let positions = figure_positions(count, Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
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
    let transforms: Vec<Transform3> = positions
        .iter()
        .enumerate()
        .map(|(index, position)| {
            Transform3::new(
                Vec3::new(position.x, position.y, 0.0),
                index as f32 * 0.7,
                1.0,
            )
        })
        .collect();

    let mut rows = Vec::new();

    // Construcción de malla: una malla por figura, como arma la escena.
    rows.push(Row {
        label: "malla",
        ms: bench(iterations, || {
            for index in 0..count {
                let mesh = player_mesh(
                    &poses[index % poses.len()],
                    Color::rgb(200, 48, 48),
                    Color::rgb(214, 164, 124),
                );
                black_box(&mesh);
            }
        }),
    });

    // Sombras: las tres capas que dibuja la escena por figura.
    rows.push(Row {
        label: "sombra proyectada",
        ms: bench(iterations, || {
            for position in &positions {
                draw_projected_shadow(&mut fb, &camera, *position, 1.8, 0.4, &lighting);
            }
        }),
    });
    rows.push(Row {
        label: "sombra contacto",
        ms: bench(iterations, || {
            for position in &positions {
                draw_ground_contact_shadow(&mut fb, &camera, *position, 0.30, 0.0);
            }
        }),
    });
    rows.push(Row {
        label: "reflejo",
        ms: bench(iterations, || {
            for position in &positions {
                draw_ground_reflection(&mut fb, &camera, *position, 0.4, Color::RED, 0.6);
            }
        }),
    });

    // Mallas ya armadas: el rasterizador es lo que se mide acá.
    let meshes: Vec<_> = (0..count)
        .map(|index| {
            player_mesh(
                &poses[index % poses.len()],
                Color::rgb(200, 48, 48),
                Color::rgb(214, 164, 124),
            )
        })
        .collect();
    rows.push(Row {
        label: "raster opaco",
        ms: bench(iterations, || {
            depth.clear();
            for (mesh, transform) in meshes.iter().zip(transforms.iter()) {
                draw_mesh(&mut fb, &mut depth, &camera, mesh, transform, &lighting);
            }
        }),
    });
    rows.push(Row {
        label: "raster fundido",
        ms: bench(iterations, || {
            depth.clear();
            for (mesh, transform) in meshes.iter().zip(transforms.iter()) {
                draw_mesh_blended(&mut fb, &mut depth, &camera, mesh, transform, &lighting, 0.45);
            }
        }),
    });
    rows.push(Row {
        label: "z-buffer clear",
        ms: bench(iterations, || {
            depth.clear();
        }),
    });

    // Ordenamiento pintor: proyectar, descartar lo que no se ve y ordenar de
    // atrás hacia adelante, como hace `pitch::draw_players`.
    let viewport = (width as u32, height as u32);
    let mut visible: Vec<(f32, Vec2)> = Vec::with_capacity(count);
    rows.push(Row {
        label: "orden (proy+sort)",
        ms: bench(iterations, || {
            visible.clear();
            for position in &positions {
                if let Some(projected) = camera.project(*position, viewport) {
                    visible.push((projected.depth, *position));
                }
            }
            visible.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            black_box(&visible);
        }),
    });

    // Figura 2D completa (orden + sprite): el camino que usa la vista 2D.
    let sprites: Vec<PlayerSprite> = positions
        .iter()
        .enumerate()
        .map(|(index, position)| {
            PlayerSprite::new(*position, (index % 30 + 1) as u8, Color::rgb(200, 48, 48))
                .with_stride((index as f32 * 0.3) % 1.0)
        })
        .collect();
    rows.push(Row {
        label: "sprite 2D (orden+fig)",
        ms: bench(iterations, || {
            rb_render::pitch::draw_players(&mut fb, &camera, &sprites);
        }),
    });

    rows
}

fn main() {
    let iterations: usize = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(5);

    println!("figure_bench: {iterations} iteraciones por etapa, perfil dev");
    for (width, height) in [(1280usize, 720usize), (1920, 1080)] {
        let counts = [1usize, 11, 22, 40];
        let cases: Vec<Vec<Row>> = counts
            .iter()
            .map(|count| run_case(width, height, *count, iterations))
            .collect();
        println!("\n== {width}x{height} ==");
        print!("{:<22}", "etapa (ms/cuadro)");
        for count in counts {
            print!("{:>12}", format!("{count} fig"));
        }
        println!();
        let labels: Vec<&str> = cases[0].iter().map(|row| row.label).collect();
        for (row_index, label) in labels.iter().enumerate() {
            print!("{label:<22}");
            for case in &cases {
                print!("{:>12.3}", case[row_index].ms);
            }
            println!();
        }
        // Costo por figura de lo que escala con la cantidad de figuras:
        // sombras + rasterizado (opaco y fundido).
        print!("{:<22}", "µs/figura (sombr+rast)");
        for (case, count) in cases.iter().zip(counts.iter()) {
            let ms: f64 = case[1..6].iter().map(|row| row.ms).sum();
            print!("{:>12.1}", ms * 1000.0 / *count as f64);
        }
        println!();
    }
}
