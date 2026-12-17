//! Costo del fondo animado del menú comparado con el fondo estático.
//!
//! Mide a 1280x720 (resolución de las capturas de QA) cuántos milisegundos
//! agrega el fondo de fútbol en vivo por cuadro. La animación se actualiza a
//! 12 FPS, pero el cuadro se redibuja con el menú: este número es el techo.
//!
//! ```text
//! cargo run -p rb-render --example menu_match_bench --offline
//! cargo run -p rb-render --example menu_match_bench --offline -- 120
//! ```

use std::time::Instant;

use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::menu::{draw_stadium_backdrop, Motion};
use rb_render::menu_match::draw_match_backdrop;
use rb_render::ui::Theme;

fn bench<F: FnMut()>(label: &str, iterations: usize, mut work: F) {
    work();
    let start = Instant::now();
    for _ in 0..iterations.max(1) {
        work();
    }
    let elapsed = start.elapsed();
    let per_frame = elapsed.as_secs_f64() * 1000.0 / iterations.max(1) as f64;
    println!("{label:<28} {per_frame:8.2} ms/cuadro");
}

fn main() {
    let iterations: usize = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(60);
    let theme = Theme {
        background: Color::rgb(7, 12, 24),
        panel: Color::rgb(13, 23, 41),
        panel_border: Color::rgb(36, 62, 102),
        accent: Color::rgb(0, 208, 255),
        text: Color::rgb(238, 245, 253),
        dim: Color::rgb(134, 156, 184),
        error: Color::rgb(255, 96, 96),
        success: Color::rgb(76, 222, 152),
    };
    let mut fb = Framebuffer::new(1280, 720);
    println!("menu_match_bench: 1280x720, {iterations} iteraciones, perfil dev");

    bench("fondo estático (apagado)", iterations, || {
        draw_stadium_backdrop(&mut fb, &theme, Motion::settled());
    });
    bench("fondo animado", iterations, || {
        draw_match_backdrop(&mut fb, &theme, Motion::at(6.0));
    });
    // Durante la transición se dibujan las dos escenas: es el cuadro más caro.
    bench("fondo animado (transición)", iterations, || {
        draw_match_backdrop(&mut fb, &theme, Motion::at(12.7));
    });
    // Costo por escena a cuadro completo (sin tribuna ni velo).
    for (label, time) in [
        ("escena contraataque", 6.0f32),
        ("escena tiro libre", 18.0),
        ("escena penal", 30.0),
    ] {
        bench(label, iterations, || {
            draw_match_backdrop(&mut fb, &theme, Motion::at(time));
        });
    }
}
