//! Lenguaje visual de menús: fondo de estadio, paneles de vidrio, tarjetas,
//! íconos procedurales, medidores, mini canchas y animación.
//!
//! Todo se dibuja con las primitivas de [`crate::framebuffer`] y la fuente
//! bitmap del proyecto: no hay assets externos ni imágenes copiadas de otro
//! juego. Las formas de club salen de [`crate::crest`].

use crate::color::Color;
use crate::crest;
use crate::framebuffer::Framebuffer;
use crate::text;
use crate::ui::Theme;

// ---------------------------------------------------------------------------
// Animación
// ---------------------------------------------------------------------------

fn clamp01(t: f32) -> f32 {
    if t.is_nan() {
        0.0
    } else {
        t.clamp(0.0, 1.0)
    }
}

/// Curva de salida rápida y frenado suave: entradas y transiciones.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = clamp01(t);
    1.0 - (1.0 - t).powi(3)
}

/// Curva suave en los dos extremos: movimientos de cámara y barras.
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = clamp01(t);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Curva con un pequeño rebote final: aparición de tarjetas.
pub fn ease_out_back(t: f32) -> f32 {
    let t = clamp01(t);
    let c1 = 1.70158_f32;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// Oscilación 0..1 para brillos que respiran.
pub fn pulse(time: f32, speed: f32) -> f32 {
    0.5 + 0.5 * (time * speed).sin()
}

/// Oscilación -1..1 con fase, para partículas y haces.
pub fn wave(time: f32, speed: f32, phase: f32) -> f32 {
    (time * speed + phase).sin()
}

/// Interpolación lineal de `f32`.
pub fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * clamp01(t)
}

/// Interpolación lineal de `i32`.
pub fn lerp_i32(a: i32, b: i32, t: f32) -> i32 {
    (a as f32 + (b - a) as f32 * clamp01(t)).round() as i32
}

/// Estado de animación de un cuadro de menú.
///
/// `time` avanza siempre (brillos, partículas) y `transition` (0..1) mide la
/// entrada de la pantalla actual. Las capturas usan [`Motion::settled`] para
/// obtener el estado ya asentado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub time: f32,
    pub transition: f32,
}

impl Motion {
    /// Animación quieta: todo en su lugar, sin movimiento pendiente.
    pub fn settled() -> Self {
        Self {
            time: 1.2,
            transition: 1.0,
        }
    }

    /// Animación con el reloj dado y la entrada ya completa.
    pub fn at(time: f32) -> Self {
        Self {
            time,
            transition: 1.0,
        }
    }

    /// Entrada en curso: `transition` es el avance 0..1 de la transición.
    pub fn entering(time: f32, transition: f32) -> Self {
        Self {
            time,
            transition: clamp01(transition),
        }
    }

    /// Progreso de entrada global, ya suavizado.
    pub fn entry(&self) -> f32 {
        ease_out_cubic(self.transition)
    }

    /// Progreso de entrada de un ítem `index`, con retardo escalonado.
    pub fn entry_at(&self, index: usize, step: f32) -> f32 {
        let delay = (index as f32 * step).max(0.0);
        let span = (1.0 - delay).max(0.001);
        ease_out_cubic((self.transition - delay) / span)
    }

    /// Brillo que respira.
    pub fn pulse(&self, speed: f32) -> f32 {
        pulse(self.time, speed)
    }

    /// Desplazamiento horizontal de entrada (desde la derecha).
    pub fn slide_x(&self, distance: i32) -> i32 {
        lerp_i32(distance, 0, self.entry())
    }

    /// Desplazamiento vertical de entrada (desde abajo).
    pub fn slide_y(&self, distance: i32) -> i32 {
        lerp_i32(distance, 0, self.entry())
    }
}

// ---------------------------------------------------------------------------
// Fondos
// ---------------------------------------------------------------------------

fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

fn hash_unit(seed: u32) -> f32 {
    (hash_u32(seed) & 0xFFFF) as f32 / 65535.0
}

/// Degradado vertical entre dos colores.
pub fn draw_vertical_gradient(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    top: Color,
    bottom: Color,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let span = (h - 1).max(1) as f32;
    for row in 0..h {
        let t = row as f32 / span;
        fb.fill_rect(x, y + row, w, 1, top.lerp(bottom, t));
    }
}

/// Halo radial suave por capas de elipses.
pub fn draw_radial_glow(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    color: Color,
    strength: f32,
) {
    if radius <= 0 || strength <= 0.0 {
        return;
    }
    let layers = 5;
    for layer in 0..layers {
        let f = 1.0 - layer as f32 / layers as f32;
        let r = (radius as f32 * f) as i32;
        if r <= 0 {
            continue;
        }
        let alpha = strength * 0.9 / layers as f32;
        fb.blend_ellipse(cx, cy, r, r, color, alpha);
    }
}

/// Viñeta barata: bandas con degradado en los cuatro bordes.
pub fn draw_vignette(fb: &mut Framebuffer, color: Color, strength: f32) {
    if strength <= 0.0 {
        return;
    }
    let w = fb.width() as i32;
    let h = fb.height() as i32;
    let band = (h / 6).max(16);
    for i in 0..band {
        let t = 1.0 - i as f32 / band as f32;
        let alpha = strength * t * t * 0.55;
        fb.blend_rect(0, i, w, 1, color, alpha);
        fb.blend_rect(0, h - 1 - i, w, 1, color, alpha);
    }
    let side = (w / 7).max(12);
    for i in 0..side {
        let t = 1.0 - i as f32 / side as f32;
        let alpha = strength * t * t * 0.4;
        fb.blend_rect(i, 0, 1, h, color, alpha);
        fb.blend_rect(w - 1 - i, 0, 1, h, color, alpha);
    }
}

/// Cancha de marca muy tenue detrás del contenido.
pub fn draw_pitch_watermark(fb: &mut Framebuffer, color: Color, alpha: f32) {
    let w = fb.width() as i32;
    let h = fb.height() as i32;
    if w < 40 || h < 40 {
        return;
    }
    let cx = w / 2;
    let cy = h / 2 + h / 12;
    let r = (h as f32 * 0.28) as i32;
    fb.blend_ellipse(cx, cy, r, r, color, alpha);
    fb.blend_line(cx, 0, cx, h, color, alpha);
    let box_w = (w as f32 * 0.16) as i32;
    let box_h = (h as f32 * 0.52) as i32;
    let box_y = cy - box_h / 2;
    for (bx, dir) in [(0, 1), (w - box_w, -1)] {
        fb.blend_line(bx, box_y, bx + box_w, box_y, color, alpha);
        fb.blend_line(bx, box_y + box_h, bx + box_w, box_y + box_h, color, alpha);
        fb.blend_line(bx, box_y, bx, box_y + box_h, color, alpha);
        let _ = dir;
    }
}

fn draw_dust(fb: &mut Framebuffer, time: f32, color: Color, count: u32) {
    let w = fb.width() as f32;
    let h = fb.height() as f32;
    for i in 0..count {
        let seed = i.wrapping_mul(2_654_435_761) ^ 0x9E37_79B9;
        let bx = hash_unit(seed) * w;
        let by = hash_unit(seed ^ 0x85EB_CA6B) * h;
        let speed = 0.08 + hash_unit(seed ^ 0xC2B2_AE35) * 0.22;
        let phase = hash_unit(seed ^ 0x27D4_EB2F) * std::f32::consts::TAU;
        let drift = (time * speed + phase).sin();
        let rise = (time * (4.0 + speed * 20.0) + phase * 8.0) % h.max(1.0);
        let px = (bx + drift * 16.0) as i32;
        let py = ((by - rise).rem_euclid(h)).round() as i32;
        let alpha = 0.045 + 0.075 * hash_unit(seed ^ 0x1656_67B1);
        fb.blend_pixel(px, py, color, alpha);
    }
}

/// Fondo de menú: cielo nocturno, halos de estadio, haz de luz en movimiento,
/// cancha de marca, polvo flotante y viñeta. Determinista para un `motion`
/// dado, así las capturas son repetibles.
pub fn draw_stadium_backdrop(fb: &mut Framebuffer, theme: &Theme, motion: Motion) {
    let w = fb.width() as i32;
    let h = fb.height() as i32;
    if w <= 0 || h <= 0 {
        return;
    }
    draw_vertical_gradient(
        fb,
        0,
        0,
        w,
        h,
        Color::rgb(12, 23, 45),
        Color::rgb(3, 6, 13),
    );
    // Halos de las torres de luz, respirando.
    let breathe = 0.82 + 0.18 * motion.pulse(0.9);
    draw_radial_glow(
        fb,
        (w as f32 * 0.72) as i32,
        (h as f32 * 0.22) as i32,
        (w / 3).max(80),
        theme.accent,
        0.09 * breathe,
    );
    draw_radial_glow(
        fb,
        (w as f32 * 0.12) as i32,
        (h as f32 * 0.92) as i32,
        (w / 4).max(60),
        Color::rgb(255, 184, 64),
        0.045,
    );
    // Haces diagonales que se desplazan lento.
    for i in 0..3 {
        let phase = motion.time * 0.05 + i as f32 * 0.37;
        let x = (wave(phase, 1.0, 0.0) * 0.5 + 0.5) * w as f32;
        let x = x as i32;
        fb.blend_polygon(
            &[
                (x, 0),
                (x + w / 7, 0),
                (x + w / 4, h),
                (x + w / 14, h),
            ],
            Color::rgb(130, 196, 255),
            0.016,
        );
    }
    draw_pitch_watermark(fb, theme.accent, 0.06);
    draw_dust(fb, motion.time, theme.accent, 44);
    draw_vignette(fb, Color::BLACK, 0.42);
    // Barrido de brillo periódico.
    let sweep = (motion.time * 0.10) % 1.5;
    if sweep < 1.0 {
        let sx = (sweep * (w + 240) as f32) as i32 - 120;
        fb.blend_polygon(
            &[(sx, 0), (sx + 70, 0), (sx - 90, h), (sx - 160, h)],
            Color::WHITE,
            0.012,
        );
    }
    fb.fill_rect(0, h - 3, w, 3, theme.accent.shade(0.75));
}

// ---------------------------------------------------------------------------
// Paneles, sombras y tarjetas
// ---------------------------------------------------------------------------

/// Rectángulo redondeado semitransparente (mezcla real con el fondo).
// Las funciones de dibujo de este módulo exponen geometría y estilo como
// parámetros sueltos (es la API que consume rb-ui): agruparlos en structs sólo
// movería el ruido a cada llamada, así que el lint se permite firma por firma.
#[allow(clippy::too_many_arguments)]
pub fn blend_rounded_rect(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    radius: i32,
    color: Color,
    alpha: f32,
) {
    if w <= 0 || h <= 0 || alpha <= 0.0 || alpha.is_nan() {
        return;
    }
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(fb.width() as i32);
    let y1 = (y + h).min(fb.height() as i32);
    let r = radius.max(0).min(w / 2).min(h / 2);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let alpha = alpha.clamp(0.0, 1.0);
    for py in y0..y1 {
        for px in x0..x1 {
            let dx = if px < x + r {
                x + r - px
            } else if px >= x + w - r {
                px - (x + w - r - 1)
            } else {
                0
            };
            let dy = if py < y + r {
                y + r - py
            } else if py >= y + h - r {
                py - (y + h - r - 1)
            } else {
                0
            };
            if dx * dx + dy * dy <= r * r {
                fb.blend_pixel(px, py, color, alpha);
            }
        }
    }
}

/// Sombra difusa por capas debajo de un panel.
#[allow(clippy::too_many_arguments)]
pub fn draw_soft_shadow(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    radius: i32,
    spread: i32,
    alpha: f32,
) {
    let spread = spread.max(1);
    for i in (0..spread).rev() {
        let t = 1.0 - i as f32 / spread as f32;
        let layer_alpha = alpha * t / spread as f32 * 1.8;
        blend_rounded_rect(
            fb,
            x - i,
            y + 2 + i / 2,
            w + i * 2,
            h + i * 2,
            radius + i,
            Color::BLACK,
            layer_alpha.max(0.01),
        );
    }
}

/// Panel de vidrio: sombra, borde, relleno translúcido y brillo superior.
#[allow(clippy::too_many_arguments)]
pub fn draw_glass_panel(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    radius: i32,
    tint: Color,
    border: Color,
    glow: f32,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let radius = radius.max(0).min(w / 2).min(h / 2);
    draw_soft_shadow(fb, x, y, w, h, radius, 9, 0.08);
    blend_rounded_rect(fb, x, y, w, h, radius, border, 0.55 + 0.35 * clamp01(glow));
    blend_rounded_rect(
        fb,
        x + 1,
        y + 1,
        w - 2,
        h - 2,
        (radius - 1).max(0),
        tint,
        0.88,
    );
    // Reflejo superior y línea de acento.
    blend_rounded_rect(
        fb,
        x + 2,
        y + 2,
        w - 4,
        (h / 4).max(2),
        (radius - 1).max(0),
        Color::WHITE,
        0.025,
    );
    if glow > 0.0 {
        fb.blend_rect(
            x + radius,
            y,
            (w - radius * 2).max(1),
            2,
            border,
            clamp01(glow),
        );
    }
}

/// Estilo de una tarjeta de menú.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardStyle {
    pub accent: Color,
    /// 0 = reposo, 1 = enfocada.
    pub focus: f32,
    pub radius: i32,
}

impl CardStyle {
    pub fn new(accent: Color) -> Self {
        Self {
            accent,
            focus: 0.0,
            radius: 8,
        }
    }

    pub fn focused(mut self, focus: f32) -> Self {
        self.focus = clamp01(focus);
        self
    }
}

/// Tarjeta de menú con foco animable.
pub fn draw_menu_card(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    style: CardStyle,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let focus = clamp01(style.focus);
    let radius = style.radius.max(2).min(w / 2).min(h / 2);
    let base = theme
        .panel
        .lerp(style.accent, 0.05 + 0.17 * focus);
    let border = theme
        .panel_border
        .lerp(style.accent, 0.30 + 0.55 * focus);
    draw_soft_shadow(
        fb,
        x,
        y,
        w,
        h,
        radius,
        (4.0 + 5.0 * focus) as i32,
        0.05 + 0.07 * focus,
    );
    blend_rounded_rect(fb, x, y, w, h, radius, border, 0.40 + 0.45 * focus);
    blend_rounded_rect(
        fb,
        x + 1,
        y + 1,
        w - 2,
        h - 2,
        (radius - 1).max(0),
        base,
        0.88,
    );
    // Degradado interno que se apaga hacia abajo.
    let inner_h = h - 2;
    for row in 0..inner_h {
        let t = row as f32 / inner_h.max(1) as f32;
        let alpha = 0.10 * (1.0 - t) * (0.35 + 0.65 * focus);
        fb.blend_rect(x + 2, y + 1 + row, w - 4, 1, style.accent, alpha);
    }
    // Barra izquierda que crece con el foco.
    let bar_h = ((h - 10) as f32 * (0.5 + 0.5 * focus)) as i32;
    fb.fill_rounded_rect(
        x + 2,
        y + (h - bar_h) / 2,
        4,
        bar_h.max(4),
        2,
        style.accent,
    );
    if focus > 0.04 {
        fb.blend_rect(x + radius, y, (w - radius * 2).max(1), 2, style.accent, 0.55 * focus);
        // Brillo diagonal que barre la tarjeta enfocada.
        fb.blend_polygon(
            &[
                (x + w / 2, y),
                (x + w / 2 + w / 8, y),
                (x + w / 2 - w / 5, y + h),
                (x + w / 2 - w / 3, y + h),
            ],
            Color::WHITE,
            0.02 * focus,
        );
    }
}

// ---------------------------------------------------------------------------
// Texto y chips
// ---------------------------------------------------------------------------

/// Texto con espaciado extra entre letras (títulos y marcas).
pub fn draw_text_tracked(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    value: &str,
    color: Color,
    scale: i32,
    tracking: i32,
) {
    let scale = scale.max(1);
    let mut cx = x;
    for ch in value.chars() {
        text::draw_char(fb, cx, y, ch, color, scale);
        cx += (text::GLYPH_ADVANCE as i32 + tracking) * scale;
    }
}

/// Título de sección con barra de acento.
pub fn draw_section_title(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    title: &str,
    accent: Color,
) {
    fb.fill_rect(x, y + 1, 3, 9, accent);
    let label = title.to_uppercase();
    text::draw_text(fb, x + 9, y, &label, theme.text, 1);
    let line_x = x + 9 + text::text_width(&label, 1) + 10;
    let w = fb.width() as i32;
    if line_x < w {
        for px in line_x..w.min(line_x + 400) {
            fb.blend_pixel(px, y + 4, accent, 0.25);
        }
    }
}

/// Chip redondeado; devuelve su ancho.
pub fn draw_chip(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    label: &str,
    foreground: Color,
    background: Color,
) -> i32 {
    let w = text::text_width(label, 1) + 16;
    fb.fill_rounded_rect(x, y, w, 18, 9, background);
    text::draw_text(fb, x + 8, y + 6, label, foreground, 1);
    w
}

/// Tecla dibujada como botón; devuelve su ancho.
pub fn draw_keycap(fb: &mut Framebuffer, theme: &Theme, x: i32, y: i32, label: &str) -> i32 {
    let w = text::text_width(label, 1) + 12;
    fb.fill_rounded_rect(x, y, w, 18, 5, theme.panel.lerp(theme.accent, 0.22));
    fb.draw_rect(x, y, w, 18, theme.accent.shade(0.7));
    text::draw_text(fb, x + 6, y + 6, label, theme.text, 1);
    w
}

/// Barra de pistas de teclas/gamepad: `[("W/S", "MOVER"), ...]`.
pub fn draw_hints(fb: &mut Framebuffer, theme: &Theme, x: i32, y: i32, hints: &[(&str, &str)]) {
    let mut cx = x;
    for (key, label) in hints {
        cx += draw_keycap(fb, theme, cx, y, key) + 6;
        text::draw_text(fb, cx, y + 6, &label.to_uppercase(), theme.dim, 1);
        cx += text::text_width(label, 1) + 20;
    }
}

/// Marca del juego: balón + nombre en tipografía espaciada.
pub fn draw_brand(fb: &mut Framebuffer, theme: &Theme, x: i32, y: i32) {
    draw_icon(fb, x, y, 22, Icon::Ball, theme.accent);
    draw_text_tracked(fb, x + 30, y - 1, "RUSTBALL", theme.text, 2, 1);
    text::draw_text(fb, x + 30, y + 17, "OFFLINE CLUB EDITION", theme.dim, 1);
}

/// Flecha direccional simple.
pub fn draw_arrow(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    size: i32,
    direction: Arrow,
    color: Color,
) {
    let s = size.max(4);
    let mid = y + s / 2;
    let thick = (s / 8).max(1);
    match direction {
        Arrow::Right => {
            fb.draw_line_thick(x, mid, x + s - 2, mid, thick, color);
            fb.fill_polygon(
                &[(x + s, mid), (x + s - s / 3, mid - s / 4), (x + s - s / 3, mid + s / 4)],
                color,
            );
        }
        Arrow::Left => {
            fb.draw_line_thick(x + 2, mid, x + s, mid, thick, color);
            fb.fill_polygon(
                &[(x, mid), (x + s / 3, mid - s / 4), (x + s / 3, mid + s / 4)],
                color,
            );
        }
        Arrow::Up => {
            fb.draw_line_thick(x + s / 2, y + s, x + s / 2, y + 2, thick, color);
            fb.fill_polygon(
                &[(x + s / 2, y), (x + s / 4, y + s / 3), (x + 3 * s / 4, y + s / 3)],
                color,
            );
        }
        Arrow::Down => {
            fb.draw_line_thick(x + s / 2, y, x + s / 2, y + s - 2, thick, color);
            fb.fill_polygon(
                &[
                    (x + s / 2, y + s),
                    (x + s / 4, y + s - s / 3),
                    (x + 3 * s / 4, y + s - s / 3),
                ],
                color,
            );
        }
    }
}

/// Dirección de una flecha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrow {
    Right,
    Left,
    Up,
    Down,
}

/// Marcas de scroll arriba/abajo de una lista.
pub fn draw_scroll_markers(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    up: bool,
    down: bool,
    color: Color,
) {
    if up {
        fb.fill_polygon(
            &[(x, y + 6), (x + 5, y + 6), (x + 2, y + 1)],
            color,
        );
    }
    if down {
        fb.fill_polygon(
            &[(x, y), (x + 5, y), (x + 2, y + 5)],
            color,
        );
    }
}

/// Divisor horizontal con degradado hacia los bordes.
pub fn draw_divider(fb: &mut Framebuffer, x: i32, y: i32, w: i32, color: Color, accent: Color) {
    if w <= 0 {
        return;
    }
    for i in 0..w {
        let t = i as f32 / w as f32;
        let fade = (t * std::f32::consts::PI).sin();
        fb.blend_pixel(x + i, y, color, 0.10 + 0.30 * fade);
    }
    fb.blend_pixel(x + w / 2, y, accent, 0.8);
}

// ---------------------------------------------------------------------------
// Íconos procedurales
// ---------------------------------------------------------------------------

/// Íconos del lenguaje visual. Se dibujan con primitivas, sin assets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Ball,
    Trophy,
    Career,
    Legend,
    Training,
    Editor,
    Settings,
    Save,
    Exit,
    Team,
    Player,
    Competition,
    Calendar,
    Market,
    Contract,
    Stats,
    Formation,
    Controls,
    Display,
    Audio,
    Back,
    Confirm,
    Search,
    Sort,
    Star,
    Shield,
    Whistle,
    Clock,
    Home,
    Flag,
    Lock,
    Play,
    Users,
    Versus,
    Heading,
    Generic,
}

impl Icon {
    pub const ALL: &'static [Icon] = &[
        Icon::Ball,
        Icon::Trophy,
        Icon::Career,
        Icon::Legend,
        Icon::Training,
        Icon::Editor,
        Icon::Settings,
        Icon::Save,
        Icon::Exit,
        Icon::Team,
        Icon::Player,
        Icon::Competition,
        Icon::Calendar,
        Icon::Market,
        Icon::Contract,
        Icon::Stats,
        Icon::Formation,
        Icon::Controls,
        Icon::Display,
        Icon::Audio,
        Icon::Back,
        Icon::Confirm,
        Icon::Search,
        Icon::Sort,
        Icon::Star,
        Icon::Shield,
        Icon::Whistle,
        Icon::Clock,
        Icon::Home,
        Icon::Flag,
        Icon::Lock,
        Icon::Play,
        Icon::Users,
        Icon::Versus,
        Icon::Heading,
        Icon::Generic,
    ];
}

fn star_points(cx: i32, cy: i32, outer: i32, inner: i32) -> Vec<(i32, i32)> {
    let mut points = Vec::with_capacity(10);
    for i in 0..10 {
        let radius = if i % 2 == 0 { outer } else { inner } as f32;
        let angle =
            -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        points.push((
            cx + (angle.cos() * radius) as i32,
            cy + (angle.sin() * radius) as i32,
        ));
    }
    points
}

fn draw_star(fb: &mut Framebuffer, cx: i32, cy: i32, outer: i32, inner: i32, color: Color) {
    fb.fill_polygon(&star_points(cx, cy, outer, inner), color);
}

fn draw_polygon_outline(fb: &mut Framebuffer, points: &[(i32, i32)], color: Color) {
    if points.len() < 2 {
        return;
    }
    for i in 0..points.len() {
        let (x0, y0) = points[i];
        let (x1, y1) = points[(i + 1) % points.len()];
        fb.draw_line(x0, y0, x1, y1, color);
    }
}

fn draw_arc(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    start_deg: i32,
    end_deg: i32,
    color: Color,
) {
    if radius <= 0 {
        return;
    }
    let mut deg = start_deg;
    while deg <= end_deg {
        let a = (deg as f32).to_radians();
        fb.put_pixel(
            cx + (a.cos() * radius as f32) as i32,
            cy + (a.sin() * radius as f32) as i32,
            color,
        );
        deg += 4;
    }
}

fn shield_points(x: i32, y: i32, w: i32, h: i32) -> Vec<(i32, i32)> {
    vec![
        (x, y),
        (x + w, y),
        (x + w, y + h * 6 / 10),
        (x + w / 2, y + h),
        (x, y + h * 6 / 10),
    ]
}

/// Dibuja un ícono en el cuadrado `(x, y, size)`.
pub fn draw_icon(fb: &mut Framebuffer, x: i32, y: i32, size: i32, icon: Icon, color: Color) {
    if size < 4 {
        return;
    }
    // El ícono se dibuja en un lienzo local del tamaño exacto y luego se
    // transfiere con transparencia: así nunca se sale de su caja.
    let mut local = Framebuffer::new(size as usize, size as usize);
    {
        let fb = &mut local;
        let p = |n: i32| n * size / 16;
        let s = |n: i32| n * size / 16;
        let cx = p(8);
        let cy = p(8);
        match icon {
        Icon::Ball => {
            let r = s(7).max(2);
            fb.draw_circle(cx, cy, r, color);
            fb.fill_circle(cx, cy, s(1).max(1), color);
            for i in 0..5 {
                let a = -std::f32::consts::FRAC_PI_2
                    + i as f32 * std::f32::consts::TAU / 5.0;
                fb.draw_line(
                    cx,
                    cy,
                    cx + (a.cos() * r as f32 * 0.8) as i32,
                    cy + (a.sin() * r as f32 * 0.8) as i32,
                    color,
                );
            }
        }
        Icon::Trophy => {
            fb.fill_rect(p(5), p(3), s(6), s(5), color);
            fb.fill_rect(p(6), p(8), s(4), s(2), color);
            fb.fill_rect(p(7), p(10), s(2), s(3), color);
            fb.fill_rect(p(5), p(13), s(6), s(2), color);
            draw_arc(fb, p(5), p(5), s(2).max(1), 90, 270, color);
            draw_arc(fb, p(11), p(5), s(2).max(1), -90, 90, color);
        }
        Icon::Career => {
            fb.fill_rect(p(3), p(9), s(2), s(4), color);
            fb.fill_rect(p(6), p(6), s(2), s(7), color);
            fb.fill_rect(p(9), p(8), s(2), s(5), color);
            fb.fill_rect(p(12), p(4), s(2), s(9), color);
            fb.draw_line(p(3), p(14), p(15), p(14), color);
            fb.draw_line(p(3), p(5), p(12), p(2), color);
            fb.fill_polygon(&[(p(14), p(1)), (p(14), p(5)), (p(10), p(2))], color);
        }
        Icon::Legend | Icon::Star => {
            draw_star(fb, cx, cy, s(7).max(3), s(3).max(1), color);
        }
        Icon::Training => {
            fb.draw_circle(cx, cy, s(6).max(3), color);
            fb.draw_circle(cx, cy, s(3).max(2), color);
            fb.fill_circle(cx, cy, s(1).max(1), color);
            fb.draw_line(p(2), p(14), p(13), p(3), color);
            fb.fill_polygon(&[(p(14), p(2)), (p(14), p(6)), (p(10), p(2))], color);
        }
        Icon::Editor => {
            fb.draw_line_thick(p(3), p(13), p(12), p(4), s(2).max(1), color);
            fb.fill_polygon(&[(p(2), p(14)), (p(5), p(14)), (p(2), p(11))], color);
            fb.fill_rect(p(11), p(2), s(3), s(3), color);
        }
        Icon::Settings => {
            let r = s(5).max(2);
            fb.draw_circle(cx, cy, r, color);
            fb.fill_circle(cx, cy, s(2).max(1), color);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (co, si) = (a.cos(), a.sin());
                fb.draw_line_thick(
                    cx + (co * (r as f32 + 1.0)) as i32,
                    cy + (si * (r as f32 + 1.0)) as i32,
                    cx + (co * (r as f32 + 3.0)) as i32,
                    cy + (si * (r as f32 + 3.0)) as i32,
                    s(2).max(1),
                    color,
                );
            }
        }
        Icon::Save => {
            fb.draw_rect(p(3), p(3), s(10), s(11), color);
            fb.fill_rect(p(5), p(3), s(4), s(3), color);
            fb.draw_rect(p(5), p(9), s(6), s(4), color);
            fb.fill_rect(p(10), p(4), s(1), s(1), Color::BLACK);
        }
        Icon::Exit => {
            fb.draw_rect(p(3), p(2), s(6), s(12), color);
            fb.draw_line(p(8), p(8), p(13), p(8), color);
            fb.fill_polygon(&[(p(14), p(8)), (p(10), p(5)), (p(10), p(11))], color);
        }
        Icon::Team => {
            let points = shield_points(p(3), p(2), s(10), s(12));
            draw_polygon_outline(fb, &points, color);
            fb.fill_rect(p(5), p(7), s(6), s(1), color);
        }
        Icon::Player => {
            fb.fill_polygon(
                &[
                    (p(5), p(3)),
                    (p(7), p(2)),
                    (p(9), p(2)),
                    (p(11), p(3)),
                    (p(14), p(6)),
                    (p(12), p(8)),
                    (p(11), p(7)),
                    (p(11), p(14)),
                    (p(5), p(14)),
                    (p(5), p(7)),
                    (p(4), p(8)),
                    (p(2), p(6)),
                ],
                color,
            );
        }
        Icon::Competition => {
            let points = shield_points(p(3), p(2), s(10), s(12));
            draw_polygon_outline(fb, &points, color);
            draw_star(fb, cx, p(7), s(3).max(2), s(1).max(1), color);
        }
        Icon::Calendar => {
            fb.draw_rect(p(3), p(4), s(10), s(9), color);
            fb.fill_rect(p(3), p(4), s(10), s(3), color);
            fb.fill_rect(p(5), p(2), s(1), s(3), color);
            fb.fill_rect(p(10), p(2), s(1), s(3), color);
            for i in 0..3 {
                for j in 0..2 {
                    fb.fill_rect(p(5 + i * 3), p(9 + j * 3), s(1), s(1), color);
                }
            }
        }
        Icon::Market => {
            fb.draw_line(p(3), p(8), p(11), p(8), color);
            fb.fill_polygon(&[(p(14), p(8)), (p(10), p(4)), (p(10), p(12))], color);
            fb.draw_line(p(5), p(14), p(13), p(14), color);
            fb.fill_polygon(&[(p(2), p(14)), (p(6), p(10)), (p(6), p(15))], color);
        }
        Icon::Contract => {
            fb.draw_rect(p(4), p(2), s(8), s(12), color);
            fb.fill_rect(p(6), p(5), s(4), s(1), color);
            fb.fill_rect(p(6), p(8), s(4), s(1), color);
            fb.draw_line(p(6), p(12), p(9), p(10), color);
            fb.draw_line(p(9), p(10), p(11), p(12), color);
        }
        Icon::Stats => {
            for (i, bar) in [4, 7, 5, 9].iter().enumerate() {
                fb.fill_rect(p(3 + i as i32 * 3), p(14 - bar), s(2), s(*bar), color);
            }
            fb.draw_line(p(2), p(14), p(15), p(14), color);
        }
        Icon::Formation => {
            fb.draw_rect(p(3), p(2), s(10), s(12), color);
            fb.draw_line(p(3), p(8), p(13), p(8), color);
            fb.draw_circle(cx, cy, s(2), color);
            for (dx, dy) in [(-4, 4), (4, 4), (-4, -4), (4, -4), (0, 0)] {
                fb.fill_circle(cx + s(dx), cy + s(dy), s(1).max(1), color);
            }
        }
        Icon::Controls => {
            fb.draw_rect(p(2), p(5), s(12), s(7), color);
            fb.fill_rect(p(4), p(8), s(3), s(1), color);
            fb.fill_rect(p(5), p(7), s(1), s(3), color);
            fb.draw_circle(p(12), p(8), s(1), color);
            fb.draw_circle(p(14), p(10), s(1), color);
        }
        Icon::Display => {
            fb.draw_rect(p(2), p(3), s(12), s(8), color);
            fb.fill_rect(p(7), p(11), s(2), s(3), color);
            fb.fill_rect(p(5), p(14), s(6), s(1), color);
            fb.draw_line(p(4), p(5), p(10), p(5), color);
        }
        Icon::Audio => {
            fb.fill_polygon(
                &[
                    (p(3), p(6)),
                    (p(6), p(6)),
                    (p(9), p(3)),
                    (p(9), p(13)),
                    (p(6), p(10)),
                    (p(3), p(10)),
                ],
                color,
            );
            draw_arc(fb, p(9), p(8), s(3).max(2), -60, 60, color);
            draw_arc(fb, p(9), p(8), s(5).max(3), -55, 55, color);
        }
        Icon::Back => {
            fb.draw_line_thick(p(13), p(8), p(5), p(8), s(2).max(1), color);
            fb.fill_polygon(
                &[(p(3), p(8)), (p(8), p(4)), (p(8), p(12))],
                color,
            );
        }
        Icon::Confirm => {
            fb.draw_line_thick(p(3), p(8), p(7), p(12), s(2).max(1), color);
            fb.draw_line_thick(p(7), p(12), p(13), p(4), s(2).max(1), color);
        }
        Icon::Search => {
            fb.draw_circle(p(7), p(7), s(4).max(2), color);
            fb.draw_line_thick(p(10), p(10), p(14), p(14), s(2).max(1), color);
        }
        Icon::Sort => {
            fb.draw_line(p(8), p(3), p(8), p(13), color);
            fb.fill_polygon(&[(p(8), p(2)), (p(6), p(5)), (p(10), p(5))], color);
            fb.fill_polygon(&[(p(8), p(14)), (p(6), p(11)), (p(10), p(11))], color);
        }
        Icon::Shield => {
            let points = shield_points(p(3), p(2), s(10), s(12));
            draw_polygon_outline(fb, &points, color);
            fb.draw_line(p(8), p(4), p(8), p(11), color);
        }
        Icon::Whistle => {
            fb.draw_circle(p(7), p(9), s(4).max(2), color);
            fb.fill_rect(p(10), p(8), s(4), s(3), color);
            fb.draw_circle(p(7), p(9), s(2).max(1), color);
        }
        Icon::Clock => {
            fb.draw_circle(cx, cy, s(6).max(3), color);
            fb.draw_line(cx, cy, cx, p(5), color);
            fb.draw_line(cx, cy, p(11), cy + s(2), color);
        }
        Icon::Home => {
            fb.fill_polygon(&[(p(2), p(7)), (p(8), p(2)), (p(14), p(7))], color);
            fb.draw_rect(p(4), p(7), s(8), s(7), color);
            fb.fill_rect(p(7), p(10), s(2), s(4), color);
        }
        Icon::Flag => {
            fb.fill_rect(p(4), p(2), s(1), s(12), color);
            fb.fill_polygon(&[(p(5), p(3)), (p(13), p(5)), (p(5), p(8))], color);
        }
        Icon::Lock => {
            draw_arc(fb, p(8), p(7), s(3).max(2), 180, 360, color);
            fb.draw_rect(p(4), p(7), s(8), s(7), color);
            fb.draw_circle(p(8), p(10), s(1).max(1), color);
        }
        Icon::Play => {
            fb.fill_polygon(&[(p(5), p(3)), (p(13), p(8)), (p(5), p(13))], color);
        }
        Icon::Users => {
            fb.fill_circle(p(6), p(5), s(2), color);
            fb.fill_circle(p(11), p(6), s(2), color);
            fb.fill_polygon(
                &[(p(2), p(13)), (p(4), p(8)), (p(8), p(8)), (p(10), p(13))],
                color,
            );
            fb.fill_polygon(
                &[(p(9), p(13)), (p(10), p(9)), (p(13), p(9)), (p(15), p(13))],
                color,
            );
        }
        Icon::Versus => {
            fb.draw_line_thick(p(3), p(3), p(13), p(13), s(2).max(1), color);
            fb.draw_line_thick(p(13), p(3), p(3), p(13), s(2).max(1), color);
        }
        Icon::Heading => {
            fb.fill_polygon(
                &[(p(3), p(8)), (p(5), p(6)), (p(7), p(8)), (p(5), p(10))],
                color,
            );
            fb.fill_rect(p(8), p(7), s(6), s(1), color);
        }
            Icon::Generic => {
                fb.draw_rect(p(3), p(3), s(10), s(10), color);
                fb.fill_circle(cx, cy, s(2).max(1), color);
            }
        }
    }
    for py in 0..size {
        for px in 0..size {
            if let Some(pixel) = local.get_pixel(px, py) {
                if pixel != Color::BLACK {
                    fb.put_pixel(x + px, y + py, pixel);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted_bounds(fb: &Framebuffer) -> Option<(i32, i32, i32, i32)> {
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for y in 0..fb.height() as i32 {
            for x in 0..fb.width() as i32 {
                if fb.get_pixel(x, y) != Some(Color::BLACK) {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        if min_x == i32::MAX {
            None
        } else {
            Some((min_x, min_y, max_x, max_y))
        }
    }

    fn painted_count(fb: &Framebuffer) -> usize {
        fb.pixels()
            .iter()
            .filter(|pixel| **pixel != Color::BLACK.0)
            .count()
    }

    #[test]
    fn easing_curves_are_bounded_and_monotonic() {
        for curve in [ease_out_cubic, ease_in_out_cubic, ease_out_back] {
            assert!(curve(0.0).abs() < 0.001);
            assert!((curve(1.0) - 1.0).abs() < 0.001);
            let mut previous = -0.2;
            for step in 0..=20 {
                let value = curve(step as f32 / 20.0);
                assert!(value >= previous - 0.05, "curva no monótona en {step}");
                previous = value;
            }
        }
        // Fuera de rango se acota.
        assert_eq!(ease_out_cubic(-3.0), 0.0);
        assert_eq!(ease_out_cubic(9.0), 1.0);
        assert_eq!(ease_out_cubic(f32::NAN), 0.0);
    }

    #[test]
    fn motion_entry_is_staggered_and_bounded() {
        let motion = Motion::entering(0.0, 0.5);
        let first = motion.entry_at(0, 0.08);
        let later = motion.entry_at(4, 0.08);
        assert!(first >= later, "los ítems siguientes entran más tarde");
        for index in 0..20 {
            let value = motion.entry_at(index, 0.08);
            assert!((0.0..=1.0).contains(&value), "fuera de rango: {value}");
        }
        // Con la transición completa todo está en 1.
        let settled = Motion::settled();
        assert_eq!(settled.entry_at(12, 0.08), 1.0);
        // Los desplazamientos convergen a cero.
        assert_eq!(settled.slide_x(40), 0);
        assert_eq!(settled.slide_y(20), 0);
        assert_eq!(Motion::entering(0.0, 0.0).slide_x(40), 40);
    }

    #[test]
    fn pulse_and_wave_stay_in_range() {
        for step in 0..100 {
            let time = step as f32 * 0.13;
            let p = pulse(time, 1.7);
            assert!((0.0..=1.0).contains(&p));
            let w = wave(time, 1.1, 0.4);
            assert!((-1.0..=1.0).contains(&w));
        }
    }

    #[test]
    fn backdrop_is_deterministic_and_animated() {
        let theme = Theme::default();
        let mut a = Framebuffer::new(320, 180);
        let mut b = Framebuffer::new(320, 180);
        draw_stadium_backdrop(&mut a, &theme, Motion::at(0.7));
        draw_stadium_backdrop(&mut b, &theme, Motion::at(0.7));
        assert_eq!(a.pixels(), b.pixels(), "misma entrada, mismo cuadro");
        let mut c = Framebuffer::new(320, 180);
        draw_stadium_backdrop(&mut c, &theme, Motion::at(2.9));
        assert_ne!(a.pixels(), c.pixels(), "el tiempo anima el fondo");
    }

    #[test]
    fn icons_stay_inside_their_box() {
        let color = Color::rgb(0, 220, 255);
        for icon in Icon::ALL {
            let mut fb = Framebuffer::new(96, 96);
            draw_icon(&mut fb, 24, 24, 48, *icon, color);
            let bounds =
                painted_bounds(&fb).unwrap_or_else(|| panic!("{icon:?} no dibujó nada"));
            assert!(
                bounds.0 >= 24 && bounds.1 >= 24 && bounds.2 < 72 && bounds.3 < 72,
                "{icon:?} se sale de su caja: {bounds:?}"
            );
        }
    }

    #[test]
    fn icons_skip_tiny_sizes() {
        let mut fb = Framebuffer::new(8, 8);
        draw_icon(&mut fb, 0, 0, 2, Icon::Ball, Color::WHITE);
        assert_eq!(painted_bounds(&fb), None);
    }

    #[test]
    fn meter_fill_is_proportional() {
        let color = Color::rgb(240, 80, 60);
        let mut empty = Framebuffer::new(140, 20);
        draw_meter(&mut empty, 10, 6, 100, 8, 0.0, color, Color::BLACK);
        assert_eq!(painted_count(&empty), 0);
        let mut half = Framebuffer::new(140, 20);
        draw_meter(&mut half, 10, 6, 100, 8, 0.5, color, Color::BLACK);
        let half_count = painted_count(&half);
        assert!(
            (340..=420).contains(&half_count),
            "mitad del medidor: {half_count}"
        );
        let mut full = Framebuffer::new(140, 20);
        draw_meter(&mut full, 10, 6, 100, 8, 1.0, color, Color::BLACK);
        assert!(painted_count(&full) > half_count);
        // Los valores fuera de rango se acotan.
        let mut overflow = Framebuffer::new(140, 20);
        draw_meter(&mut overflow, 10, 6, 100, 8, 3.0, color, Color::BLACK);
        assert_eq!(painted_count(&overflow), painted_count(&full));
    }

    #[test]
    fn segmented_meter_lights_expected_segments() {
        let color = Color::rgb(0, 220, 255);
        let mut fb = Framebuffer::new(220, 20);
        draw_segmented_meter(&mut fb, 5, 5, 200, 8, 0.5, 4, color, Color::BLACK);
        let mut segments = 0;
        let mut in_segment = false;
        for offset in 0..200 {
            let colored = fb.get_pixel(5 + offset, 8) != Some(Color::BLACK);
            if colored && !in_segment {
                segments += 1;
            }
            in_segment = colored;
        }
        assert_eq!(segments, 2, "segmentos encendidos");
    }

    #[test]
    fn ring_grows_with_value() {
        let color = Color::rgb(255, 205, 72);
        let mut counts = Vec::new();
        for value in [0.0, 0.5, 1.0] {
            let mut fb = Framebuffer::new(120, 120);
            draw_ring(&mut fb, 60, 60, 40, 4, value, color, Color::BLACK);
            counts.push(painted_count(&fb));
        }
        assert_eq!(counts[0], 0);
        assert!(counts[1] > 0);
        assert!(counts[2] > counts[1]);
    }

    #[test]
    fn mini_pitch_and_formation_stay_inside() {
        let mut fb = Framebuffer::new(280, 160);
        draw_mini_pitch(
            &mut fb,
            30,
            20,
            220,
            120,
            Color::WHITE,
            Color::rgb(24, 84, 44),
            Color::rgb(14, 54, 28),
        );
        let bounds = painted_bounds(&fb).unwrap();
        assert!(
            bounds.0 >= 30 && bounds.1 >= 20 && bounds.2 < 250 && bounds.3 < 140,
            "mini cancha fuera de lugar: {bounds:?}"
        );

        let mut vertical = Framebuffer::new(120, 200);
        draw_mini_pitch_vertical(
            &mut vertical,
            20,
            10,
            80,
            180,
            Color::WHITE,
            Color::rgb(24, 84, 44),
            Color::rgb(14, 54, 28),
        );
        draw_formation_vertical(
            &mut vertical,
            20,
            10,
            80,
            180,
            &[(0.5, 0.05), (0.2, 0.3), (0.8, 0.3), (0.5, 0.6), (0.5, 0.9)],
            Color::rgb(0, 220, 255),
            Color::rgb(255, 205, 72),
        );
        let bounds = painted_bounds(&vertical).unwrap();
        assert!(bounds.0 >= 20 && bounds.1 >= 10 && bounds.2 < 100 && bounds.3 < 190);
    }

    /// Dibuja una mini cancha vertical limpia (césped negro) sobre un
    /// framebuffer propio, para leer sus líneas por píxel.
    fn mini_pitch_frame(x: i32, y: i32, w: i32, h: i32) -> Framebuffer {
        let mut fb = Framebuffer::new((x + w + 20) as usize, (y + h + 20) as usize);
        draw_mini_pitch_vertical(
            &mut fb,
            x,
            y,
            w,
            h,
            Color::WHITE,
            Color::BLACK,
            Color::BLACK,
        );
        fb
    }

    #[test]
    fn mini_pitch_vertical_geometry_is_mirrored_proportional_and_contained() {
        let (x, y, w, h) = (20, 10, 80, 180);
        let geometry = mini_pitch_geometry(x, y, w, h);
        let mirror = |row: i32| y + h - 1 - (row - y);
        let (px, py, pw, ph) = geometry.rect;

        // Las dos áreas grandes son espejo exacto; ídem las chicas.
        for (top, bottom) in [
            (geometry.penalty_areas[0], geometry.penalty_areas[1]),
            (geometry.goal_areas[0], geometry.goal_areas[1]),
        ] {
            assert_eq!((top.0, top.2, top.3), (bottom.0, bottom.2, bottom.3));
            assert_eq!(bottom.1, mirror(top.1 + top.3 - 1), "área no espejada");
        }
        // Y los puntos penales.
        assert_eq!(geometry.penalty_spots[0].0, geometry.penalty_spots[1].0);
        assert_eq!(
            geometry.penalty_spots[1].1,
            mirror(geometry.penalty_spots[0].1)
        );

        // Proporciones reglamentarias (105 x 68) con el redondeo a píxeles.
        let ratio = |value: i32, total: i32| value as f32 / total as f32;
        assert!((ratio(geometry.penalty_areas[0].2, w) - 40.32 / 68.0).abs() < 0.03);
        assert!((ratio(geometry.penalty_areas[0].3, h) - 16.5 / 105.0).abs() < 0.03);
        assert!((ratio(geometry.goal_areas[0].2, w) - 18.32 / 68.0).abs() < 0.04);
        assert!((ratio(geometry.goal_areas[0].3, h) - 5.5 / 105.0).abs() < 0.02);

        // Círculo centrado en el medio campo.
        assert_eq!(geometry.center, (x + w / 2, y + (h - 1) / 2));
        assert_eq!(geometry.halfway_y, geometry.center.1);

        // Todo queda dentro del rectángulo de la cancha.
        let inside = |(rx, ry, rw, rh): (i32, i32, i32, i32)| {
            rx >= px && ry >= py && rx + rw <= px + pw && ry + rh <= py + ph
        };
        for area in geometry
            .penalty_areas
            .into_iter()
            .chain(geometry.goal_areas)
        {
            assert!(inside(area), "área fuera de la cancha: {area:?}");
        }
        for (sx, sy) in geometry.penalty_spots {
            assert!(sx > px && sx < px + pw - 1 && sy > py && sy < py + ph - 1);
        }
        assert!(geometry.center.1 - geometry.center_circle > py);
        assert!(geometry.center.1 + geometry.center_circle < py + ph - 1);
    }

    #[test]
    fn mini_pitch_vertical_draws_the_halfway_line_horizontally() {
        let (x, y, w, h) = (20, 10, 80, 180);
        let line = Color::WHITE;
        let fb = mini_pitch_frame(x, y, w, h);

        // La fila del medio cruza la cancha de banda a banda.
        let mid = y + (h - 1) / 2;
        let across = (x..x + w)
            .filter(|px| fb.get_pixel(*px, mid) == Some(line))
            .count();
        assert_eq!(
            across, w as usize,
            "la línea de medio campo debe ser horizontal y completa"
        );

        // Ninguna columna interior tiene una línea vertical completa.
        for px in x + 1..x + w - 1 {
            let down = (y..y + h)
                .filter(|py| fb.get_pixel(px, *py) == Some(line))
                .count();
            assert!(
                down < (h / 2) as usize,
                "columna {px} con una línea vertical de {down} px"
            );
        }
    }

    #[test]
    fn mini_pitch_vertical_lines_are_mirrored_top_to_bottom() {
        let (x, y, w, h) = (20, 10, 80, 181); // impar a propósito
        let line = Color::WHITE;
        let fb = mini_pitch_frame(x, y, w, h);
        for px in x..x + w {
            for py in y..y + h {
                let top = fb.get_pixel(px, py) == Some(line);
                let bottom = fb.get_pixel(px, y + h - 1 - (py - y)) == Some(line);
                assert_eq!(top, bottom, "línea asimétrica en ({px}, {py})");
            }
        }
    }

    #[test]
    fn mini_pitch_vertical_centers_the_circle_and_the_formation_dots() {
        let (x, y, w, h) = (20, 10, 80, 180);
        let line = Color::WHITE;
        let mut fb = mini_pitch_frame(x, y, w, h);
        let geometry = mini_pitch_geometry(x, y, w, h);
        let (cx, cy) = geometry.center;
        let radius = geometry.center_circle;
        // El círculo existe en los cuatro extremos, alrededor del centro.
        assert_eq!(fb.get_pixel(cx + radius, cy), Some(line));
        assert_eq!(fb.get_pixel(cx - radius, cy), Some(line));
        assert_eq!(fb.get_pixel(cx, cy + radius), Some(line));
        assert_eq!(fb.get_pixel(cx, cy - radius), Some(line));
        assert_eq!(cy, geometry.halfway_y);

        // Un jugador en el punto penal cae dentro del área grande: los puntos
        // usan la misma geometría que las líneas.
        let keeper = Color::rgb(255, 205, 72);
        draw_formation_vertical(
            &mut fb,
            x,
            y,
            w,
            h,
            &[(0.5, 11.0 / 105.0)],
            keeper,
            keeper,
        );
        let px = x + (0.5 * (w - 1) as f32) as i32;
        let py = y + (h - 1) - ((11.0 / 105.0) * (h - 1) as f32) as i32;
        assert_eq!(fb.get_pixel(px, py), Some(keeper));
        let (ax, ay, aw, ah) = geometry.penalty_areas[1];
        assert!(
            px >= ax && px < ax + aw && py >= ay && py <= ay + ah,
            "jugador fuera del área: ({px}, {py}) vs {ax} {ay} {aw} {ah}"
        );
    }

    /// Escribe el framebuffer como BMP de 32 bits (para capturas de QA).
    fn write_bmp(fb: &Framebuffer, path: &std::path::Path) -> std::io::Result<()> {
        let width = fb.width() as u32;
        let height = fb.height() as u32;
        let row_bytes = width * 4;
        let image_size = row_bytes * height;
        let file_size = 54 + image_size;
        let mut out = Vec::with_capacity(file_size as usize);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&file_size.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(width as i32).to_le_bytes());
        out.extend_from_slice(&(height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&image_size.to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for y in (0..height).rev() {
            for x in 0..width {
                let color = Color(fb.pixels()[(y * width + x) as usize]);
                out.extend_from_slice(&[color.b(), color.g(), color.r(), 255]);
            }
        }
        std::fs::write(path, out)
    }

    /// Captura de la mini cancha del editor, a demanda:
    /// `cargo test -p rb-render --offline mini_pitch_vertical_capture -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn mini_pitch_vertical_capture() {
        let (x, y, w, h) = (20, 20, 150, 232);
        let mut fb = Framebuffer::new((x + w + 20) as usize, (y + h + 20) as usize);
        fb.clear(Color::rgb(8, 14, 22));
        draw_mini_pitch_vertical(
            &mut fb,
            x,
            y,
            w,
            h,
            Color::rgb(210, 226, 214),
            Color::rgb(22, 76, 40),
            Color::rgb(12, 46, 24),
        );
        let formation = [
            (0.5, 0.05),
            (0.2, 0.22),
            (0.5, 0.25),
            (0.8, 0.22),
            (0.3, 0.45),
            (0.7, 0.45),
            (0.5, 0.55),
            (0.2, 0.72),
            (0.5, 0.78),
            (0.8, 0.72),
            (0.5, 0.92),
        ];
        draw_formation_vertical(
            &mut fb,
            x,
            y,
            w,
            h,
            &formation,
            Color::rgb(0, 220, 255),
            Color::rgb(255, 205, 72),
        );
        let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        std::fs::create_dir_all(&target).expect("target");
        let path = target.join("mini_pitch_vertical.bmp");
        write_bmp(&fb, &path).expect("captura escrita");
        println!("captura: {}", path.display());
    }

    #[test]
    fn badges_versus_and_emblem_draw() {
        let mut fb = Framebuffer::new(200, 120);
        draw_team_badge(
            &mut fb,
            10,
            10,
            60,
            "Rustball FC",
            Color::BLUE,
            Color::YELLOW,
            Some(7),
        );
        draw_versus(&mut fb, 120, 40, 28, Color::rgb(0, 220, 255));
        draw_mode_emblem(
            &mut fb,
            150,
            90,
            24,
            Icon::Trophy,
            Color::rgb(255, 205, 72),
            Motion::at(0.8),
        );
        assert!(painted_count(&fb) > 500);
        // Los widgets se recortan sin romper en un framebuffer mínimo.
        let mut tiny = Framebuffer::new(8, 8);
        let theme = Theme::default();
        draw_glass_panel(
            &mut tiny,
            -4,
            -4,
            20,
            20,
            6,
            theme.panel,
            theme.panel_border,
            0.5,
        );
        draw_menu_card(
            &mut tiny,
            &theme,
            2,
            2,
            10,
            6,
            CardStyle::new(theme.accent).focused(1.0),
        );
        draw_hints(&mut tiny, &theme, 0, 0, &[("ENTER", "ELEGIR"), ("B", "VOLVER")]);
        draw_divider(&mut tiny, 0, 4, 8, theme.accent, theme.accent);
        draw_scroll_markers(&mut tiny, 0, 0, true, true, theme.accent);
        draw_brand(&mut tiny, &theme, 0, 0);
    }

    #[test]
    fn keycap_reports_its_width() {
        let theme = Theme::default();
        let mut fb = Framebuffer::new(120, 30);
        let w = draw_keycap(&mut fb, &theme, 4, 4, "ENTER");
        assert!(w >= text::text_width("ENTER", 1) + 12);
        assert!((4..=120).contains(&w));
    }

    #[test]
    fn stars_light_the_requested_count() {
        let color = Color::rgb(255, 205, 72);
        let mut two = Framebuffer::new(100, 20);
        draw_stars(&mut two, 4, 4, 10, 5, 2, color, Color::BLACK);
        let mut four = Framebuffer::new(100, 20);
        draw_stars(&mut four, 4, 4, 10, 5, 4, color, Color::BLACK);
        assert!(painted_count(&four) > painted_count(&two));
    }

    #[test]
    fn shortcut_badge_fits_its_text_and_paints() {
        let theme = Theme::default();
        let mut fb = Framebuffer::new(160, 40);
        let w = draw_shortcut_badge(&mut fb, &theme, 6, 6, "1", theme.accent);
        assert!(w >= text::text_width("1", 1) + 12);
        assert!(painted_count(&fb) > 0);
        let bounds = painted_bounds(&fb).unwrap();
        assert!(bounds.0 >= 6 && bounds.1 >= 6 && bounds.2 < 6 + w && bounds.3 < 40);
        // Una tecla más larga agranda la píldora.
        let mut wide = Framebuffer::new(160, 40);
        let wide_w = draw_shortcut_badge(&mut wide, &theme, 6, 6, "ENTER", theme.accent);
        assert!(wide_w > w);
        // En un framebuffer mínimo no rompe.
        let mut tiny = Framebuffer::new(4, 4);
        draw_shortcut_badge(&mut tiny, &theme, -2, -2, "1", theme.accent);
    }

    #[test]
    fn status_row_draws_label_value_and_clips() {
        let theme = Theme::default();
        let mut fb = Framebuffer::new(220, 20);
        draw_status_row(
            &mut fb,
            &theme,
            8,
            4,
            200,
            "Equipo",
            "Rustball FC · Primera",
            Color::rgb(0, 220, 255),
        );
        assert!(painted_count(&fb) > 40);
        let bounds = painted_bounds(&fb).unwrap();
        assert!(bounds.0 >= 8 && bounds.2 < 208, "se sale del ancho: {bounds:?}");
        // Un valor larguísimo se recorta y no se sale de la fila.
        let mut clipped = Framebuffer::new(220, 20);
        draw_status_row(
            &mut clipped,
            &theme,
            8,
            4,
            120,
            "Última partida",
            "Un texto larguísimo que no entra ni de casualidad",
            Color::WHITE,
        );
        let bounds = painted_bounds(&clipped).unwrap();
        assert!(bounds.2 < 8 + 120, "el valor recortado se sale: {bounds:?}");
        // Ancho insuficiente: no dibuja.
        let mut none = Framebuffer::new(20, 20);
        draw_status_row(&mut none, &theme, 0, 0, 4, "A", "B", Color::WHITE);
        assert_eq!(painted_bounds(&none), None);
    }
}

// ---------------------------------------------------------------------------
// Medidores y estadísticas
// ---------------------------------------------------------------------------

/// Barra de progreso redondeada; `value` va de 0 a 1.
#[allow(clippy::too_many_arguments)]
pub fn draw_meter(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    value: f32,
    color: Color,
    track: Color,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let h = h.max(2);
    fb.fill_rounded_rect(x, y, w, h, h / 2, track);
    let fill = (w as f32 * clamp01(value)).round() as i32;
    if fill > 0 {
        fb.fill_rounded_rect(x, y, fill.max(h), h, h / 2, color);
        fb.fill_rounded_rect(
            x + 1,
            y + 1,
            fill.max(h) - 2,
            (h / 3).max(1),
            h / 4,
            color.lerp(Color::WHITE, 0.35),
        );
    }
}

/// Medidor segmentado estilo broadcast deportivo.
#[allow(clippy::too_many_arguments)]
pub fn draw_segmented_meter(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    value: f32,
    segments: i32,
    color: Color,
    track: Color,
) {
    let segments = segments.max(1);
    let gap = 2;
    let seg_w = ((w - gap * (segments - 1)) / segments).max(1);
    let lit = (clamp01(value) * segments as f32).ceil() as i32;
    for i in 0..segments {
        let sx = x + i * (seg_w + gap);
        let color = if i < lit { color } else { track };
        fb.fill_rounded_rect(sx, y, seg_w, h, (h / 3).max(1), color);
    }
}

/// Anillo de progreso con pista; `value` va de 0 a 1.
#[allow(clippy::too_many_arguments)]
pub fn draw_ring(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    thickness: i32,
    value: f32,
    color: Color,
    track: Color,
) {
    if radius <= 1 || thickness <= 0 {
        return;
    }
    for t in 0..thickness {
        fb.draw_circle(cx, cy, radius - t, track);
    }
    let steps = (360.0 * clamp01(value)) as i32;
    for deg in 0..steps {
        let a = (deg as f32).to_radians() - std::f32::consts::FRAC_PI_2;
        for t in 0..thickness {
            let r = (radius - t) as f32;
            fb.put_pixel(
                cx + (a.cos() * r) as i32,
                cy + (a.sin() * r) as i32,
                color,
            );
        }
    }
}

/// Fila de estadística: etiqueta, valor y barra.
#[allow(clippy::too_many_arguments)]
pub fn draw_stat_row(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    label: &str,
    value: u8,
    color: Color,
) {
    let label = label.to_uppercase();
    text::draw_text(fb, x, y, &label, theme.dim, 1);
    let value_text = format!("{value:02}");
    text::draw_text(
        fb,
        x + w - text::text_width(&value_text, 1),
        y,
        &value_text,
        theme.text,
        1,
    );
    draw_meter(
        fb,
        x,
        y + 10,
        w,
        5,
        value as f32 / 100.0,
        color,
        theme.panel_border,
    );
}

/// Estrellas de nivel: `filled` de `count` encendidas.
#[allow(clippy::too_many_arguments)]
pub fn draw_stars(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    size: i32,
    count: usize,
    filled: usize,
    color: Color,
    empty: Color,
) {
    for i in 0..count {
        let cx = x + i as i32 * (size + 3) + size / 2;
        let cy = y + size / 2;
        let c = if i < filled { color } else { empty };
        draw_star(fb, cx, cy, size / 2, (size / 4).max(1), c);
    }
}

/// Insignia romboidal con un número (nivel del equipo).
pub fn draw_level_badge(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    level: u8,
    color: Color,
) {
    let s = 13;
    let cx = x + s / 2;
    let cy = y + s / 2;
    fb.fill_polygon(
        &[(cx, y), (x + s, cy), (cx, y + s), (x, cy)],
        Color::rgb(6, 11, 22),
    );
    draw_polygon_outline(
        fb,
        &[(cx, y), (x + s, cy), (cx, y + s), (x, cy)],
        color,
    );
    let label = level.to_string();
    text::draw_text(
        fb,
        cx - text::text_width(&label, 1) / 2,
        cy - text::text_height(1) / 2,
        &label,
        color,
        1,
    );
}

// ---------------------------------------------------------------------------
// Mini canchas y escudos
// ---------------------------------------------------------------------------

/// Mini cancha horizontal con césped rayado y líneas.
#[allow(clippy::too_many_arguments)]
pub fn draw_mini_pitch(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    line: Color,
    grass_top: Color,
    grass_bottom: Color,
) {
    if w < 12 || h < 12 {
        return;
    }
    draw_vertical_gradient(fb, x, y, w, h, grass_top, grass_bottom);
    for i in 0..10 {
        if i % 2 == 0 {
            fb.blend_rect(x, y + i * h / 10, w, h / 10, Color::WHITE, 0.02);
        }
    }
    fb.draw_rect(x, y, w, h, line);
    let cy = y + h / 2;
    fb.fill_rect(x, cy, w, 1, line);
    fb.draw_circle(x + w / 2, cy, (h as f32 * 0.14) as i32, line);
    fb.fill_circle(x + w / 2, cy, 2.min(h / 20).max(1), line);
    let aw = (w as f32 * 0.16) as i32;
    let ah = (h as f32 * 0.56) as i32;
    let ay = y + (h - ah) / 2;
    fb.draw_rect(x, ay, aw, ah, line);
    fb.draw_rect(x + w - aw, ay, aw, ah, line);
    let sw = (w as f32 * 0.07) as i32;
    let sh = (h as f32 * 0.28) as i32;
    let sy = y + (h - sh) / 2;
    fb.draw_rect(x, sy, sw, sh, line);
    fb.draw_rect(x + w - sw, sy, sw, sh, line);
    fb.fill_circle(x + (w as f32 * 0.11) as i32, cy, 1, line);
    fb.fill_circle(x + w - (w as f32 * 0.11) as i32, cy, 1, line);
}

// Medidas reglamentarias de la cancha en metros (largo de arco a arco x ancho
// de banda a banda).
const PITCH_METERS_LENGTH: f32 = 105.0;
const PITCH_METERS_WIDTH: f32 = 68.0;

/// Geometría en píxeles de la mini cancha vertical.
///
/// La cancha se dibuja con los arcos arriba y abajo: el ancho del rectángulo
/// representa los 68 m (banda a banda) y el alto los 105 m (arco a arco). Todo
/// sale de esas dos escalas, y las dos áreas de cada tipo son espejo exacto una
/// de la otra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MiniPitchGeometry {
    /// Rectángulo de la cancha `(x, y, w, h)`.
    rect: (i32, i32, i32, i32),
    /// Fila de la línea de medio campo: horizontal, la cancha es vertical.
    halfway_y: i32,
    /// Centro de la cancha: círculo y punto central.
    center: (i32, i32),
    /// Radio del círculo central.
    center_circle: i32,
    /// Área grande de cada extremo: arco de arriba (0) y de abajo (1).
    penalty_areas: [(i32, i32, i32, i32); 2],
    /// Área chica de cada extremo.
    goal_areas: [(i32, i32, i32, i32); 2],
    /// Punto penal de cada extremo.
    penalty_spots: [(i32, i32); 2],
    /// Radio de los arcos de esquina.
    corner_arc: i32,
}

/// Calcula la geometría de la mini cancha vertical a partir de su rectángulo.
fn mini_pitch_geometry(x: i32, y: i32, w: i32, h: i32) -> MiniPitchGeometry {
    // Se dibuja de (x, y) a (x + w - 1, y + h - 1): la escala se reparte en ese
    // span y no en w/h, para que la última línea caiga sobre el borde.
    let span_x = (w - 1).max(1) as f32;
    let span_y = (h - 1).max(1) as f32;
    let scale_x = span_x / PITCH_METERS_WIDTH;
    let scale_y = span_y / PITCH_METERS_LENGTH;
    let meters_x = |meters: f32| ((meters * scale_x).round() as i32).clamp(1, (w - 2).max(1));
    let meters_y = |meters: f32| ((meters * scale_y).round() as i32).clamp(1, (h - 2).max(1));
    let center = (x + w / 2, y + (h - 1) / 2);
    let penalty_w = meters_x(40.32);
    let penalty_h = meters_y(16.5);
    let goal_w = meters_x(18.32);
    let goal_h = meters_y(5.5);
    let spot_dy = meters_y(11.0);
    // El círculo usa la escala menor para no salirse si el rectángulo no
    // conserva la proporción de la cancha.
    let circle = ((9.15 * scale_x.min(scale_y)).round() as i32)
        .max(2)
        .min((w / 2 - 1).max(2))
        .min((h / 2 - 1).max(2));
    MiniPitchGeometry {
        rect: (x, y, w, h),
        halfway_y: center.1,
        center,
        center_circle: circle,
        penalty_areas: [
            (x + (w - penalty_w) / 2, y, penalty_w, penalty_h),
            (
                x + (w - penalty_w) / 2,
                y + h - penalty_h,
                penalty_w,
                penalty_h,
            ),
        ],
        goal_areas: [
            (x + (w - goal_w) / 2, y, goal_w, goal_h),
            (x + (w - goal_w) / 2, y + h - goal_h, goal_w, goal_h),
        ],
        penalty_spots: [(center.0, y + spot_dy), (center.0, y + h - 1 - spot_dy)],
        corner_arc: (scale_x.min(scale_y).round() as i32).clamp(1, 4),
    }
}

/// Cuarto de círculo hacia `(dx, dy)` desde `(cx, cy)`: arcos de esquina.
fn draw_quarter_arc(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    dx: i32,
    dy: i32,
    color: Color,
) {
    if radius <= 0 {
        return;
    }
    let steps = (radius * 6).max(8);
    for step in 0..=steps {
        let angle = std::f32::consts::FRAC_PI_2 * step as f32 / steps as f32;
        let px = cx + dx * (angle.cos() * radius as f32).round() as i32;
        let py = cy + dy * (angle.sin() * radius as f32).round() as i32;
        fb.put_pixel(px, py, color);
    }
}

/// Mini cancha vertical (vista de alineación), con los arcos arriba y abajo.
///
/// Respeta la proporción reglamentaria (105 m de largo por 68 m de ancho):
/// áreas grandes y chicas en ambos extremos, línea de medio campo horizontal,
/// círculo y punto central sobre ella, puntos penales y arcos de esquina.
#[allow(clippy::too_many_arguments)]
pub fn draw_mini_pitch_vertical(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    line: Color,
    grass_top: Color,
    grass_bottom: Color,
) {
    if w < 12 || h < 12 {
        return;
    }
    draw_vertical_gradient(fb, x, y, w, h, grass_top, grass_bottom);
    for i in 0..12 {
        if i % 2 == 0 {
            fb.blend_rect(x, y + i * h / 12, w, h / 12, Color::WHITE, 0.02);
        }
    }
    let geometry = mini_pitch_geometry(x, y, w, h);
    let (px, py, pw, ph) = geometry.rect;
    fb.draw_rect(px, py, pw, ph, line);
    // Medio campo horizontal: en la cancha vertical los arcos están arriba y
    // abajo, así que la línea que divide las mitades cruza de banda a banda.
    fb.fill_rect(px, geometry.halfway_y, pw, 1, line);
    fb.draw_circle(
        geometry.center.0,
        geometry.center.1,
        geometry.center_circle,
        line,
    );
    fb.fill_circle(
        geometry.center.0,
        geometry.center.1,
        2.min(w / 20).max(1),
        line,
    );
    for (ax, ay, aw, ah) in geometry.penalty_areas {
        fb.draw_rect(ax, ay, aw, ah, line);
    }
    for (ax, ay, aw, ah) in geometry.goal_areas {
        fb.draw_rect(ax, ay, aw, ah, line);
    }
    let spot = 2.min(w / 24).max(1);
    for (sx, sy) in geometry.penalty_spots {
        fb.fill_circle(sx, sy, spot, line);
    }
    // Arcos de esquina: un cuarto de círculo hacia adentro en cada vértice.
    let radius = geometry.corner_arc;
    for (cx, cy, dx, dy) in [
        (px, py, 1, 1),
        (px + pw - 1, py, -1, 1),
        (px, py + ph - 1, 1, -1),
        (px + pw - 1, py + ph - 1, -1, -1),
    ] {
        draw_quarter_arc(fb, cx, cy, radius, dx, dy, line);
    }
}

/// Puntos de formación sobre una cancha vertical.
///
/// Cada punto es `(lateral, profundidad)` normalizado: `(0, 0)` es el arco
/// propio y `(1, 1)` el arco rival. El primer punto se pinta como arquero.
/// Usa el mismo rectángulo que las líneas de la cancha: `0` cae sobre el borde
/// izquierdo/inferior y `1` sobre el derecho/superior, así que un jugador en el
/// área se ve dentro del área.
#[allow(clippy::too_many_arguments)]
pub fn draw_formation_vertical(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    dots: &[(f32, f32)],
    color: Color,
    keeper: Color,
) {
    let span_x = (w - 1).max(1) as f32;
    let span_y = (h - 1).max(1) as f32;
    for (i, (lateral, depth)) in dots.iter().enumerate() {
        let px = x + (clamp01(*lateral) * span_x) as i32;
        let py = y + (h - 1) - (clamp01(*depth) * span_y) as i32;
        fb.fill_circle(px, py, 4, Color::BLACK);
        fb.fill_circle(px, py, 3, if i == 0 { keeper } else { color });
    }
}

/// Escudo de club con halo; opcionalmente con insignia de nivel.
#[allow(clippy::too_many_arguments)]
pub fn draw_team_badge(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    size: i32,
    name: &str,
    primary: Color,
    secondary: Color,
    level: Option<u8>,
) {
    if size <= 0 {
        return;
    }
    draw_radial_glow(fb, x + size / 2, y + size / 2, size, primary, 0.16);
    crest::draw_team_crest(fb, x, y, size, name, primary, secondary);
    if let Some(level) = level {
        draw_level_badge(fb, x + size - 10, y + size - 12, level, Color::WHITE);
    }
}

/// Medallón "VS" para enfrentamientos.
pub fn draw_versus(fb: &mut Framebuffer, cx: i32, cy: i32, radius: i32, accent: Color) {
    if radius < 8 {
        return;
    }
    draw_radial_glow(fb, cx, cy, radius * 2, accent, 0.20);
    fb.fill_circle(cx, cy, radius, Color::rgb(6, 11, 22));
    fb.draw_circle(cx, cy, radius, accent);
    fb.draw_circle(cx, cy, radius - 2, accent.shade(0.55));
    let scale = (radius / 10).max(1);
    text::draw_text_centered(fb, cx, cy - text::text_height(scale) / 2, "VS", Color::WHITE, scale);
    let gap = radius / 3;
    fb.fill_polygon(
        &[
            (cx - gap - 4, cy),
            (cx - gap, cy - 5),
            (cx - gap, cy + 5),
        ],
        accent,
    );
    fb.fill_polygon(
        &[
            (cx + gap + 4, cy),
            (cx + gap, cy - 5),
            (cx + gap, cy + 5),
        ],
        accent,
    );
}

/// Emblema grande de un modo: anillo, ícono y órbita animada.
pub fn draw_mode_emblem(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    icon: Icon,
    color: Color,
    motion: Motion,
) {
    if radius < 10 {
        return;
    }
    let breathe = motion.pulse(1.3);
    draw_radial_glow(fb, cx, cy, radius * 2, color, 0.16 + 0.08 * breathe);
    fb.fill_circle(cx, cy, radius, Color::rgb(7, 13, 25));
    fb.draw_circle(cx, cy, radius, color.shade(0.85));
    fb.draw_circle(cx, cy, radius - 2, color.shade(0.35));
    // Aros internos punteados.
    for i in 0..36 {
        if i % 3 != 0 {
            continue;
        }
        let a = i as f32 * std::f32::consts::TAU / 36.0 + motion.time * 0.15;
        fb.put_pixel(
            cx + (a.cos() * (radius - 8) as f32) as i32,
            cy + (a.sin() * (radius - 8) as f32) as i32,
            color.shade(0.6),
        );
    }
    let icon_size = (radius as f32 * 0.85) as i32;
    draw_icon(
        fb,
        cx - icon_size / 2,
        cy - icon_size / 2,
        icon_size,
        icon,
        color,
    );
    // Satélite orbitando.
    let angle = motion.time * 0.7;
    let ox = cx + (angle.cos() * radius as f32 * 1.22) as i32;
    let oy = cy + (angle.sin() * radius as f32 * 1.22) as i32;
    fb.fill_circle(ox, oy, 2, Color::WHITE);
}

// ---------------------------------------------------------------------------
// Piezas del menú principal
// ---------------------------------------------------------------------------

/// Insignia de atajo (número o tecla) con forma de píldora; devuelve su ancho.
pub fn draw_shortcut_badge(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    key: &str,
    accent: Color,
) -> i32 {
    let size = (text::text_height(1) + 12).max(18);
    let w = (text::text_width(key, 1) + 12).max(size);
    blend_rounded_rect(fb, x, y, w, size, size / 2, accent, 0.60);
    blend_rounded_rect(
        fb,
        x + 1,
        y + 1,
        w - 2,
        size - 2,
        (size - 2) / 2,
        theme.panel,
        0.90,
    );
    text::draw_text(
        fb,
        x + (w - text::text_width(key, 1)) / 2,
        y + (size - text::text_height(1)) / 2,
        key,
        theme.text,
        1,
    );
    w
}

/// Fila de estado del menú: punto de color, etiqueta tenue y valor a la
/// derecha (recortado si no entra).
#[allow(clippy::too_many_arguments)]
pub fn draw_status_row(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    label: &str,
    value: &str,
    tone: Color,
) {
    if w < 24 {
        return;
    }
    let label = label.to_uppercase();
    fb.fill_circle(x + 2, y + 4, 2, tone);
    text::draw_text(fb, x + 9, y, &label, theme.dim, 1);
    let used = 9 + text::text_width(&label, 1) + 12;
    let value = text::truncate(value, (w - used).max(8), 1);
    text::draw_text(
        fb,
        x + w - text::text_width(&value, 1),
        y,
        &value,
        tone,
        1,
    );
}
