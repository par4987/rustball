//! Post-proceso barato de pantalla completa: corrección de color, viñeta y
//! bloom sutil.
//!
//! Todo se resuelve en una sola pasada por píxel con aritmética entera (tablas
//! precalculadas) más una pasada de bloom a muy baja resolución. Sin estado: el
//! mismo framebuffer y el mismo estilo dan exactamente el mismo resultado, así
//! que el camino software y el GPU (que sube este framebuffer como textura)
//! quedan coherentes.
//!
//! El estilo por defecto es deliberadamente suave: un poco de contraste y
//! saturación, un tinte apenas cálido y viñeta leve. El bloom contenido en las
//! zonas más brillantes (reflectores, camisetas claras) queda disponible con
//! [`PostStyle::cinematic`] porque es el efecto más caro.

use crate::framebuffer::Framebuffer;

/// Estilo del post-proceso. Cada campo tiene un valor neutro propio, así que
/// [`PostStyle::OFF`] no toca ni un píxel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostStyle {
    /// Contraste alrededor del gris medio (1.0 = sin cambio).
    pub contrast: f32,
    /// Saturación (1.0 = sin cambio).
    pub saturation: f32,
    /// Levante de negros: sube apenas las sombras (0.0 = sin cambio).
    pub lift: f32,
    /// Tinte de color: positivo = cálido, negativo = frío (-1..1).
    pub warmth: f32,
    /// Fuerza de la viñeta (0 = sin viñeta, 1 = esquinas negras).
    pub vignette: f32,
    /// Fuerza del bloom (0 = apagado).
    pub bloom: f32,
    /// Umbral de brillo a partir del cual un píxel alimenta el bloom (0..1).
    pub bloom_threshold: f32,
}

impl Default for PostStyle {
    fn default() -> Self {
        Self {
            contrast: 1.07,
            saturation: 1.12,
            lift: 0.02,
            warmth: 0.12,
            vignette: 0.20,
            // El bloom queda apagado por defecto: es el efecto más caro y el
            // que menos aporta a este render. Se activa con `cinematic()`.
            bloom: 0.0,
            bloom_threshold: 0.70,
        }
    }
}

impl PostStyle {
    /// Estilo neutro: [`apply_post`] devuelve el framebuffer intacto.
    pub const OFF: PostStyle = PostStyle {
        contrast: 1.0,
        saturation: 1.0,
        lift: 0.0,
        warmth: 0.0,
        vignette: 0.0,
        bloom: 0.0,
        bloom_threshold: 1.0,
    };

    /// Estilo cinematográfico: el default más un bloom contenido.
    pub fn cinematic() -> Self {
        Self {
            bloom: 0.20,
            bloom_threshold: 0.70,
            ..Self::default()
        }
    }

    /// Estilo sólo con corrección de color y viñeta, sin bloom (más barato).
    pub fn graded() -> Self {
        Self {
            bloom: 0.0,
            ..Self::default()
        }
    }

    /// Acota cada campo a un rango razonable y neutraliza valores no finitos.
    pub fn sane(self) -> Self {
        let unit = |value: f32, fallback: f32| {
            if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                fallback
            }
        };
        let around_one = |value: f32, min: f32, max: f32| {
            if value.is_finite() {
                value.clamp(min, max)
            } else {
                1.0
            }
        };
        Self {
            contrast: around_one(self.contrast, 0.25, 3.0),
            saturation: around_one(self.saturation, 0.0, 3.0),
            lift: if self.lift.is_finite() {
                self.lift.clamp(-0.2, 0.2)
            } else {
                0.0
            },
            warmth: if self.warmth.is_finite() {
                self.warmth.clamp(-1.0, 1.0)
            } else {
                0.0
            },
            vignette: unit(self.vignette, 0.0),
            bloom: unit(self.bloom, 0.0),
            bloom_threshold: unit(self.bloom_threshold, 1.0),
        }
    }

    /// Si el estilo no cambia nada (para saltear la pasada entera).
    pub fn is_neutral(&self) -> bool {
        let s = self.sane();
        (s.contrast - 1.0).abs() < 1e-4
            && (s.saturation - 1.0).abs() < 1e-4
            && s.lift.abs() < 1e-4
            && s.warmth.abs() < 1e-4
            && s.vignette <= 1e-4
            && s.bloom <= 1e-4
    }
}

/// Luminancia perceptual de un color (0..1).
fn luma(r: f32, g: f32, b: f32) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

/// Bloom a baja resolución: color ya umbralizado y desenfocado.
struct Bloom {
    color: Vec<[f32; 3]>,
    width: usize,
    height: usize,
}

/// Tamaño de bloque del post-proceso: la máscara de viñeta y el bloom se
/// calculan una vez por bloque y se reusan en todos sus píxeles.
const BLOCK: usize = 4;
/// Divisor de resolución del bloom (1/8 del ancho y alto).
const BLOOM_DIV: usize = 8;

/// Aplica el post-proceso al framebuffer.
///
/// Con un estilo neutro no hace nada: el costo es cero cuando el efecto está
/// apagado. Si hay bloom, primero se prepara a baja resolución y después todo
/// se compone en una única pasada por píxel.
pub fn apply_post(fb: &mut Framebuffer, style: &PostStyle) {
    let style = style.sane();
    if style.is_neutral() || fb.width() == 0 || fb.height() == 0 {
        return;
    }
    let width = fb.width();
    let height = fb.height();

    // LUT por canal con contraste, saturación aproximada (escala alrededor del
    // gris medio), levante y temperatura ya aplicados. Concentrar todo en la
    // tabla deja el bucle por píxel en tres lecturas y una multiplicación.
    let color_scale = style.contrast * style.saturation;
    let gains = [
        1.0 + style.warmth * 0.16,
        1.0 + style.warmth * 0.03,
        1.0 - style.warmth * 0.15,
    ];
    let mut lut = [[0u32; 256]; 3];
    // Pivote del contraste por debajo del gris medio: una escena nocturna es
    // mayormente oscura y pivotear en 0.5 la apagaría entera.
    const CONTRAST_PIVOT: f32 = 0.40;
    for (channel, table) in lut.iter_mut().enumerate() {
        for (value, slot) in table.iter_mut().enumerate() {
            let mut x = value as f32 / 255.0;
            x = (x - CONTRAST_PIVOT) * color_scale + CONTRAST_PIVOT + style.lift;
            x *= gains[channel];
            *slot = (x.clamp(0.0, 1.0) * 255.0).round() as u32;
        }
    }

    // Viñeta en punto fijo: por columna y por fila se guarda la componente
    // cuadrática normalizada (0..65536). Sumarlas da la distancia al cuadrado,
    // sin raíz ni potencias por píxel.
    let cx = width as f32 * 0.5;
    let cy = height as f32 * 0.5;
    let inv_r2 = 1.0 / (cx * cx + cy * cy).max(1.0);
    let mut x_term = vec![0u32; width];
    for (x, slot) in x_term.iter_mut().enumerate() {
        let dx = x as f32 + 0.5 - cx;
        *slot = (dx * dx * inv_r2 * 65536.0) as u32;
    }
    let mut y_term = vec![0u32; height];
    for (y, slot) in y_term.iter_mut().enumerate() {
        let dy = y as f32 + 0.5 - cy;
        *slot = (dy * dy * inv_r2 * 65536.0) as u32;
    }
    let vignette = (style.vignette * 256.0).round() as u32;

    // Bloom opcional (se prepara antes de tomar el préstamo mutable).
    let bloom = if style.bloom > 0.0 {
        Some(build_bloom(fb, &style))
    } else {
        None
    };
    let bloom_strength = style.bloom;
    let pixels = fb.pixels_mut();

    for y in 0..height {
        let block_y = y / BLOCK;
        let row = &mut pixels[y * width..(y + 1) * width];
        // Máscara y bloom de cada bloque horizontal de esta fila.
        for (block_x, chunk) in row.chunks_mut(BLOCK).enumerate() {
            let sample_x = (block_x * BLOCK + BLOCK / 2).min(width - 1);
            let sample_y = (block_y * BLOCK + BLOCK / 2).min(height - 1);
            let distance = x_term[sample_x] + y_term[sample_y]; // 0..65536
            let mask = 256u32.saturating_sub((vignette * distance.min(65536)) >> 16);
            let glow = bloom
                .as_ref()
                .map(|b| {
                    let sx = (sample_x / BLOOM_DIV).min(b.width - 1);
                    let sy = (sample_y / BLOOM_DIV).min(b.height - 1);
                    b.color[sy * b.width + sx]
                })
                .unwrap_or([0.0; 3]);
            let add = [
                (glow[0] * 255.0 * bloom_strength) as u32,
                (glow[1] * 255.0 * bloom_strength) as u32,
                (glow[2] * 255.0 * bloom_strength) as u32,
            ];
            for pixel in chunk.iter_mut() {
                let value = *pixel;
                let r = (lut[0][((value >> 16) & 0xFF) as usize] + add[0]).min(255);
                let g = (lut[1][((value >> 8) & 0xFF) as usize] + add[1]).min(255);
                let b = (lut[2][(value & 0xFF) as usize] + add[2]).min(255);
                *pixel = (((r * mask) >> 8) << 16) | (((g * mask) >> 8) << 8) | ((b * mask) >> 8);
            }
        }
    }
}

/// Anti-aliasing direccional selectivo (estilo FXAA) sobre un framebuffer ya
/// rasterizado.
///
/// El rasterizador 3D por software deja escalones duros en las siluetas y en
/// los bordes de kit. Esta pasada detecta los píxeles de borde por el contraste
/// de luminancia en la vecindad 3x3, elige la dirección del borde y mezcla el
/// píxel con el promedio de sus vecinos *a través* del borde. Los píxeles de
/// color plano no se tocan y los núcleos de líneas finas se conservan (si los
/// dos vecinos son iguales al centro no hay gradiente que mezclar), así que el
/// texto y las líneas de la cancha no se comen.
///
/// `strength` 0..1: 0 no toca nada, 0.5 es un buen compromiso para 1280x720.
/// Todo es aritmética entera: mismo framebuffer y misma fuerza dan exactamente
/// el mismo resultado.
pub fn apply_edge_aa(fb: &mut Framebuffer, strength: f32) {
    apply_edge_aa_in(fb, strength, None);
}

/// Igual que [`apply_edge_aa`] pero limitado a un rectángulo de pantalla
/// `(x0, y0, x1, y1)` inclusivo: AA selectivo sólo donde hay figuras 3D.
pub fn apply_edge_aa_in(
    fb: &mut Framebuffer,
    strength: f32,
    region: Option<(i32, i32, i32, i32)>,
) {
    let strength = if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let width = fb.width();
    let height = fb.height();
    if strength <= 0.0 || width < 3 || height < 3 {
        return;
    }
    // Región a procesar, recortada para que cada píxel tenga sus 4 vecinos.
    let (x0, x1, y0, y1) = match region {
        Some((xa, ya, xb, yb)) => (
            xa.max(1),
            xb.min(width as i32 - 2),
            ya.max(1),
            yb.min(height as i32 - 2),
        ),
        None => (1, width as i32 - 2, 1, height as i32 - 2),
    };
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    // Umbral de contraste: por debajo el borde no se nota y mezclar sólo
    // ensuciaría la textura.
    const THRESHOLD: i32 = 10;
    // Luminancia entera (pesos de BT.601 en punto fijo) de un píxel empaquetado.
    let luma = |pixel: u32| -> u8 {
        let r = ((pixel >> 16) & 0xFF) as u32;
        let g = ((pixel >> 8) & 0xFF) as u32;
        let b = (pixel & 0xFF) as u32;
        ((r * 54 + g * 183 + b * 19) >> 8) as u8
    };
    // Recíprocos en punto fijo: evita una división por píxel de borde.
    let mut reciprocal = [0u32; 256];
    for (value, slot) in reciprocal.iter_mut().enumerate().skip(1) {
        *slot = (1 << 16) / value as u32;
    }
    let weight = (strength * 16.0).round() as u32;
    // Tres filas rodantes: se lee siempre el cuadro original (las filas que
    // faltan procesar todavía no se tocaron) sin copiar el framebuffer entero.
    let source = fb.pixels();
    let row = |index: usize| index * width;
    let mut prev = source[row(y0 as usize - 1)..row(y0 as usize)].to_vec();
    let mut curr = source[row(y0 as usize)..row(y0 as usize + 1)].to_vec();
    let mut next = source[row(y0 as usize + 1)..row(y0 as usize + 2)].to_vec();
    let mut prev_luma: Vec<u8> = prev.iter().map(|pixel| luma(*pixel)).collect();
    let mut curr_luma: Vec<u8> = curr.iter().map(|pixel| luma(*pixel)).collect();
    let mut next_luma: Vec<u8> = next.iter().map(|pixel| luma(*pixel)).collect();
    let mut out = vec![0u32; width];
    // Mezcla entera de dos píxeles empaquetados (t en 0..=16, punto fijo).
    let mix = |a: u32, b: u32, t: u32| -> u32 {
        let channel = |shift: u32| -> u32 {
            let ca = (a >> shift) & 0xFF;
            let cb = (b >> shift) & 0xFF;
            (ca * (16 - t) + cb * t) >> 4
        };
        (channel(16) << 16) | (channel(8) << 8) | channel(0)
    };
    let pixels = fb.pixels_mut();
    for y in y0 as usize..=y1 as usize {
        out.copy_from_slice(&curr);
        for x in x0 as usize..=x1 as usize {
            let lc = curr_luma[x] as i32;
            let ln = prev_luma[x] as i32;
            let ls = next_luma[x] as i32;
            let lw = curr_luma[x - 1] as i32;
            let le = curr_luma[x + 1] as i32;
            let lmin = lc.min(ln).min(ls).min(lw).min(le);
            let lmax = lc.max(ln).max(ls).max(lw).max(le);
            if lmax - lmin < THRESHOLD {
                continue;
            }
            // El borde corre a lo largo del eje donde la luma casi no cambia:
            // se mezcla al otro lado.
            let (a, b, la, lb) = if (le - lw).abs() >= (ln - ls).abs() {
                (curr[x - 1], curr[x + 1], lw, le)
            } else {
                (prev[x], next[x], ln, ls)
            };
            let grad = (lb - la).abs();
            if grad < THRESHOLD {
                // Los dos vecinos son iguales: línea fina o zona plana, no se toca.
                continue;
            }
            // Peso de mezcla en punto fijo 0..16: cobertura fraccional estimada
            // por la asimetría del centro respecto de sus dos vecinos.
            let offset = ((2 * lc - la - lb).abs() as u32).min(grad as u32);
            let amount = ((offset * weight * reciprocal[grad as usize]) >> 16).min(16);
            if amount == 0 {
                continue;
            }
            let average = mix(a, b, 8);
            out[x] = mix(curr[x], average, amount);
        }
        pixels[row(y)..row(y + 1)].copy_from_slice(&out);
        // Rotar las filas rodantes y traer la siguiente del cuadro original.
        std::mem::swap(&mut prev, &mut curr);
        std::mem::swap(&mut curr, &mut next);
        std::mem::swap(&mut prev_luma, &mut curr_luma);
        std::mem::swap(&mut curr_luma, &mut next_luma);
        if y + 2 < height {
            next.copy_from_slice(&pixels[row(y + 2)..row(y + 3)]);
            for (slot, pixel) in next_luma.iter_mut().zip(next.iter()) {
                *slot = luma(*pixel);
            }
        }
    }
}
/// Prepara el bloom: muestrea a 1/8, umbraliza por luminancia y desenfoca.
fn build_bloom(fb: &Framebuffer, style: &PostStyle) -> Bloom {
    let width = fb.width();
    let height = fb.height();
    let sw = width.div_ceil(BLOOM_DIV).max(1);
    let sh = height.div_ceil(BLOOM_DIV).max(1);
    let threshold = style.bloom_threshold;
    let span = (1.0 - threshold).max(1e-3);
    let pixels = fb.pixels();
    let mut color = vec![[0.0f32; 3]; sw * sh];
    for sy in 0..sh {
        let y = (sy * BLOOM_DIV).min(height - 1);
        for sx in 0..sw {
            let x = (sx * BLOOM_DIV).min(width - 1);
            // Promedio de 2x2: suficiente para no perder un brillo chico.
            let mut acc = [0.0f32; 3];
            for (oy, ox) in [(0usize, 0usize), (0, 1), (1, 0), (1, 1)] {
                let px = (x + ox).min(width - 1);
                let py = (y + oy).min(height - 1);
                let value = pixels[py * width + px];
                acc[0] += ((value >> 16) & 0xFF) as f32;
                acc[1] += ((value >> 8) & 0xFF) as f32;
                acc[2] += (value & 0xFF) as f32;
            }
            for slot in acc.iter_mut() {
                *slot /= 4.0 * 255.0;
            }
            let l = luma(acc[0], acc[1], acc[2]);
            let excess = ((l - threshold) / span).clamp(0.0, 1.0);
            if excess > 0.0 {
                color[sy * sw + sx] = [acc[0] * excess, acc[1] * excess, acc[2] * excess];
            }
        }
    }
    let mut scratch = vec![[0.0f32; 3]; sw * sh];
    box_blur(&mut color, &mut scratch, sw, sh, 2);
    box_blur(&mut color, &mut scratch, sw, sh, 2);
    Bloom {
        color,
        width: sw,
        height: sh,
    }
}

/// Pasada de caja separable con radio `radius` sobre una imagen RGB chica.
///
/// `image` queda desenfocada y `scratch` se usa como buffer temporal (su
/// contenido final no importa). En vez de sumar la ventana entera por píxel,
/// se mantiene la suma deslizante: al avanzar un píxel se resta el que sale de
/// la ventana y se suma el que entra, así el costo es O(píxeles) sin importar
/// el radio (bloom casi gratis).
fn box_blur(
    image: &mut [[f32; 3]],
    scratch: &mut [[f32; 3]],
    width: usize,
    height: usize,
    radius: usize,
) {
    let radius = radius.min(width.max(height).saturating_sub(1) / 2);
    if radius == 0 || width == 0 || height == 0 {
        return;
    }
    // Horizontal: image -> scratch.
    for y in 0..height {
        let row = &image[y * width..(y + 1) * width];
        let out = &mut scratch[y * width..(y + 1) * width];
        // Ventana inicial del píxel 0: [0 ..= radius] recortada al ancho.
        let mut acc = [0.0f32; 3];
        let last = radius.min(width - 1);
        for item in &row[..=last] {
            acc[0] += item[0];
            acc[1] += item[1];
            acc[2] += item[2];
        }
        for x in 0..width {
            let from = x.saturating_sub(radius);
            let to = (x + radius).min(width - 1);
            let count = (to - from + 1) as f32;
            out[x] = [acc[0] / count, acc[1] / count, acc[2] / count];
            // Deslizar a x+1: sale `x - radius`, entra `x + 1 + radius`.
            if x >= radius {
                let old = row[x - radius];
                acc[0] -= old[0];
                acc[1] -= old[1];
                acc[2] -= old[2];
            }
            let entering = x + 1 + radius;
            if entering < width {
                let new = row[entering];
                acc[0] += new[0];
                acc[1] += new[1];
                acc[2] += new[2];
            }
        }
    }
    // Vertical: scratch -> image.
    for x in 0..width {
        let mut acc = [0.0f32; 3];
        let last = radius.min(height - 1);
        for row in 0..=last {
            let item = scratch[row * width + x];
            acc[0] += item[0];
            acc[1] += item[1];
            acc[2] += item[2];
        }
        for y in 0..height {
            let from = y.saturating_sub(radius);
            let to = (y + radius).min(height - 1);
            let count = (to - from + 1) as f32;
            image[y * width + x] = [acc[0] / count, acc[1] / count, acc[2] / count];
            if y >= radius {
                let old = scratch[(y - radius) * width + x];
                acc[0] -= old[0];
                acc[1] -= old[1];
                acc[2] -= old[2];
            }
            let entering = y + 1 + radius;
            if entering < height {
                let new = scratch[entering * width + x];
                acc[0] += new[0];
                acc[1] += new[1];
                acc[2] += new[2];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;

    /// Frame con un degradado y un bloque brillante, para ejercitar bloom y viñeta.
    fn test_frame(width: usize, height: usize) -> Framebuffer {
        let mut fb = Framebuffer::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let t = y as f32 / height.max(1) as f32;
                let color = Color::rgb(40, 120, 56).lerp(Color::rgb(80, 140, 96), t);
                fb.put_pixel(x as i32, y as i32, color);
            }
        }
        let cx = width as i32 / 2;
        let cy = height as i32 / 3;
        fb.fill_rect(cx - 2, cy - 2, 4, 4, Color::WHITE);
        fb
    }

    #[test]
    fn neutral_style_leaves_the_frame_untouched() {
        let original = test_frame(64, 36);
        let mut fb = original.clone();
        apply_post(&mut fb, &PostStyle::OFF);
        assert_eq!(fb.pixels(), original.pixels());
        assert!(PostStyle::OFF.is_neutral());
        // Un estilo cuyos parámetros equivalen al neutro tampoco pinta.
        let mut fb = original.clone();
        apply_post(
            &mut fb,
            &PostStyle {
                bloom: 0.0,
                bloom_threshold: 1.0,
                ..PostStyle::OFF
            },
        );
        assert_eq!(fb.pixels(), original.pixels());
    }

    #[test]
    fn vignette_darkens_corners_more_than_the_center() {
        let mut fb = Framebuffer::new(80, 45);
        fb.clear(Color::rgb(200, 200, 200));
        apply_post(
            &mut fb,
            &PostStyle {
                contrast: 1.0,
                saturation: 1.0,
                lift: 0.0,
                warmth: 0.0,
                vignette: 0.8,
                bloom: 0.0,
                bloom_threshold: 1.0,
            },
        );
        let center = fb.get_pixel(40, 22).unwrap();
        let corner = fb.get_pixel(0, 0).unwrap();
        assert!(center.r() > corner.r(), "{center:?} vs {corner:?}");
        assert!(center.r() >= 190, "el centro no debe oscurecerse de más");
        assert!(corner.r() < 90, "la esquina debe quedar notablemente más oscura");
    }

    #[test]
    fn grade_changes_color_and_is_deterministic() {
        let original = test_frame(64, 36);
        let mut warm = original.clone();
        apply_post(
            &mut warm,
            &PostStyle {
                warmth: 1.0,
                ..PostStyle::graded()
            },
        );
        assert_ne!(warm.pixels(), original.pixels());
        let mut again = original.clone();
        apply_post(
            &mut again,
            &PostStyle {
                warmth: 1.0,
                ..PostStyle::graded()
            },
        );
        assert_eq!(warm.pixels(), again.pixels(), "debe ser determinista");
        // El tinte cálido sube el rojo y baja el azul de un gris medio.
        let mut flat = Framebuffer::new(8, 8);
        flat.clear(Color::rgb(128, 128, 128));
        apply_post(
            &mut flat,
            &PostStyle {
                contrast: 1.0,
                saturation: 1.0,
                lift: 0.0,
                warmth: 1.0,
                vignette: 0.0,
                bloom: 0.0,
                bloom_threshold: 1.0,
            },
        );
        let pixel = flat.get_pixel(4, 4).unwrap();
        assert!(pixel.r() > pixel.b(), "{pixel:?}");
    }

    #[test]
    fn bloom_brightens_bright_areas_and_not_dark_ones() {
        let mut fb = Framebuffer::new(128, 72);
        fb.clear(Color::rgb(8, 16, 12));
        fb.fill_rect(56, 30, 16, 12, Color::WHITE);
        let before = fb.clone();
        apply_post(
            &mut fb,
            &PostStyle {
                contrast: 1.0,
                saturation: 1.0,
                lift: 0.0,
                warmth: 0.0,
                vignette: 0.0,
                bloom: 0.7,
                bloom_threshold: 0.5,
            },
        );
        let inside = fb.get_pixel(63, 36).unwrap();
        let around = fb.get_pixel(50, 36).unwrap();
        let far = fb.get_pixel(1, 1).unwrap();
        assert!(inside.r() >= 250, "el núcleo sigue brillante: {inside:?}");
        assert!(
            around.r() > before.get_pixel(50, 36).unwrap().r(),
            "el halo debe iluminar alrededor: {around:?}"
        );
        assert!(
            far.r() <= before.get_pixel(1, 1).unwrap().r() + 2,
            "lejos del brillo casi no debe cambiar: {far:?}"
        );
    }

    #[test]
    fn edge_aa_smooths_hard_edges_but_keeps_flat_areas() {
        // Borde vertical duro entre dos mitades planas.
        let mut fb = Framebuffer::new(16, 8);
        fb.clear(Color::rgb(20, 20, 20));
        fb.fill_rect(8, 0, 8, 8, Color::rgb(220, 220, 220));
        let original = fb.clone();
        apply_edge_aa(&mut fb, 0.6);
        // Lejos del borde no cambia nada.
        assert_eq!(fb.get_pixel(2, 4).unwrap(), original.get_pixel(2, 4).unwrap());
        assert_eq!(
            fb.get_pixel(13, 4).unwrap(),
            original.get_pixel(13, 4).unwrap()
        );
        // Justo en el borde aparece un tono intermedio en ambos lados.
        let left = fb.get_pixel(8, 4).unwrap();
        let right = fb.get_pixel(7, 4).unwrap();
        assert!(
            left.r() > 20 && left.r() < 220,
            "el lado claro no se suavizó: {left:?}"
        );
        assert!(
            right.r() > 20 && right.r() < 220,
            "el lado oscuro no se suavizó: {right:?}"
        );
        assert!(left.r() > right.r(), "{left:?} {right:?}");
    }

    #[test]
    fn edge_aa_preserves_thin_lines_and_is_deterministic() {
        // Una línea de 1 píxel sobre fondo plano: sus vecinos son iguales al
        // fondo, así que el núcleo no se diluye.
        let mut fb = Framebuffer::new(16, 8);
        fb.clear(Color::rgb(30, 30, 30));
        for y in 0..8 {
            fb.put_pixel(8, y, Color::rgb(240, 240, 240));
        }
        let line_before = fb.get_pixel(8, 4).unwrap();
        let mut once = fb.clone();
        apply_edge_aa(&mut once, 0.8);
        assert_eq!(once.get_pixel(8, 4).unwrap(), line_before);
        // Determinista y sin cambios con fuerza cero.
        let mut twice = fb.clone();
        apply_edge_aa(&mut twice, 0.8);
        assert_eq!(once.pixels(), twice.pixels());
        let mut off = fb.clone();
        apply_edge_aa(&mut off, 0.0);
        assert_eq!(off.pixels(), fb.pixels());
        // Tamaños chicos no rompen.
        for (w, h) in [(1, 1), (2, 2), (3, 3), (5, 4)] {
            let mut tiny = Framebuffer::new(w, h);
            apply_edge_aa(&mut tiny, 1.0);
            assert_eq!((tiny.width(), tiny.height()), (w, h));
        }
    }

    #[test]
    fn edge_aa_region_leaves_the_rest_of_the_frame_untouched() {
        let mut fb = Framebuffer::new(32, 16);
        fb.clear(Color::rgb(20, 20, 20));
        fb.fill_rect(16, 0, 16, 16, Color::rgb(220, 220, 220));
        let original = fb.clone();
        // La zona pedida cubre el borde: ahí sí se suaviza.
        apply_edge_aa_in(&mut fb, 0.6, Some((10, 2, 22, 12)));
        assert_ne!(fb.get_pixel(16, 6).unwrap(), original.get_pixel(16, 6).unwrap());
        // Fuera de la zona (misma columna de borde pero otra fila) no se toca.
        assert_eq!(fb.get_pixel(16, 0).unwrap(), original.get_pixel(16, 0).unwrap());
        assert_eq!(fb.get_pixel(16, 15).unwrap(), original.get_pixel(16, 15).unwrap());
        assert_eq!(fb.get_pixel(4, 6).unwrap(), original.get_pixel(4, 6).unwrap());
        // Zona vacía o fuera del cuadro: no cambia nada ni rompe.
        let mut untouched = original.clone();
        apply_edge_aa_in(&mut untouched, 1.0, Some((0, 0, 0, 0)));
        apply_edge_aa_in(&mut untouched, 1.0, Some((-50, -50, -10, -10)));
        apply_edge_aa_in(&mut untouched, 1.0, Some((31, 15, 31, 15)));
        assert_eq!(untouched.pixels(), original.pixels());
    }

    #[test]
    fn tiny_framebuffers_and_odd_styles_do_not_panic() {
        for (w, h) in [(1, 1), (2, 2), (3, 5), (4, 4), (8, 8), (33, 17)] {
            let mut fb = Framebuffer::new(w, h);
            apply_post(&mut fb, &PostStyle::default());
            apply_post(
                &mut fb,
                &PostStyle {
                    contrast: f32::NAN,
                    saturation: f32::INFINITY,
                    lift: f32::NAN,
                    warmth: f32::NEG_INFINITY,
                    vignette: 9.0,
                    bloom: 9.0,
                    bloom_threshold: -3.0,
                },
            );
            assert_eq!(fb.width(), w);
            assert_eq!(fb.height(), h);
        }
        // Estilo saneado: todo dentro de rango.
        let sane = PostStyle {
            contrast: f32::NAN,
            saturation: 50.0,
            lift: 5.0,
            warmth: f32::INFINITY,
            vignette: -1.0,
            bloom: 2.0,
            bloom_threshold: 7.0,
        }
        .sane();
        assert_eq!(sane.contrast, 1.0);
        assert_eq!(sane.saturation, 3.0);
        assert_eq!(sane.lift, 0.2);
        assert_eq!(sane.warmth, 0.0);
        assert_eq!(sane.vignette, 0.0);
        assert_eq!(sane.bloom, 1.0);
        assert_eq!(sane.bloom_threshold, 1.0);
    }
}
