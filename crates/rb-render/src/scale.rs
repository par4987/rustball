//! Escalado del framebuffer a la ventana preservando el aspecto.
//!
//! El juego dibuja siempre en un framebuffer lógico (la resolución elegida) y
//! la ventana puede ser de cualquier tamaño: al maximizar o entrar a pantalla
//! completa la imagen se ajusta sin deformarse, con barras negras
//! (letterbox/pillarbox) si el aspecto no coincide.
//!
//! [`fit_rect`] es la única fuente de verdad del rectángulo destino: la usan el
//! presentador GPU (viewport), el camino DIB (`StretchBlt`) y el mapeo del
//! mouse hacia coordenadas del framebuffer.

use crate::color::Color;
use crate::framebuffer::Framebuffer;

/// Rectángulo donde se dibuja el framebuffer dentro de la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FitRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl FitRect {
    /// `true` si el rectángulo cubre exactamente el destino (sin barras).
    pub fn fills(self, target: (u32, u32)) -> bool {
        self.x == 0
            && self.y == 0
            && self.width == target.0.max(1)
            && self.height == target.1.max(1)
    }
}

/// Rectángulo centrado que ajusta `source` dentro de `target` sin deformar.
///
/// Se compara por productos cruzados en `u64` para no perder precisión con
/// resoluciones grandes (4K, ultrawide). Si el destino es más ancho que la
/// fuente quedan barras a los lados (pillarbox); si es más alto, arriba y abajo
/// (letterbox). Un destino o fuente vacío se trata como 1x1.
pub fn fit_rect(source: (u32, u32), target: (u32, u32)) -> FitRect {
    let (sw, sh) = (source.0.max(1) as u64, source.1.max(1) as u64);
    let (tw, th) = (target.0.max(1) as u64, target.1.max(1) as u64);

    let (width, height) = if tw * sh <= th * sw {
        // El destino es más angosto (o igual): manda el ancho.
        (tw, (tw * sh / sw).max(1))
    } else {
        // El destino es más ancho: manda el alto.
        ((th * sw / sh).max(1), th)
    };
    let width = width.min(tw) as u32;
    let height = height.min(th) as u32;
    FitRect {
        x: ((tw - width as u64) / 2) as i32,
        y: ((th - height as u64) / 2) as i32,
        width,
        height,
    }
}

/// Convierte coordenadas de la ventana a coordenadas del framebuffer.
///
/// Es la inversa de [`fit_rect`]: sirve para que el mouse siga apuntando al
/// botón correcto cuando la imagen está escalada o con barras. Los puntos
/// fuera de la imagen se recortan al borde del framebuffer.
pub fn map_point(x: i32, y: i32, source: (u32, u32), target: (u32, u32)) -> (i32, i32) {
    let (sw, sh) = (source.0.max(1), source.1.max(1));
    let fit = fit_rect((sw, sh), target);
    if fit.width == 0 || fit.height == 0 {
        return (0, 0);
    }
    let map = |value: i32, offset: i32, src: u32, dst: u32| -> i32 {
        let relative = (value - offset) as f64;
        let scaled = relative * src as f64 / dst as f64;
        (scaled.floor() as i32).clamp(0, src as i32 - 1)
    };
    (
        map(x, fit.x, sw, fit.width),
        map(y, fit.y, sh, fit.height),
    )
}

/// Escala `source` dentro de `dest` con muestreo bilineal y barras negras.
///
/// Es el equivalente por software del presentador GPU/DIB: se usa para
/// capturas de QA y para testear el ajuste sin abrir una ventana.
pub fn scale_into(dest: &mut Framebuffer, source: &Framebuffer) {
    dest.clear(Color::BLACK);
    let target = (dest.width() as u32, dest.height() as u32);
    let fit = fit_rect((source.width() as u32, source.height() as u32), target);
    if fit.width == 0 || fit.height == 0 {
        return;
    }
    let sw = source.width();
    let sh = source.height();
    if sw == 0 || sh == 0 {
        return;
    }
    // Bilineal separable en punto fijo de 8 bits: primero se escala en
    // horizontal cada fila fuente que haga falta (una vez por fila, no una vez
    // por píxel) y después se mezcla en vertical. Antes cada píxel hacía cuatro
    // lecturas con recorte y tres mezclas en coma flotante: decenas de veces
    // más caro que el cuadro que estaba escalando.
    let mut columns: Vec<(usize, usize, u32)> = Vec::with_capacity(fit.width as usize);
    for column in 0..fit.width as usize {
        // Centro del píxel destino llevado al espacio de la fuente.
        let fx = (column as f64 + 0.5) / fit.width as f64 * sw as f64 - 0.5;
        let floor = fx.floor();
        let weight = (((fx - floor) * 256.0).round() as i64).clamp(0, 256) as u32;
        let left = (floor as i64).clamp(0, sw as i64 - 1) as usize;
        let right = ((floor as i64) + 1).clamp(0, sw as i64 - 1) as usize;
        columns.push((left, right, weight));
    }
    let source_pixels = source.pixels();
    // Dos filas fuente ya escaladas en horizontal, con el índice de la fila
    // que guardan para no recalcularlas cuando dos filas destino comparten
    // la misma (al ampliar, cada fila fuente se usa más de una vez).
    let mut top_row = vec![0u32; fit.width as usize];
    let mut bottom_row = vec![0u32; fit.width as usize];
    let mut top_index = usize::MAX;
    let mut bottom_index = usize::MAX;
    let horizontal = |out: &mut [u32], row: &[u32]| {
        for (slot, &(left, right, weight)) in out.iter_mut().zip(columns.iter()) {
            let a = row[left];
            let b = row[right];
            let keep = 256 - weight;
            let channel = |shift: u32| {
                ((((a >> shift) & 0xFF) * keep + ((b >> shift) & 0xFF) * weight) >> 8) & 0xFF
            };
            *slot = (channel(16) << 16) | (channel(8) << 8) | channel(0);
        }
    };
    let dest_width = dest.width();
    let pixels = dest.pixels_mut();
    for row in 0..fit.height as usize {
        let fy = (row as f64 + 0.5) / fit.height as f64 * sh as f64 - 0.5;
        let floor = fy.floor();
        let weight = (((fy - floor) * 256.0).round() as i64).clamp(0, 256) as u32;
        let upper = (floor as i64).clamp(0, sh as i64 - 1) as usize;
        let lower = ((floor as i64) + 1).clamp(0, sh as i64 - 1) as usize;
        if top_index != upper {
            horizontal(&mut top_row, &source_pixels[upper * sw..(upper + 1) * sw]);
            top_index = upper;
        }
        if bottom_index != lower {
            horizontal(&mut bottom_row, &source_pixels[lower * sw..(lower + 1) * sw]);
            bottom_index = lower;
        }
        let offset = (fit.y as usize + row) * dest_width + fit.x as usize;
        let keep = 256 - weight;
        for (column, pixel) in pixels[offset..offset + fit.width as usize]
            .iter_mut()
            .enumerate()
        {
            let a = top_row[column];
            let b = bottom_row[column];
            let channel = |shift: u32| {
                ((((a >> shift) & 0xFF) * keep + ((b >> shift) & 0xFF) * weight) >> 8) & 0xFF
            };
            *pixel = (channel(16) << 16) | (channel(8) << 8) | channel(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aspect(rect: FitRect) -> f64 {
        rect.width as f64 / rect.height as f64
    }

    fn source_aspect(source: (u32, u32)) -> f64 {
        source.0 as f64 / source.1 as f64
    }

    #[test]
    fn exact_aspect_fills_target() {
        let fit = fit_rect((1280, 720), (1920, 1080));
        assert_eq!(
            fit,
            FitRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080
            }
        );
        assert!(fit.fills((1920, 1080)));
    }

    #[test]
    fn maximizing_from_720p_to_1080p_has_no_bars() {
        // Ambos 16:9: el escalado al maximizar no deja barras.
        let fit = fit_rect((1280, 720), (1920, 1080));
        assert!(fit.fills((1920, 1080)));
        assert!((aspect(fit) - source_aspect((1280, 720))).abs() < 1e-6);
    }

    #[test]
    fn wide_target_gets_pillarbox() {
        // Ventana ultrawide (21:9) con juego 16:9: barras a los lados.
        let fit = fit_rect((1280, 720), (2560, 1080));
        assert_eq!(fit.height, 1080);
        assert_eq!(fit.width, 1920);
        assert_eq!(fit.x, (2560 - 1920) / 2);
        assert_eq!(fit.y, 0);
        assert!((aspect(fit) - 16.0 / 9.0).abs() < 1e-3);
    }

    #[test]
    fn tall_target_gets_letterbox() {
        // Ventana 4:3 con juego 16:9: barras arriba y abajo.
        let fit = fit_rect((1280, 720), (1024, 768));
        assert_eq!(fit.width, 1024);
        assert_eq!(fit.height, 576);
        assert_eq!(fit.x, 0);
        assert_eq!(fit.y, (768 - 576) / 2);
        assert!((aspect(fit) - 16.0 / 9.0).abs() < 1e-3);
    }

    #[test]
    fn tiny_target_still_fits_inside() {
        let fit = fit_rect((1280, 720), (320, 200));
        assert!(fit.width <= 320 && fit.height <= 200);
        assert!(fit.x >= 0 && fit.y >= 0);
        assert!(fit.width > 0 && fit.height > 0);
    }

    #[test]
    fn degenerate_sizes_do_not_panic() {
        let fit = fit_rect((0, 0), (0, 0));
        assert_eq!(fit.width, 1);
        assert_eq!(fit.height, 1);
    }

    #[test]
    fn aspect_is_preserved_across_many_targets() {
        for target in [
            (640, 480),
            (800, 600),
            (1366, 768),
            (1920, 1080),
            (2560, 1440),
            (3440, 1440),
            (3840, 2160),
            (500, 1000),
        ] {
            let fit = fit_rect((1280, 720), target);
            assert!(
                (aspect(fit) - 16.0 / 9.0).abs() < 0.01,
                "aspecto deformado en {target:?}: {fit:?}"
            );
            assert!(fit.x >= 0 && fit.y >= 0);
            assert!(fit.x as u32 + fit.width <= target.0);
            assert!(fit.y as u32 + fit.height <= target.1);
        }
    }

    #[test]
    fn map_point_inverts_the_fit() {
        let source = (1280, 720);
        let target = (1920, 1080);
        // Esquina superior izquierda de la imagen.
        assert_eq!(map_point(0, 0, source, target), (0, 0));
        // Centro del destino cae en el centro de la fuente.
        assert_eq!(map_point(960, 540, source, target), (640, 360));
        // Fuera de la imagen: se recorta al borde.
        assert_eq!(map_point(-100, -100, source, target), (0, 0));
        assert_eq!(map_point(5000, 5000, source, target), (1279, 719));
    }

    #[test]
    fn map_point_ignores_letterbox_bars() {
        // 4:3 dentro de 16:9: las barras laterales mapean al borde.
        let source = (1024, 768);
        let target = (1920, 1080);
        let fit = fit_rect(source, target);
        assert!(fit.x > 0, "hay pillarbox");
        assert_eq!(map_point(fit.x - 50, 540, source, target).0, 0);
        assert_eq!(
            map_point((fit.x + fit.width as i32 + 50).min(1919), 540, source, target).0,
            1023
        );
    }

    #[test]
    fn scale_into_letterboxes_and_keeps_colors() {
        let mut source = Framebuffer::new(4, 2);
        source.clear(Color::WHITE);
        let mut dest = Framebuffer::new(4, 4);
        dest.clear(Color::rgb(255, 0, 0));
        scale_into(&mut dest, &source);

        // 4x2 dentro de 4x4: la imagen ocupa las filas del medio.
        assert_eq!(dest.get_pixel(0, 0), Some(Color::BLACK));
        assert_eq!(dest.get_pixel(0, 3), Some(Color::BLACK));
        for y in 1..3 {
            for x in 0..4 {
                assert_eq!(dest.get_pixel(x, y), Some(Color::WHITE));
            }
        }
    }

    #[test]
    fn scale_into_pillarboxes_wide_targets() {
        let mut source = Framebuffer::new(2, 2);
        source.clear(Color::rgb(0, 0, 255));
        let mut dest = Framebuffer::new(8, 2);
        scale_into(&mut dest, &source);
        // 2x2 dentro de 8x2: cuadrado centrado, columnas negras a los lados.
        assert_eq!(dest.get_pixel(0, 0), Some(Color::BLACK));
        assert_eq!(dest.get_pixel(7, 0), Some(Color::BLACK));
        assert_eq!(dest.get_pixel(3, 0), Some(Color::rgb(0, 0, 255)));
        assert_eq!(dest.get_pixel(4, 1), Some(Color::rgb(0, 0, 255)));
    }
}
