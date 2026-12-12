//! Fuente bitmap 5x7 propia para dibujar texto sin depender de GDI.
//!
//! Cada glifo ocupa 5 columnas por 7 filas. En cada fila el bit 4 (el más alto
//! de los 5 bits usados) es la columna izquierda. El avance horizontal es de 6
//! píxeles (5 del glifo + 1 de separación), multiplicado por la escala.
//!
//! Solo se cubre ASCII imprimible (32..=126). Los acentos y signos del español
//! se normalizan al carácter base (`ñ` -> `n`, `á` -> `a`, `¿` -> `?`), así los
//! textos de la UI se leen igual sin necesitar una fuente más grande.

use crate::color::Color;
use crate::framebuffer::Framebuffer;

/// Ancho de un glifo en píxeles (escala 1).
pub const GLYPH_WIDTH: usize = 5;
/// Alto de un glifo en píxeles (escala 1).
pub const GLYPH_HEIGHT: usize = 7;
/// Avance horizontal entre glifos (glifo + separación) a escala 1.
pub const GLYPH_ADVANCE: usize = GLYPH_WIDTH + 1;

/// Primer y último carácter imprimible cubiertos por la tabla.
const FIRST_CHAR: u32 = 32;
const LAST_CHAR: u32 = 126;
const GLYPH_COUNT: usize = (LAST_CHAR - FIRST_CHAR + 1) as usize;

/// Filas de un glifo, de arriba hacia abajo.
pub type Glyph = [u8; GLYPH_HEIGHT];

/// Tabla de glifos en orden ASCII, desde el espacio (32) hasta `~` (126).
const GLYPHS: [Glyph; GLYPH_COUNT] = [
    [
        0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000,
    ], // ' '
    [
        0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100,
    ], // '!'
    [
        0b01010, 0b01010, 0b01010, 0b00000, 0b00000, 0b00000, 0b00000,
    ], // '"'
    [
        0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010,
    ], // '#'
    [
        0b00100, 0b01111, 0b10100, 0b01110, 0b00101, 0b11110, 0b00100,
    ], // '$'
    [
        0b11001, 0b11001, 0b00010, 0b00100, 0b01000, 0b10011, 0b10011,
    ], // '%'
    [
        0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101,
    ], // '&'
    [
        0b00100, 0b00100, 0b01000, 0b00000, 0b00000, 0b00000, 0b00000,
    ], // '\''
    [
        0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
    ], // '('
    [
        0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
    ], // ')'
    [
        0b00000, 0b00100, 0b10101, 0b01110, 0b10101, 0b00100, 0b00000,
    ], // '*'
    [
        0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
    ], // '+'
    [
        0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00100, 0b01000,
    ], // ','
    [
        0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
    ], // '-'
    [
        0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00110,
    ], // '.'
    [
        0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
    ], // '/'
    [
        0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
    ], // '0'
    [
        0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
    ], // '1'
    [
        0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
    ], // '2'
    [
        0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110,
    ], // '3'
    [
        0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
    ], // '4'
    [
        0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
    ], // '5'
    [
        0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
    ], // '6'
    [
        0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
    ], // '7'
    [
        0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
    ], // '8'
    [
        0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
    ], // '9'
    [
        0b00000, 0b00110, 0b00110, 0b00000, 0b00110, 0b00110, 0b00000,
    ], // ':'
    [
        0b00000, 0b00110, 0b00110, 0b00000, 0b00110, 0b00100, 0b01000,
    ], // ';'
    [
        0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010,
    ], // '<'
    [
        0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000,
    ], // '='
    [
        0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000,
    ], // '>'
    [
        0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100,
    ], // '?'
    [
        0b01110, 0b10001, 0b10111, 0b10101, 0b10111, 0b10000, 0b01111,
    ], // '@'
    [
        0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
    ], // 'A'
    [
        0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
    ], // 'B'
    [
        0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
    ], // 'C'
    [
        0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
    ], // 'D'
    [
        0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
    ], // 'E'
    [
        0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
    ], // 'F'
    [
        0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111,
    ], // 'G'
    [
        0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
    ], // 'H'
    [
        0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
    ], // 'I'
    [
        0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
    ], // 'J'
    [
        0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
    ], // 'K'
    [
        0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
    ], // 'L'
    [
        0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
    ], // 'M'
    [
        0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
    ], // 'N'
    [
        0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
    ], // 'O'
    [
        0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
    ], // 'P'
    [
        0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
    ], // 'Q'
    [
        0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
    ], // 'R'
    [
        0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
    ], // 'S'
    [
        0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
    ], // 'T'
    [
        0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
    ], // 'U'
    [
        0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
    ], // 'V'
    [
        0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
    ], // 'W'
    [
        0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
    ], // 'X'
    [
        0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
    ], // 'Y'
    [
        0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
    ], // 'Z'
    [
        0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110,
    ], // '['
    [
        0b10000, 0b01000, 0b01000, 0b00100, 0b00010, 0b00010, 0b00001,
    ], // '\\'
    [
        0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110,
    ], // ']'
    [
        0b00100, 0b01010, 0b10001, 0b00000, 0b00000, 0b00000, 0b00000,
    ], // '^'
    [
        0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111,
    ], // '_'
    [
        0b01000, 0b00100, 0b00010, 0b00000, 0b00000, 0b00000, 0b00000,
    ], // '`'
    [
        0b00000, 0b00000, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111,
    ], // 'a'
    [
        0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b11110,
    ], // 'b'
    [
        0b00000, 0b00000, 0b01111, 0b10000, 0b10000, 0b10000, 0b01111,
    ], // 'c'
    [
        0b00001, 0b00001, 0b01111, 0b10001, 0b10001, 0b10001, 0b01111,
    ], // 'd'
    [
        0b00000, 0b00000, 0b01110, 0b10001, 0b11111, 0b10000, 0b01110,
    ], // 'e'
    [
        0b00110, 0b01001, 0b01000, 0b11100, 0b01000, 0b01000, 0b01000,
    ], // 'f'
    [
        0b00000, 0b01111, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110,
    ], // 'g'
    [
        0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001,
    ], // 'h'
    [
        0b00100, 0b00000, 0b01100, 0b00100, 0b00100, 0b00100, 0b01110,
    ], // 'i'
    [
        0b00010, 0b00000, 0b00110, 0b00010, 0b00010, 0b10010, 0b01100,
    ], // 'j'
    [
        0b10000, 0b10000, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010,
    ], // 'k'
    [
        0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
    ], // 'l'
    [
        0b00000, 0b00000, 0b11010, 0b10101, 0b10101, 0b10101, 0b10101,
    ], // 'm'
    [
        0b00000, 0b00000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001,
    ], // 'n'
    [
        0b00000, 0b00000, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110,
    ], // 'o'
    [
        0b00000, 0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000,
    ], // 'p'
    [
        0b00000, 0b01111, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001,
    ], // 'q'
    [
        0b00000, 0b00000, 0b10110, 0b11001, 0b10000, 0b10000, 0b10000,
    ], // 'r'
    [
        0b00000, 0b00000, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110,
    ], // 's'
    [
        0b01000, 0b01000, 0b11100, 0b01000, 0b01000, 0b01001, 0b00110,
    ], // 't'
    [
        0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101,
    ], // 'u'
    [
        0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
    ], // 'v'
    [
        0b00000, 0b00000, 0b10001, 0b10001, 0b10101, 0b10101, 0b01010,
    ], // 'w'
    [
        0b00000, 0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001,
    ], // 'x'
    [
        0b00000, 0b10001, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110,
    ], // 'y'
    [
        0b00000, 0b00000, 0b11111, 0b00010, 0b00100, 0b01000, 0b11111,
    ], // 'z'
    [
        0b00010, 0b00100, 0b00100, 0b01000, 0b00100, 0b00100, 0b00010,
    ], // '{'
    [
        0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
    ], // '|'
    [
        0b01000, 0b00100, 0b00100, 0b00010, 0b00100, 0b00100, 0b01000,
    ], // '}'
    [
        0b00000, 0b00000, 0b01000, 0b10101, 0b00010, 0b00000, 0b00000,
    ], // '~'
];

/// Normaliza caracteres latinos acentuados y signos del español a ASCII.
pub fn normalize_char(ch: char) -> char {
    match ch {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
        'Á' | 'À' | 'Ä' | 'Â' | 'Ã' | 'Å' => 'A',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'É' | 'È' | 'Ë' | 'Ê' => 'E',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'Í' | 'Ì' | 'Ï' | 'Î' => 'I',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' => 'O',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'Ú' | 'Ù' | 'Ü' | 'Û' => 'U',
        'ñ' => 'n',
        'Ñ' => 'N',
        'ç' => 'c',
        'Ç' => 'C',
        '¿' => '?',
        '¡' => '!',
        '«' | '»' => '"',
        '–' | '—' => '-',
        _ => ch,
    }
}

/// Devuelve las filas del glifo de `ch`, o `None` si no es representable.
pub fn glyph(ch: char) -> Option<&'static Glyph> {
    let ch = normalize_char(ch);
    let code = ch as u32;
    if !(FIRST_CHAR..=LAST_CHAR).contains(&code) {
        return None;
    }
    Some(&GLYPHS[(code - FIRST_CHAR) as usize])
}

/// Escala efectiva: nunca menor que 1.
fn effective_scale(scale: i32) -> i32 {
    scale.max(1)
}

/// Ancho en píxeles de `text` a la escala dada (sin el espaciado final).
pub fn text_width(text: &str, scale: i32) -> i32 {
    let scale = effective_scale(scale);
    let mut widest = 0;
    let mut line_chars = 0;
    for ch in text.chars() {
        if ch == '\n' {
            widest = widest.max(line_width(line_chars, scale));
            line_chars = 0;
        } else {
            line_chars += 1;
        }
    }
    widest.max(line_width(line_chars, scale))
}

fn line_width(chars: i32, scale: i32) -> i32 {
    if chars <= 0 {
        0
    } else {
        chars * GLYPH_ADVANCE as i32 * scale - scale
    }
}

/// Alto en píxeles de una línea de texto a la escala dada.
pub fn text_height(scale: i32) -> i32 {
    GLYPH_HEIGHT as i32 * effective_scale(scale)
}

/// Dibuja un carácter en `(x, y)` (esquina superior izquierda).
pub fn draw_char(fb: &mut Framebuffer, x: i32, y: i32, ch: char, color: Color, scale: i32) {
    let scale = effective_scale(scale);
    let Some(glyph) = glyph(ch) else {
        return;
    };
    for (row, bits) in glyph.iter().enumerate() {
        for col in 0..GLYPH_WIDTH {
            let bit = (bits >> (GLYPH_WIDTH - 1 - col)) & 1;
            if bit == 1 {
                fb.fill_rect(
                    x + col as i32 * scale,
                    y + row as i32 * scale,
                    scale,
                    scale,
                    color,
                );
            }
        }
    }
}

/// Dibuja texto multilínea en `(x, y)`. Los caracteres no representables se
/// omiten y `\n` salta a la línea siguiente.
pub fn draw_text(fb: &mut Framebuffer, x: i32, y: i32, text: &str, color: Color, scale: i32) {
    let scale = effective_scale(scale);
    let line_height = (GLYPH_HEIGHT as i32 + 2) * scale;
    let origin_x = x;
    let mut cursor_x = x;
    let mut cursor_y = y;
    for ch in text.chars() {
        if ch == '\n' {
            cursor_x = origin_x;
            cursor_y += line_height;
            continue;
        }
        draw_char(fb, cursor_x, cursor_y, ch, color, scale);
        cursor_x += GLYPH_ADVANCE as i32 * scale;
    }
}

/// Dibuja un carácter mezclando con el fondo (sombras y rótulos suaves).
pub fn draw_char_blended(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    ch: char,
    color: Color,
    alpha: f32,
    scale: i32,
) {
    if alpha.is_nan() || alpha <= 0.0 {
        return;
    }
    let scale = effective_scale(scale);
    let Some(glyph) = glyph(ch) else {
        return;
    };
    let alpha = alpha.clamp(0.0, 1.0);
    for (row, bits) in glyph.iter().enumerate() {
        for col in 0..GLYPH_WIDTH {
            let bit = (bits >> (GLYPH_WIDTH - 1 - col)) & 1;
            if bit == 1 {
                fb.blend_rect(
                    x + col as i32 * scale,
                    y + row as i32 * scale,
                    scale,
                    scale,
                    color,
                    alpha,
                );
            }
        }
    }
}

/// Texto semitransparente con la misma disposición que [`draw_text`].
pub fn draw_text_blended(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    text: &str,
    color: Color,
    alpha: f32,
    scale: i32,
) {
    let scale = effective_scale(scale);
    let line_height = (GLYPH_HEIGHT as i32 + 2) * scale;
    let origin_x = x;
    let mut cursor_x = x;
    let mut cursor_y = y;
    for ch in text.chars() {
        if ch == '\n' {
            cursor_x = origin_x;
            cursor_y += line_height;
            continue;
        }
        draw_char_blended(fb, cursor_x, cursor_y, ch, color, alpha, scale);
        cursor_x += GLYPH_ADVANCE as i32 * scale;
    }
}

/// Texto con sombra desplazada: mejora la legibilidad sobre césped, tribunas
/// y paneles claros sin cambiar el tamaño ni el color del glifo.
pub fn draw_text_shadowed(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    text: &str,
    color: Color,
    scale: i32,
) {
    let offset = effective_scale(scale).min(2);
    draw_text_blended(fb, x + offset, y + offset, text, Color::BLACK, 0.55, scale);
    draw_text(fb, x, y, text, color, scale);
}

/// Dibuja texto centrado horizontalmente en `cx`.
pub fn draw_text_centered(
    fb: &mut Framebuffer,
    cx: i32,
    y: i32,
    text: &str,
    color: Color,
    scale: i32,
) {
    let width = text_width(text, scale);
    draw_text(fb, cx - width / 2, y, text, color, scale);
}

/// Recorta `text` para que entre en `max_width` píxeles a la escala dada.
pub fn truncate(text: &str, max_width: i32, scale: i32) -> String {
    let scale = effective_scale(scale);
    if text_width(text, scale) <= max_width {
        return text.to_string();
    }
    let advance = GLYPH_ADVANCE as i32 * scale;
    let mut out = String::new();
    let mut width = 0;
    for ch in text.chars() {
        let next = if out.is_empty() {
            GLYPH_WIDTH as i32 * scale
        } else {
            width + advance
        };
        if next > max_width {
            break;
        }
        out.push(ch);
        width = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_table_is_ascii_complete() {
        for code in FIRST_CHAR..=LAST_CHAR {
            let ch = char::from_u32(code).unwrap();
            assert!(glyph(ch).is_some(), "falta el glifo de {ch:?}");
        }
        assert!(glyph('\u{1F600}').is_none());
    }

    #[test]
    fn spanish_accents_fall_back_to_base_letters() {
        assert_eq!(glyph('ñ'), glyph('n'));
        assert_eq!(glyph('Á'), glyph('A'));
        assert_eq!(glyph('¿'), glyph('?'));
        assert_eq!(normalize_char('ü'), 'u');
    }

    #[test]
    fn text_metrics_scale_linearly() {
        assert_eq!(text_width("", 1), 0);
        assert_eq!(text_width("A", 1), 5);
        assert_eq!(text_width("AB", 1), 11);
        assert_eq!(text_width("AB", 2), 22);
        assert_eq!(text_height(3), 21);
        assert_eq!(text_width("AB\nA", 1), 11);
    }

    #[test]
    fn draw_text_paints_expected_pixels() {
        let mut fb = Framebuffer::new(20, 12);
        draw_text(&mut fb, 1, 1, "A", Color::WHITE, 1);
        let painted = fb.pixels().iter().filter(|p| **p == Color::WHITE.0).count();
        assert_eq!(painted, 18); // bits encendidos en el glifo 'A'
        assert_eq!(fb.get_pixel(1, 1), Some(Color(0)));
        assert_eq!(fb.get_pixel(2, 1), Some(Color::WHITE));
    }

    #[test]
    fn draw_text_multiline_and_center() {
        let mut fb = Framebuffer::new(40, 30);
        draw_text_centered(&mut fb, 20, 2, "OK", Color::GREEN, 2);
        let painted = fb.pixels().iter().filter(|p| **p == Color::GREEN.0).count();
        assert!(painted > 0);
        draw_text(&mut fb, 0, 0, "A\nB", Color::RED, 1);
        assert_eq!(fb.get_pixel(0, 8), Some(Color(0))); // separación entre líneas
        assert_eq!(fb.get_pixel(0, 9), Some(Color::RED)); // primera fila de 'B'
    }

    #[test]
    fn truncate_respects_width() {
        assert_eq!(truncate("ABCDE", 100, 1), "ABCDE");
        assert_eq!(truncate("ABCDE", 11, 1), "AB");
        assert_eq!(truncate("ABCDE", 0, 1), "");
        assert_eq!(truncate("AB", 4, 1), "");
    }
}
