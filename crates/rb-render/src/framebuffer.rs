//! Framebuffer de píxeles con primitivas de dibujo 2D.

use crate::color::Color;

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
        for yy in y0..y1 {
            let row = yy * self.width;
            for xx in x0..x1 {
                let dst = Color(self.pixels[row + xx]);
                self.pixels[row + xx] = dst.lerp(color, alpha).0;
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
    pub fn blend_ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, color: Color, alpha: f32) {
        if rx <= 0 || ry <= 0 || alpha.is_nan() || alpha <= 0.0 {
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
            self.blend_rect(cx - span, cy + dy, span * 2 + 1, 1, color, alpha);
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
}
