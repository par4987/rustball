//! Framebuffer de píxeles con primitivas de dibujo 2D.

use crate::color::Color;

/// Matriz de Bayer 4x4 (valores 0..15) para dithering ordenado: reparte el
/// error de cuantización de un degradado en un patrón estable y periódico.
const BAYER_4X4: [u8; 16] = [
    0, 8, 2, 10, //
    12, 4, 14, 6, //
    3, 11, 1, 9, //
    15, 7, 13, 5,
];

/// Umbral de Bayer 4x4 en `(0, 1)` para la celda `(x, y)`.
///
/// Reparte el error de cuantización de un degradado en un patrón estable: el
/// promedio de la zona es el color exacto pero sin bandas visibles.
pub fn bayer4_threshold(x: i32, y: i32) -> f32 {
    (BAYER_4X4[(y & 3) as usize * 4 + (x & 3) as usize] as f32 + 0.5) / 16.0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Framebuffer {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            pixels: vec![0; width.max(1) * height.max(1)],
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [u32] {
        &mut self.pixels
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        self.width = width.max(1);
        self.height = height.max(1);
        self.pixels.resize(self.width * self.height, 0);
    }

    pub fn clear(&mut self, color: Color) {
        self.pixels.fill(color.0);
    }

    pub fn put_pixel(&mut self, x: i32, y: i32, color: Color) {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return;
        }
        self.pixels[y as usize * self.width + x as usize] = color.0;
    }

    pub fn blend_pixel(&mut self, x: i32, y: i32, color: Color, alpha: f32) {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return;
        }
        let idx = y as usize * self.width + x as usize;
        let dst = Color(self.pixels[idx]);
        self.pixels[idx] = dst.lerp(color, alpha).0;
    }

    pub fn get_pixel(&self, x: i32, y: i32) -> Option<Color> {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            None
        } else {
            Some(Color(self.pixels[y as usize * self.width + x as usize]))
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = ((x + w).max(0) as usize).min(self.width);
        let y1 = ((y + h).max(0) as usize).min(self.height);
        for yy in y0..y1 {
            let row = yy * self.width;
            for xx in x0..x1 {
                self.pixels[row + xx] = color.0;
            }
        }
    }

    /// Pinta una fila entera con el degradado entre `from` y `to` (`t` 0..1)
    /// usando dithering ordenado 4x4.
    ///
    /// El color ideal de la fila se reparte entre los dos niveles de 8 bits
    /// vecinos según la matriz de Bayer: el promedio es el color exacto pero
    /// no aparecen bandas horizontales en cielos y degradados largos.
    pub fn fill_row_gradient_dithered(&mut self, y: i32, from: Color, to: Color, t: f32) {
        if y < 0 || y as usize >= self.height {
            return;
        }
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let mix = |a: u8, b: u8| a as f32 + (b as f32 - a as f32) * t;
        let target = [mix(from.r(), to.r()), mix(from.g(), to.g()), mix(from.b(), to.b())];
        // Patrón de la fila: un color por celda de la matriz 4x4.
        let mut pattern = [0u32; 16];
        for (index, slot) in pattern.iter_mut().enumerate() {
            let threshold = (BAYER_4X4[index] as f32 + 0.5) / 16.0;
            let channel = |value: f32| -> u32 {
                let low = value.floor();
                if threshold < value - low {
                    (low + 1.0).min(255.0) as u32
                } else {
                    low as u32
                }
            };
            *slot = (channel(target[0]) << 16)
                | (channel(target[1]) << 8)
                | channel(target[2]);
        }
        let row_start = y as usize * self.width;
        let pattern_row = (y as usize & 3) * 4;
        for (x, pixel) in self.pixels[row_start..row_start + self.width]
            .iter_mut()
            .enumerate()
        {
            *pixel = pattern[pattern_row + (x & 3)];
        }
    }

    /// Igual que [`Framebuffer::blend_rect`] para una sola fila, pero con el
    /// alpha repartido entre el nivel inferior y el superior según la fila de
    /// Bayer 4x4.
    ///
    /// En un degradado vertical el color ideal es constante a lo largo de la
    /// fila: la banda aparece entre filas. Alternar el alpha por fila (4 fases)
    /// conserva el promedio y mata el escalón sin costar nada por píxel: es un
    /// `blend_rect` común con el alpha ya elegido.
    pub fn blend_row_dithered(&mut self, y: i32, color: Color, alpha: f32) {
        if y < 0 || y as usize >= self.height || alpha.is_nan() || alpha <= 0.0 {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        // Alpha en punto fijo 0..=256, con la parte fraccionaria para repartir.
        let scaled = alpha * 256.0;
        let low = scaled.floor();
        let frac = scaled - low;
        let threshold = bayer4_threshold(0, y);
        let a = if threshold < frac { low + 1.0 } else { low };
        self.blend_rect(0, y, self.width as i32, 1, color, a / 256.0);
    }

    pub fn draw_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill_rect(x, y, w, 1, color);
        self.fill_rect(x, y + h - 1, w, 1, color);
        self.fill_rect(x, y, 1, h, color);
        self.fill_rect(x + w - 1, y, 1, h, color);
    }

    /// Línea de Bresenham.
    pub fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: Color) {
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let (mut x, mut y) = (x0, y0);
        loop {
            self.put_pixel(x, y, color);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// Disco relleno.
    pub fn fill_circle(&mut self, cx: i32, cy: i32, radius: i32, color: Color) {
        if radius <= 0 {
            self.put_pixel(cx, cy, color);
            return;
        }
        let r2 = radius * radius;
        for dy in -radius..=radius {
            let span = ((r2 - dy * dy) as f32).sqrt() as i32;
            self.fill_rect(cx - span, cy + dy, span * 2 + 1, 1, color);
        }
    }

    pub fn draw_circle(&mut self, cx: i32, cy: i32, radius: i32, color: Color) {
        let mut x = radius;
        let mut y = 0;
        let mut err = 0;
        while x >= y {
            for (px, py) in [
                (x, y),
                (y, x),
                (-y, x),
                (-x, y),
                (-x, -y),
                (-y, -x),
                (y, -x),
                (x, -y),
            ] {
                self.put_pixel(cx + px, cy + py, color);
            }
            y += 1;
            if err <= 0 {
                err += 2 * y + 1;
            }
            if err > 0 {
                x -= 1;
                err -= 2 * x + 1;
            }
        }
    }

    /// Línea de Bresenham con grosor aproximado (sella un disco en cada paso).
    pub fn draw_line_thick(
        &mut self,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        thickness: i32,
        color: Color,
    ) {
        let radius = (thickness - 1) / 2;
        if radius <= 0 {
            self.draw_line(x0, y0, x1, y1, color);
            return;
        }
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let (mut x, mut y) = (x0, y0);
        loop {
            self.fill_circle(x, y, radius, color);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// Elipse rellena (aproximación por filas).
    pub fn fill_ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, color: Color) {
        if rx <= 0 || ry <= 0 {
            return;
        }
        let rx2 = (rx * rx) as f32;
        let ry2 = (ry * ry) as f32;
        for dy in -ry..=ry {
            let rest = 1.0 - (dy * dy) as f32 / ry2;
            if rest <= 0.0 {
                continue;
            }
            let span = (rx2 * rest).sqrt() as i32;
            self.fill_rect(cx - span, cy + dy, span * 2 + 1, 1, color);
        }
    }

    /// Polígono relleno por scanline (regla par-impar). Acepta polígonos convexos
    /// o cóncavos simples; los puntos pueden estar fuera de pantalla.
    pub fn fill_polygon(&mut self, points: &[(i32, i32)], color: Color) {
        if points.len() < 3 || self.height == 0 {
            return;
        }
        let y_min = points.iter().map(|p| p.1).min().unwrap().max(0);
        let y_max = points
            .iter()
            .map(|p| p.1)
            .max()
            .unwrap()
            .min(self.height as i32 - 1);
        if y_min > y_max {
            return;
        }
        let mut crossings: Vec<i32> = Vec::with_capacity(points.len());
        for y in y_min..=y_max {
            crossings.clear();
            for i in 0..points.len() {
                let (x0, y0) = points[i];
                let (x1, y1) = points[(i + 1) % points.len()];
                let crosses = (y0 <= y && y1 > y) || (y1 <= y && y0 > y);
                if !crosses || y0 == y1 {
                    continue;
                }
                let t = (y - y0) as f32 / (y1 - y0) as f32;
                crossings.push((x0 as f32 + (x1 - x0) as f32 * t).round() as i32);
            }
            crossings.sort_unstable();
            let mut i = 0;
            while i + 1 < crossings.len() {
                let start = crossings[i];
                let end = crossings[i + 1];
                self.fill_rect(start, y, end - start + 1, 1, color);
                i += 2;
            }
        }
    }

    /// Rectángulo con esquinas redondeadas aproximadas.
    pub fn fill_rounded_rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: Color) {
        let r = radius.min(w / 2).min(h / 2).max(0);
        self.fill_rect(x + r, y, w - 2 * r, h, color);
        self.fill_rect(x, y + r, r, h - 2 * r, color);
        self.fill_rect(x + w - r, y + r, r, h - 2 * r, color);
        self.fill_circle(x + r, y + r, r, color);
        self.fill_circle(x + w - r - 1, y + r, r, color);
        self.fill_circle(x + r, y + h - r - 1, r, color);
        self.fill_circle(x + w - r - 1, y + h - r - 1, r, color);
    }

    // -----------------------------------------------------------------
    // Primitivas anti-aliased: la cobertura fraccional del píxel se mezcla
    // con el fondo. Son la base de las líneas de cancha, los bordes del HUD
    // y los detalles finos (red, radar, clima).
    // -----------------------------------------------------------------

    /// Línea anti-aliased con núcleo sólido.
    ///
    /// El píxel más cercano a la recta conserva el color exacto y el vecino se
    /// mezcla con la cobertura fraccional. Así las diagonales no se ven
    /// escalonadas y los colores exactos siguen presentes (importante para las
    /// marcas de la cancha y para los tests que comparan píxeles).
    pub fn draw_line_aa(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: Color) {
        self.line_aa(x0, y0, x1, y1, color, 1.0, true);
    }

    /// Línea anti-aliased semitransparente, sin núcleo forzado: sólo cobertura.
    pub fn blend_line_aa(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: Color, alpha: f32) {
        if alpha.is_nan() || alpha <= 0.0 {
            return;
        }
        self.line_aa(x0, y0, x1, y1, color, alpha.clamp(0.0, 1.0), false);
    }

    /// Núcleo común de las líneas anti-aliased.
    ///
    /// Recorre el eje dominante en pasos de un píxel y reparte la cobertura
    /// vertical entre los dos píxeles que toca la recta. Con `solid_core` el
    /// píxel más cercano se escribe opaco y el vecino recibe la cobertura
    /// restante; sin él, ambos se mezclan con su cobertura exacta.
    #[allow(clippy::too_many_arguments)]
    fn line_aa(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        color: Color,
        alpha: f32,
        solid_core: bool,
    ) {
        if ![x0, y0, x1, y1, alpha].iter().all(|v| v.is_finite()) || alpha <= 0.0 {
            return;
        }
        let steep = (y1 - y0).abs() > (x1 - x0).abs();
        let (mut x0, mut y0, mut x1, mut y1) = if steep {
            (y0, x0, y1, x1)
        } else {
            (x0, y0, x1, y1)
        };
        if x0 > x1 {
            std::mem::swap(&mut x0, &mut x1);
            std::mem::swap(&mut y0, &mut y1);
        }
        let dx = x1 - x0;
        let dy = y1 - y0;
        let gradient = if dx.abs() < 1e-6 { 1.0 } else { dy / dx };
        let x_start = x0.round() as i32;
        let x_end = x1.round() as i32;
        let mut y = y0 + gradient * (x_start as f32 - x0);
        for x in x_start..=x_end {
            let y_floor = y.floor();
            let frac = (y - y_floor).clamp(0.0, 1.0);
            let iy = y_floor as i32;
            let (px, py) = if steep { (iy, x) } else { (x, iy) };
            let (nx, ny) = if steep { (iy + 1, x) } else { (x, iy + 1) };
            if solid_core {
                // Píxel dominante opaco y vecino con la cobertura restante.
                let (cx, cy, ox, oy, cover) = if frac < 0.5 {
                    (px, py, nx, ny, frac)
                } else {
                    (nx, ny, px, py, 1.0 - frac)
                };
                self.put_pixel(cx, cy, color);
                if cover > 0.004 {
                    self.blend_pixel(ox, oy, color, cover * alpha);
                }
            } else {
                self.blend_pixel(px, py, color, (1.0 - frac) * alpha);
                if frac > 0.004 {
                    self.blend_pixel(nx, ny, color, frac * alpha);
                }
            }
            y += gradient;
        }
    }

    /// Línea gruesa anti-aliased: varias líneas paralelas con perfil de
    /// cobertura suave (el núcleo es sólido y los bordes se desvanecen).
    pub fn draw_line_thick_aa(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        thickness: i32,
        color: Color,
    ) {
        if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) {
            return;
        }
        let thickness = thickness.max(1);
        if thickness == 1 {
            self.draw_line_aa(x0, y0, x1, y1, color);
            return;
        }
        let (dx, dy) = (x1 - x0, y1 - y0);
        let length = (dx * dx + dy * dy).sqrt();
        if length < 1e-6 {
            self.fill_circle(x0.round() as i32, y0.round() as i32, thickness / 2, color);
            return;
        }
        let (nx, ny) = (-dy / length, dx / length);
        let half = (thickness - 1) as f32 * 0.5;
        let mut offset = -half;
        while offset <= half + 1e-3 {
            let t = if half > 0.0 {
                (offset.abs() / half).clamp(0.0, 1.0)
            } else {
                0.0
            };
            // Perfil suave: el centro queda opaco y los bordes a media luz.
            let weight = 1.0 - 0.7 * t * t;
            let (ox, oy) = (nx * offset, ny * offset);
            if weight >= 0.999 {
                self.draw_line_aa(x0 + ox, y0 + oy, x1 + ox, y1 + oy, color);
            } else {
                self.blend_line_aa(x0 + ox, y0 + oy, x1 + ox, y1 + oy, color, weight);
            }
            offset += 1.0;
        }
    }

    /// Disco relleno con borde suave (cobertura fraccional en el contorno).
    ///
    /// Para radios grandes delega en [`Framebuffer::fill_circle`]: el costo es
    /// cuadrático y este primitivo está pensado para puntos y detalles chicos
    /// (balón, viñetas del radar, copos de nieve).
    pub fn fill_circle_aa(&mut self, cx: i32, cy: i32, radius: i32, color: Color) {
        if radius <= 0 {
            self.blend_pixel(cx, cy, color, 0.85);
            return;
        }
        if radius > 64 {
            self.fill_circle(cx, cy, radius, color);
            return;
        }
        let r = radius as f32;
        let outer = radius + 1;
        for dy in -outer..=outer {
            for dx in -outer..=outer {
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                let cover = (r + 0.5 - dist).clamp(0.0, 1.0);
                if cover > 0.02 {
                    if cover >= 0.999 {
                        self.put_pixel(cx + dx, cy + dy, color);
                    } else {
                        self.blend_pixel(cx + dx, cy + dy, color, cover);
                    }
                }
            }
        }
    }

    /// Circunferencia anti-aliased: mezcla los píxeles cercanos al anillo con
    /// su cobertura. Costosa sólo en radios chicos (HUD, radar, detalles).
    pub fn draw_circle_aa(&mut self, cx: i32, cy: i32, radius: i32, color: Color) {
        if radius <= 0 {
            self.blend_pixel(cx, cy, color, 0.85);
            return;
        }
        if radius > 64 {
            self.draw_circle(cx, cy, radius, color);
            return;
        }
        let r = radius as f32;
        let outer = radius + 1;
        for dy in -outer..=outer {
            for dx in -outer..=outer {
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                let cover = 1.0 - (dist - r).abs().clamp(0.0, 1.0);
                if cover > 0.02 {
                    self.blend_pixel(cx + dx, cy + dy, color, cover * 0.9);
                }
            }
        }
    }

    // -----------------------------------------------------------------
    // Primitivas semitransparentes: mezclan con lo que ya hay dibujado.
    // Son la base de los efectos (agua, estelas, polvillo, penumbras).
    // -----------------------------------------------------------------

    /// Rectángulo semitransparente.
    ///
    /// `alpha` se acota a `0..=1`; con `alpha <= 0` no toca nada. Un `alpha`
    /// no finito se ignora (no se dibuja), para no propagar NaN al buffer.
    pub fn blend_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color, alpha: f32) {
        if w <= 0 || h <= 0 || alpha.is_nan() || alpha <= 0.0 {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = ((x + w).max(0) as usize).min(self.width);
        let y1 = ((y + h).max(0) as usize).min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        // Alpha en punto fijo 0..=256: una multiplicación y una suma por canal
        // en enteros, sin llamar a `Color::lerp` por píxel. Es el blend que más
        // se usa (clima, HUD, sombras), así que la diferencia se nota.
        let a = (alpha * 256.0).round() as i32;
        if a <= 0 {
            return;
        }
        if a >= 256 {
            self.fill_rect(x, y, w, h, color);
            return;
        }
        let inv = 256 - a;
        let sr = color.r() as i32;
        let sg = color.g() as i32;
        let sb = color.b() as i32;
        for yy in y0..y1 {
            let row = yy * self.width;
            for pixel in &mut self.pixels[row + x0..row + x1] {
                let dst = *pixel;
                let dr = ((dst >> 16) & 0xFF) as i32;
                let dg = ((dst >> 8) & 0xFF) as i32;
                let db = (dst & 0xFF) as i32;
                let r = (dr * inv + sr * a + 128) >> 8;
                let g = (dg * inv + sg * a + 128) >> 8;
                let b = (db * inv + sb * a + 128) >> 8;
                *pixel = ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
            }
        }
    }

    /// Línea de Bresenham semitransparente.
    pub fn blend_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: Color, alpha: f32) {
        if alpha.is_nan() || alpha <= 0.0 {
            return;
        }
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let (mut x, mut y) = (x0, y0);
        loop {
            self.blend_pixel(x, y, color, alpha);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// Elipse rellena semitransparente (misma aproximación por filas que
    /// [`Framebuffer::fill_ellipse`]).
    ///
    /// La mezcla se hace en el mismo recorrido de filas, en punto fijo: antes
    /// cada fila llamaba a `blend_rect`, que recalculaba el color, el alpha y
    /// el recorte. Es una de las rutas más usadas por las sombras de figuras,
    /// así que el ahorro por fila se nota.
    pub fn blend_ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, color: Color, alpha: f32) {
        if rx <= 0 || ry <= 0 || alpha.is_nan() || alpha <= 0.0 {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let a = (alpha * 256.0).round() as i32;
        if a <= 0 {
            return;
        }
        if a >= 256 {
            self.fill_ellipse(cx, cy, rx, ry, color);
            return;
        }
        let inv = 256 - a;
        let sr = color.r() as i32;
        let sg = color.g() as i32;
        let sb = color.b() as i32;
        let rx2 = (rx * rx) as f32;
        let ry2 = (ry * ry) as f32;
        let x_limit = self.width as i32 - 1;
        let height = self.height as i32;
        for dy in -ry..=ry {
            let rest = 1.0 - (dy * dy) as f32 / ry2;
            if rest <= 0.0 {
                continue;
            }
            let span = (rx2 * rest).sqrt() as i32;
            let y = cy + dy;
            if y < 0 || y >= height {
                continue;
            }
            let x0 = (cx - span).max(0);
            let x1 = (cx + span).min(x_limit);
            if x0 > x1 {
                continue;
            }
            let row = y as usize * self.width;
            for pixel in &mut self.pixels[row + x0 as usize..row + x1 as usize + 1] {
                let dst = *pixel;
                let dr = ((dst >> 16) & 0xFF) as i32;
                let dg = ((dst >> 8) & 0xFF) as i32;
                let db = (dst & 0xFF) as i32;
                let r = (dr * inv + sr * a + 128) >> 8;
                let g = (dg * inv + sg * a + 128) >> 8;
                let b = (db * inv + sb * a + 128) >> 8;
                *pixel = ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
            }
        }
    }

    /// Polígono relleno semitransparente (misma regla par-impar que
    /// [`Framebuffer::fill_polygon`]).
    pub fn blend_polygon(&mut self, points: &[(i32, i32)], color: Color, alpha: f32) {
        if points.len() < 3 || alpha.is_nan() || alpha <= 0.0 {
            return;
        }
        let y_min = points.iter().map(|p| p.1).min().unwrap().max(0);
        let y_max = points
            .iter()
            .map(|p| p.1)
            .max()
            .unwrap()
            .min(self.height as i32 - 1);
        if y_min > y_max {
            return;
        }
        let mut crossings: Vec<i32> = Vec::with_capacity(points.len());
        for y in y_min..=y_max {
            crossings.clear();
            for i in 0..points.len() {
                let (x0, y0) = points[i];
                let (x1, y1) = points[(i + 1) % points.len()];
                let crosses = (y0 <= y && y1 > y) || (y1 <= y && y0 > y);
                if !crosses || y0 == y1 {
                    continue;
                }
                let t = (y - y0) as f32 / (y1 - y0) as f32;
                crossings.push((x0 as f32 + (x1 - x0) as f32 * t).round() as i32);
            }
            crossings.sort_unstable();
            let mut i = 0;
            while i + 1 < crossings.len() {
                let start = crossings[i];
                let end = crossings[i + 1];
                self.blend_rect(start, y, end - start + 1, 1, color, alpha);
                i += 2;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_is_safe() {
        let mut fb = Framebuffer::new(10, 10);
        fb.put_pixel(-5, -5, Color::RED);
        fb.put_pixel(100, 100, Color::RED);
        fb.fill_rect(-5, -5, 100, 100, Color::BLUE);
        assert_eq!(fb.get_pixel(0, 0), Some(Color::BLUE));
        assert_eq!(
            fb.pixels().iter().filter(|p| **p == Color::BLUE.0).count(),
            100
        );
    }

    #[test]
    fn line_is_connected() {
        let mut fb = Framebuffer::new(20, 20);
        fb.draw_line(0, 0, 19, 7, Color::WHITE);
        let painted = fb.pixels().iter().filter(|p| **p == Color::WHITE.0).count();
        assert!(painted >= 20);
    }

    #[test]
    fn circle_is_roundish() {
        let mut fb = Framebuffer::new(21, 21);
        fb.fill_circle(10, 10, 5, Color::GREEN);
        assert_eq!(fb.get_pixel(10, 10), Some(Color::GREEN));
        assert_eq!(fb.get_pixel(10, 5), Some(Color::GREEN));
        assert_eq!(fb.get_pixel(10, 0), Some(Color(0)));
    }

    #[test]
    fn ellipse_fills_inside_only() {
        let mut fb = Framebuffer::new(41, 21);
        fb.fill_ellipse(20, 10, 10, 4, Color::YELLOW);
        assert_eq!(fb.get_pixel(20, 10), Some(Color::YELLOW));
        assert_eq!(fb.get_pixel(29, 10), Some(Color::YELLOW));
        assert_eq!(fb.get_pixel(20, 13), Some(Color::YELLOW));
        assert_eq!(fb.get_pixel(20, 15), Some(Color(0)));
        assert_eq!(fb.get_pixel(31, 10), Some(Color(0)));
    }

    #[test]
    fn polygon_fills_square() {
        let mut fb = Framebuffer::new(20, 20);
        let square = [(2, 2), (8, 2), (8, 8), (2, 8)];
        fb.fill_polygon(&square, Color::RED);
        assert_eq!(fb.get_pixel(5, 5), Some(Color::RED));
        assert_eq!(fb.get_pixel(2, 2), Some(Color::RED));
        assert_eq!(fb.get_pixel(1, 5), Some(Color(0)));
        assert_eq!(fb.get_pixel(5, 9), Some(Color(0)));
        let painted = fb.pixels().iter().filter(|p| **p == Color::RED.0).count();
        assert_eq!(painted, 42); // el borde inferior (y = 8) es semiabierto
        assert_eq!(fb.get_pixel(5, 8), Some(Color(0)));
    }

    #[test]
    fn thick_line_covers_neighbours() {
        let mut fb = Framebuffer::new(30, 30);
        fb.draw_line_thick(5, 15, 25, 15, 3, Color::WHITE);
        assert_eq!(fb.get_pixel(15, 15), Some(Color::WHITE));
        assert_eq!(fb.get_pixel(15, 14), Some(Color::WHITE));
        assert_eq!(fb.get_pixel(15, 13), Some(Color(0)));
    }

    #[test]
    fn blend_rect_mixes_with_background() {
        let mut fb = Framebuffer::new(8, 8);
        fb.clear(Color::BLACK);
        fb.blend_rect(2, 2, 4, 4, Color::WHITE, 0.5);
        assert_eq!(fb.get_pixel(3, 3), Some(Color::rgb(128, 128, 128)));
        assert_eq!(fb.get_pixel(0, 0), Some(Color::BLACK));
        assert_eq!(fb.get_pixel(6, 6), Some(Color::BLACK));

        // Alpha nulo o inválido no toca el buffer.
        let before = fb.pixels().to_vec();
        fb.blend_rect(0, 0, 8, 8, Color::RED, 0.0);
        fb.blend_rect(0, 0, 8, 8, Color::RED, f32::NAN);
        assert_eq!(fb.pixels(), before.as_slice());
    }

    #[test]
    fn dithered_gradient_keeps_the_average_and_breaks_bands() {
        let mut fb = Framebuffer::new(64, 8);
        // Medio gris: la mitad de las celdas quedan en 127 y la otra en 128.
        fb.fill_row_gradient_dithered(3, Color::BLACK, Color::WHITE, 0.5);
        let row: Vec<u32> = (0..64)
            .map(|x| fb.get_pixel(x, 3).unwrap().0)
            .collect();
        let values: std::collections::BTreeSet<u32> = row.iter().copied().collect();
        assert_eq!(values.len(), 2, "el dithering debe alternar dos niveles");
        let average = row
            .iter()
            .map(|v| Color(*v).r() as f64)
            .sum::<f64>()
            / row.len() as f64;
        assert!((average - 127.5).abs() < 0.6, "promedio {average}");
        // La fila de al lado usa otra fase del patrón (matriz 4x4).
        assert_ne!(fb.get_pixel(0, 3), fb.get_pixel(0, 4));
        // Un valor extremo es plano y no pinta fuera del buffer.
        fb.fill_row_gradient_dithered(5, Color::RED, Color::BLUE, 0.0);
        assert_eq!(fb.get_pixel(7, 5), Some(Color::RED));
        fb.fill_row_gradient_dithered(-1, Color::RED, Color::BLUE, 0.5);
        fb.fill_row_gradient_dithered(99, Color::RED, Color::BLUE, 0.5);
    }

    #[test]
    fn dithered_blend_matches_the_requested_alpha_on_average() {
        let mut fb = Framebuffer::new(64, 4);
        fb.clear(Color::BLACK);
        let color = Color::rgb(200, 200, 200);
        // Alpha con fracción: entre las 4 fases de Bayer se reparte entre 128
        // y 129 en punto fijo.
        for y in 0..4 {
            fb.blend_row_dithered(y, color, 0.503);
        }
        let average: f64 = (0..4)
            .flat_map(|y| (0..64).map(move |x| (x, y)))
            .map(|(x, y)| fb.get_pixel(x, y).unwrap().r() as f64)
            .sum::<f64>()
            / 256.0;
        assert!((average - 0.503 * 200.0).abs() < 1.5, "promedio {average}");
        // Las cuatro fases no son todas iguales: hay dithering de verdad.
        let rows: std::collections::BTreeSet<u32> =
            (0..4).map(|y| fb.get_pixel(0, y).unwrap().0).collect();
        assert_eq!(rows.len(), 2, "debe alternar dos niveles");
        // Determinista y seguro con valores raros.
        let mut again = Framebuffer::new(64, 4);
        again.clear(Color::BLACK);
        for y in 0..4 {
            again.blend_row_dithered(y, color, 0.503);
        }
        assert_eq!(fb.pixels(), again.pixels());
        let before = fb.pixels().to_vec();
        fb.blend_row_dithered(1, Color::RED, 0.0);
        fb.blend_row_dithered(1, Color::RED, f32::NAN);
        fb.blend_row_dithered(-3, Color::RED, 0.5);
        assert_eq!(fb.pixels(), before.as_slice());
    }

    #[test]
    fn blend_line_and_ellipse_and_polygon_paint() {
        let mut fb = Framebuffer::new(21, 21);
        fb.clear(Color::BLACK);
        fb.blend_line(0, 0, 20, 20, Color::WHITE, 1.0);
        assert_eq!(fb.get_pixel(10, 10), Some(Color::WHITE));

        fb.blend_ellipse(10, 10, 5, 3, Color::RED, 0.5);
        let center = fb.get_pixel(10, 10).unwrap();
        assert!(center.r() > 0, "la elipse debe mezclar rojo: {center:?}");
        assert_eq!(fb.get_pixel(10, 20), Some(Color(0)));

        let mut poly = Framebuffer::new(10, 10);
        poly.blend_polygon(&[(1, 1), (8, 1), (8, 8), (1, 8)], Color::GREEN, 0.5);
        let inside = poly.get_pixel(4, 4).unwrap();
        assert!(inside.g() > 0);
        assert_eq!(poly.get_pixel(0, 0), Some(Color(0)));
    }

    #[test]
    fn aa_line_keeps_solid_core_and_blends_fringe() {
        let mut fb = Framebuffer::new(40, 40);
        fb.clear(Color::BLACK);
        fb.draw_line_aa(2.0, 3.0, 37.0, 21.0, Color::WHITE);
        // Núcleo exacto: hay píxeles del color pedido.
        let exact = fb.pixels().iter().filter(|p| **p == Color::WHITE.0).count();
        assert!(exact > 20, "núcleo sólido: {exact}");
        // Franja anti-aliased: grises intermedios junto a la línea.
        let mut blended = 0;
        for p in fb.pixels() {
            let c = Color(*p);
            if c != Color::BLACK && c != Color::WHITE && c.r() == c.g() && c.g() == c.b() {
                blended += 1;
            }
        }
        assert!(blended > 10, "cobertura mezclada: {blended}");
    }

    #[test]
    fn aa_line_handles_steep_horizontal_and_degenerate() {
        for (x0, y0, x1, y1) in [
            (5.0, 0.0, 5.0, 30.0),
            (0.0, 12.0, 30.0, 12.0),
            (4.0, 4.0, 4.0, 4.0),
            (30.0, 2.0, 2.0, 20.0),
        ] {
            let mut fb = Framebuffer::new(32, 32);
            fb.draw_line_aa(x0, y0, x1, y1, Color::WHITE);
            let painted = fb.pixels().iter().filter(|p| **p != 0).count();
            assert!(painted > 0, "línea {x0},{y0}->{x1},{y1} sin pintar");
        }
    }

    #[test]
    fn aa_line_ignores_non_finite_points() {
        let mut fb = Framebuffer::new(16, 16);
        fb.draw_line_aa(f32::NAN, 0.0, 10.0, 10.0, Color::WHITE);
        fb.draw_line_aa(0.0, f32::INFINITY, 10.0, 10.0, Color::WHITE);
        fb.blend_line_aa(0.0, 0.0, 10.0, 10.0, Color::WHITE, f32::NAN);
        assert!(fb.pixels().iter().all(|p| *p == 0));
    }

    #[test]
    fn thick_aa_line_has_soft_edges() {
        let mut fb = Framebuffer::new(40, 20);
        fb.clear(Color::BLACK);
        fb.draw_line_thick_aa(4.0, 10.0, 36.0, 10.0, 3, Color::WHITE);
        // Centro opaco y borde superior/inferior atenuado.
        assert_eq!(fb.get_pixel(20, 10), Some(Color::WHITE));
        let above = fb.get_pixel(20, 9).unwrap();
        let below = fb.get_pixel(20, 11).unwrap();
        assert!(above != Color::BLACK && above != Color::WHITE, "{above:?}");
        assert!(below != Color::BLACK && below != Color::WHITE, "{below:?}");
        assert_eq!(fb.get_pixel(20, 12), Some(Color::BLACK));
    }

    #[test]
    fn aa_circles_are_soft_and_bounded() {
        let mut fb = Framebuffer::new(31, 31);
        fb.fill_circle_aa(15, 15, 6, Color::RED);
        assert_eq!(fb.get_pixel(15, 15), Some(Color::RED));
        // El borde exterior queda mezclado, no duro.
        let rim = fb.get_pixel(15, 21).unwrap();
        assert!(rim != Color(0) && rim != Color::RED, "borde: {rim:?}");
        assert_eq!(fb.get_pixel(15, 24), Some(Color(0)));

        let mut ring = Framebuffer::new(31, 31);
        ring.draw_circle_aa(15, 15, 8, Color::WHITE);
        assert!(ring.get_pixel(15, 7).unwrap() != Color(0));
        assert!(ring.get_pixel(15, 15).unwrap() == Color(0));
    }
}
