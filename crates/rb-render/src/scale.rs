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
    let sw = source.width() as f32;
    let sh = source.height() as f32;
    for row in 0..fit.height {
        for column in 0..fit.width {
            // Centro del píxel destino llevado al espacio de la fuente.
            let fx = (column as f32 + 0.5) / fit.width as f32 * sw - 0.5;
            let fy = (row as f32 + 0.5) / fit.height as f32 * sh - 0.5;
            let color = sample_bilinear(source, fx, fy);
            dest.put_pixel(fit.x + column as i32, fit.y + row as i32, color);
        }
    }
}

/// Muestreo bilineal con bordes repetidos (`clamp`) de la fuente.
fn sample_bilinear(source: &Framebuffer, fx: f32, fy: f32) -> Color {
    let max_x = source.width().saturating_sub(1) as i32;
    let max_y = source.height().saturating_sub(1) as i32;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - fx.floor();
    let ty = fy - fy.floor();
    let at = |x: i32, y: i32| {
        source
            .get_pixel(x.clamp(0, max_x), y.clamp(0, max_y))
            .unwrap_or(Color::BLACK)
    };
    let mix = |a: Color, b: Color, t: f32| a.lerp(b, t);
    let top = mix(at(x0, y0), at(x0 + 1, y0), tx);
    let bottom = mix(at(x0, y0 + 1), at(x0 + 1, y0 + 1), tx);
    mix(top, bottom, ty)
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
