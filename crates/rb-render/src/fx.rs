//! Efectos visuales de la escena: superficie mojada, rastro del balón,
//! polvillo de césped y neblina de profundidad.
//!
//! Todo es determinista y puro respecto del framebuffer: las posiciones
//! pseudoaleatorias salen de un hash estable de la semilla y del índice, nunca
//! de un RNG con estado. Así el mismo estilo y el mismo tiempo producen
//! exactamente el mismo cuadro, y el orden de dibujo no altera el resultado.
//!
//! Estos efectos se dibujan **encima** del césped ya pintado y se mezclan con
//! lo que hay debajo (no reemplazan píxeles), para que la cancha conserve sus
//! franjas y sus marcas.

use std::f32::consts::{PI, TAU};

use rb_core::math::Vec2;

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::pitch::{
    corner_flags, Camera, Vec3, GOAL_NET_DEPTH, GOAL_POST_HEIGHT,
};
use crate::raster3d::Lighting;

// ---------------------------------------------------------------------------
// Determinismo
// ---------------------------------------------------------------------------

/// Mezclador entero determinista (finalizador tipo MurmurHash3).
fn mix32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    x = x.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 16;
    x
}

/// Valor pseudoaleatorio estable en `[0, 1)` para la celda `(a, b, c)`.
fn hash_unit(seed: u32, a: u32, b: u32, c: u32) -> f32 {
    let h = mix32(seed ^ mix32(a) ^ mix32(b.rotate_left(11)) ^ mix32(c.rotate_left(22)));
    (h >> 8) as f32 / 16_777_216.0
}

/// Acota a `0..1`; un valor no finito cae en `fallback`.
fn unit_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

/// Devuelve `value` si es finito; si no, `fallback`.
fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

fn viewport(fb: &Framebuffer) -> (u32, u32) {
    (fb.width() as u32, fb.height() as u32)
}

/// Disco relleno semitransparente (sin primitiva propia: mezcla píxel a píxel).
fn blend_disc(fb: &mut Framebuffer, cx: i32, cy: i32, radius: i32, color: Color, alpha: f32) {
    let radius = radius.max(0);
    if alpha.is_nan() || alpha <= 0.0 {
        return;
    }
    let alpha = alpha.clamp(0.0, 1.0);
    let r2 = radius * radius;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= r2 {
                fb.blend_pixel(cx + dx, cy + dy, color, alpha);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Superficie mojada
// ---------------------------------------------------------------------------

/// Tinte del césped empapado: más oscuro y más saturado que el seco.
const WET_GRASS_TINT: Color = Color::rgb(16, 76, 52);
/// Color del agua de los charcos (reflejo del cielo nocturno).
const PUDDLE_WATER: Color = Color::rgb(52, 76, 96);
/// Brillo interior de la lámina de agua.
const PUDDLE_SHEEN: Color = Color::rgb(150, 180, 206);
/// Brillo del borde de un charco.
const PUDDLE_RIM: Color = Color::rgb(196, 218, 236);
/// Color de los destellos especulares sobre el césped mojado.
const WET_GLINT: Color = Color::rgb(160, 192, 216);
/// Tinte del césped soleado: amarillo cálido de tarde.
const WARM_GRASS_TINT: Color = Color::rgb(206, 182, 104);
/// Tinte del césped con frío: azul grisáceo de lluvia.
const COLD_GRASS_TINT: Color = Color::rgb(74, 104, 132);

/// Estilo de superficie del césped.
///
/// Con `wetness = 0` (el valor por defecto) no dibuja nada: la cancha queda
/// exactamente como la pinta [`crate::pitch::draw_pitch_field`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceStyle {
    /// Humedad del césped: 0 = seco, 1 = encharcado.
    pub wetness: f32,
    /// Cantidad máxima de charcos deterministas.
    pub puddles: u8,
    /// Semilla del patrón de charcos y destellos.
    pub seed: u32,
    /// Fuerza del brillo especular (1 = normal; la lluvia lo sube).
    pub specular: f32,
    /// Calidez del césped en `-1..1`: positivo cálido (sol), negativo frío.
    pub warmth: f32,
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        Self {
            wetness: 0.0,
            puddles: 9,
            seed: 0x5EED_2017,
            specular: 1.0,
            warmth: 0.0,
        }
    }
}

impl SurfaceStyle {
    /// Superficie con la humedad indicada (se acota a `0..1`).
    pub fn wet(wetness: f32) -> Self {
        Self {
            wetness: unit_or(wetness, 0.0),
            ..Default::default()
        }
    }

    pub fn with_seed(mut self, seed: u32) -> Self {
        self.seed = seed;
        self
    }

    pub fn with_puddles(mut self, puddles: u8) -> Self {
        self.puddles = puddles;
        self
    }

    /// Ajusta la fuerza del brillo especular (0 = mate, >1 = marcado).
    pub fn with_specular(mut self, specular: f32) -> Self {
        self.specular = if specular.is_finite() {
            specular.clamp(0.0, 4.0)
        } else {
            1.0
        };
        self
    }

    /// Ajusta la calidez del césped (`-1` frío, `1` cálido).
    pub fn with_warmth(mut self, warmth: f32) -> Self {
        self.warmth = if warmth.is_finite() {
            warmth.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// Humedad efectiva: acotada y tolerante a `NaN`.
    pub fn wetness(&self) -> f32 {
        unit_or(self.wetness, 0.0)
    }

    /// Fuerza especular efectiva: acotada y tolerante a `NaN`.
    pub fn specular(&self) -> f32 {
        if self.specular.is_finite() {
            self.specular.clamp(0.0, 4.0)
        } else {
            1.0
        }
    }

    /// Calidez efectiva, acotada y tolerante a `NaN`.
    pub fn warmth(&self) -> f32 {
        if self.warmth.is_finite() {
            self.warmth.clamp(-1.0, 1.0)
        } else {
            0.0
        }
    }

    /// Color del césped con la humedad aplicada.
    pub fn grass_color(&self, base: Color) -> Color {
        let wet = base.lerp(WET_GRASS_TINT, self.wetness() * 0.35);
        let warmth = self.warmth();
        if warmth.abs() <= 0.001 {
            wet
        } else if warmth > 0.0 {
            wet.lerp(WARM_GRASS_TINT, warmth * 0.32)
        } else {
            wet.lerp(COLD_GRASS_TINT, -warmth * 0.32)
        }
    }
}

/// Charco determinista de la cancha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Puddle {
    /// Centro en metros del plano del césped.
    pub center: Vec2,
    /// Radio mayor en metros.
    pub radius: f32,
    /// Fase del contorno irregular, en radianes.
    pub phase: f32,
}

/// Disposición determinista de los charcos.
///
/// Los centros quedan dentro de la cancha con margen para el radio, así el
/// charco entero cae sobre el césped. El orden es estable y no depende de la
/// cámara. Con humedad (casi) nula devuelve una lista vacía.
pub fn puddle_layout(style: &SurfaceStyle) -> Vec<Puddle> {
    puddle_layout_in(style, rb_core::geometry::PitchGeometry::STANDARD)
}

/// Igual que [`puddle_layout`] sobre la cancha efectiva `pitch`: los charcos
/// quedan sobre el césped que realmente se dibuja (en 4v4, el reducido).
pub fn puddle_layout_in(
    style: &SurfaceStyle,
    pitch: rb_core::geometry::PitchGeometry,
) -> Vec<Puddle> {
    let wetness = style.wetness();
    if wetness <= 0.02 || style.puddles == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(style.puddles as usize);
    for i in 0..style.puddles as u32 {
        let hx = hash_unit(style.seed, i, 11, 3);
        let hy = hash_unit(style.seed, i, 23, 5);
        let hr = hash_unit(style.seed, i, 37, 7);
        let hp = hash_unit(style.seed, i, 41, 9);
        let radius = (1.4 + hr * 3.4) * (0.45 + 0.55 * wetness);
        let x = radius + hx * (pitch.length - 2.0 * radius).max(0.0);
        let y = radius + hy * (pitch.width - 2.0 * radius).max(0.0);
        out.push(Puddle {
            center: Vec2::new(x, y),
            radius,
            phase: hp * TAU,
        });
    }
    out
}

/// Dibuja el brillo de superficie mojada sobre el césped ya pintado.
///
/// Capas: reflejo de la tribuna lejana junto a la línea de banda, charcos con
/// borde iluminado y destellos especulares. Todo mezclado con lo que hay
/// debajo, así que las franjas y las marcas siguen leyéndose.
pub fn draw_wet_sheen(fb: &mut Framebuffer, camera: &Camera, style: &SurfaceStyle) {
    let wetness = style.wetness();
    if wetness <= 0.01 {
        return;
    }
    let vp = viewport(fb);
    draw_far_reflection(fb, camera, vp, wetness);
    for puddle in puddle_layout_in(style, camera.pitch) {
        draw_puddle(fb, camera, vp, puddle, wetness);
    }
    draw_structure_reflections(fb, camera, style);
    draw_glints(fb, camera, vp, wetness, style.seed, style.specular());
}

/// Reflejos de las estructuras del campo (arcos, red y banderines) sobre el
/// césped húmedo y los charcos.
///
/// Cada punto de la estructura se refleja respecto del plano del césped
/// (`z -> -z`) y se proyecta con la misma cámara: el reflejo cae exactamente
/// debajo del objeto, se estira con la perspectiva y se desvanece con la
/// altura reflejada. Sobre un charco el reflejo se refuerza (el agua es un
/// espejo); sobre césped sólo húmedo queda una insinuación.
pub fn draw_structure_reflections(fb: &mut Framebuffer, camera: &Camera, style: &SurfaceStyle) {
    let wetness = style.wetness();
    if wetness <= 0.15 {
        return;
    }
    let vp = viewport(fb);
    // Contornos de charco: se calculan una vez y se reusan por cada reflejo.
    let puddles: Vec<Vec<(i32, i32)>> = puddle_layout_in(style, camera.pitch)
        .iter()
        .filter_map(|puddle| {
            puddle_polygon(
                camera,
                vp,
                puddle.center,
                puddle.radius,
                puddle.phase,
                1.0,
                Vec2::ZERO,
            )
        })
        .collect();
    let inside_puddle =
        |x: i32, y: i32| puddles.iter().any(|poly| point_in_polygon((x, y), poly));

    let post_color = Color::rgb(226, 234, 228);
    let net_color = Color::rgb(188, 202, 196);
    let pitch = camera.pitch;
    for (line_x, inward) in [(0.0f32, 1.0f32), (pitch.length, -1.0)] {
        let y0 = (pitch.width - pitch.goal_width) * 0.5;
        let y1 = (pitch.width + pitch.goal_width) * 0.5;
        // Postes y travesaño.
        for y in [y0, y1] {
            reflect_segment(
                fb,
                camera,
                vp,
                Vec3::new(line_x, y, 0.0),
                Vec3::new(line_x, y, GOAL_POST_HEIGHT),
                post_color,
                wetness,
                &inside_puddle,
            );
        }
        reflect_segment(
            fb,
            camera,
            vp,
            Vec3::new(line_x, y0, GOAL_POST_HEIGHT),
            Vec3::new(line_x, y1, GOAL_POST_HEIGHT),
            post_color,
            wetness,
            &inside_puddle,
        );
        // Red: verticales del fondo y una horizontal, más tenues.
        for k in 1..6 {
            let t = k as f32 / 6.0;
            let y = y0 + (y1 - y0) * t;
            reflect_segment(
                fb,
                camera,
                vp,
                Vec3::new(line_x + inward * GOAL_NET_DEPTH, y, 0.0),
                Vec3::new(line_x + inward * GOAL_NET_DEPTH, y, GOAL_POST_HEIGHT - 0.44),
                net_color,
                wetness * 0.75,
                &inside_puddle,
            );
        }
    }
    // Banderines de córner: palo y triángulo de tela.
    for flag in corner_flags() {
        reflect_segment(
            fb,
            camera,
            vp,
            flag.base,
            flag.pole_top,
            Color::rgb(232, 232, 224),
            wetness * 0.9,
            &inside_puddle,
        );
        for edge in 0..3 {
            reflect_segment(
                fb,
                camera,
                vp,
                flag.cloth[edge],
                flag.cloth[(edge + 1) % 3],
                Color::rgb(230, 198, 52),
                wetness * 0.8,
                &inside_puddle,
            );
        }
    }
}

/// Refleja un segmento del mundo respecto del césped y lo dibuja partido en
/// tramos, con más intensidad donde cae sobre un charco.
#[allow(clippy::too_many_arguments)]
fn reflect_segment(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    base: Vec3,
    top: Vec3,
    color: Color,
    wetness: f32,
    inside_puddle: &impl Fn(i32, i32) -> bool,
) {
    // El plano del césped es z = 0: reflejar es negar la altura.
    let Some(a) = camera.project_point(Vec3::new(base.x, base.y, -base.z), vp) else {
        return;
    };
    let Some(b) = camera.project_point(Vec3::new(top.x, top.y, -top.z), vp) else {
        return;
    };
    if !a.x.is_finite() || !a.y.is_finite() || !b.x.is_finite() || !b.y.is_finite() {
        return;
    }
    let length = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
    let steps = (length / 6.0).clamp(1.0, 8.0) as usize;
    for step in 0..steps {
        let t0 = step as f32 / steps as f32;
        let t1 = (step + 1) as f32 / steps as f32;
        let x0 = a.x + (b.x - a.x) * t0;
        let y0 = a.y + (b.y - a.y) * t0;
        let x1 = a.x + (b.x - a.x) * t1;
        let y1 = a.y + (b.y - a.y) * t1;
        let mid_x = ((x0 + x1) * 0.5) as i32;
        let mid_y = ((y0 + y1) * 0.5) as i32;
        let on_puddle = inside_puddle(mid_x, mid_y);
        // El reflejo pierde fuerza a medida que se aleja del punto de apoyo.
        let height_fade = 1.0 - (t0 + t1) * 0.5 * 0.55;
        let alpha = wetness * if on_puddle { 0.32 } else { 0.10 } * height_fade;
        if alpha < 0.01 {
            continue;
        }
        fb.blend_line_aa(x0, y0, x1, y1, color, alpha);
    }
}

/// Punto dentro de un polígono (ray casting): para recortar reflejos a charcos.
fn point_in_polygon(point: (i32, i32), polygon: &[(i32, i32)]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let (px, py) = (point.0 as f32 + 0.5, point.1 as f32 + 0.5);
    let mut inside = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let (xi, yi) = (polygon[i].0 as f32, polygon[i].1 as f32);
        let (xj, yj) = (polygon[j].0 as f32, polygon[j].1 as f32);
        if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Reflejo de la tribuna/césped lejano: banda que se oscurece hacia el
/// espectador.
///
/// Es apenas un tinte azulado que separa la línea de banda lejana del césped;
/// demasiado contraste y se lee como una mancha gris sobre la cancha.
fn draw_far_reflection(fb: &mut Framebuffer, camera: &Camera, vp: (u32, u32), wetness: f32) {
    let pitch = camera.pitch;
    let Some(far_mid) = camera.project(Vec2::new(pitch.length * 0.5, pitch.width), vp) else {
        return;
    };
    let Some(left) = camera.project(Vec2::new(0.0, pitch.width), vp) else {
        return;
    };
    let Some(right) = camera.project(Vec2::new(pitch.length, pitch.width), vp) else {
        return;
    };
    let base = far_mid.y.round() as i32;
    let x0 = left.x.min(right.x).round() as i32;
    let x1 = left.x.max(right.x).round() as i32;
    if x1 <= x0 {
        return;
    }
    let band = ((fb.height() as f32) * 0.05).round() as i32;
    // Reflejo oscuro del techo de tribuna: se apaga rápido hacia la cámara.
    for d in 0..band {
        let t = d as f32 / band.max(1) as f32;
        let alpha = (1.0 - t) * (1.0 - t) * 0.12 * wetness;
        fb.blend_rect(x0, base + d, x1 - x0, 1, Color::rgb(24, 34, 44), alpha);
    }
}

/// Contorno proyectado de un charco, o `None` si no es visible.
///
/// `scale` encoge el contorno (para la capa de brillo interior) y `offset`
/// corre el centro en metros.
pub(crate) fn puddle_polygon(
    camera: &Camera,
    vp: (u32, u32),
    center: Vec2,
    radius: f32,
    phase: f32,
    scale: f32,
    offset: Vec2,
) -> Option<Vec<(i32, i32)>> {
    const STEPS: usize = 16;
    let mut poly: Vec<(i32, i32)> = Vec::with_capacity(STEPS);
    for i in 0..STEPS {
        let angle = TAU * i as f32 / STEPS as f32;
        // Contorno irregular pero estable: dos armónicos con la fase del charco.
        let wobble =
            1.0 + 0.22 * (angle * 3.0 + phase).sin() + 0.10 * (angle * 5.0 - phase * 1.7).sin();
        let local = Vec2::new(
            angle.cos() * radius * scale * wobble,
            angle.sin() * radius * 0.62 * scale * wobble,
        );
        let world = center + offset + local;
        let p = camera.project(world, vp)?;
        if !p.x.is_finite() || !p.y.is_finite() {
            return None;
        }
        poly.push((p.x.round() as i32, p.y.round() as i32));
    }
    Some(poly)
}

fn draw_puddle(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    puddle: Puddle,
    wetness: f32,
) {
    let Some(poly) = puddle_polygon(
        camera,
        vp,
        puddle.center,
        puddle.radius,
        puddle.phase,
        1.0,
        Vec2::ZERO,
    ) else {
        return; // charco fuera de cámara: no se dibuja parcial
    };

    // Cuerpo del agua por anillos concéntricos: el borde se desvanece en vez
    // de cortar en seco contra el césped.
    let body_alpha = 0.07 + 0.13 * wetness;
    for ring in 0..4 {
        let scale = 1.0 - ring as f32 * 0.17;
        let phase = puddle.phase + ring as f32 * 0.7;
        if let Some(layer) = puddle_polygon(
            camera,
            vp,
            puddle.center,
            puddle.radius,
            phase,
            scale,
            Vec2::ZERO,
        ) {
            fb.blend_polygon(
                &layer,
                PUDDLE_WATER,
                body_alpha * (0.6 + ring as f32 * 0.35),
            );
        }
    }

    // Brillo interior: la lámina refleja el cielo en su mitad lejana.
    if let Some(sheen) = puddle_polygon(
        camera,
        vp,
        puddle.center,
        puddle.radius,
        puddle.phase + 1.3,
        0.48,
        Vec2::new(0.0, puddle.radius * 0.20),
    ) {
        fb.blend_polygon(&sheen, PUDDLE_SHEEN, 0.06 + 0.10 * wetness);
    }
    if let Some(glint) = puddle_polygon(
        camera,
        vp,
        puddle.center,
        puddle.radius,
        puddle.phase + 2.1,
        0.24,
        Vec2::new(0.0, puddle.radius * 0.26),
    ) {
        fb.blend_polygon(&glint, PUDDLE_SHEEN, 0.10 + 0.14 * wetness);
    }

    // Borde cercano iluminado: da la sensación de lámina de agua.
    let mut nearest = 0;
    for (i, p) in poly.iter().enumerate() {
        if p.1 > poly[nearest].1 {
            nearest = i;
        }
    }
    let prev = poly[(nearest + poly.len() - 1) % poly.len()];
    let next = poly[(nearest + 1) % poly.len()];
    let rim_alpha = 0.18 + 0.28 * wetness;
    fb.blend_line(
        prev.0,
        prev.1,
        poly[nearest].0,
        poly[nearest].1,
        PUDDLE_RIM,
        rim_alpha,
    );
    fb.blend_line(
        poly[nearest].0,
        poly[nearest].1,
        next.0,
        next.1,
        PUDDLE_RIM,
        rim_alpha,
    );
}

/// Destellos largos y finos a lo largo de la cancha (reflejo especular).
fn draw_glints(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    wetness: f32,
    seed: u32,
    specular: f32,
) {
    let count = (8.0 + 20.0 * wetness) as u32;
    let pitch = camera.pitch;
    for i in 0..count {
        let x0 = hash_unit(seed, i, 101, 1) * pitch.length;
        let y = hash_unit(seed, i, 103, 2) * pitch.width;
        let len = 1.2 + hash_unit(seed, i, 107, 3) * 3.6;
        let x1 = (x0 + len).min(pitch.length);
        let Some(((sx0, sy0), (sx1, sy1))) =
            camera.project_segment(Vec2::new(x0, y), Vec2::new(x1, y), vp)
        else {
            continue;
        };
        let tint = 0.4 + 0.6 * hash_unit(seed, i, 109, 4);
        let alpha = ((0.05 + 0.10 * wetness) * tint * specular).min(1.0);
        fb.blend_line(
            sx0.round() as i32,
            sy0.round() as i32,
            sx1.round() as i32,
            sy1.round() as i32,
            WET_GLINT,
            alpha,
        );
    }
}

/// Neblina de profundidad sobre el borde lejano de la cancha.
///
/// Separa el césped de la tribuna con una banda que se desvanece hacia el
/// espectador. `strength` va de 0 (nada) a 1 (máximo); valores no finitos o
/// negativos no dibujan.
pub fn draw_aerial_haze(fb: &mut Framebuffer, camera: &Camera, strength: f32) {
    let strength = unit_or(strength, 0.0);
    if strength <= 0.0 {
        return;
    }
    let vp = viewport(fb);
    let pitch = camera.pitch;
    let Some(far) = camera.project(Vec2::new(pitch.length * 0.5, pitch.width), vp) else {
        return;
    };
    let base = far.y.round() as i32;
    let band = ((fb.height() as f32) * 0.10).round() as i32;
    for d in 0..band {
        let t = d as f32 / band.max(1) as f32;
        let alpha = (1.0 - t) * (1.0 - t) * strength;
        // Dithering: la bruma es un degradado muy tenue sobre el césped.
        fb.blend_row_dithered(base + d, Color::rgb(76, 98, 124), alpha);
    }
}

// ---------------------------------------------------------------------------
// Sombras proyectadas
// ---------------------------------------------------------------------------

/// Sombra blanda y coherente de una figura parada en el césped.
///
/// La sombra se estira desde los pies en la dirección opuesta a la luz del
/// estadio (la misma [`Lighting`] que sombrea las mallas 3D), con la longitud
/// que corresponde a la altura del objeto. Se dibuja como varias elipses
/// alineadas con el segmento proyectado, cada una más ancha y tenue: el
/// resultado es una penumbra continua en vez de un óvalo duro desconectado de
/// los pies.
///
/// `position` es el punto de apoyo en el mundo, `height` la altura del objeto
/// sobre el césped (metros) y `radius` su radio aproximado (metros).
pub fn draw_projected_shadow(
    fb: &mut Framebuffer,
    camera: &Camera,
    position: Vec2,
    height: f32,
    radius: f32,
    lighting: &Lighting,
) {
    let vp = viewport(fb);
    let Some(ground) = camera.project(position, vp) else {
        return;
    };
    if !ground.x.is_finite() || !ground.y.is_finite() {
        return;
    }
    let height = if height.is_finite() {
        height.max(0.0)
    } else {
        0.0
    };
    let radius = if radius.is_finite() {
        radius.max(0.05)
    } else {
        0.3
    };
    // La sombra cae del lado opuesto a la fuente de luz, sobre el plano del
    // césped.
    let light = Vec2::new(lighting.direction.x, lighting.direction.y);
    let shadow_dir = light.normalized_or(Vec2::new(0.0, 1.0)) * -1.0;
    let length = lighting.shadow_length(height);
    let tip = position + shadow_dir * length;
    let (tip_x, tip_y) = match camera.project(tip, vp) {
        Some(p) if p.x.is_finite() && p.y.is_finite() => (p.x, p.y),
        _ => (ground.x, ground.y),
    };

    let scale = ground.scale.max(0.5);
    let base_rx = (radius * scale).max(1.0);
    // Un objeto alto proyecta una sombra más larga y más tenue: la penumbra
    // gana ancho con la altura y el núcleo pierde fuerza.
    let softness = (height / (height + 1.0)).clamp(0.0, 1.0);
    // Descarte fuera de pantalla antes de tocar píxeles: el rectángulo que
    // cubre todas las capas se calcula primero.
    let contact_rx = base_rx.round().max(1.0) as i32;
    let ground_x = ground.x.round() as i32;
    let ground_y = ground.y.round() as i32;
    let max_rx = (base_rx * 1.77).round() as i32 + 2;
    let (tip_px, tip_py) = (tip_x.round() as i32, tip_y.round() as i32);
    let min_x = ground_x.min(tip_px) - max_rx;
    let max_x = ground_x.max(tip_px) + max_rx;
    let min_y = ground_y.min(tip_py) - max_rx;
    let max_y = ground_y.max(tip_py) + max_rx;
    if max_x < 0 || max_y < 0 || min_x >= fb.width() as i32 || min_y >= fb.height() as i32 {
        return;
    }
    let layers = 6;
    for layer in 0..layers {
        let t = layer as f32 / (layers - 1).max(1) as f32;
        let cx = ground.x + (tip_x - ground.x) * t * 0.9;
        let cy = ground.y + (tip_y - ground.y) * t * 0.9;
        // Se ensancha y se aclara a medida que se aleja de los pies.
        let rx = (base_rx * (0.62 + 0.9 * t + 0.25 * softness * t)).round() as i32;
        let ry = ((rx as f32) * (0.34 + 0.12 * t)).round().max(1.0) as i32;
        let alpha = 0.20 * (1.0 - t * 0.55) * (1.0 - 0.35 * softness);
        fb.blend_ellipse(
            cx.round() as i32,
            cy.round() as i32,
            rx.max(1),
            ry,
            SHADOW_GROUND,
            alpha,
        );
    }
    // Núcleo de contacto: pegado a los pies, más oscuro cuanto más apoyado
    // está el objeto.
    let contact_ry = ((base_rx * 0.42).round() as i32).max(1);
    fb.blend_ellipse(
        ground_x,
        ground_y,
        contact_rx,
        contact_ry,
        SHADOW_GROUND,
        0.30 * (1.0 - 0.45 * softness),
    );
}

/// Opacidad de la sombra de contacto según la altura del objeto (metros).
///
/// A ras del suelo la sombra es plena; a medida que el balón o los botines
/// suben, la penumbra se aclara de forma inversa a la altura. Es una hipérbola
/// (no un corte lineal) para que el cambio se sienta natural en todo el rango:
/// 1.0 abajo, ~0.36 a un metro y ~0.18 a dos metros y medio.
pub fn contact_shadow_opacity(height: f32) -> f32 {
    let height = if height.is_finite() {
        height.max(0.0)
    } else {
        0.0
    };
    1.0 / (1.0 + height * 1.8)
}

/// Sombra de contacto compacta bajo los botines o el balón.
///
/// Dos elipses (penumbra ancha + núcleo) pegadas al punto de apoyo, con la
/// opacidad inversa a `height`. Cuesta cuatro blends por objeto: está pensada
/// para dibujarse todos los cuadros con decenas de figuras.
pub fn draw_ground_contact_shadow(
    fb: &mut Framebuffer,
    camera: &Camera,
    position: Vec2,
    radius: f32,
    height: f32,
) {
    if !position.is_finite() {
        return;
    }
    let vp = viewport(fb);
    let Some(ground) = camera.project(position, vp) else {
        return;
    };
    if !ground.x.is_finite() || !ground.y.is_finite() {
        return;
    }
    let opacity = contact_shadow_opacity(height);
    if opacity <= 0.02 {
        return;
    }
    let cx = ground.x.round() as i32;
    let cy = ground.y.round() as i32;
    let scale = ground.scale.max(0.2);
    let radius = if radius.is_finite() {
        radius.clamp(0.02, 3.0)
    } else {
        0.3
    };
    let rx = (radius * scale).clamp(1.0, 240.0);
    let ry = (rx * 0.42).max(1.0);
    // Penumbra: ancha y tenue; el ancho crece con la altura (más difusa).
    let spread = 1.0 + (1.0 - opacity) * 0.8;
    // Descarte fuera de pantalla: si la penumbra no toca el framebuffer no se
    // rasteriza nada.
    let extent_x = (rx * 1.8 * spread).round() as i32 + 1;
    let extent_y = (ry * 1.8 * spread).round() as i32 + 1;
    if cx + extent_x < 0
        || cy + extent_y < 0
        || cx - extent_x >= fb.width() as i32
        || cy - extent_y >= fb.height() as i32
    {
        return;
    }
    // Penumbra, núcleo y núcleo duro: tres elipses concéntricas.
    fb.blend_ellipse(
        cx,
        cy,
        ((rx * 1.8 * spread).round() as i32).max(1),
        ((ry * 1.8 * spread).round() as i32).max(1),
        SHADOW_GROUND,
        0.10 * opacity,
    );
    // Núcleo de contacto: pegado al apoyo y más oscuro.
    fb.blend_ellipse(
        cx,
        cy,
        rx.round().max(1.0) as i32,
        ry.round().max(1.0) as i32,
        SHADOW_GROUND,
        0.32 * opacity,
    );
    // Núcleo duro bajo el botín: apenas más chico y bien oscuro, para que el
    // pie se lea apoyado en vez de flotando sobre una mancha difusa.
    fb.blend_ellipse(
        cx,
        cy,
        ((rx * 0.58).round() as i32).max(1),
        ((ry * 0.78).round() as i32).max(1),
        SHADOW_GROUND,
        0.20 * opacity,
    );
}

/// Reflejo tenue de una figura sobre césped húmedo.
///
/// Con la cancha mojada el pasto devuelve una silueta invertida y borrosa: unas
/// elipses alargadas debajo del punto de apoyo, en el color del kit, con la
/// opacidad proporcional a la humedad. Se dibuja antes de la figura (la malla
/// tapa la mitad de arriba) y cuesta tres mezclas por figura.
pub fn draw_ground_reflection(
    fb: &mut Framebuffer,
    camera: &Camera,
    position: Vec2,
    radius: f32,
    color: Color,
    wetness: f32,
) {
    let wetness = if wetness.is_finite() {
        wetness.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if wetness <= 0.05 || !position.is_finite() {
        return;
    }
    let vp = viewport(fb);
    let Some(ground) = camera.project(position, vp) else {
        return;
    };
    if !ground.x.is_finite() || !ground.y.is_finite() {
        return;
    }
    let scale = ground.scale.max(0.2);
    let radius = if radius.is_finite() {
        radius.clamp(0.05, 3.0)
    } else {
        0.3
    };
    let rx = (radius * scale * 0.8).clamp(1.0, 180.0);
    let cx = ground.x.round() as i32;
    let cy = ground.y.round() as i32;
    // Tres capas: la más cercana al pie es la más opaca y las siguientes se
    // estiran hacia la cámara y se apagan, como un reflejo roto por el pasto.
    for layer in 0..3 {
        let t = layer as f32 / 2.0;
        let ry = (rx * (0.45 + t * 0.85)).round().max(1.0) as i32;
        let y = cy + (ry as f32 * 0.75) as i32;
        let alpha = wetness * 0.11 * (1.0 - t * 0.55);
        fb.blend_ellipse(cx, y, rx.round().max(1.0) as i32, ry, color, alpha);
    }
}

/// Color base de las sombras sobre el césped.
const SHADOW_GROUND: Color = Color::rgb(8, 26, 14);

// ---------------------------------------------------------------------------
// Rastro del balón
// ---------------------------------------------------------------------------

/// Estilo de la estela que deja el balón a alta velocidad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BallTrailStyle {
    /// Máximo de estelas a dibujar (se usan las más recientes).
    pub max_points: usize,
    /// Radio base en píxeles de la estela más nueva (escala con la cámara).
    pub radius: f32,
    /// Color de la estela.
    pub color: Color,
    /// Brillo máximo de la estela más nueva (0..1).
    pub strength: f32,
}

impl Default for BallTrailStyle {
    fn default() -> Self {
        Self {
            max_points: 10,
            radius: 0.32,
            color: Color::rgb(240, 248, 255),
            strength: 0.5,
        }
    }
}

/// Dibuja el rastro del balón sobre sus posiciones previas.
///
/// `previous` va de la posición más vieja a la más nueva (sin incluir la
/// actual). La estela se desvanece con la antigüedad y se encadena con líneas
/// para que se lea como una trayectoria continua. Posiciones no finitas se
/// saltean sin cortar el resto.
pub fn draw_ball_trail(
    fb: &mut Framebuffer,
    camera: &Camera,
    previous: &[Vec2],
    style: &BallTrailStyle,
) {
    let max = style.max_points.min(previous.len());
    if max == 0 {
        return;
    }
    let vp = viewport(fb);
    let start = previous.len() - max;
    let strength = unit_or(style.strength, 0.0);
    let radius_base = finite_or(style.radius, 0.0).max(0.0);
    let mut last: Option<(i32, i32, f32)> = None;

    for (i, position) in previous[start..].iter().enumerate() {
        let t = (i + 1) as f32 / max as f32; // 1 = la más nueva
        if !position.is_finite() {
            last = None;
            continue;
        }
        let Some(p) = camera.project(*position, vp) else {
            last = None;
            continue;
        };
        if !p.x.is_finite() || !p.y.is_finite() {
            last = None;
            continue;
        }
        let px = p.x.round() as i32;
        let py = p.y.round() as i32;
        let alpha = (strength * t * t).clamp(0.0, 1.0);
        if let Some((lx, ly, la)) = last {
            fb.blend_line(lx, ly, px, py, style.color, (alpha.min(la)) * 0.6);
        }
        let radius = (radius_base * p.scale * (0.35 + 0.65 * t)).clamp(0.0, 9.0) as i32;
        blend_disc(fb, px, py, radius, style.color, alpha);
        last = Some((px, py, alpha));
    }
}

// ---------------------------------------------------------------------------
// Polvillo de césped
// ---------------------------------------------------------------------------

/// Estilo del polvillo que levantan los jugadores al frenar o girar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrassDustStyle {
    /// Partículas a intensidad 1.
    pub particles: u32,
    /// Color base del polvillo.
    pub color: Color,
    /// Vida de cada partícula en segundos.
    pub life: f32,
    /// Dispersión horizontal en metros.
    pub spread: f32,
    /// Altura máxima en metros.
    pub rise: f32,
    /// Semilla del patrón determinista.
    pub seed: u32,
}

impl Default for GrassDustStyle {
    fn default() -> Self {
        Self {
            particles: 16,
            color: Color::rgb(108, 168, 88),
            life: 0.7,
            spread: 2.6,
            rise: 0.9,
            seed: 0x5EED_2017,
        }
    }
}

/// Dibuja polvillo de césped saliendo de `origin` en la dirección `direction`.
///
/// `amount` (0..1) regula cuántas partículas se emiten y `time` anima el ciclo
/// de vida. Es determinista: mismos argumentos => mismos píxeles.
pub fn draw_grass_dust(
    fb: &mut Framebuffer,
    camera: &Camera,
    origin: Vec2,
    direction: Vec2,
    amount: f32,
    time: f32,
) {
    draw_grass_dust_styled(
        fb,
        camera,
        origin,
        direction,
        amount,
        time,
        &GrassDustStyle::default(),
    );
}

/// Igual que [`draw_grass_dust`] con un estilo explícito.
#[allow(clippy::too_many_arguments)]
pub fn draw_grass_dust_styled(
    fb: &mut Framebuffer,
    camera: &Camera,
    origin: Vec2,
    direction: Vec2,
    amount: f32,
    time: f32,
    style: &GrassDustStyle,
) {
    let amount = unit_or(amount, 0.0);
    if amount <= 0.0 || !origin.is_finite() {
        return;
    }
    let life = finite_or(style.life, 0.7).clamp(0.05, 10.0);
    let spread = finite_or(style.spread, 2.6).clamp(0.0, 40.0);
    let rise = finite_or(style.rise, 0.9).clamp(0.0, 20.0);
    let time = finite_or(time, 0.0).max(0.0);
    let count = ((style.particles.min(256) as f32) * amount).round() as u32;
    if count == 0 {
        return;
    }
    let dir = direction.normalized_or(Vec2::new(1.0, 0.0));
    let side = dir.perp();
    let vp = viewport(fb);

    for i in 0..count {
        // Cada partícula tiene su fase y su forma derivadas sólo del índice.
        let phase = hash_unit(style.seed, i, 1, 2) * life;
        let age = (time + phase) % life;
        let t = age / life;
        let lateral = (hash_unit(style.seed, i, 3, 4) - 0.5) * spread;
        let forward = (0.3 + 0.7 * hash_unit(style.seed, i, 5, 6)) * spread * t;
        let height = rise * (PI * t).sin() * (0.5 + 0.5 * hash_unit(style.seed, i, 7, 8));
        let world = origin + dir * forward + side * lateral;
        let Some(p) = camera.project_point(Vec3::new(world.x, world.y, height), vp) else {
            continue;
        };
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        let alpha = (1.0 - t) * 0.7 * amount;
        let radius = ((p.scale * 0.06).round() as i32).clamp(1, 3);
        let shade = 0.8 + 0.4 * hash_unit(style.seed, i, 9, 10);
        blend_disc(
            fb,
            p.x.round() as i32,
            p.y.round() as i32,
            radius,
            style.color.shade(shade),
            alpha,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::{Camera, PITCH_LENGTH, PITCH_WIDTH};

    const GRASS: Color = Color::rgb(40, 120, 56);

    fn camera() -> Camera {
        Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5))
    }

    fn grass_frame(w: usize, h: usize) -> Framebuffer {
        let mut fb = Framebuffer::new(w, h);
        fb.clear(GRASS);
        fb
    }

    /// Cuenta los píxeles que difieren entre dos buffers del mismo tamaño.
    fn diff_count(a: &Framebuffer, b: &Framebuffer) -> usize {
        a.pixels()
            .iter()
            .zip(b.pixels())
            .filter(|(pa, pb)| pa != pb)
            .count()
    }

    #[test]
    fn surface_wetness_is_clamped_and_nan_safe() {
        assert_eq!(SurfaceStyle::default().wetness(), 0.0);
        assert_eq!(SurfaceStyle::wet(2.0).wetness(), 1.0);
        assert_eq!(SurfaceStyle::wet(-1.0).wetness(), 0.0);
        assert_eq!(SurfaceStyle::wet(f32::NAN).wetness(), 0.0);
        // El color seco es exactamente el original.
        let style = SurfaceStyle::default();
        assert_eq!(style.grass_color(GRASS), GRASS);
        assert_ne!(SurfaceStyle::wet(1.0).grass_color(GRASS), GRASS);
    }

    #[test]
    fn puddle_layout_is_deterministic_and_inside_pitch() {
        let style = SurfaceStyle::wet(0.8);
        let a = puddle_layout(&style);
        let b = puddle_layout(&style);
        assert_eq!(a, b);
        assert_eq!(a.len(), style.puddles as usize);
        for puddle in &a {
            assert!(puddle.radius > 0.0);
            assert!(puddle.center.x - puddle.radius >= -1e-3);
            assert!(puddle.center.x + puddle.radius <= PITCH_LENGTH + 1e-3);
            assert!(puddle.center.y - puddle.radius >= -1e-3);
            assert!(puddle.center.y + puddle.radius <= PITCH_WIDTH + 1e-3);
        }
        // Otra semilla => otro patrón; seco => sin charcos.
        assert_ne!(a, puddle_layout(&style.with_seed(7)));
        assert!(puddle_layout(&SurfaceStyle::default()).is_empty());
        assert!(puddle_layout(&SurfaceStyle::wet(0.8).with_puddles(0)).is_empty());
    }

    #[test]
    fn wet_sheen_only_paints_when_wet() {
        let camera = camera();
        let dry = grass_frame(640, 360);
        let mut dry_after = grass_frame(640, 360);
        draw_wet_sheen(&mut dry_after, &camera, &SurfaceStyle::default());
        assert_eq!(diff_count(&dry, &dry_after), 0, "seco no debe pintar nada");

        let mut wet = grass_frame(640, 360);
        draw_wet_sheen(&mut wet, &camera, &SurfaceStyle::wet(0.9));
        assert!(diff_count(&dry, &wet) > 50, "mojado debe cambiar píxeles");
    }

    #[test]
    fn wet_sheen_changes_pixels_inside_the_pitch() {
        let camera = camera();
        let vp = (640u32, 360u32);
        let dry = grass_frame(640, 360);
        let mut wet = grass_frame(640, 360);
        draw_wet_sheen(&mut wet, &camera, &SurfaceStyle::wet(1.0));

        // Caja proyectada de la cancha con margen para el grosor de línea.
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        for corner in [
            Vec2::new(0.0, 0.0),
            Vec2::new(PITCH_LENGTH, 0.0),
            Vec2::new(0.0, PITCH_WIDTH),
            Vec2::new(PITCH_LENGTH, PITCH_WIDTH),
        ] {
            let p = camera.project(corner, vp).expect("cancha visible");
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        let margin = 3.0;
        for (i, (a, b)) in dry.pixels().iter().zip(wet.pixels()).enumerate() {
            if a == b {
                continue;
            }
            let x = (i % 640) as f32;
            let y = (i / 640) as f32;
            assert!(
                x >= min_x - margin
                    && x <= max_x + margin
                    && y >= min_y - margin
                    && y <= max_y + margin,
                "píxel mojado fuera de la cancha: ({x}, {y})"
            );
        }
    }

    #[test]
    fn wet_sheen_is_deterministic_and_safe_on_tiny_framebuffers() {
        let camera = camera();
        let style = SurfaceStyle::wet(0.75).with_seed(42);
        let mut a = grass_frame(320, 180);
        let mut b = grass_frame(320, 180);
        draw_wet_sheen(&mut a, &camera, &style);
        draw_wet_sheen(&mut b, &camera, &style);
        assert_eq!(a.pixels(), b.pixels());

        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17)] {
            let mut fb = Framebuffer::new(w, h);
            draw_wet_sheen(&mut fb, &camera, &style);
            draw_aerial_haze(&mut fb, &camera, 0.5);
            assert_eq!(fb.width(), w);
            assert_eq!(fb.height(), h);
        }
    }

    #[test]
    fn aerial_haze_only_paints_below_the_far_line() {
        let camera = camera();
        let vp = (640u32, 360u32);
        let dry = grass_frame(640, 360);
        let mut hazy = grass_frame(640, 360);
        draw_aerial_haze(&mut hazy, &camera, 0.3);
        assert!(diff_count(&dry, &hazy) > 0);
        let far_line = camera
            .project(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH), vp)
            .unwrap()
            .y
            .round() as i32;
        for (i, (a, b)) in dry.pixels().iter().zip(hazy.pixels()).enumerate() {
            if a != b {
                assert!((i / 640) as i32 >= far_line, "neblina fuera de lugar");
            }
        }
        // Sin intensidad no pinta.
        let mut none = grass_frame(640, 360);
        draw_aerial_haze(&mut none, &camera, 0.0);
        assert_eq!(diff_count(&dry, &none), 0);
    }

    #[test]
    fn ball_trail_fades_and_only_paints_when_there_are_points() {
        let camera = camera();
        let style = BallTrailStyle::default();
        let empty = grass_frame(640, 360);
        let mut no_points = grass_frame(640, 360);
        draw_ball_trail(&mut no_points, &camera, &[], &style);
        assert_eq!(diff_count(&empty, &no_points), 0);

        let positions = [
            Vec2::new(30.0, 30.0),
            Vec2::new(40.0, 32.0),
            Vec2::new(50.0, 34.0),
        ];
        let mut trailed = grass_frame(640, 360);
        draw_ball_trail(&mut trailed, &camera, &positions, &style);
        assert!(diff_count(&empty, &trailed) > 0);

        // Determinista.
        let mut again = grass_frame(640, 360);
        draw_ball_trail(&mut again, &camera, &positions, &style);
        assert_eq!(trailed.pixels(), again.pixels());

        // Posiciones inválidas no rompen ni ensucian.
        let mut odd = grass_frame(640, 360);
        draw_ball_trail(
            &mut odd,
            &camera,
            &[Vec2::new(f32::NAN, 0.0), Vec2::new(1.0e30, 1.0e30)],
            &style,
        );
        // Tope de puntos: no cambia el resultado de un tramo más largo.
        let mut long = grass_frame(640, 360);
        draw_ball_trail(
            &mut long,
            &camera,
            &positions,
            &BallTrailStyle {
                max_points: 1,
                ..style
            },
        );
        let mut short = grass_frame(640, 360);
        draw_ball_trail(
            &mut short,
            &camera,
            &positions[2..],
            &BallTrailStyle {
                max_points: 1,
                ..style
            },
        );
        assert_eq!(long.pixels(), short.pixels());
    }

    #[test]
    fn ball_trail_and_dust_are_safe_on_tiny_framebuffers() {
        let camera = camera();
        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17)] {
            let mut fb = Framebuffer::new(w, h);
            draw_ball_trail(
                &mut fb,
                &camera,
                &[Vec2::new(10.0, 10.0), Vec2::new(20.0, 20.0)],
                &BallTrailStyle::default(),
            );
            draw_grass_dust(
                &mut fb,
                &camera,
                Vec2::new(20.0, 20.0),
                Vec2::new(1.0, 0.5),
                1.0,
                0.3,
            );
        }
    }

    #[test]
    fn grass_dust_scales_with_amount_and_is_deterministic() {
        let camera = camera();
        let clean = grass_frame(640, 360);
        let origin = Vec2::new(52.5, 34.0);
        let direction = Vec2::new(1.0, 0.0);

        let mut none = grass_frame(640, 360);
        draw_grass_dust(&mut none, &camera, origin, direction, 0.0, 0.4);
        assert_eq!(diff_count(&clean, &none), 0);

        let mut some = grass_frame(640, 360);
        draw_grass_dust(&mut some, &camera, origin, direction, 1.0, 0.4);
        let painted = diff_count(&clean, &some);
        assert!(painted > 0);

        let mut again = grass_frame(640, 360);
        draw_grass_dust(&mut again, &camera, origin, direction, 1.0, 0.4);
        assert_eq!(some.pixels(), again.pixels());

        // Más cantidad => más partículas pintadas.
        let mut few = grass_frame(640, 360);
        draw_grass_dust(&mut few, &camera, origin, direction, 0.25, 0.4);
        assert!(diff_count(&clean, &few) < painted);

        // Tiempo no finito u origen inválido: no entra en pánico.
        let mut odd = grass_frame(640, 360);
        draw_grass_dust(&mut odd, &camera, origin, direction, 1.0, f32::NAN);
        draw_grass_dust(
            &mut odd,
            &camera,
            Vec2::new(f32::INFINITY, 0.0),
            direction,
            1.0,
            0.4,
        );
    }

    #[test]
    fn dust_moves_with_time() {
        let camera = camera();
        let origin = Vec2::new(52.5, 34.0);
        let direction = Vec2::new(1.0, 0.0);
        let mut a = grass_frame(320, 180);
        let mut b = grass_frame(320, 180);
        draw_grass_dust(&mut a, &camera, origin, direction, 1.0, 0.1);
        draw_grass_dust(&mut b, &camera, origin, direction, 1.0, 0.35);
        assert_ne!(a.pixels(), b.pixels());
    }

    #[test]
    fn projected_shadow_is_soft_and_fades_with_height() {
        let camera = camera();
        let lighting = Lighting::default();
        let position = Vec2::new(52.5, 34.0);
        let clean = grass_frame(640, 360);
        let mut grounded = grass_frame(640, 360);
        draw_projected_shadow(&mut grounded, &camera, position, 0.0, 0.35, &lighting);
        let mut airborne = grass_frame(640, 360);
        draw_projected_shadow(&mut airborne, &camera, position, 1.6, 0.35, &lighting);

        assert!(diff_count(&clean, &grounded) > 0, "la sombra no pinta nada");
        // Determinista: misma figura, misma sombra.
        let mut again = grass_frame(640, 360);
        draw_projected_shadow(&mut again, &camera, position, 0.0, 0.35, &lighting);
        assert_eq!(grounded.pixels(), again.pixels());
        // Un objeto alto proyecta una sombra más larga (más píxeles) pero más
        // tenue: la penumbra gana ancho y pierde opacidad con la altura.
        let painted = |fb: &Framebuffer| diff_count(&clean, fb);
        assert!(
            painted(&airborne) > painted(&grounded),
            "la sombra alta no es más larga: {} vs {}",
            painted(&airborne),
            painted(&grounded)
        );
        let peak_darkness = |fb: &Framebuffer| -> i64 {
            fb.pixels()
                .iter()
                .map(|pixel| (GRASS.r() as i64 - Color(*pixel).r() as i64).max(0))
                .max()
                .unwrap_or(0)
        };
        assert!(
            peak_darkness(&grounded) > peak_darkness(&airborne),
            "la sombra alta no es más tenue: apoyado {} vs alto {}",
            peak_darkness(&grounded),
            peak_darkness(&airborne)
        );
        // Valores raros: no entra en pánico ni ensucia.
        let mut odd = grass_frame(64, 64);
        draw_projected_shadow(
            &mut odd,
            &camera,
            Vec2::new(f32::NAN, 0.0),
            f32::NAN,
            f32::NAN,
            &lighting,
        );
    }

    #[test]
    fn contact_shadow_opacity_is_inverse_to_height() {
        assert_eq!(contact_shadow_opacity(0.0), 1.0);
        let low = contact_shadow_opacity(0.5);
        let high = contact_shadow_opacity(2.5);
        assert!(low < 1.0 && high < low && high > 0.0);
        // Valores raros: altura no finita o negativa se trata como apoyo.
        assert_eq!(contact_shadow_opacity(f32::NAN), 1.0);
        assert_eq!(contact_shadow_opacity(-4.0), 1.0);
    }

    #[test]
    fn ground_contact_shadow_darkens_less_when_airborne() {
        let camera = camera();
        let position = Vec2::new(52.5, 34.0);
        let clean = grass_frame(640, 360);
        let mut grounded = grass_frame(640, 360);
        draw_ground_contact_shadow(&mut grounded, &camera, position, 0.3, 0.0);
        let mut airborne = grass_frame(640, 360);
        draw_ground_contact_shadow(&mut airborne, &camera, position, 0.3, 2.0);
        assert!(diff_count(&clean, &grounded) > 0, "no pinta nada");
        // La sombra alta se agranda pero se aclara: el pico de oscuridad baja.
        let peak_darkness = |fb: &Framebuffer| {
            fb.pixels()
                .iter()
                .zip(clean.pixels())
                .map(|(drawn, base)| (Color(*base).g() as i64 - Color(*drawn).g() as i64).max(0))
                .max()
                .unwrap_or(0)
        };
        assert!(
            peak_darkness(&grounded) > peak_darkness(&airborne),
            "la sombra alta debería ser más tenue: {} vs {}",
            peak_darkness(&grounded),
            peak_darkness(&airborne)
        );
        // Determinista.
        let mut again = grass_frame(640, 360);
        draw_ground_contact_shadow(&mut again, &camera, position, 0.3, 0.0);
        assert_eq!(grounded.pixels(), again.pixels());
        // Chico o fuera de cámara: seguro.
        let mut tiny = Framebuffer::new(3, 3);
        draw_ground_contact_shadow(&mut tiny, &camera, position, f32::NAN, f32::NAN);
        draw_ground_contact_shadow(&mut tiny, &camera, Vec2::new(-500.0, -500.0), 0.3, 0.0);
    }

    #[test]
    fn wet_ground_reflection_scales_with_wetness() {
        let camera = camera();
        let position = Vec2::new(52.5, 34.0);
        let clean = grass_frame(640, 360);
        // Seco: no hay reflejo, ni un píxel.
        let mut dry = grass_frame(640, 360);
        draw_ground_reflection(&mut dry, &camera, position, 0.35, Color::WHITE, 0.0);
        assert_eq!(dry.pixels(), clean.pixels(), "sin humedad no hay reflejo");
        // Mojado: pinta, y más humedad pinta más.
        let mut wet = grass_frame(640, 360);
        draw_ground_reflection(&mut wet, &camera, position, 0.35, Color::WHITE, 0.85);
        let mut wetter = grass_frame(640, 360);
        draw_ground_reflection(&mut wetter, &camera, position, 0.35, Color::WHITE, 1.0);
        assert!(diff_count(&clean, &wet) > 0, "el reflejo no pinta nada");
        let brightness = |fb: &Framebuffer| -> i64 {
            fb.pixels()
                .iter()
                .zip(clean.pixels())
                .map(|(drawn, base)| (Color(*drawn).r() as i64 - Color(*base).r() as i64).max(0))
                .sum()
        };
        assert!(brightness(&wetter) > brightness(&wet));
        // Determinista y seguro con valores raros.
        let mut again = grass_frame(640, 360);
        draw_ground_reflection(&mut again, &camera, position, 0.35, Color::WHITE, 0.85);
        assert_eq!(wet.pixels(), again.pixels());
        let mut tiny = Framebuffer::new(3, 3);
        draw_ground_reflection(
            &mut tiny,
            &camera,
            Vec2::new(f32::NAN, 0.0),
            f32::NAN,
            Color::WHITE,
            f32::NAN,
        );
    }

    #[test]
    fn specular_scales_the_wet_glints() {
        let camera = camera();
        let wet = SurfaceStyle::wet(0.9);
        let render = |specular: f32| {
            let mut fb = grass_frame(640, 360);
            draw_wet_sheen(&mut fb, &camera, &wet.with_specular(specular));
            fb.pixels().to_vec()
        };
        let matte = render(0.0);
        let normal = render(1.0);
        let marked = render(3.0);
        assert_ne!(matte, normal, "el especular no modula el brillo");
        assert_ne!(normal, marked);
        // Un valor no finito cae al brillo normal.
        assert_eq!(render(f32::NAN), normal);
        assert_eq!(wet.with_specular(9.0).specular(), 4.0);
    }

    /// Test de costo, a demanda: `cargo test -p rb-render --offline
    /// shadow_cost_report -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn shadow_cost_report() {
        let camera = camera();
        let lighting = Lighting::default();
        let mut fb = grass_frame(1280, 720);
        // 23 figuras por cuadro (22 jugadores + árbitro), como en el partido.
        let positions: Vec<Vec2> = (0..23)
            .map(|index| Vec2::new(20.0 + index as f32 * 2.3, 30.0 + (index % 7) as f32))
            .collect();
        let frames = 300;
        let start = std::time::Instant::now();
        for frame in 0..frames {
            for position in &positions {
                let height = 1.6 + 0.3 * (frame as f32 * 0.1).sin();
                draw_projected_shadow(&mut fb, &camera, *position, height, 0.4, &lighting);
            }
        }
        let per_frame = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        println!("23 sombras por cuadro (1280x720): {per_frame:.3} ms/cuadro");
    }

    #[test]
    fn structure_reflections_appear_only_on_wet_ground_and_are_deterministic() {
        // Cámara cerca del arco izquierdo: el arco y los banderines entran en
        // cuadro, que es cuando el reflejo tiene sentido.
        let camera = Camera::broadcast(Vec2::new(4.0, PITCH_WIDTH * 0.5));
        let mut dry = grass_frame(640, 360);
        let before = dry.clone();
        draw_structure_reflections(&mut dry, &camera, &SurfaceStyle::default());
        assert_eq!(dry.pixels(), before.pixels(), "cancha seca: sin reflejos");

        let wet = SurfaceStyle::wet(0.9);
        let mut a = grass_frame(640, 360);
        let mut b = grass_frame(640, 360);
        draw_structure_reflections(&mut a, &camera, &wet);
        draw_structure_reflections(&mut b, &camera, &wet);
        assert_eq!(a.pixels(), b.pixels(), "debe ser determinista");
        let painted = diff_count(&a, &before);
        assert!(
            painted > 40,
            "el reflejo de arco/banderín debe verse: {painted} px"
        );
        // Más agua, reflejo más marcado.
        let brightness = |fb: &Framebuffer| -> u64 {
            fb.pixels()
                .iter()
                .map(|p| (((p >> 16) & 0xFF) + ((p >> 8) & 0xFF) + (p & 0xFF)) as u64)
                .sum()
        };
        let mut wetter = grass_frame(640, 360);
        draw_structure_reflections(&mut wetter, &camera, &SurfaceStyle::wet(1.0));
        assert!(brightness(&wetter) >= brightness(&a));
        // Framebuffers chicos no rompen.
        let mut tiny = Framebuffer::new(3, 3);
        draw_structure_reflections(&mut tiny, &camera, &wet);
    }

    /// Test de costo, a demanda: `cargo test -p rb-render --offline
    /// wet_structure_reflection_cost_report -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn wet_structure_reflection_cost_report() {
        let camera = camera();
        let style = SurfaceStyle::wet(0.8);
        let mut fb = grass_frame(1280, 720);
        let frames = 200;
        let start = std::time::Instant::now();
        for _ in 0..frames {
            draw_structure_reflections(std::hint::black_box(&mut fb), &camera, &style);
        }
        let per_frame = start.elapsed().as_secs_f64() * 1e6 / frames as f64;
        println!("Reflejos de estructuras por cuadro (1280x720): {per_frame:.1} μs");
    }
}
