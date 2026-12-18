//! Presentación de estadio: cielo, tribunas, público, carteles y torres de luz.
//!
//! Está pensado para dibujarse **antes** que la cancha. Todo lo que pinta queda
//! por encima de la proyección de la línea de banda lejana, así que el césped,
//! las marcas, los jugadores y el HUD se dibujan encima sin que el estadio
//! invada la zona inferior de la pantalla.
//!
//! Composición típica:
//!
//! ```text
//! draw_match_view(&mut fb, &camera, &StadiumStyle::default());
//! draw_players(&mut fb, &camera, &players);
//! draw_hud(&mut fb, &hud, &players, Some(ball));
//! ```

use rb_core::math::Vec2;
use rb_core::weather::Weather;
use std::cell::RefCell;

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::fx::SurfaceStyle;
use crate::pitch::{Camera, RefereeLook, Vec3, PITCH_LENGTH, PITCH_WIDTH};
use crate::text;
use crate::weather::{draw_weather, WeatherStyle};

/// Límite de coordenadas para no desbordar los enteros del rasterizador cuando
/// un punto queda casi sobre el plano cercano.
const COORD_LIMIT: i32 = 10_000;

/// Estilo configurable de la presentación del estadio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StadiumStyle {
    /// Color del cielo en el borde superior.
    pub sky_top: Color,
    /// Color del cielo junto al horizonte.
    pub sky_horizon: Color,
    /// Color de la tribuna más cercana a la cancha.
    pub stand_front: Color,
    /// Color de la tribuna más lejana (arriba).
    pub stand_back: Color,
    /// Cantidad de gradas (anillos) de la tribuna.
    pub tiers: u8,
    /// Fracción de asientos ocupados, de 0 a 1.
    pub crowd_density: f32,
    /// Paleta para el público.
    pub crowd_colors: [Color; 5],
    /// Paleta para los carteles publicitarios.
    pub ad_colors: [Color; 4],
    /// Si se dibujan carteles publicitarios.
    pub ad_boards: bool,
    /// Si se dibujan torres de iluminación.
    pub floodlights: bool,
    /// Cantidad de torres de luz.
    pub light_towers: u8,
    /// Color de las luces.
    pub light_color: Color,
    /// Intensidad del halo de las luces (0 = sin halo).
    pub halo_strength: f32,
    /// Color del terreno alrededor de la cancha al componer la vista.
    pub ground: Color,
    /// Semilla del patrón determinista de público y carteles.
    pub seed: u32,
    /// Si se dibuja un segundo anillo de tribuna (platea alta).
    pub upper_deck: bool,
    /// Si se dibuja el túnel de vestuarios.
    pub tunnel: bool,
    /// Si se cuelgan banderas en el frente de la tribuna.
    pub banners: bool,
}

impl Default for StadiumStyle {
    fn default() -> Self {
        Self {
            sky_top: Color::rgb(8, 14, 34),
            sky_horizon: Color::rgb(52, 68, 104),
            stand_front: Color::rgb(52, 54, 64),
            stand_back: Color::rgb(16, 18, 24),
            tiers: 5,
            crowd_density: 0.74,
            crowd_colors: [
                Color::rgb(224, 84, 72),
                Color::rgb(232, 220, 196),
                Color::rgb(72, 112, 200),
                Color::rgb(240, 192, 72),
                Color::rgb(104, 196, 136),
            ],
            ad_colors: [
                Color::rgb(196, 44, 52),
                Color::rgb(28, 96, 196),
                Color::rgb(220, 176, 40),
                Color::rgb(28, 148, 96),
            ],
            ad_boards: true,
            floodlights: true,
            light_towers: 3,
            light_color: Color::rgb(226, 238, 255),
            halo_strength: 0.32,
            ground: Color::rgb(24, 62, 32),
            seed: 0x5EED_2017,
            upper_deck: true,
            tunnel: true,
            banners: true,
        }
    }
}

impl StadiumStyle {
    /// Estilo de presentación con el cielo y la luz del clima.
    ///
    /// El clima se aplica en la paleta de origen (colores que se eligen al
    /// pintar) y no como un velo a pantalla completa: el grado de color no
    /// cuesta un pase de píxeles por cuadro.
    pub fn for_weather(weather: Weather) -> Self {
        let base = Self::default();
        match weather {
            // Tarde cálida: horizonte dorado y luces más ámbar.
            Weather::Clear => Self {
                sky_top: Color::rgb(24, 34, 66),
                sky_horizon: Color::rgb(128, 104, 92),
                light_color: Color::rgb(255, 232, 196),
                halo_strength: 0.38,
                ground: Color::rgb(34, 72, 34),
                ..base
            },
            // Lluvia fría: cielo plomizo y luces más azules y débiles.
            Weather::Rain => Self {
                sky_top: Color::rgb(6, 10, 24),
                sky_horizon: Color::rgb(34, 48, 68),
                light_color: Color::rgb(198, 216, 240),
                halo_strength: 0.20,
                ground: Color::rgb(18, 46, 30),
                ..base
            },
            // Nieve: aire gris claro, sin halo marcado.
            Weather::Snow => Self {
                sky_top: Color::rgb(22, 28, 44),
                sky_horizon: Color::rgb(96, 106, 124),
                light_color: Color::rgb(230, 236, 248),
                halo_strength: 0.26,
                ground: Color::rgb(30, 58, 38),
                ..base
            },
        }
    }
}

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
///
/// No usa estado ni RNG: la misma semilla y la misma celda siempre dan el
/// mismo valor, en cualquier orden de dibujo.
fn hash_unit(seed: u32, a: u32, b: u32, c: u32) -> f32 {
    let h = mix32(seed ^ mix32(a) ^ mix32(b.rotate_left(11)) ^ mix32(c.rotate_left(22)));
    (h >> 8) as f32 / 16_777_216.0
}

/// Índice estable en `0..len` para la celda `(a, b, c)`.
fn hash_index(seed: u32, a: u32, b: u32, c: u32, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    (hash_unit(seed, a, b, c) * len as f32) as usize % len
}

// ---------------------------------------------------------------------------
// Proyección
// ---------------------------------------------------------------------------

fn viewport(fb: &Framebuffer) -> (u32, u32) {
    (fb.width() as u32, fb.height() as u32)
}

/// Proyecta un punto 3D y recorta la coordenada vertical a `max_y`.
fn project_px(camera: &Camera, point: Vec3, vp: (u32, u32), max_y: i32) -> Option<(i32, i32)> {
    let p = camera.project_point(point, vp)?;
    if !p.x.is_finite() || !p.y.is_finite() {
        return None;
    }
    let upper = max_y.clamp(-COORD_LIMIT, COORD_LIMIT);
    Some((
        (p.x.round() as i32).clamp(-COORD_LIMIT, COORD_LIMIT),
        (p.y.round() as i32).clamp(-COORD_LIMIT, upper),
    ))
}

/// Proyecta un cuadrilátero 3D recortando todo a `max_y`.
fn project_quad_px(
    camera: &Camera,
    quad: [Vec3; 4],
    vp: (u32, u32),
    max_y: i32,
) -> Option<[(i32, i32); 4]> {
    if max_y < 0 {
        return None;
    }
    let mut out = [(0, 0); 4];
    for (slot, point) in out.iter_mut().zip(quad) {
        *slot = project_px(camera, point, vp, max_y)?;
    }
    Some(out)
}

/// Franja vertical de presentación: `(horizonte, corte)` en píxeles.
///
/// El corte es la proyección de la línea de banda lejana: el estadio se dibuja
/// estrictamente arriba de ese valor.
fn presentation_band(camera: &Camera, vp: (u32, u32)) -> Option<(i32, i32)> {
    let h = vp.1 as i32;
    let far_line = camera.project(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH), vp)?;
    if !far_line.y.is_finite() {
        return None;
    }
    let cutoff = (far_line.y.round() as i32).clamp(0, h);
    if cutoff <= 0 {
        return None;
    }
    // Horizonte: proyección de un punto muy lejano sobre el plano del césped.
    let horizon = camera
        .project(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH + 10_000.0), vp)
        .filter(|p| p.y.is_finite())
        .map(|p| p.y.round() as i32)
        .unwrap_or(cutoff / 2);
    Some((horizon.clamp(0, cutoff), cutoff))
}

// ---------------------------------------------------------------------------
// Cielo y tribunas
// ---------------------------------------------------------------------------

fn draw_sky(fb: &mut Framebuffer, horizon: i32, style: &StadiumStyle) {
    if horizon <= 0 {
        return;
    }
    let w = fb.width() as i32;
    for y in 0..horizon {
        let t = y as f32 / horizon as f32;
        // Curva: el color cambia más cerca del horizonte, como un cielo real.
        let curve = t * 0.45 + t * t * 0.55;
        // Dithering 4x4: el degradado del cielo es largo y tenue, justo donde
        // la cuantización a 8 bits deja bandas visibles.
        fb.fill_row_gradient_dithered(y, style.sky_top, style.sky_horizon, curve);
    }
    // Halo de reflectores/humo sobre el borde de la tribuna: corto y suave,
    // para que no se lea como una franja azul dura.
    let band = ((horizon as f32) * 0.12).round() as i32;
    if band > 0 {
        let glow = style.sky_horizon.lerp(Color::rgb(110, 126, 152), 0.45);
        for i in 0..band {
            let t = (i as f32 + 1.0) / band as f32;
            fb.blend_rect(0, horizon - band + i, w, 1, glow, t * t * 0.16);
        }
    }
    // Bruma justo sobre el horizonte: une el cielo con la tribuna.
    for i in 0..3 {
        let t = i as f32 / 3.0;
        fb.blend_rect(
            0,
            (horizon - 3 + i).max(0),
            w,
            1,
            style.sky_horizon.lerp(Color::rgb(120, 134, 160), 0.4),
            0.12 * (1.0 - t),
        );
    }
}

/// Estrellas tenues del cielo nocturno, deterministas por celda de pantalla.
///
/// Sólo se dibujan por encima del horizonte (nunca sobre la tribuna ni la
/// cancha) y son un puñado de píxeles: dan profundidad al cielo sin costar caro.
fn draw_sky_stars(fb: &mut Framebuffer, horizon: i32, style: &StadiumStyle) {
    const CELL_W: i32 = 7;
    const CELL_H: i32 = 5;
    if horizon <= CELL_H {
        return;
    }
    let w = fb.width() as i32;
    let rows = ((horizon - 2) as f32 / CELL_H as f32).ceil() as u32;
    let cols = (w as f32 / CELL_W as f32).ceil() as u32;
    for row in 0..rows {
        for col in 0..cols {
            let hash = hash_unit(style.seed, col, row, 91);
            if hash < 0.86 {
                continue;
            }
            let bright = ((hash - 0.86) / 0.14).clamp(0.0, 1.0);
            let x = col as i32 * CELL_W + (hash_unit(style.seed, col, row, 93) * CELL_W as f32) as i32;
            let y = row as i32 * CELL_H + (hash_unit(style.seed, col, row, 97) * CELL_H as f32) as i32;
            if y >= horizon - 1 {
                continue;
            }
            let color = Color::rgb(188, 202, 228).lerp(Color::WHITE, bright);
            fb.blend_pixel(x, y, color, 0.22 + bright * 0.45);
        }
    }
}

/// Cielo de fondo cuando la cámara no mira hacia la tribuna.
///
/// Se mezcla en la mitad superior con alpha decreciente: si ya había algo
/// dibujado no se borra, y la cancha que se dibuja después tapa la parte baja.
fn draw_sky_fallback(fb: &mut Framebuffer, style: &StadiumStyle) {
    let h = fb.height() as i32;
    let band = ((h as f32) * 0.65).round() as i32;
    for y in 0..band {
        let t = y as f32 / band.max(1) as f32;
        let curve = t * 0.45 + t * t * 0.55;
        fb.blend_row_dithered(
            y,
            style.sky_top.lerp(style.sky_horizon, curve),
            1.0 - t * 0.55,
        );
    }
}

/// Nubosidad tenue del cielo nocturno: bandas horizontales con alpha por fila
/// más algunos jirones alargados. Todo sale de hashes estables, así el cielo es
/// idéntico en cada cuadro y no cuesta memoria ni estado.
fn draw_sky_clouds(fb: &mut Framebuffer, horizon: i32, style: &StadiumStyle) {
    if horizon <= 6 {
        return;
    }
    let w = fb.width() as i32;
    let cloud = style.sky_horizon.lerp(Color::rgb(150, 164, 192), 0.55);
    // Bandas: dos senos de frecuencia distinta modulan el brillo por fila.
    for y in 0..horizon {
        let t = y as f32 / horizon as f32;
        let slow = ((t * 7.0 + 0.6).sin() * 0.5 + 0.5).powi(2);
        let fast = ((t * 19.0 + 2.1).sin() * 0.5 + 0.5).powi(3);
        let alpha = (slow * 0.55 + fast * 0.25) * (1.0 - t).powf(1.4) * 0.20;
        if alpha < 0.004 {
            continue;
        }
        fb.blend_rect(0, y, w, 1, cloud, alpha);
    }
    // Jirones: elipses anchas y chatas que rompen la regularidad de las bandas.
    let blobs = 7;
    for i in 0..blobs {
        let cx = (hash_unit(style.seed, i, 1, 21) * w as f32) as i32;
        let cy = (hash_unit(style.seed, i, 2, 22) * horizon as f32 * 0.6) as i32;
        let rx = (w as f32 * (0.06 + 0.10 * hash_unit(style.seed, i, 3, 23))).max(4.0) as i32;
        let ry =
            ((horizon as f32 * 0.018) * (0.6 + hash_unit(style.seed, i, 4, 24))).max(1.0) as i32;
        if cy + ry >= horizon {
            continue;
        }
        let alpha = 0.03 + 0.05 * hash_unit(style.seed, i, 5, 25);
        fb.blend_ellipse(cx, cy, rx, ry, cloud, alpha);
    }
}

/// Luna tenue con halo sobre la tribuna: un ancla visual para el cielo.
///
/// Es puramente decorativa y determinista (posición por hash de la semilla),
/// siempre por encima del horizonte.
fn draw_sky_moon(fb: &mut Framebuffer, horizon: i32, style: &StadiumStyle) {
    if horizon <= 24 {
        return;
    }
    let w = fb.width() as i32;
    let x = (w as f32 * (0.12 + 0.76 * hash_unit(style.seed, 7, 3, 41))) as i32;
    let y = (horizon as f32 * (0.14 + 0.22 * hash_unit(style.seed, 8, 4, 42))) as i32;
    let r = ((horizon as f32) * 0.022).round().max(2.0) as i32;
    if y - r * 4 < 0 {
        return;
    }
    // Halo: discos cada vez más grandes y tenues.
    for (factor, alpha) in [(4.0f32, 0.02f32), (2.6, 0.035), (1.7, 0.05)] {
        fb.blend_ellipse(
            x,
            y,
            (r as f32 * factor) as i32,
            (r as f32 * factor * 0.9) as i32,
            Color::rgb(198, 210, 232),
            alpha,
        );
    }
    fb.fill_circle_aa(x, y, r, Color::rgb(238, 242, 248));
    // Cráteres apenas insinuados, con la misma semilla.
    for i in 0..3 {
        let cx = x + ((hash_unit(style.seed, i, 6, 43) - 0.5) * r as f32 * 1.2) as i32;
        let cy = y + ((hash_unit(style.seed, i, 7, 44) - 0.5) * r as f32 * 1.2) as i32;
        let cr = (r / 3).max(1);
        fb.blend_ellipse(cx, cy, cr, cr, Color::rgb(196, 202, 214), 0.35);
    }
}

fn draw_stand_backdrop(fb: &mut Framebuffer, horizon: i32, cutoff: i32, style: &StadiumStyle) {
    let rows = cutoff - horizon;
    if rows <= 0 {
        return;
    }
    let w = fb.width() as i32;
    for y in horizon..cutoff {
        let t = (y - horizon) as f32 / rows as f32;
        // Arriba queda la tribuna lejana (oscura); abajo se acerca la delantera.
        let color = style.stand_back.lerp(style.stand_front, t);
        fb.fill_rect(0, y, w, 1, color);
    }
}

/// Profundidad de cada grada en metros.
const TIER_DEPTH: f32 = 5.6;
/// Altura que sube cada grada.
const TIER_RISE: f32 = 2.3;
/// Altura de la primera fila sobre el césped.
const STAND_BASE_Z: f32 = 0.9;
/// Distancia de la primera fila detrás de la línea de banda.
const STAND_BASE_Y: f32 = PITCH_WIDTH + 3.0;
/// Extremos horizontales de la tribuna (más allá de los arcos).
const STAND_X0: f32 = -30.0;
const STAND_X1: f32 = PITCH_LENGTH + 30.0;

fn draw_stands(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
    time_seconds: f32,
) {
    let tiers = style.tiers.max(1) as usize;
    let max_y = cutoff - 1;
    // De atrás hacia adelante: las gradas delanteras tapan a las de atrás.
    for tier in (0..tiers).rev() {
        let y0 = STAND_BASE_Y + tier as f32 * TIER_DEPTH;
        let y1 = y0 + TIER_DEPTH;
        let z0 = STAND_BASE_Z + tier as f32 * TIER_RISE;
        let z1 = z0 + TIER_RISE;
        let frac = if tiers > 1 {
            tier as f32 / (tiers - 1) as f32
        } else {
            0.0
        };
        let color = style.stand_front.lerp(style.stand_back, frac);
        let quad = [
            Vec3::new(STAND_X0, y0, z0),
            Vec3::new(STAND_X1, y0, z0),
            Vec3::new(STAND_X1, y1, z1),
            Vec3::new(STAND_X0, y1, z1),
        ];
        if let Some(poly) = project_quad_px(camera, quad, vp, max_y) {
            fb.fill_polygon(&poly, color);
            // Borde de la grada para que se lean los anillos.
            fb.draw_line_aa(
                poly[0].0 as f32,
                poly[0].1 as f32,
                poly[1].0 as f32,
                poly[1].1 as f32,
                color.shade(1.35),
            );
            // Baranda iluminada sobre el borde delantero.
            fb.blend_line(poly[0].0, poly[0].1, poly[1].0, poly[1].1, color.shade(1.6), 0.35);
            // Escaleras: líneas oscuras que suben de grada en grada.
            let mut x = STAND_X0 + 6.0;
            while x < STAND_X1 {
                if let (Some(a), Some(b)) = (
                    project_px(camera, Vec3::new(x, y0, z0), vp, max_y),
                    project_px(camera, Vec3::new(x, y1, z1), vp, max_y),
                ) {
                    fb.blend_line(a.0, a.1, b.0, b.1, Color::BLACK, 0.22);
                }
                x += 12.0;
            }
        }
        draw_crowd(
            fb,
            camera,
            vp,
            cutoff,
            style,
            tier as u32,
            y0,
            y1,
            z0,
            z1,
            time_seconds,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_crowd(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
    tier: u32,
    y0: f32,
    y1: f32,
    z0: f32,
    z1: f32,
    time_seconds: f32,
) {
    let density = style.crowd_density.clamp(0.0, 1.0);
    if density <= 0.0 {
        return;
    }
    // El público cubre toda la tribuna (no sólo el tramo del campo): así las
    // bandejas laterales no quedan vacías cuando la cámara se abre.
    let stand_span = STAND_X1 - STAND_X0;
    // Asientos cada 1.15 m y ocho filas por grada: a distancia de transmisión
    // la tribuna se lee llena y no como puntos sueltos.
    let seats = (stand_span / 1.15).round().max(1.0) as u32;
    let rows = 8u32;
    let palette = style.crowd_colors.len();
    // La animación sale del tiempo y de hashes estables, sin RNG con estado:
    // el mismo tiempo siempre produce el mismo cuadro. El color cambia por
    // "tick" (2 por segundo) y la ola modula el brillo de forma continua.
    let time = if time_seconds.is_finite() {
        time_seconds.max(0.0)
    } else {
        0.0
    };
    let tick = (time * 2.0).floor() as u32;
    for row in 0..rows {
        let t = (row as f32 + 0.5) / rows as f32;
        let y = y0 + (y1 - y0) * t;
        let z = z0 + (z1 - z0) * t;
        // Perspectiva aérea: las filas del fondo reciben menos luz.
        let depth = 1.0 - 0.30 * t;
        // Respaldos de butaca: una línea oscura por fila asienta al público.
        if let (Some(a), Some(b)) = (
            project_px(camera, Vec3::new(STAND_X0, y, z), vp, cutoff - 1),
            project_px(camera, Vec3::new(STAND_X1, y, z), vp, cutoff - 1),
        ) {
            fb.blend_line(a.0, a.1, b.0, b.1, Color::rgb(4, 6, 10), 0.18);
        }
        for seat in 0..seats {
            // Densidad por sector: hay tribunas llenas y otras más flojas.
            let section = x_section(seat, seats, stand_span) as u32;
            let section_density =
                (density * (0.72 + 0.5 * hash_unit(style.seed, section, tier, 13))).min(1.0);
            if hash_unit(style.seed, tier * 131 + row, seat, 17) > section_density {
                continue;
            }
            let x = STAND_X0 + (seat as f32 + 0.5) * stand_span / seats as f32;
            // Pasillos: coinciden con las escaleras dibujadas sobre la grada.
            if (x - (STAND_X0 + 6.0)).rem_euclid(12.0) < 1.0 {
                continue;
            }
            let Some(p) = camera.project_point(Vec3::new(x, y, z), vp) else {
                continue;
            };
            if !p.x.is_finite() || !p.y.is_finite() {
                continue;
            }
            let px = p.x.round() as i32;
            let py = p.y.round() as i32;
            if py < 0 || py >= cutoff {
                continue;
            }
            // Ola que recorre la tribuna y parpadeo de colores por tick.
            let wave = ((seat as f32 * 0.55 - time * 1.6).sin() + 1.0) * 0.5;
            // El público se agrupa por secciones: cada bloque tiene un color
            // dominante del equipo local y algunos simpatizantes distintos.
            let dominant = hash_index(style.seed, section, tier, 5, palette);
            let random = hash_index(
                style.seed,
                tier,
                seat,
                row.wrapping_add(3).wrapping_add(tick.wrapping_mul(7)),
                palette,
            );
            let color_index = if hash_unit(style.seed, section, seat, 9) < 0.72 {
                dominant
            } else {
                random
            };
            let color = style.crowd_colors[color_index]
                .shade((0.70 + 0.42 * wave) * depth)
                // La muchedumbre iluminada por reflectores no es tan saturada
                // como la paleta pura: se mezcla con la tribuna.
                .lerp(style.stand_front, 0.34);
            fb.put_pixel(px, py, color);
            // Con escala suficiente, la persona ocupa un par de píxeles: torso,
            // cabeza y hombros. El brillo sube con la ola.
            if p.scale > 4.5 {
                let body = color.shade(0.82);
                fb.put_pixel(px + 1, py, body);
                let head = if wave > 0.8 {
                    color.shade(1.35)
                } else {
                    color.shade(1.18)
                };
                fb.put_pixel(px, py - 1, head);
                fb.put_pixel(px + 1, py - 1, head.shade(0.9));
                if p.scale > 9.0 {
                    fb.put_pixel(px - 1, py, body.shade(0.85));
                    fb.put_pixel(px, py - 2, head.shade(1.1));
                    // Banderitas y bufandas: manchas de color que rompen la
                    // textura uniforme del público.
                    let flag_hash = hash_unit(style.seed, tier, seat, row.wrapping_add(77));
                    if flag_hash > 0.968 {
                        let flag = style.crowd_colors
                            [hash_index(style.seed, seat, row, 8, palette)]
                        .shade(1.2 + 0.2 * wave);
                        // La bandera ondea: el ancho y el alto cambian con el tiempo.
                        let wave_px = ((time * 3.0 + seat as f32).sin() * 1.5) as i32;
                        fb.fill_rect(px - 1, py - 5 - wave_px.abs(), 3, 3, flag);
                        fb.put_pixel(px + 1, py - 3, flag.shade(0.8));
                    }
                    // Destellos de cámara: un píxel blanco que aparece y
                    // desaparece por tick, como los flashes del público.
                    if hash_unit(
                        style.seed,
                        seat,
                        row,
                        tick.wrapping_mul(31).wrapping_add(7),
                    ) > 0.996
                    {
                        fb.put_pixel(px, py - 1, Color::WHITE);
                    }
                }
            }
        }
    }
}

/// Índice de sector estable para un asiento (los sectores agrupan ~14 m).
fn x_section(seat: u32, seats: u32, span: f32) -> usize {
    let x = STAND_X0 + (seat as f32 + 0.5) * span / seats as f32;
    (x / 14.0).floor().max(0.0) as usize
}

// ---------------------------------------------------------------------------
// Segundo anillo, túnel y banderas
// ---------------------------------------------------------------------------

/// Profundidad de cada fila de la platea alta en metros.
const UPPER_TIER_DEPTH: f32 = 4.4;
/// Altura que sube cada fila de la platea alta.
const UPPER_TIER_RISE: f32 = 1.8;
/// Pasillo que separa la tribuna baja de la platea alta.
const UPPER_DECK_GAP: f32 = 6.5;

/// Sombra del voladizo del techo sobre la platea alta.
///
/// Se dibuja después de las tribunas (el techo tapa la luz y oscurece las
/// gradas de abajo) y se desvanece hacia el público para no ensuciar el cuadro.
fn draw_roof_shadow(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
) {
    if !style.upper_deck {
        return;
    }
    let tiers = style.tiers.max(1) as usize;
    let y_start = STAND_BASE_Y + tiers as f32 * TIER_DEPTH + UPPER_DECK_GAP;
    let z_start = STAND_BASE_Z + tiers as f32 * TIER_RISE + 2.5;
    let roof_y = y_start + 4.0 * UPPER_TIER_DEPTH;
    let roof_z = z_start + 4.0 * UPPER_TIER_RISE + 1.6;
    let max_y = cutoff - 1;
    let (Some(left), Some(right)) = (
        project_px(camera, Vec3::new(STAND_X0, roof_y, roof_z), vp, max_y),
        project_px(camera, Vec3::new(STAND_X1, roof_y, roof_z), vp, max_y),
    ) else {
        return;
    };
    let base_y = left.1.min(right.1);
    let x0 = left.0.min(right.0);
    let width = (right.0 - left.0).abs().max(1);
    let band = ((fb.height() as f32) * 0.06).round() as i32;
    for i in 0..band {
        let t = i as f32 / band.max(1) as f32;
        let alpha = (1.0 - t).powf(1.6) * 0.30;
        if alpha < 0.004 {
            continue;
        }
        fb.blend_rect(x0, base_y + i, width, 1, Color::rgb(2, 4, 8), alpha);
    }
}

/// Segundo anillo de tribuna: pasillo, platea alta con público y techo.
///
/// Se dibuja antes que la tribuna baja, así las gradas delanteras lo tapan
/// donde corresponde y el estadio gana profundidad sin invadir la cancha.
fn draw_upper_deck(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
    time_seconds: f32,
) {
    if !style.upper_deck {
        return;
    }
    let tiers = style.tiers.max(1) as usize;
    let y_start = STAND_BASE_Y + tiers as f32 * TIER_DEPTH + UPPER_DECK_GAP;
    let z_start = STAND_BASE_Z + tiers as f32 * TIER_RISE + 2.5;
    let rows = 4usize;
    let max_y = cutoff - 1;

    // Pasillo intermedio: banda oscura entre la tribuna baja y la platea.
    let walkway = [
        Vec3::new(STAND_X0, y_start - 2.5, z_start - 1.2),
        Vec3::new(STAND_X1, y_start - 2.5, z_start - 1.2),
        Vec3::new(STAND_X1, y_start, z_start),
        Vec3::new(STAND_X0, y_start, z_start),
    ];
    if let Some(poly) = project_quad_px(camera, walkway, vp, max_y) {
        fb.fill_polygon(&poly, Color::rgb(18, 20, 28));
    }

    for row in (0..rows).rev() {
        let y0 = y_start + row as f32 * UPPER_TIER_DEPTH;
        let y1 = y0 + UPPER_TIER_DEPTH;
        let z0 = z_start + row as f32 * UPPER_TIER_RISE;
        let z1 = z0 + UPPER_TIER_RISE;
        let frac = row as f32 / (rows - 1).max(1) as f32;
        let color = style.stand_back.lerp(style.stand_front, 0.10 + 0.22 * frac);
        let quad = [
            Vec3::new(STAND_X0, y0, z0),
            Vec3::new(STAND_X1, y0, z0),
            Vec3::new(STAND_X1, y1, z1),
            Vec3::new(STAND_X0, y1, z1),
        ];
        if let Some(poly) = project_quad_px(camera, quad, vp, max_y) {
            fb.fill_polygon(&poly, color);
            fb.draw_line_aa(
                poly[0].0 as f32,
                poly[0].1 as f32,
                poly[1].0 as f32,
                poly[1].1 as f32,
                color.shade(1.4),
            );
        }
        draw_crowd(
            fb,
            camera,
            vp,
            cutoff,
            style,
            100 + row as u32,
            y0,
            y1,
            z0,
            z1,
            time_seconds,
        );
    }

    // Techo en voladizo sobre la platea alta.
    let roof_y = y_start + rows as f32 * UPPER_TIER_DEPTH;
    let roof_z = z_start + rows as f32 * UPPER_TIER_RISE + 1.6;
    // Columnas de sostén: del borde del techo hacia abajo, una cada 24 m.
    let mut column_x = STAND_X0 + 12.0;
    while column_x < STAND_X1 {
        if let (Some(top), Some(base)) = (
            project_px(camera, Vec3::new(column_x, roof_y, roof_z), vp, max_y),
            project_px(camera, Vec3::new(column_x, y_start - 2.5, z_start - 1.2), vp, max_y),
        ) {
            fb.blend_line(top.0, top.1, base.0, base.1, Color::rgb(4, 5, 8), 0.45);
            fb.blend_line(top.0 + 1, top.1, base.0 + 1, base.1, Color::rgb(70, 78, 96), 0.20);
        }
        column_x += 24.0;
    }
    let roof = [
        Vec3::new(STAND_X0, roof_y, roof_z),
        Vec3::new(STAND_X1, roof_y, roof_z),
        Vec3::new(STAND_X1, roof_y + 9.0, roof_z + 2.6),
        Vec3::new(STAND_X0, roof_y + 9.0, roof_z + 2.6),
    ];
    if let Some(poly) = project_quad_px(camera, roof, vp, max_y) {
        // Tres franjas: el alero (más claro) se apaga hacia arriba.
        let mix = |a: i32, b: i32, t: f32| a + ((b - a) as f32 * t) as i32;
        for (i, shade) in [1.0f32, 0.72, 0.5].iter().enumerate() {
            let t0 = i as f32 / 3.0;
            let t1 = (i + 1) as f32 / 3.0;
            let strip = [
                (mix(poly[0].0, poly[3].0, t0), mix(poly[0].1, poly[3].1, t0)),
                (mix(poly[1].0, poly[2].0, t0), mix(poly[1].1, poly[2].1, t0)),
                (mix(poly[1].0, poly[2].0, t1), mix(poly[1].1, poly[2].1, t1)),
                (mix(poly[0].0, poly[3].0, t1), mix(poly[0].1, poly[3].1, t1)),
            ];
            fb.fill_polygon(&strip, Color::rgb(10, 12, 18).shade(*shade));
        }
        // Filo iluminado del alero.
        fb.draw_line_aa(
            poly[0].0 as f32,
            poly[0].1 as f32,
            poly[1].0 as f32,
            poly[1].1 as f32,
            Color::rgb(96, 106, 128),
        );
    }
}

/// Boca del túnel de vestuarios, en el centro de la tribuna.
///
/// Se dibuja sobre las gradas y debajo de los carteles, así los carteles tapan
/// la base como en una cancha real.
fn draw_tunnel(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
) {
    if !style.tunnel {
        return;
    }
    let max_y = cutoff - 1;
    let cx = PITCH_LENGTH * 0.5;
    let half_w = 5.2;
    let y = STAND_BASE_Y + 1.4;
    let height = 3.4;

    // Marco exterior del túnel.
    let frame = [
        Vec3::new(cx - half_w - 0.8, y, 0.0),
        Vec3::new(cx + half_w + 0.8, y, 0.0),
        Vec3::new(cx + half_w + 0.8, y, height + 0.7),
        Vec3::new(cx - half_w - 0.8, y, height + 0.7),
    ];
    if let Some(poly) = project_quad_px(camera, frame, vp, max_y) {
        fb.fill_polygon(&poly, Color::rgb(84, 92, 110));
    }
    // Boca oscura: interior en penumbra con un arco escalonado arriba.
    let mouth = [
        Vec3::new(cx - half_w, y, 0.0),
        Vec3::new(cx + half_w, y, 0.0),
        Vec3::new(cx + half_w, y, height),
        Vec3::new(cx - half_w, y, height),
    ];
    if let Some(poly) = project_quad_px(camera, mouth, vp, max_y) {
        fb.fill_polygon(&poly, Color::rgb(5, 6, 9));
        // Arco: tres franjas cada vez más angostas sobre la parte alta de la
        // boca, para que el túnel no sea un rectángulo perfecto.
        let left = poly[0].0.min(poly[3].0);
        let right = poly[1].0.max(poly[2].0);
        let top = poly[2].1.min(poly[3].1);
        let bottom = poly[0].1.max(poly[1].1);
        let width = (right - left).max(1);
        let height = (bottom - top).max(1);
        for (i, shade) in [0.30f32, 0.55, 0.8].iter().enumerate() {
            let inset = (width as f32 * 0.16 * (i as f32 + 1.0)) as i32;
            fb.blend_rect(
                left + inset,
                top + (height as f32 * (0.12 + 0.18 * i as f32)) as i32,
                (width - inset * 2).max(1),
                (height as f32 * 0.10).max(1.0) as i32,
                Color::rgb(10, 12, 16),
                *shade,
            );
        }
        // Luz interior al ras del piso.
        fb.blend_rect(
            left + width / 4,
            bottom - (height as f32 * 0.18) as i32,
            (width / 2).max(1),
            (height as f32 * 0.12).max(1.0) as i32,
            Color::rgb(60, 78, 64),
            0.45,
        );
    }
    // Cartel iluminado sobre la boca.
    let sign = [
        Vec3::new(cx - half_w, y, height + 0.9),
        Vec3::new(cx + half_w, y, height + 0.9),
        Vec3::new(cx + half_w, y, height + 1.5),
        Vec3::new(cx - half_w, y, height + 1.5),
    ];
    if let Some(poly) = project_quad_px(camera, sign, vp, max_y) {
        fb.fill_polygon(&poly, Color::rgb(36, 148, 96));
    }
    // Dos siluetas de jugadores saliendo del túnel.
    for (i, kit) in [Color::rgb(200, 48, 48), Color::rgb(48, 96, 200)]
        .iter()
        .enumerate()
    {
        let x = cx - 1.6 + i as f32 * 3.2;
        if let Some(p) = camera.project_point(Vec3::new(x, y - 0.6, 0.0), vp) {
            if p.x.is_finite() && p.y.is_finite() {
                let r = ((0.5 * p.scale) as i32).clamp(1, 4);
                let px = p.x.round() as i32;
                let py = p.y.round() as i32;
                // Recortado a la franja del estadio: la silueta no puede
                // invadir la cancha que se dibuja después.
                if py - r * 3 < max_y {
                    fb.fill_circle(px, py - r * 2, r, *kit);
                }
                let top = (py - r).min(max_y - 1);
                let bottom = (py + r).min(max_y);
                if bottom > top {
                    fb.fill_rect(px - r / 2, top, r.max(1), bottom - top, *kit);
                }
            }
        }
    }
}

/// Banderas colgadas en el frente de la tribuna con variación determinista.
fn draw_banners(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
) {
    if !style.banners {
        return;
    }
    let max_y = cutoff - 1;
    let y = STAND_BASE_Y - 0.4;
    let count = 9u32;
    for i in 0..count {
        let span = PITCH_LENGTH + 8.0;
        let x0 = -4.0 + i as f32 * span / count as f32;
        let x1 = x0 + 8.6;
        let z0 = 1.5 + hash_unit(style.seed, i, 201, 1) * 0.5;
        let z1 = z0 + 1.05;
        let quad = [
            Vec3::new(x0, y, z0),
            Vec3::new(x1, y, z0),
            Vec3::new(x1, y, z1),
            Vec3::new(x0, y, z1),
        ];
        let Some(poly) = project_quad_px(camera, quad, vp, max_y) else {
            continue;
        };
        let primary = style.ad_colors[hash_index(style.seed, i, 211, 2, style.ad_colors.len())];
        let secondary =
            style.crowd_colors[hash_index(style.seed, i, 223, 3, style.crowd_colors.len())];
        fb.fill_polygon(&poly, primary);
        // Franja central: cada bandera queda distinta pero estable.
        let stripe_w = 1.2 + hash_unit(style.seed, i, 227, 4) * 1.8;
        let sx = x0 + 2.0 + hash_unit(style.seed, i, 229, 5) * 2.5;
        let stripe = [
            Vec3::new(sx, y, z0),
            Vec3::new(sx + stripe_w, y, z0),
            Vec3::new(sx + stripe_w, y, z1),
            Vec3::new(sx, y, z1),
        ];
        if let Some(sp) = project_quad_px(camera, stripe, vp, max_y) {
            fb.fill_polygon(&sp, secondary);
        }
        // Borde inferior colgante.
        fb.draw_line_aa(
            poly[0].0 as f32,
            poly[0].1 as f32,
            poly[1].0 as f32,
            poly[1].1 as f32,
            primary.shade(0.6),
        );
    }
}

// ---------------------------------------------------------------------------
// Carteles publicitarios
// ---------------------------------------------------------------------------

const AD_LABELS: [&str; 6] = [
    "RUSTBALL", "RB-SIM", "OFFLINE", "RB CORE", "RUSTBALL", "SUPERSUB",
];

fn draw_ad_boards(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
) {
    if !style.ad_boards {
        return;
    }
    let board_y = PITCH_WIDTH + 1.0;
    let board_h = 1.15;
    let board_w = 7.5;
    let count = (PITCH_LENGTH / board_w).ceil().max(1.0) as u32;
    let max_y = cutoff - 1;
    let palette = style.ad_colors.len();
    for i in 0..count {
        let x0 = i as f32 * board_w - 2.0;
        let x1 = (x0 + board_w - 0.6).min(PITCH_LENGTH + 2.0);
        if x1 <= x0 {
            continue;
        }
        let quad = [
            Vec3::new(x0, board_y, 0.0),
            Vec3::new(x1, board_y, 0.0),
            Vec3::new(x1, board_y, board_h),
            Vec3::new(x0, board_y, board_h),
        ];
        let Some(poly) = project_quad_px(camera, quad, vp, max_y) else {
            continue;
        };
        let color = style.ad_colors[i as usize % palette];
        fb.fill_polygon(&poly, color);
        // Espesor del cartel: cara superior en perspectiva y sombra al pie.
        let top_quad = [
            Vec3::new(x0, board_y, board_h),
            Vec3::new(x1, board_y, board_h),
            Vec3::new(x1, board_y + 0.45, board_h + 0.06),
            Vec3::new(x0, board_y + 0.45, board_h + 0.06),
        ];
        if let Some(top) = project_quad_px(camera, top_quad, vp, max_y) {
            fb.fill_polygon(&top, color.shade(1.55));
        }
        // Borde superior iluminado.
        fb.draw_line(poly[2].0, poly[2].1, poly[3].0, poly[3].1, color.shade(1.6));
        fb.blend_line(poly[0].0, poly[0].1, poly[1].0, poly[1].1, Color::BLACK, 0.35);
        draw_ad_label(fb, &poly, i, color);
    }
}

fn draw_ad_label(fb: &mut Framebuffer, poly: &[(i32, i32); 4], index: u32, color: Color) {
    let min_x = poly.iter().map(|p| p.0).min().unwrap_or(0);
    let max_x = poly.iter().map(|p| p.0).max().unwrap_or(0);
    let min_y = poly.iter().map(|p| p.1).min().unwrap_or(0);
    let max_y = poly.iter().map(|p| p.1).max().unwrap_or(0);
    let label = AD_LABELS[index as usize % AD_LABELS.len()];
    let text_w = text::text_width(label, 1);
    let text_h = text::text_height(1);
    if max_x - min_x < text_w + 4 || max_y - min_y < text_h + 2 || min_y < 0 {
        return;
    }
    text::draw_text(
        fb,
        (min_x + max_x) / 2 - text_w / 2,
        (min_y + max_y) / 2 - text_h / 2,
        label,
        color.shade(1.9),
        1,
    );
}

// ---------------------------------------------------------------------------
// Torres de luz
// ---------------------------------------------------------------------------

fn draw_glow(fb: &mut Framebuffer, cx: i32, cy: i32, radius: i32, color: Color, strength: f32) {
    if radius <= 0 || strength <= 0.0 {
        return;
    }
    let r2 = (radius * radius) as f32;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let d2 = (dx * dx + dy * dy) as f32;
            if d2 > r2 {
                continue;
            }
            let falloff = 1.0 - (d2 / r2).sqrt();
            let alpha = (strength * falloff * falloff).clamp(0.0, 1.0);
            if alpha > 0.01 {
                fb.blend_pixel(cx + dx, cy + dy, color, alpha);
            }
        }
    }
}

fn draw_floodlights(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
) {
    if !style.floodlights {
        return;
    }
    let count = style.light_towers.max(1) as u32;
    let tower_y = PITCH_WIDTH + 85.0;
    let tower_h = 26.0;
    let thickness = ((fb.height() as i32) / 240).clamp(1, 4);
    let max_y = cutoff - 1;
    for i in 0..count {
        let x = PITCH_LENGTH * (i as f32 + 0.5) / count as f32;
        let Some(base) = project_px(camera, Vec3::new(x, tower_y, 0.0), vp, max_y) else {
            continue;
        };
        let Some(top) = project_px(camera, Vec3::new(x, tower_y, tower_h), vp, max_y) else {
            continue;
        };
        // Palo de la torre.
        fb.draw_line_thick(
            base.0,
            base.1,
            top.0,
            top.1,
            thickness,
            Color::rgb(58, 64, 78),
        );

        let panel_w = ((fb.height() as f32) * 0.055).round().clamp(6.0, 34.0) as i32;
        let panel_h = (panel_w / 2).max(3);
        // Halo detrás del panel: bloom contenido (núcleo brillante y un halo
        // corto) para que las torres no se coman el cielo.
        if style.halo_strength > 0.0 {
            draw_glow(
                fb,
                top.0,
                top.1,
                (panel_w * 3 / 2).max(5),
                style.light_color,
                style.halo_strength * 1.1,
            );
            draw_glow(
                fb,
                top.0,
                top.1,
                (panel_w / 2).max(2),
                style.light_color,
                (style.halo_strength * 1.8).min(1.0),
            );
            // Derrame tenue de luz sobre la tribuna de abajo.
            fb.blend_ellipse(
                top.0,
                top.1 + panel_w,
                panel_w,
                (panel_w as f32 * 1.6) as i32,
                style.light_color,
                style.halo_strength * 0.06,
            );
        }
        // Panel con grilla de luces.
        let px = top.0 - panel_w / 2;
        let py = top.1 - panel_h / 2;
        fb.fill_rect(px, py, panel_w, panel_h, Color::rgb(16, 18, 24));
        let cols = (panel_w / 3).clamp(2, 8);
        let rows = 3;
        for row in 0..rows {
            for col in 0..cols {
                let lx = px + 1 + col * (panel_w - 2).max(1) / cols;
                let ly = py + 1 + row * (panel_h - 2).max(1) / rows;
                fb.fill_rect(lx, ly, (panel_w / 18).max(1), 1, style.light_color);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// API pública
// ---------------------------------------------------------------------------

/// Dibuja la presentación del estadio en la franja superior de la pantalla.
///
/// No limpia el framebuffer ni pinta la cancha: la cancha se dibuja después
/// con [`crate::pitch::draw_pitch_field`] (o directamente con
/// [`draw_match_view`]). Si la cámara no mira hacia la cancha, no dibuja nada.
pub fn draw_stadium(fb: &mut Framebuffer, camera: &Camera, style: &StadiumStyle) {
    draw_stadium_at(fb, camera, style, 0.0);
}

/// Igual que [`draw_stadium`] pero con un tiempo en segundos para animar al
/// público (ola y parpadeo).
///
/// La animación es determinista: el mismo tiempo produce exactamente el mismo
/// cuadro, sin estado ni RNG. Un tiempo negativo o no finito se trata como `0`.
pub fn draw_stadium_at(
    fb: &mut Framebuffer,
    camera: &Camera,
    style: &StadiumStyle,
    time_seconds: f32,
) {
    let vp = viewport(fb);
    let Some((horizon, cutoff)) = presentation_band(camera, vp) else {
        // Cámara fuera del encuadre de transmisión (primer plano de set piece,
        // arco de cerca): se pinta un cielo suave para no dejar el fondo negro.
        draw_sky_fallback(fb, style);
        return;
    };
    // La animación del público se cuantiza a 18 Hz: a esa frecuencia no se
    // nota el salto y la franja entera se puede reutilizar entre cuadros.
    let (tick, time) = quantized_animation(time_seconds);
    if blit_cached_band(fb, camera, style, tick, cutoff) {
        return;
    }
    draw_sky(fb, horizon, style);
    draw_sky_clouds(fb, horizon, style);
    draw_sky_stars(fb, horizon, style);
    draw_sky_moon(fb, horizon, style);
    draw_stand_backdrop(fb, horizon, cutoff, style);
    draw_upper_deck(fb, camera, vp, cutoff, style, time);
    draw_stands(fb, camera, vp, cutoff, style, time);
    draw_roof_shadow(fb, camera, vp, cutoff, style);
    draw_tunnel(fb, camera, vp, cutoff, style);
    draw_banners(fb, camera, vp, cutoff, style);
    draw_ad_boards(fb, camera, vp, cutoff, style);
    draw_floodlights(fb, camera, vp, cutoff, style);
    // Guardar la franja cuesta una copia de ~1 MB: sólo se hace cuando la
    // escena se repite (cámara y estilo quietos). Con la cámara en movimiento
    // el cuadro nunca se reusaría y la copia sería puro costo.
    let repeated = STADIUM_LAST.with(|last| {
        let mut last = last.borrow_mut();
        let key = (*camera, *style, tick);
        let repeated = last.as_ref() == Some(&key);
        *last = Some(key);
        repeated
    });
    if repeated {
        store_band(fb, camera, style, tick, cutoff);
    }
}

// ---------------------------------------------------------------------------
// Caché de la franja de estadio
// ---------------------------------------------------------------------------

/// Frecuencia a la que se cuantiza la animación del público. 18 Hz está por
/// encima de lo que se distingue en una tribuna lejana y por debajo de 60, así
/// varios cuadros seguidos comparten el mismo dibujo.
const STADIUM_CACHE_HZ: f32 = 18.0;

/// Cuantiza el tiempo a la grilla de animación y devuelve `(tick, segundos)`.
fn quantized_animation(time_seconds: f32) -> (u32, f32) {
    let time = if time_seconds.is_finite() {
        time_seconds.max(0.0)
    } else {
        0.0
    };
    let tick = (time * STADIUM_CACHE_HZ) as u32;
    (tick, tick as f32 / STADIUM_CACHE_HZ)
}

/// Franja superior de la pantalla (cielo + tribunas) ya dibujada.
///
/// La franja es opaca: el cielo y el fondo de tribuna se pintan primero a
/// pantalla completa, así el resultado no depende de lo que hubiera abajo y se
/// puede copiar tal cual.
struct StadiumBand {
    camera: Camera,
    style: StadiumStyle,
    tick: u32,
    width: usize,
    height: usize,
    cutoff: i32,
    pixels: Vec<u32>,
}

thread_local! {
    /// Última franja dibujada de este hilo (una entrada alcanza: el partido
    /// alterna entre cuadros de la misma cámara).
    static STADIUM_BAND: RefCell<Option<StadiumBand>> = RefCell::new(None);
    /// Clave del último cuadro dibujado, para no copiar la franja mientras la
    /// cámara se mueve.
    static STADIUM_LAST: RefCell<Option<(Camera, StadiumStyle, u32)>> = RefCell::new(None);
}

/// Copia la franja cacheada si coincide cámara, estilo, tick y tamaño.
fn blit_cached_band(
    fb: &mut Framebuffer,
    camera: &Camera,
    style: &StadiumStyle,
    tick: u32,
    cutoff: i32,
) -> bool {
    STADIUM_BAND.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(band) = slot.as_mut() else {
            return false;
        };
        if band.camera != *camera
            || band.style != *style
            || band.tick != tick
            || band.width != fb.width()
            || band.height != fb.height()
            || band.cutoff != cutoff
        {
            return false;
        }
        let length = band.cutoff.max(0) as usize * band.width;
        fb.pixels_mut()[..length].copy_from_slice(&band.pixels[..length]);
        true
    })
}

/// Guarda la franja recién dibujada, reutilizando la memoria de la anterior.
fn store_band(
    fb: &Framebuffer,
    camera: &Camera,
    style: &StadiumStyle,
    tick: u32,
    cutoff: i32,
) {
    STADIUM_BAND.with(|slot| {
        let mut slot = slot.borrow_mut();
        let band = slot.get_or_insert_with(|| StadiumBand {
            camera: *camera,
            style: *style,
            tick,
            width: fb.width(),
            height: fb.height(),
            cutoff,
            pixels: Vec::new(),
        });
        band.camera = *camera;
        band.style = *style;
        band.tick = tick;
        band.width = fb.width();
        band.height = fb.height();
        band.cutoff = cutoff;
        let length = cutoff.max(0) as usize * fb.width();
        band.pixels.clear();
        band.pixels.extend_from_slice(&fb.pixels()[..length]);
    });
}

/// Pinta el terreno alrededor de la cancha desde la línea de banda lejana
/// hacia abajo. Se resuelve en espacio de pantalla para no depender de que
/// todos los vértices del mundo queden delante de la cámara.
fn draw_ground(fb: &mut Framebuffer, camera: &Camera, style: &StadiumStyle) {
    let vp = viewport(fb);
    let Some((_, cutoff)) = presentation_band(camera, vp) else {
        return;
    };
    let h = fb.height() as i32;
    let w = fb.width() as i32;
    if cutoff >= h {
        return;
    }
    let rows = h - cutoff;
    for y in cutoff..h {
        let t = (y - cutoff) as f32 / rows as f32;
        // Se oscurece hacia el pie de la pantalla para dar profundidad.
        let color = style.ground.lerp(style.ground.shade(0.62), t);
        fb.fill_rect(0, y, w, 1, color);
    }
}

/// Compone la vista de partido: estadio arriba, terreno y cancha encima.
///
/// Es el orden correcto de capas: el estadio primero, la cancha después.
pub fn draw_match_view(fb: &mut Framebuffer, camera: &Camera, style: &StadiumStyle) {
    draw_match_view_at(fb, camera, style, 0.0);
}

/// Igual que [`draw_match_view`] con tiempo para animar la tribuna.
pub fn draw_match_view_at(
    fb: &mut Framebuffer,
    camera: &Camera,
    style: &StadiumStyle,
    time_seconds: f32,
) {
    draw_match_view_at_with_referee(fb, camera, style, time_seconds, None);
}

/// Igual que [`draw_match_view_at`], pero ubicando al árbitro según el partido.
pub fn draw_match_view_at_with_referee(
    fb: &mut Framebuffer,
    camera: &Camera,
    style: &StadiumStyle,
    time_seconds: f32,
    referee: Option<RefereeLook>,
) {
    draw_match_view_full(
        fb,
        camera,
        style,
        &SurfaceStyle::default(),
        Weather::Clear,
        &WeatherStyle::default(),
        time_seconds,
        referee,
    );
}

/// Vista de partido completa: estadio, terreno, cancha con superficie
/// configurable, detalles, clima y árbitro.
///
/// Es la composición de mayor nivel del crate, pensada para el bucle de un
/// partido real. La superficie mojada (con brillo y charcos) y el clima se
/// combinan; todo es determinista para un mismo `time_seconds`.
#[allow(clippy::too_many_arguments)]
pub fn draw_match_view_full(
    fb: &mut Framebuffer,
    camera: &Camera,
    style: &StadiumStyle,
    surface: &SurfaceStyle,
    weather: Weather,
    weather_style: &WeatherStyle,
    time_seconds: f32,
    referee: Option<RefereeLook>,
) {
    draw_match_view_layers(
        fb,
        camera,
        style,
        surface,
        weather,
        weather_style,
        time_seconds,
        Some(referee),
    );
}

/// Igual que [`draw_match_view_full`] pero sin árbitro 2D: el llamador lo
/// dibuja por su cuenta sobre la cancha (el partido lo hace en 3D con la malla
/// del jugador y kit de árbitro).
#[allow(clippy::too_many_arguments)]
pub fn draw_match_view_full_without_referee(
    fb: &mut Framebuffer,
    camera: &Camera,
    style: &StadiumStyle,
    surface: &SurfaceStyle,
    weather: Weather,
    weather_style: &WeatherStyle,
    time_seconds: f32,
) {
    draw_match_view_layers(
        fb,
        camera,
        style,
        surface,
        weather,
        weather_style,
        time_seconds,
        None,
    );
}

/// Capas comunes de la vista de partido; `referee` en `None` deja al árbitro
/// fuera para que lo dibuje el llamador.
#[allow(clippy::too_many_arguments)]
fn draw_match_view_layers(
    fb: &mut Framebuffer,
    camera: &Camera,
    style: &StadiumStyle,
    surface: &SurfaceStyle,
    weather: Weather,
    weather_style: &WeatherStyle,
    time_seconds: f32,
    referee: Option<Option<RefereeLook>>,
) {
    draw_stadium_at(fb, camera, style, time_seconds);
    draw_ground(fb, camera, style);
    crate::pitch::draw_pitch_field_styled(fb, camera, surface);
    match referee {
        Some(referee) => crate::pitch::draw_pitch_details_with(fb, camera, referee),
        None => crate::pitch::draw_pitch_details_without_referee(fb, camera),
    }
    draw_weather(fb, weather, weather_style, time_seconds);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_camera() -> Camera {
        Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5))
    }

    const SENTINEL: Color = Color::rgb(255, 0, 255);

    fn painted_in_band(fb: &Framebuffer, y0: usize, y1: usize) -> usize {
        let mut count = 0;
        for y in y0..y1.min(fb.height()) {
            for x in 0..fb.width() {
                if fb.get_pixel(x as i32, y as i32) != Some(SENTINEL) {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn tiny_framebuffers_do_not_panic() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17), (320, 180)] {
            let mut fb = Framebuffer::new(w, h);
            draw_stadium(&mut fb, &camera, &style);
            assert_eq!(fb.width(), w.max(1));
            assert_eq!(fb.height(), h.max(1));
        }
    }

    #[test]
    fn drawing_is_deterministic() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        let mut a = Framebuffer::new(320, 180);
        let mut b = Framebuffer::new(320, 180);
        draw_stadium(&mut a, &camera, &style);
        draw_stadium(&mut b, &camera, &style);
        assert_eq!(a.pixels(), b.pixels());

        let mut c = Framebuffer::new(320, 180);
        let mut d = Framebuffer::new(320, 180);
        draw_match_view(&mut c, &camera, &style);
        draw_match_view(&mut d, &camera, &style);
        assert_eq!(c.pixels(), d.pixels());
    }

    #[test]
    fn stadium_structures_stay_above_the_far_touchline() {
        const SENTINEL: Color = Color::rgb(255, 0, 255);
        let vp = (1280u32, 720u32);
        // Cámaras de banda de todos los niveles: baja pegada al césped, media,
        // aérea y las de pelota parada, con el foco sobre la cancha.
        let focus = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
        let mut cameras = vec![
            Camera::new(
                Vec3::new(focus.x, -4.0, 2.2),
                Vec3::new(focus.x, focus.y, 0.0),
                27f32.to_radians(),
            ),
            Camera::new(
                Vec3::new(focus.x, -9.5, 5.9),
                Vec3::new(focus.x, focus.y, 0.0),
                27f32.to_radians(),
            ),
            Camera::new(
                Vec3::new(focus.x, -18.0, 18.9),
                Vec3::new(focus.x, focus.y, 0.0),
                38f32.to_radians(),
            ),
            Camera::broadcast(focus),
        ];
        for kind in crate::pitch::SetPieceKind::ALL {
            cameras.push(Camera::set_piece(focus, kind));
        }
        for camera in cameras {
            // Contrato del módulo: el estadio se dibuja estrictamente arriba
            // de la proyección de la línea de banda lejana (el borde superior
            // del campo). La cancha se pinta después, así que nada del estadio
            // (tribunas, techo, túnel, carteles, torres) puede invadir el
            // césped, y la composición lo garantiza por orden de capas.
            let Some(far_line) = camera.project(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH), vp)
            else {
                continue;
            };
            let cutoff = (far_line.y.round() as i32).clamp(0, vp.1 as i32);
            if cutoff <= 0 {
                continue;
            }
            let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
            fb.clear(SENTINEL);
            draw_stadium_at(&mut fb, &camera, &StadiumStyle::default(), 3.0);
            let mut painted_below = 0usize;
            for y in cutoff..vp.1 as i32 {
                for x in 0..vp.0 as i32 {
                    if fb.get_pixel(x, y) != Some(SENTINEL) {
                        painted_below += 1;
                    }
                }
            }
            assert_eq!(
                painted_below, 0,
                "el estadio invadió la cancha con la cámara {camera:?}"
            );
        }
    }

    #[test]
    fn paints_upper_zone_without_invading_lower_zone() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        let mut fb = Framebuffer::new(640, 360);
        fb.clear(SENTINEL);
        draw_stadium(&mut fb, &camera, &style);
        let h = fb.height();
        let top = painted_in_band(&fb, 0, h / 4);
        let bottom = painted_in_band(&fb, h * 3 / 4, h);
        assert!(top > 0, "la zona superior debe tener contenido");
        assert_eq!(bottom, 0, "la zona inferior no debe tocarse");
    }

    #[test]
    fn style_controls_crowd_and_lights() {
        let camera = test_camera();
        let mut base = Framebuffer::new(480, 270);
        draw_stadium(&mut base, &camera, &StadiumStyle::default());

        let mut no_crowd = Framebuffer::new(480, 270);
        let style = StadiumStyle {
            crowd_density: 0.0,
            ..Default::default()
        };
        draw_stadium(&mut no_crowd, &camera, &style);
        assert_ne!(base.pixels(), no_crowd.pixels());

        let mut no_lights = Framebuffer::new(480, 270);
        let style = StadiumStyle {
            floodlights: false,
            ..Default::default()
        };
        draw_stadium(&mut no_lights, &camera, &style);
        assert_ne!(base.pixels(), no_lights.pixels());
    }

    #[test]
    fn match_view_draws_stadium_and_pitch() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        let mut fb = Framebuffer::new(640, 360);
        draw_match_view(&mut fb, &camera, &style);
        // El césped está presente.
        assert!(
            fb.pixels().iter().any(|pixel| {
                let color = Color(*pixel);
                color.g() > color.r() && color.g() > color.b() && color.g() > 80
            }),
            "no se pintó césped"
        );
        // Arriba quedó la presentación (cielo/tribuna), no el verde del campo.
        let top = fb.get_pixel(fb.width() as i32 / 2, 0).unwrap();
        let is_grass =
            |color: Color| color.g() > color.r() && color.g() > color.b() && color.g() > 80;
        assert!(!is_grass(top), "arriba hay césped: {top:?}");
        assert_ne!(top, Color(0));
    }

    #[test]
    fn weather_changes_the_stadium_palette() {
        let clear = StadiumStyle::for_weather(Weather::Clear);
        let rain = StadiumStyle::for_weather(Weather::Rain);
        assert_ne!(clear.sky_horizon, rain.sky_horizon);
        assert!(
            clear.sky_horizon.r() > clear.sky_horizon.b(),
            "el despejado debe tener horizonte cálido"
        );
        assert!(
            rain.sky_horizon.b() > rain.sky_horizon.r(),
            "la lluvia debe enfriar el horizonte"
        );
        assert!(clear.halo_strength > rain.halo_strength);
        // El resto del estilo se conserva y es determinista.
        assert_eq!(clear.crowd_density, StadiumStyle::default().crowd_density);
        assert_eq!(rain, StadiumStyle::for_weather(Weather::Rain));
    }

    #[test]
    fn odd_camera_is_safe() {
        let camera = Camera::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 10.0, 5.0),
            45f32.to_radians(),
        );
        let mut fb = Framebuffer::new(64, 64);
        draw_stadium(&mut fb, &camera, &StadiumStyle::default());
    }

    #[test]
    fn draw_stadium_matches_zero_time_variant() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        let mut plain = Framebuffer::new(320, 180);
        let mut timed = Framebuffer::new(320, 180);
        draw_stadium(&mut plain, &camera, &style);
        draw_stadium_at(&mut timed, &camera, &style, 0.0);
        assert_eq!(plain.pixels(), timed.pixels());

        let mut plain_view = Framebuffer::new(320, 180);
        let mut timed_view = Framebuffer::new(320, 180);
        draw_match_view(&mut plain_view, &camera, &style);
        draw_match_view_at(&mut timed_view, &camera, &style, 0.0);
        assert_eq!(plain_view.pixels(), timed_view.pixels());
    }

    #[test]
    fn crowd_animation_is_deterministic_by_time() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        let render = |t: f32| {
            let mut fb = Framebuffer::new(320, 180);
            draw_stadium_at(&mut fb, &camera, &style, t);
            fb.pixels().to_vec()
        };
        // Mismo tiempo => mismos píxeles.
        assert_eq!(render(0.0), render(0.0));
        assert_eq!(render(3.5), render(3.5));
        // Distinto tiempo => cambia el público.
        assert_ne!(render(0.0), render(3.5));
        assert_ne!(render(1.0), render(9.25));

        // Sin público el tiempo no cambia nada: la animación es sólo tribuna.
        let empty = StadiumStyle {
            crowd_density: 0.0,
            ..Default::default()
        };
        let render_empty = |t: f32| {
            let mut fb = Framebuffer::new(320, 180);
            draw_stadium_at(&mut fb, &camera, &empty, t);
            fb.pixels().to_vec()
        };
        assert_eq!(render_empty(0.0), render_empty(9.0));
    }

    #[test]
    fn stadium_band_is_cached_at_the_animation_frequency() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        let render = |t: f32| {
            let mut fb = Framebuffer::new(320, 180);
            draw_stadium_at(&mut fb, &camera, &style, t);
            fb.pixels().to_vec()
        };
        // Dos tiempos dentro del mismo tick de 18 Hz producen el mismo cuadro.
        let t0 = 2.0;
        assert_eq!(render(t0), render(t0 + 1.0 / 40.0));
        // Un tick después sí cambia.
        assert_ne!(render(t0), render(t0 + 0.1));
        // La copia cacheada es idéntica al dibujo fresco: se borra la caché y
        // se compara el segundo dibujo (que sí pega en la caché) con el primero.
        STADIUM_BAND.with(|slot| *slot.borrow_mut() = None);
        let fresh = render(t0);
        let cached = render(t0);
        assert_eq!(fresh, cached);
        // Un framebuffer de otro tamaño invalida la entrada.
        let mut other = Framebuffer::new(321, 180);
        draw_stadium_at(&mut other, &camera, &style, t0);
    }

    #[test]
    fn animated_stadium_handles_tiny_framebuffers_and_odd_times() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        for (w, h) in [(1, 1), (2, 3), (9, 7), (33, 17)] {
            for t in [-5.0, 0.0, 0.016, 33.3, 1.0e6, f32::NAN, f32::INFINITY] {
                let mut fb = Framebuffer::new(w, h);
                draw_stadium_at(&mut fb, &camera, &style, t);
            }
        }
    }

    #[test]
    fn new_layers_can_be_toggled() {
        let camera = test_camera();
        let base = StadiumStyle::default();
        let mut full = Framebuffer::new(480, 270);
        draw_stadium(&mut full, &camera, &base);
        for (label, style) in [
            (
                "upper_deck",
                StadiumStyle {
                    upper_deck: false,
                    ..base
                },
            ),
            (
                "tunnel",
                StadiumStyle {
                    tunnel: false,
                    ..base
                },
            ),
            (
                "banners",
                StadiumStyle {
                    banners: false,
                    ..base
                },
            ),
        ] {
            let mut fb = Framebuffer::new(480, 270);
            draw_stadium(&mut fb, &camera, &style);
            assert_ne!(
                fb.pixels(),
                full.pixels(),
                "la capa {label} apagada debe cambiar el cuadro"
            );
        }
    }

    #[test]
    fn full_match_view_reacts_to_weather_and_surface() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        let weather_style = WeatherStyle::default();
        let render = |surface: &SurfaceStyle, weather: Weather| {
            let mut fb = Framebuffer::new(480, 270);
            draw_match_view_full(
                &mut fb,
                &camera,
                &style,
                surface,
                weather,
                &weather_style,
                0.4,
                None,
            );
            fb.pixels().to_vec()
        };
        let dry = render(&SurfaceStyle::default(), Weather::Clear);
        let wet = render(&SurfaceStyle::wet(0.9), Weather::Clear);
        let rainy = render(
            &crate::weather::surface_for_weather(Weather::Rain),
            Weather::Rain,
        );
        assert_ne!(dry, wet, "la superficie mojada debe cambiar el cuadro");
        assert_ne!(dry, rainy, "la lluvia debe cambiar el cuadro");
        assert_eq!(
            rainy,
            render(
                &crate::weather::surface_for_weather(Weather::Rain),
                Weather::Rain
            ),
            "la vista completa debe ser determinista"
        );

        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17)] {
            let mut fb = Framebuffer::new(w, h);
            draw_match_view_full(
                &mut fb,
                &camera,
                &style,
                &SurfaceStyle::wet(1.0),
                Weather::Rain,
                &weather_style,
                3.2,
                None,
            );
        }
    }

    #[test]
    fn match_view_can_leave_the_referee_to_the_caller() {
        // El partido dibuja al árbitro en 3D después: la vista 2D no debe
        // pintarlo dos veces.
        let camera = test_camera();
        let style = StadiumStyle::default();
        let mut full = Framebuffer::new(480, 270);
        draw_match_view_full(
            &mut full,
            &camera,
            &style,
            &SurfaceStyle::default(),
            Weather::Clear,
            &WeatherStyle::default(),
            0.0,
            None,
        );
        let mut without = Framebuffer::new(480, 270);
        draw_match_view_full_without_referee(
            &mut without,
            &camera,
            &style,
            &SurfaceStyle::default(),
            Weather::Clear,
            &WeatherStyle::default(),
            0.0,
        );
        assert_ne!(
            full.pixels(),
            without.pixels(),
            "quitar el árbitro 2D debe cambiar el cuadro"
        );
        // El resto de la escena (estadio, césped, clima) es idéntico fuera de
        // la zona del árbitro.
        let different = full
            .pixels()
            .iter()
            .zip(without.pixels())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            different > 0 && different < full.pixels().len() / 4,
            "demasiado cambió al quitar al árbitro: {different}"
        );
    }
}
