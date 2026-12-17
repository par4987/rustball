//! Guarda el fondo animado del menú como PPM para revisarlo sin abrir ventana.
//!
//! Escribe un cuadro por escena (contraataque, tiro libre y penal) y uno en
//! plena transición. Es la misma función que usa el menú, así que sirve de QA
//! visual rápido del fondo.
//!
//! ```text
//! cargo run -p rb-render --example menu_match_preview --offline
//! cargo run -p rb-render --example menu_match_preview --offline -- target/menu
//! ```

use rb_render::color::Color;
use rb_render::framebuffer::Framebuffer;
use rb_render::menu::Motion;
use rb_render::menu_match::draw_match_backdrop;
use rb_render::ui::Theme;

fn main() -> std::io::Result<()> {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/menu_match".to_string());
    std::fs::create_dir_all(&dir)?;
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
    for (name, time) in [
        ("menu_match_counter", 6.0f32),
        ("menu_match_free_kick", 18.0),
        ("menu_match_penalty", 30.0),
        ("menu_match_transition", 12.7),
    ] {
        draw_match_backdrop(&mut fb, &theme, Motion::at(time));
        let path = format!("{dir}/{name}.ppm");
        let mut ppm = Vec::with_capacity(fb.width() * fb.height() * 3 + 32);
        ppm.extend_from_slice(format!("P6\n{} {}\n255\n", fb.width(), fb.height()).as_bytes());
        for pixel in fb.pixels() {
            let color = Color(*pixel);
            ppm.extend_from_slice(&[color.r(), color.g(), color.b()]);
        }
        std::fs::write(&path, ppm)?;
        println!("menu_match_preview: {path}");
    }
    Ok(())
}
