//! Widgets de interfaz sobre el framebuffer: fondo, paneles, texto, menús,
//! mensajes, prompts y overlays de pausa.

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::text;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub background: Color,
    pub panel: Color,
    pub panel_border: Color,
    pub accent: Color,
    pub text: Color,
    pub dim: Color,
    pub error: Color,
    pub success: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: Color::rgb(10, 22, 18),
            panel: Color::rgb(18, 36, 30),
            panel_border: Color::rgb(52, 96, 72),
            accent: Color::rgb(0, 200, 120),
            text: Color::rgb(235, 244, 240),
            dim: Color::rgb(150, 172, 160),
            error: Color::rgb(235, 92, 92),
            success: Color::rgb(90, 220, 150),
        }
    }
}

/// Fondo con un degradado vertical sutil.
pub fn draw_background(fb: &mut Framebuffer, theme: &Theme) {
    let h = fb.height() as i32;
    let w = fb.width() as i32;
    for y in 0..h {
        let t = y as f32 / h.max(1) as f32;
        let color = theme.background.lerp(Color::BLACK, t * 0.45);
        fb.fill_rect(0, y, w, 1, color);
    }
    // Franja de acento superior.
    fb.fill_rect(0, 0, w, 3, theme.accent.shade(0.6));
}

pub fn draw_header(
    fb: &mut Framebuffer,
    theme: &Theme,
    title: &str,
    breadcrumb: &str,
    scale: i32,
) -> i32 {
    let x = 40;
    let mut y = 28;
    text::draw_text(fb, x, y, title, theme.text, scale);
    y += text::text_height(scale) + 8;
    if !breadcrumb.is_empty() {
        text::draw_text(fb, x, y, breadcrumb, theme.dim, (scale - 1).max(1));
        y += text::text_height((scale - 1).max(1)) + 4;
    }
    y
}

pub fn draw_footer(fb: &mut Framebuffer, theme: &Theme, footer: &str, scale: i32) {
    let h = fb.height() as i32;
    let y = h - text::text_height(scale) - 22;
    fb.fill_rect(0, y - 8, fb.width() as i32, 1, theme.panel_border);
    text::draw_text(fb, 40, y, footer, theme.dim, scale);
}

pub fn draw_panel(fb: &mut Framebuffer, theme: &Theme, x: i32, y: i32, w: i32, h: i32) {
    fb.fill_rounded_rect(x, y, w, h, 8, theme.panel);
    fb.draw_rect(x, y, w, h, theme.panel_border);
}

/// Corta texto en líneas que entren en `max_width` píxeles.
pub fn wrap_text(text_value: &str, max_width: i32, scale: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let max_width = max_width.max(text::GLYPH_ADVANCE as i32 * scale);
    for paragraph in text_value.split('\n') {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if text::text_width(&candidate, scale) <= max_width {
                current = candidate;
            } else {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                // Palabra sola más larga que el ancho: cortarla.
                if text::text_width(word, scale) > max_width {
                    let mut chunk = String::new();
                    for ch in word.chars() {
                        let candidate: String = format!("{chunk}{ch}");
                        if text::text_width(&candidate, scale) > max_width && !chunk.is_empty() {
                            lines.push(std::mem::take(&mut chunk));
                        }
                        chunk.push(ch);
                    }
                    current = chunk;
                } else {
                    current = word.to_string();
                }
            }
        }
        lines.push(current);
    }
    lines
}

/// Dibuja líneas de texto con salto automático. Devuelve la próxima `y`.
pub fn draw_lines(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    max_width: i32,
    lines: &[String],
    scale: i32,
) -> i32 {
    let line_height = text::text_height(scale) + 5;
    let mut cursor_y = y;
    for line in lines {
        for wrapped in wrap_text(line, max_width, scale) {
            text::draw_text(fb, x, cursor_y, &wrapped, theme.text, scale);
            cursor_y += line_height;
        }
    }
    cursor_y
}

/// Rectángulo clickeable de un ítem de menú: `(x, y, ancho, alto)`.
pub type MenuHit = (i32, i32, i32, i32);

/// Resultado de dibujar un menú: próxima `y` y zonas clickeables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuLayout {
    pub next_y: i32,
    pub hits: Vec<MenuHit>,
}

/// Dibuja un menú con selección y scroll. Devuelve la próxima `y`.
#[allow(clippy::too_many_arguments)]
pub fn draw_menu(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    width: i32,
    line_height: i32,
    items: &[String],
    cursor: usize,
    max_visible: usize,
    scale: i32,
) -> i32 {
    draw_menu_layout(
        fb,
        theme,
        x,
        y,
        width,
        line_height,
        items,
        cursor,
        max_visible,
        scale,
    )
    .next_y
}

/// Igual que [`draw_menu`], pero además devuelve las zonas clickeables de los
/// ítems visibles (para soporte de mouse).
#[allow(clippy::too_many_arguments)]
pub fn draw_menu_layout(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    width: i32,
    line_height: i32,
    items: &[String],
    cursor: usize,
    max_visible: usize,
    scale: i32,
) -> MenuLayout {
    if items.is_empty() {
        return MenuLayout {
            next_y: y,
            hits: Vec::new(),
        };
    }
    let visible = max_visible.clamp(1, items.len());
    let start = if items.len() <= visible {
        0
    } else {
        let half = visible / 2;
        cursor.saturating_sub(half).min(items.len() - visible)
    };
    let mut cursor_y = y;
    let mut hits = Vec::with_capacity(visible);
    for row in 0..visible {
        let index = start + row;
        let selected = index == cursor;
        let label = items[index]
            .trim_start()
            .trim_start_matches('>')
            .trim_start();
        hits.push((x - 10, cursor_y - 5, width + 20, line_height));
        if selected {
            fb.fill_rounded_rect(
                x - 10,
                cursor_y - 5,
                width + 20,
                line_height,
                6,
                theme.accent.shade(0.28),
            );
            fb.fill_rect(x - 10, cursor_y - 5, 4, line_height, theme.accent);
        }
        let color = if selected { theme.text } else { theme.dim };
        text::draw_text(fb, x, cursor_y, label, color, scale);
        cursor_y += line_height;
    }
    if start > 0 {
        text::draw_text(fb, x - 2, y - line_height, "▲", theme.dim, scale);
    }
    if start + visible < items.len() {
        text::draw_text(fb, x - 2, cursor_y, "▼", theme.dim, scale);
    }
    MenuLayout {
        next_y: cursor_y,
        hits,
    }
}

pub fn draw_message(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    max_width: i32,
    message: Option<(&str, bool)>,
    scale: i32,
) -> i32 {
    let Some((text_value, is_error)) = message else {
        return y;
    };
    let color = if is_error { theme.error } else { theme.success };
    let lines = wrap_text(text_value, max_width - 20, scale);
    let height = (lines.len() as i32) * (text::text_height(scale) + 4) + 12;
    fb.fill_rounded_rect(x, y, max_width, height, 6, color.shade(0.22));
    let mut cursor_y = y + 6;
    for line in lines {
        text::draw_text(fb, x + 10, cursor_y, &line, color.shade(1.6), scale);
        cursor_y += text::text_height(scale) + 4;
    }
    y + height
}

// Firma de dibujo con geometría y estilo explícitos, igual que las funciones
// de arriba en este módulo: se mantiene para no tocar a sus llamadores.
#[allow(clippy::too_many_arguments)]
pub fn draw_prompt(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    max_width: i32,
    label: &str,
    current: &str,
    hint: &str,
    scale: i32,
) -> i32 {
    let height = text::text_height(scale) * 3 + 26;
    fb.fill_rounded_rect(x, y, max_width, height, 6, theme.accent.shade(0.22));
    fb.draw_rect(x, y, max_width, height, theme.accent.shade(0.8));
    text::draw_text(fb, x + 10, y + 6, label, theme.text, scale);
    let value = format!("{current}_");
    text::draw_text(
        fb,
        x + 10,
        y + 10 + text::text_height(scale),
        &value,
        theme.accent,
        scale,
    );
    text::draw_text(
        fb,
        x + 10,
        y + 14 + text::text_height(scale) * 2,
        hint,
        theme.dim,
        (scale - 1).max(1),
    );
    y + height
}

/// Overlay centrado para pausa / fin de partido.
pub fn draw_overlay(
    fb: &mut Framebuffer,
    theme: &Theme,
    title: &str,
    lines: &[String],
    footer: &str,
    scale: i32,
) {
    let w = (fb.width() as i32 * 2) / 3;
    let h = (fb.height() as i32 * 2) / 3;
    let x = (fb.width() as i32 - w) / 2;
    let y = (fb.height() as i32 - h) / 2;
    // Oscurecer el fondo.
    for py in y..y + h {
        for px in x..x + w {
            if px >= 0 && py >= 0 {
                let _ = fb.get_pixel(px, py).map(|c| {
                    fb.put_pixel(px, py, c.shade(0.35));
                });
            }
        }
    }
    draw_panel(fb, theme, x, y, w, h);
    let title_w = text::text_width(title, scale);
    text::draw_text(
        fb,
        x + (w - title_w) / 2,
        y + 24,
        title,
        theme.accent,
        scale,
    );
    let mut cursor_y = y + 24 + text::text_height(scale) + 20;
    for line in lines {
        for wrapped in wrap_text(line, w - 48, (scale - 1).max(1)) {
            text::draw_text(
                fb,
                x + 24,
                cursor_y,
                &wrapped,
                theme.text,
                (scale - 1).max(1),
            );
            cursor_y += text::text_height((scale - 1).max(1)) + 5;
        }
    }
    let footer_w = text::text_width(footer, (scale - 1).max(1));
    text::draw_text(
        fb,
        x + (w - footer_w) / 2,
        y + h - text::text_height((scale - 1).max(1)) - 20,
        footer,
        theme.dim,
        (scale - 1).max(1),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_respects_width() {
        let lines = wrap_text(
            "Un texto largo que debería cortarse en varias líneas para entrar en el ancho disponible",
            160,
            2,
        );
        assert!(lines.len() > 1);
        for line in &lines {
            assert!(
                text::text_width(line, 2) <= 160,
                "línea demasiado ancha: {line}"
            );
        }
    }

    #[test]
    fn wrap_handles_long_words_and_newlines() {
        let lines = wrap_text("Supercalifragilisticoespialidoso\nsegunda linea", 120, 1);
        assert!(lines.len() >= 3);
        assert_eq!(lines.last().map(String::as_str), Some("segunda linea"));
    }

    #[test]
    fn widgets_do_not_panic_on_tiny_framebuffer() {
        let mut fb = Framebuffer::new(8, 8);
        let theme = Theme::default();
        draw_background(&mut fb, &theme);
        draw_panel(&mut fb, &theme, 0, 0, 4, 4);
        draw_header(&mut fb, &theme, "Titulo", "ruta", 2);
        draw_footer(&mut fb, &theme, "footer", 1);
        draw_menu(
            &mut fb,
            &theme,
            2,
            2,
            10,
            8,
            &["uno".into(), "dos".into()],
            1,
            5,
            1,
        );
        draw_message(&mut fb, &theme, 0, 0, 20, Some(("mensaje", true)), 1);
        draw_prompt(&mut fb, &theme, 0, 0, 20, "label", "valor", "hint", 1);
        draw_overlay(&mut fb, &theme, "Pausa", &["linea".into()], "enter", 2);
    }

    #[test]
    fn menu_scrolls_to_cursor() {
        let mut fb = Framebuffer::new(320, 200);
        let theme = Theme::default();
        let items: Vec<String> = (0..20).map(|i| format!("item {i}")).collect();
        // No debe entrar en pánico y debe dibujar la ventana centrada.
        draw_menu(&mut fb, &theme, 20, 20, 200, 12, &items, 15, 8, 1);
        assert!(fb.pixels().iter().any(|p| *p != 0));
    }

    #[test]
    fn menu_layout_reports_clickable_hits() {
        let mut fb = Framebuffer::new(320, 200);
        let theme = Theme::default();
        let items = vec!["uno".to_string(), "dos".to_string()];
        let layout = draw_menu_layout(&mut fb, &theme, 20, 30, 100, 12, &items, 0, 5, 1);
        assert_eq!(layout.hits.len(), 2);
        let (x, y, w, h) = layout.hits[1];
        assert!(x <= 20, "el hit debe cubrir el texto: {layout:?}");
        assert!(y > 30);
        assert!(w >= 100);
        assert_eq!(h, 12);
        assert_eq!(layout.next_y, 30 + 2 * 12);
    }
}
