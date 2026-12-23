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
use std::f32::consts::{FRAC_PI_2, PI, TAU};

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
    /// Si se dibujan tribunas de fondo detrás de cada arco.
    pub end_stands: bool,
    /// Cantidad de gradas (anillos) de cada tribuna de fondo.
    pub end_tiers: u8,
    /// Altura que sube cada grada de fondo, en metros.
    pub end_tier_rise: f32,
    /// Segmentos rectos del arco de esquina que une la tribuna lateral con la
    /// de fondo. 0 deja la esquina sin rellenar (el escalón entre ambas).
    pub corner_segments: u8,
    /// Radio en planta de la primera fila de la esquina, medido desde la
    /// esquina de la cancha, en metros. Con 3 (lo mismo que la separación de
    /// las tribunas) el arco es continuo con la lateral y con el fondo.
    pub corner_radius: f32,
    /// Viento 0..1 en la tribuna: agita banderas y tifo.
    pub wind: f32,
    /// Intensidad extra de flashes de cámara 0..1 (0 = los destellos normales,
    /// 1 = ráfaga de fotógrafos en el momento del gol).
    pub camera_flash: f32,
    /// Densidad de niebla 0..1: bruma sobre las tribunas y el haz de las torres.
    /// Con 0 no se dibuja nada (el costo es cero cuando el clima es despejado).
    pub fog: f32,
    /// Marcador del jumbotrón; `None` no lo dibuja.
    pub scoreboard: Option<Scoreboard>,
}

/// Datos del marcador 3D de la platea alta: resultado y minuto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scoreboard {
    pub home: u8,
    pub away: u8,
    /// Minuto de juego (0..=130).
    pub minute: u16,
}

impl Scoreboard {
    pub fn new(home: u8, away: u8, minute: u16) -> Self {
        Self {
            home,
            away,
            minute: minute.min(130),
        }
    }

    /// Texto del resultado, con el guion de los marcadores de estadio.
    pub fn score_text(&self) -> String {
        format!("{} - {}", self.home, self.away)
    }

    /// Texto del minuto, como se muestra en el jumbotrón.
    pub fn minute_text(&self) -> String {
        format!("{}'", self.minute)
    }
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
            end_stands: true,
            end_tiers: 4,
            end_tier_rise: 2.0,
            corner_segments: 6,
            corner_radius: 3.0,
            wind: 0.32,
            camera_flash: 0.0,
            fog: 0.0,
            scoreboard: None,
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
                wind: 0.20,
                fog: 0.10,
                ..base
            },
            // Lluvia fría: cielo plomizo y luces más azules y débiles.
            Weather::Rain => Self {
                sky_top: Color::rgb(6, 10, 24),
                sky_horizon: Color::rgb(34, 48, 68),
                light_color: Color::rgb(198, 216, 240),
                halo_strength: 0.20,
                ground: Color::rgb(18, 46, 30),
                wind: 0.70,
                fog: 0.62,
                ..base
            },
            // Nieve: aire gris claro, sin halo marcado.
            Weather::Snow => Self {
                sky_top: Color::rgb(22, 28, 44),
                sky_horizon: Color::rgb(96, 106, 124),
                light_color: Color::rgb(230, 236, 248),
                halo_strength: 0.26,
                ground: Color::rgb(30, 58, 38),
                wind: 0.45,
                fog: 0.46,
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

/// Proyecta una cara 3D recortándola contra el plano cercano y el horizonte.
///
/// A diferencia de [`project_quad_px`], un vértice detrás de la cámara no
/// descarta toda la cara: [`Camera::project_polygon`] la recorta y devuelve la
/// parte visible. Es lo que hace falta para las tribunas de fondo, que con
/// cámaras de pelota parada quedan a un lado y otro del ojo. La coordenada
/// vertical se acota a `max_y` (el corte del estadio) igual que el resto de la
/// presentación.
fn project_face_px(
    camera: &Camera,
    points: &[Vec3],
    vp: (u32, u32),
    max_y: i32,
) -> Option<Vec<(i32, i32)>> {
    if max_y < 0 || points.len() < 3 {
        return None;
    }
    let poly = camera.project_polygon(points, vp)?;
    if poly.len() < 3 {
        return None;
    }
    let upper = max_y.clamp(-COORD_LIMIT, COORD_LIMIT);
    let mut out = Vec::with_capacity(poly.len());
    for (x, y) in poly {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        out.push((
            (x.round() as i32).clamp(-COORD_LIMIT, COORD_LIMIT),
            (y.round() as i32).clamp(-COORD_LIMIT, upper),
        ));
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
    // Brillo de horizonte: segunda capa cálida sobre el último tercio del
    // cielo. El degradado de dos colores solo no alcanza a separar el azul
    // profundo del resplandor de la ciudad/reflectores; esta banda lo hace
    // sin un tercer color en la fórmula ni un pase extra por píxel.
    let glow_band = ((horizon as f32) * 0.30).round() as i32;
    if glow_band > 1 {
        let glow = style.sky_horizon.lerp(Color::rgb(184, 156, 148), 0.38);
        for i in 0..glow_band {
            let t = i as f32 / glow_band as f32;
            fb.blend_row_dithered(horizon - glow_band + i, glow, 0.12 * t * t);
        }
    }
    // Velo violeta en la mitad alta: separa el cenit del resto del degradado.
    let veil_band = (horizon / 2).max(1);
    let veil = style.sky_top.lerp(Color::rgb(34, 28, 62), 0.45);
    for i in 0..veil_band {
        let t = i as f32 / veil_band as f32;
        let alpha = 0.07 * (1.0 - t).powf(1.5);
        fb.blend_row_dithered(i, veil, alpha);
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
    const CELL_W: i32 = 6;
    const CELL_H: i32 = 4;
    if horizon <= CELL_H {
        return;
    }
    let w = fb.width() as i32;
    let rows = ((horizon - 2) as f32 / CELL_H as f32).ceil() as u32;
    let cols = (w as f32 / CELL_W as f32).ceil() as u32;
    for row in 0..rows {
        for col in 0..cols {
            let hash = hash_unit(style.seed, col, row, 91);
            let x =
                col as i32 * CELL_W + (hash_unit(style.seed, col, row, 93) * CELL_W as f32) as i32;
            let y =
                row as i32 * CELL_H + (hash_unit(style.seed, col, row, 97) * CELL_H as f32) as i32;
            if y >= horizon - 1 {
                continue;
            }
            // Vía Láctea: una franja diagonal donde las estrellas se juntan.
            // Sale de la posición, no de otro hash: es una cuenta barata.
            let band_center = horizon as f32 * 0.46 + (x - w / 2) as f32 * 0.22;
            let band =
                (1.0 - (y as f32 - band_center).abs() / (horizon as f32 * 0.18)).clamp(0.0, 1.0);
            let threshold = 0.86 - 0.075 * band;
            if hash < threshold {
                continue;
            }
            let bright = ((hash - threshold) / (1.0 - threshold)).clamp(0.0, 1.0);
            let tint = hash_unit(style.seed, col, row, 101);
            let color = if tint < 0.22 {
                Color::rgb(206, 218, 255)
            } else if tint > 0.84 {
                Color::rgb(255, 228, 198)
            } else {
                Color::rgb(188, 202, 228)
            }
            .lerp(Color::WHITE, bright * 0.6);
            let fade = 1.0 - (y as f32 / horizon as f32) * 0.45;
            let alpha = (0.20 + bright * 0.50) * fade;
            fb.blend_pixel(x, y, color, alpha);
            // Estrellas de primera magnitud: destello en cruz de cuatro píxeles.
            if hash > 0.992 {
                fb.blend_pixel(x - 1, y, color, alpha * 0.35);
                fb.blend_pixel(x + 1, y, color, alpha * 0.35);
                fb.blend_pixel(x, y - 1, color, alpha * 0.30);
                fb.blend_pixel(x, y + 1, color, alpha * 0.30);
            }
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
    for (factor, alpha) in [(6.0f32, 0.012f32), (4.0, 0.02), (2.6, 0.035), (1.7, 0.05)] {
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
    // Fase: un disco de sombra corrido deja un cuarto creciente. La posición
    // sale de la semilla, así la luna siempre tiene la misma fase.
    let phase = hash_unit(style.seed, 9, 5, 45);
    let shadow_dx = ((r as f32) * (0.25 + 0.75 * phase)) as i32;
    let shadow_dy = ((r as f32) * 0.25) as i32;
    fb.blend_ellipse(
        x + shadow_dx,
        y + shadow_dy,
        r,
        r,
        Color::rgb(16, 22, 40),
        0.78,
    );
    // Filo iluminado del lado del sol, para que la fase se lea redonda.
    fb.blend_ellipse(
        x - shadow_dx / 2,
        y - shadow_dy / 2,
        (r as f32 * 0.35) as i32,
        (r as f32 * 0.35) as i32,
        Color::rgb(250, 252, 255),
        0.18,
    );
    // Velo de nubes cruzando la luna: la integra con el cielo.
    fb.blend_ellipse(
        x,
        y + r / 2,
        r * 3,
        (r as f32 * 0.55) as i32,
        Color::rgb(90, 104, 136),
        0.10,
    );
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

/// Distancia de la primera fila de la tribuna de fondo detrás de la línea de
/// fondo (misma separación que la tribuna lateral respecto de la banda).
const END_STAND_BASE_X: f32 = 3.0;
/// Profundidad de cada grada de fondo en metros.
const END_TIER_DEPTH: f32 = 4.6;
/// Extremos de la tribuna de fondo a lo largo del eje `y`: llega hasta donde
/// llega la tribuna lateral, así las esquinas se cierran.
const END_STAND_Y0: f32 = -30.0;
const END_STAND_Y1: f32 = PITCH_WIDTH + 30.0;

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
            fb.blend_line(
                poly[0].0,
                poly[0].1,
                poly[1].0,
                poly[1].1,
                color.shade(1.6),
                0.35,
            );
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
    draw_crowd_face(
        fb,
        camera,
        vp,
        cutoff,
        style,
        tier,
        Vec3::new(STAND_X0, y0, z0),
        Vec3::new(STAND_X1, y0, z0),
        Vec3::new(0.0, y1 - y0, z1 - z0),
        STAND_X0,
        time_seconds,
    );
}

/// Público sobre una cara de tribuna cualquiera.
///
/// La cara se describe con la recta de la fila delantera (`along_start` a
/// `along_end`) y el vector `depth` que va de la fila delantera a la trasera.
/// Así la tribuna lateral (a lo largo de `x`) y las de fondo (a lo largo de
/// `y`) comparten el mismo patrón de público, la misma animación y el mismo
/// costo por asiento. `section_anchor` es la coordenada de mundo del extremo
/// `along_start`: mantiene los sectores (color dominante y tifo) alineados con
/// las escaleras igual que antes.
#[allow(clippy::too_many_arguments)]
fn draw_crowd_face(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
    tier: u32,
    along_start: Vec3,
    along_end: Vec3,
    depth: Vec3,
    section_anchor: f32,
    time_seconds: f32,
) {
    let density = style.crowd_density.clamp(0.0, 1.0);
    if density <= 0.0 {
        return;
    }
    // El público cubre toda la tribuna (no sólo el tramo del campo): así las
    // bandejas laterales no quedan vacías cuando la cámara se abre.
    let span = along_end - along_start;
    let stand_span = span.length();
    // `!(x > 0.0)` a propósito: también corta con NaN, y `x <= 0.0` no lo haría.
    if stand_span.is_nan() || stand_span <= 0.0 {
        return;
    }
    // Asientos cada 1.05 m y nueve filas por grada: la tribuna se lee llena a
    // distancia de transmisión sin llegar a ser una textura de un píxel.
    let seats = (stand_span / 1.05).round().max(1.0) as u32;
    let rows = 9u32;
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
    // Viento de la tribuna: agita banderas y tifo. El mismo número para todas
    // las gradas y cuadros, así la animación sigue siendo determinista.
    let wind = if style.wind.is_finite() {
        style.wind.clamp(0.0, 1.0)
    } else {
        0.0
    };
    // Base y distancia focal de la cámara una sola vez: proyectar miles de
    // asientos con `project_point` recalcularía los productos vectoriales en
    // cada uno y eso pesa más que el propio dibujo del público.
    let Some(focal) = camera.focal_length(vp) else {
        return;
    };
    let frame = camera.frame();

    // Por sector (bloques de ~14 m): color dominante, densidad, tinte y si
    // arma un mosaico de tifo. Se resuelve una vez por grada en vez de repetir
    // las mezclas por cada asiento.
    const SECTIONS_MAX: usize = 32;
    let section_count = (((stand_span / 14.0).ceil() as usize) + 1).clamp(1, SECTIONS_MAX);
    let mut dominant = [0usize; SECTIONS_MAX];
    let mut section_density = [0f32; SECTIONS_MAX];
    let mut tifo = [false; SECTIONS_MAX];
    let mut section_tint = [0f32; SECTIONS_MAX];
    for section in 0..section_count {
        let s = section as u32;
        dominant[section] = hash_index(style.seed, s, tier, 5, palette);
        section_density[section] =
            (density * (0.72 + 0.5 * hash_unit(style.seed, s, tier, 13))).min(1.0);
        tifo[section] = hash_unit(style.seed, s, tier, 19) > 0.80;
        section_tint[section] = 0.90 + 0.18 * hash_unit(style.seed, s, tier, 23);
    }

    for row in 0..rows {
        let t = (row as f32 + 0.5) / rows as f32;
        let row_offset = depth * t;
        let row_start = along_start + row_offset;
        let row_end = along_end + row_offset;
        // Perspectiva aérea: las filas del fondo reciben menos luz.
        let depth_shade = 1.0 - 0.30 * t;
        // Recorte barato por fila: si los dos extremos caen por debajo del
        // horizonte, ningún asiento de la fila puede verse y se evita
        // proyectarlos uno por uno. Sólo se descarta cuando ambos extremos
        // proyectan (si uno queda detrás del plano cercano, la fila puede
        // asomar por el borde y se dibuja igual).
        let cam_start = camera.world_to_camera_with(row_start, &frame);
        let cam_end = camera.world_to_camera_with(row_end, &frame);
        if let (Some(a), Some(b)) = (
            camera.project_camera_space_with_focal(cam_start, vp, focal),
            camera.project_camera_space_with_focal(cam_end, vp, focal),
        ) {
            if a.y >= cutoff as f32 && b.y >= cutoff as f32 {
                continue;
            }
        }
        // Respaldos de butaca: una línea oscura por fila asienta al público y
        // un filo claro marca el borde del asiento.
        if let (Some(a), Some(b)) = (
            project_px(camera, row_start, vp, cutoff - 1),
            project_px(camera, row_end, vp, cutoff - 1),
        ) {
            fb.blend_line(a.0, a.1, b.0, b.1, Color::rgb(4, 6, 10), 0.18);
        }
        // Base estable por fila: el hash de cada asiento sale de mezclar esta
        // base con el índice del asiento (una sola mezcla por asiento).
        let row_seed = tier.wrapping_mul(131).wrapping_add(row);
        let row_base = mix32(style.seed ^ mix32(row_seed));
        // La fila es una recta en el mundo: en espacio de cámara también, así
        // que el punto de cada asiento se obtiene sumando un paso fijo. Se
        // ahorra la transformación completa por asiento (miles por cuadro).
        let cam_step = (cam_end - cam_start) * (1.0 / seats as f32);
        for seat in 0..seats {
            let along = (seat as f32 + 0.5) / seats as f32;
            let along_world = section_anchor + along * stand_span;
            // Pasillos: coinciden con las escaleras dibujadas sobre la grada.
            if (along * stand_span - 6.0).rem_euclid(12.0) < 1.0 {
                continue;
            }
            let section = ((along_world / 14.0).floor().max(0.0) as usize).min(section_count - 1);
            let h = mix32(row_base ^ seat.wrapping_mul(0x9E37_79B9));
            // Ocupación: de los bits altos del hash del asiento.
            let occupied = (h >> 8 & 0xFF) as f32 / 255.0;
            // Mosaico de tifo: las primeras filas van completas y del color
            // dominante, como un cartón levantado por la hinchada.
            let mosaic = tifo[section] && row < 3;
            if !mosaic && occupied > section_density[section] {
                continue;
            }
            let camera_point = cam_start + cam_step * (seat as f32 + 0.5);
            let Some(p) = camera.project_camera_space_with_focal(camera_point, vp, focal) else {
                continue;
            };
            if !p.x.is_finite() || !p.y.is_finite() {
                continue;
            }
            let px = p.x.round() as i32;
            let py = p.y.round() as i32;
            if py < 0 || py >= cutoff || px < -8 || px >= vp.0 as i32 + 8 {
                continue;
            }
            // Ola triangular (sin trigonometría por asiento) que recorre la
            // tribuna; el brillo de cada persona sigue la misma fase.
            let phase = (seat as f32 * 0.55 - time * 1.6) * std::f32::consts::FRAC_1_PI;
            let tri = phase.rem_euclid(2.0);
            let wave = if tri > 1.0 { 2.0 - tri } else { tri };
            // Agrupación por sectores: cada bloque tiene un color dominante y
            // algunos simpatizantes distintos.
            let color_index = if mosaic || (h & 7) < 5 {
                dominant[section]
            } else {
                ((h >> 16) as usize) % palette
            };
            let color = style.crowd_colors[color_index]
                .shade(
                    (0.70 + 0.42 * wave)
                        * depth_shade
                        * section_tint[section]
                        // El tifo ondea con el viento: brillo oscilante por sector.
                        * if mosaic {
                            1.0 + wind * 0.28 * (time * 2.2 + section as f32 * 1.7).sin()
                        } else {
                            1.0
                        },
                )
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
                let bob = i32::from(wave > 0.86);
                fb.put_pixel(px, py - 1 - bob, head);
                fb.put_pixel(px + 1, py - 1 - bob, head.shade(0.9));
                if p.scale > 8.0 {
                    fb.put_pixel(px - 1, py, body.shade(0.85));
                    fb.put_pixel(px, py - 2 - bob, head.shade(1.1));
                    // Banderitas y bufandas: emergen en ~1 de cada 256
                    // asientos, repartidas por toda la tribuna.
                    if (h >> 9) & 0xFF == 0 {
                        let flag = style.crowd_colors[(h as usize >> 4) % palette]
                            .shade(1.15 + 0.25 * wave);
                        // El viento estira el vaivén de la bandera.
                        let sway = ((time * (2.4 + 2.2 * wind) + seat as f32).sin()
                            * (1.2 + 2.6 * wind)) as i32;
                        let pole = py - 4 - sway.abs();
                        fb.put_pixel(px + 2, pole, Color::rgb(210, 214, 220));
                        fb.fill_rect(px + 1, pole, 3, 2, flag);
                        fb.put_pixel(px + 1, pole + 1, flag.shade(0.8));
                    }
                    // Destellos de cámara: hash por tick, así aparecen y se
                    // apagan de un cuadro a otro repartidos por la tribuna.
                    // En el gol (camera_flash alto) se multiplican: la tribuna
                    // se llena de flashes.
                    let flash_strength = if style.camera_flash.is_finite() {
                        style.camera_flash.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let flash_spread = if flash_strength > 0.35 { 0x1F } else { 0x3F };
                    if (h & flash_spread) == 0 {
                        let sparkle = mix32(row_base ^ tick.wrapping_mul(0x9E37_79B9) ^ seat);
                        let threshold =
                            132u32.saturating_sub((flash_strength * 96.0) as u32);
                        if sparkle & 0xFF > threshold {
                            let color = if sparkle & 1 == 0 {
                                Color::rgb(255, 246, 214)
                            } else {
                                Color::WHITE
                            };
                            fb.put_pixel(px, py - 1 - bob, color);
                            fb.put_pixel(px + 1, py - 1 - bob, color.shade(0.9));
                        }
                    }
                }
                // Primeras filas (las más cercanas a cámara): silueta orgánica
                // completa -cabeza, cuello, hombros, brazos y bufanda- en vez de
                // un puñado de píxeles sueltos.
                if p.scale > 7.0 && row < 3 {
                    draw_near_fan(fb, px, py, color, head, h, wave, time, wind, style, cutoff, vp);
                }
            }
        }
    }
}

/// Silueta de un hincha de las primeras filas.
///
/// Sólo se llama para asientos que proyectan grandes (primeras filas), así que
/// el costo extra está acotado a unas pocas decenas de personas por cuadro. La
/// forma sale de hashes estables del asiento: contextura, brazos levantados,
/// bufanda, gorro y salto. El viento mueve la bufanda y el brillo de la ola
/// levanta los brazos, sin estado ni RNG.
#[allow(clippy::too_many_arguments)]
fn draw_near_fan(
    fb: &mut Framebuffer,
    px: i32,
    py: i32,
    color: Color,
    head: Color,
    h: u32,
    wave: f32,
    time: f32,
    wind: f32,
    style: &StadiumStyle,
    cutoff: i32,
    vp: (u32, u32),
) {
    // El recorte es el mismo de la franja de presentación: la silueta no puede
    // pisar la cancha ni salirse del cuadro.
    // Envolvente de la silueta: hasta 3 px a los costados, 5 px abajo (hombros
    // y bufanda) y 7 arriba (brazos levantados). Se exige que toda la silueta
    // caiga dentro de la franja de presentación y del cuadro.
    if px < 3 || px + 3 >= vp.0 as i32 || py + 5 >= cutoff || py - 7 < 0 {
        return;
    }
    let jump = i32::from(wave > 0.82);
    let bob = i32::from(wave > 0.55);
    let base = py + 1 - jump;
    // Torso a contraluz, fundido con la tribuna.
    let silhouette = color.shade(0.46).lerp(style.stand_front, 0.32);
    let wide: i32 = if h & 4 == 0 { 1 } else { 0 };
    for dx in -2..=2 + wide {
        let shoulder_drop = (dx.abs() - 1).max(0);
        let shade = 0.94 + 0.03 * (2 - dx.abs()) as f32;
        fb.put_pixel(px + dx, base + shoulder_drop, silhouette.shade(shade));
    }
    // Cuello y cabeza: dos píxeles de cara y uno de pelo/gorro.
    fb.put_pixel(px, base - 1, head.shade(0.80));
    fb.put_pixel(px + 1, base - 1 - bob, head.shade(0.92));
    fb.put_pixel(px, base - 2 - bob, head.shade(0.86));
    fb.put_pixel(px + 1, base - 2 - bob, head.shade(0.74));
    let hair = if h & 8 == 0 {
        Color::rgb(28, 24, 22)
    } else {
        style.crowd_colors[((h >> 6) as usize) % style.crowd_colors.len()].shade(0.55)
    };
    fb.put_pixel(px, base - 3 - bob, hair);
    fb.put_pixel(px + 1, base - 3 - bob, hair.shade(0.8));
    // Brazos: suben con la ola; los dos, uno o ninguno.
    let both = h & 3 != 0;
    let arm = 2 + (wave * 3.0) as i32;
    for side in [-1, 2] {
        if !both && side > 0 {
            continue;
        }
        for step in 1..=arm {
            let shade = 0.76 + 0.06 * step as f32;
            fb.put_pixel(px + side, base - step - bob, silhouette.shade(shade));
        }
        // Mano un píxel más clara al final del brazo.
        fb.put_pixel(px + side, base - arm - 1 - bob, head.shade(0.78));
    }
    // Bufanda: banda corta que ondea con el viento y el tiempo.
    if h & 16 == 0 {
        let scarf = style.crowd_colors[((h >> 9) as usize) % style.crowd_colors.len()].shade(1.25);
        fb.put_pixel(px, base, scarf);
        fb.put_pixel(px + 1, base, scarf.shade(0.9));
        let sway = ((time * (1.8 + 2.6 * wind) + (h & 0xFF) as f32 * 0.11).sin()
            * (0.8 + 1.6 * wind)) as i32;
        fb.put_pixel(px - 1, base + 1 + sway.abs().min(1), scarf.shade(0.8));
        if wind > 0.5 {
            fb.put_pixel(px - 2, base + sway.clamp(0, 2), scarf.shade(0.7));
        }
    }
    // Banderín ocasional en las manos levantadas.
    if h & 0x60 == 0 {
        let flag = style.crowd_colors[((h >> 13) as usize) % style.crowd_colors.len()].shade(1.3);
        fb.fill_rect(px + 2, base - arm - 3, 2, 2, flag);
    }
}

/// Tribuna de fondo detrás de un arco.
///
/// Se arma como la lateral pero perpendicular a la cancha: la cara de cada
/// grada corre a lo largo de `y` y los anillos suben hacia afuera en `x`.
/// `side` vale `-1` para el arco izquierdo (`x < 0`) y `+1` para el derecho
/// (`x > PITCH_LENGTH`). Todo se recorta a la franja de presentación, así que
/// nunca invade la cancha.
fn draw_end_stand(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
    time_seconds: f32,
    side: f32,
) {
    if !style.end_stands {
        return;
    }
    let tiers = style.end_tiers.max(1) as usize;
    let rise = if style.end_tier_rise.is_finite() {
        style.end_tier_rise.clamp(0.6, 6.0)
    } else {
        2.0
    };
    let outward = if side < 0.0 { -1.0 } else { 1.0 };
    let front_x = if side < 0.0 {
        -END_STAND_BASE_X
    } else {
        PITCH_LENGTH + END_STAND_BASE_X
    };
    let max_y = cutoff - 1;
    // Semilla propia por tribuna: el público de cada fondo no es un calco del
    // de la otra ni del de la lateral.
    let seed_tier = if side < 0.0 { 200u32 } else { 300u32 };
    for tier in (0..tiers).rev() {
        let x0 = front_x + outward * tier as f32 * END_TIER_DEPTH;
        let x1 = x0 + outward * END_TIER_DEPTH;
        let z0 = STAND_BASE_Z + tier as f32 * rise;
        let z1 = z0 + rise;
        let frac = if tiers > 1 {
            tier as f32 / (tiers - 1) as f32
        } else {
            0.0
        };
        let color = style.stand_front.lerp(style.stand_back, frac);
        let quad = [
            Vec3::new(x0, END_STAND_Y0, z0),
            Vec3::new(x0, END_STAND_Y1, z0),
            Vec3::new(x1, END_STAND_Y1, z1),
            Vec3::new(x1, END_STAND_Y0, z1),
        ];
        if let Some(poly) = project_face_px(camera, &quad, vp, max_y) {
            fb.fill_polygon(&poly, color);
            // Filo delantero de la grada y baranda iluminada.
            if let (Some(a), Some(b)) = (
                project_px(camera, quad[0], vp, max_y),
                project_px(camera, quad[1], vp, max_y),
            ) {
                fb.draw_line_aa(
                    a.0 as f32,
                    a.1 as f32,
                    b.0 as f32,
                    b.1 as f32,
                    color.shade(1.35),
                );
                fb.blend_line(a.0, a.1, b.0, b.1, color.shade(1.6), 0.35);
                // Postes de la baranda, cortos y espaciados.
                let mut y = END_STAND_Y0 + 4.0;
                while y < END_STAND_Y1 {
                    if let Some(base) = project_px(camera, Vec3::new(x0, y, z0), vp, max_y) {
                        fb.blend_line(base.0, base.1, base.0, base.1 - 3, color.shade(1.5), 0.35);
                    }
                    y += 8.0;
                }
            }
            // Escaleras: suben de grada en grada cada 12 m.
            let mut y = END_STAND_Y0 + 6.0;
            while y < END_STAND_Y1 {
                if let (Some(a), Some(b)) = (
                    project_px(camera, Vec3::new(x0, y, z0), vp, max_y),
                    project_px(camera, Vec3::new(x1, y, z1), vp, max_y),
                ) {
                    fb.blend_line(a.0, a.1, b.0, b.1, Color::BLACK, 0.22);
                }
                y += 12.0;
            }
        }
        draw_crowd_face(
            fb,
            camera,
            vp,
            cutoff,
            style,
            seed_tier + tier as u32,
            Vec3::new(x0, END_STAND_Y0, z0),
            Vec3::new(x0, END_STAND_Y1, z0),
            Vec3::new(x1 - x0, 0.0, z1 - z0),
            END_STAND_Y0,
            time_seconds,
        );
        // Techo del anillo superior, dibujado justo después para que la sombra
        // caiga sobre su público pero los anillos de adelante lo tapen.
        if tier + 1 == tiers {
            draw_end_roof(fb, camera, vp, max_y, x0, x1, z1, outward);
        }
    }
}

/// Techo en voladizo de la tribuna de fondo, con celosía, columnas y la sombra
/// que proyecta sobre el último anillo.
#[allow(clippy::too_many_arguments)]
fn draw_end_roof(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    max_y: i32,
    tier_front_x: f32,
    tier_back_x: f32,
    top_z: f32,
    outward: f32,
) {
    let front_x = tier_front_x - outward * 2.0;
    let front_z = top_z + 3.0;
    let back_x = tier_back_x + outward * 3.5;
    let back_z = top_z + 4.4;
    let roof = [
        Vec3::new(front_x, END_STAND_Y0, front_z),
        Vec3::new(front_x, END_STAND_Y1, front_z),
        Vec3::new(back_x, END_STAND_Y1, back_z),
        Vec3::new(back_x, END_STAND_Y0, back_z),
    ];
    if let Some(poly) = project_face_px(camera, &roof, vp, max_y) {
        fb.fill_polygon(&poly, Color::rgb(16, 18, 26));
        // Alero iluminado por los reflectores.
        if let (Some(a), Some(b)) = (
            project_px(camera, roof[0], vp, max_y),
            project_px(camera, roof[1], vp, max_y),
        ) {
            fb.draw_line_aa(
                a.0 as f32,
                a.1 as f32,
                b.0 as f32,
                b.1 as f32,
                Color::rgb(96, 106, 128),
            );
            // Fascia del alero: franja clara justo debajo del filo.
            fb.blend_line(a.0, a.1 + 1, b.0, b.1 + 1, Color::rgb(70, 78, 96), 0.55);
            fb.blend_line(a.0, a.1 + 2, b.0, b.1 + 2, Color::rgb(44, 50, 62), 0.45);
        }
        // Celosía del voladizo.
        let mut y = END_STAND_Y0 + 6.0;
        while y < END_STAND_Y1 {
            if let (Some(a), Some(b)) = (
                project_px(camera, Vec3::new(front_x, y, front_z), vp, max_y),
                project_px(
                    camera,
                    Vec3::new(front_x + outward * 7.0, y + 8.0, back_z),
                    vp,
                    max_y,
                ),
            ) {
                fb.blend_line(a.0, a.1, b.0, b.1, Color::rgb(58, 64, 78), 0.38);
            }
            y += 12.0;
        }
        // Columnas de sostén del alero.
        let mut y = END_STAND_Y0 + 12.0;
        while y < END_STAND_Y1 {
            if let (Some(top), Some(base)) = (
                project_px(camera, Vec3::new(front_x, y, front_z), vp, max_y),
                project_px(camera, Vec3::new(tier_front_x, y, top_z), vp, max_y),
            ) {
                fb.blend_line(top.0, top.1, base.0, base.1, Color::rgb(4, 5, 8), 0.45);
            }
            y += 24.0;
        }
    }
    // Sombra dura del alero sobre la grada alta.
    let shadow = [
        Vec3::new(front_x, END_STAND_Y0, front_z),
        Vec3::new(front_x, END_STAND_Y1, front_z),
        Vec3::new(tier_front_x, END_STAND_Y1, top_z),
        Vec3::new(tier_front_x, END_STAND_Y0, top_z),
    ];
    if let Some(poly) = project_face_px(camera, &shadow, vp, max_y) {
        fb.blend_polygon(&poly, Color::rgb(2, 4, 8), 0.18);
    }
}

// ---------------------------------------------------------------------------
// Esquinas del estadio
// ---------------------------------------------------------------------------

/// Una esquina de la cancha, donde se encuentran la tribuna lateral y la de
/// fondo. El arco de gradas se tiende sobre el cuarto de círculo que las une.
#[derive(Debug, Clone, Copy)]
struct CornerSpec {
    /// Esquina de la cancha que oficia de centro del arco.
    center: Vec2,
    /// Ángulo (radianes) del borde de la tribuna lateral.
    side_angle: f32,
    /// Ángulo (radianes) del borde de la tribuna de fondo.
    end_angle: f32,
}

/// Las cuatro esquinas: centro, borde de la lateral y borde del fondo.
///
/// En la esquina lejana izquierda el arco va del eje `+y` (la lateral, detrás
/// de la banda lejana) al eje `-x` (el fondo, detrás del arco izquierdo); en las
/// demás se espeja. Los ángulos se eligen con ese orden (primero lateral,
/// después fondo) porque el arco interpola los parámetros de una en la otra.
const CORNERS: [CornerSpec; 4] = [
    CornerSpec {
        center: Vec2::new(0.0, PITCH_WIDTH),
        side_angle: FRAC_PI_2,
        end_angle: PI,
    },
    CornerSpec {
        center: Vec2::new(PITCH_LENGTH, PITCH_WIDTH),
        side_angle: FRAC_PI_2,
        end_angle: 0.0,
    },
    CornerSpec {
        center: Vec2::new(0.0, 0.0),
        side_angle: 3.0 * FRAC_PI_2,
        end_angle: PI,
    },
    CornerSpec {
        center: Vec2::new(PITCH_LENGTH, 0.0),
        side_angle: 3.0 * FRAC_PI_2,
        end_angle: TAU,
    },
];

/// Punto del arco de esquina: a `radius` del centro y a la altura `z`.
fn corner_point(center: Vec2, angle: f32, radius: f32, z: f32) -> Vec3 {
    Vec3::new(
        center.x + radius * angle.cos(),
        center.y + radius * angle.sin(),
        z,
    )
}

/// Interpola entre los parámetros de la tribuna lateral (`phi = 0`) y los de la
/// de fondo (`phi = 1`).
fn corner_lerp(side: f32, end: f32, phi: f32) -> f32 {
    side + (end - side) * phi
}

/// Perfil de una grada del arco: `(radio interior, radio exterior, z base, z
/// alto)` para el anillo `tier` en la posición `phi` 0..1 (lateral → fondo).
///
/// El radio y la altura interpolan los parámetros de las dos tribunas, así el
/// arco arranca exactamente en el anillo `tier` de la lateral y termina en el
/// de la de fondo. Los anillos que existen en una tribuna y no en la otra se
/// cierran en cuña (`taper`) en el extremo donde faltan.
fn corner_ring(style: &StadiumStyle, radius0: f32, tier: usize, phi: f32) -> (f32, f32, f32, f32) {
    let side_tiers = style.tiers.max(1) as usize;
    let end_tiers = style.end_tiers.max(1) as usize;
    let end_rise = if style.end_tier_rise.is_finite() {
        style.end_tier_rise.clamp(0.6, 6.0)
    } else {
        2.0
    };
    let depth = corner_lerp(TIER_DEPTH, END_TIER_DEPTH, phi);
    let rise = corner_lerp(TIER_RISE, end_rise, phi) * corner_taper(side_tiers, end_tiers, tier, phi);
    let inner = radius0 + tier as f32 * depth;
    let base = STAND_BASE_Z
        + (0..tier)
            .map(|below| {
                corner_lerp(TIER_RISE, end_rise, phi)
                    * corner_taper(side_tiers, end_tiers, below, phi)
            })
            .sum::<f32>();
    (inner, inner + depth, base, base + rise)
}

/// Cuánto se abre el anillo `tier` a la altura `phi`: 1 mientras existe en esa
/// tribuna, 0 cuando el anillo sólo existe en la otra punta del arco.
fn corner_taper(side_tiers: usize, end_tiers: usize, tier: usize, phi: f32) -> f32 {
    let beyond_side = ((tier + 1) as f32 - side_tiers as f32).clamp(0.0, 1.0);
    let beyond_end = ((tier + 1) as f32 - end_tiers as f32).clamp(0.0, 1.0);
    (1.0 - beyond_side * (1.0 - phi)) * (1.0 - beyond_end * phi)
}

/// Color del anillo `tier` del arco: el mismo degradado de las tribunas
/// (del frente al fondo) interpolado entre los dos extremos, para que la
/// esquina no cambie de tono al encontrarse con ellas.
fn corner_tier_color(style: &StadiumStyle, tier: usize, phi: f32) -> Color {
    let side_tiers = style.tiers.max(1) as usize;
    let end_tiers = style.end_tiers.max(1) as usize;
    let frac = |tiers: usize| {
        if tiers > 1 {
            (tier as f32 / (tiers - 1) as f32).min(1.0)
        } else {
            0.0
        }
    };
    let mix = corner_lerp(frac(side_tiers), frac(end_tiers), phi);
    style.stand_front.lerp(style.stand_back, mix)
}

/// Arco de gradas de una esquina: une la tribuna lateral con la de fondo.
///
/// Cada anillo se tiende sobre el cuarto de círculo con los mismos parámetros
/// que las tribunas (profundidad y altura interpoladas de una a otra), con su
/// público y sus escaleras. Se recorta a la franja de presentación igual que
/// ellas, así que nunca invade la cancha.
fn draw_corner_stand(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
    time_seconds: f32,
    corner_index: usize,
) {
    if !style.end_stands {
        return;
    }
    let segments = (style.corner_segments as usize).min(24);
    if segments == 0 {
        return;
    }
    let corner = CORNERS[corner_index.min(CORNERS.len() - 1)];
    let tiers = (style.tiers.max(1) as usize).max(style.end_tiers.max(1) as usize);
    let radius0 = if style.corner_radius.is_finite() {
        style.corner_radius.clamp(2.0, 15.0)
    } else {
        3.0
    };
    let max_y = cutoff - 1;
    let span = corner.end_angle - corner.side_angle;
    // Longitud de arco acumulada en la primera fila: mantiene los sectores de
    // público alineados a lo largo del arco, como las escaleras de la lateral.
    let mut arc_length = 0.0f32;
    for tier in (0..tiers).rev() {
        for segment in 0..segments {
            let phi_a = segment as f32 / segments as f32;
            let phi_b = (segment + 1) as f32 / segments as f32;
            let angle_a = corner.side_angle + span * phi_a;
            let angle_b = corner.side_angle + span * phi_b;
            let color = corner_tier_color(style, tier, (phi_a + phi_b) * 0.5);
            let (in_a, out_a, base_a, top_a) = corner_ring(style, radius0, tier, phi_a);
            let (in_b, out_b, base_b, top_b) = corner_ring(style, radius0, tier, phi_b);
            let arc = (angle_b - angle_a).abs() * in_a;
            let quad = [
                corner_point(corner.center, angle_a, in_a, base_a),
                corner_point(corner.center, angle_b, in_b, base_b),
                corner_point(corner.center, angle_b, out_b, top_b),
                corner_point(corner.center, angle_a, out_a, top_a),
            ];
            if let Some(poly) = project_quad_px(camera, quad, vp, max_y) {
                fb.fill_polygon(&poly, color);
                // Filo y baranda del borde delantero, como en las tribunas.
                fb.draw_line_aa(
                    poly[0].0 as f32,
                    poly[0].1 as f32,
                    poly[1].0 as f32,
                    poly[1].1 as f32,
                    color.shade(1.35),
                );
                fb.blend_line(
                    poly[0].0,
                    poly[0].1,
                    poly[1].0,
                    poly[1].1,
                    color.shade(1.6),
                    0.35,
                );
                // Escaleras: una cada 12 m de arco, igual que en la lateral.
                let stairs = (arc / 12.0).round() as usize;
                for stair in 0..stairs {
                    let t = (stair as f32 + 0.5) / stairs as f32;
                    let phi = phi_a + (phi_b - phi_a) * t;
                    let angle = corner.side_angle + span * phi;
                    let (r_in, r_out, z_base, z_top) = corner_ring(style, radius0, tier, phi);
                    if let (Some(a), Some(b)) = (
                        project_px(
                            camera,
                            corner_point(corner.center, angle, r_in, z_base),
                            vp,
                            max_y,
                        ),
                        project_px(
                            camera,
                            corner_point(corner.center, angle, r_out, z_top),
                            vp,
                            max_y,
                        ),
                    ) {
                        fb.blend_line(a.0, a.1, b.0, b.1, Color::BLACK, 0.22);
                    }
                }
                // Público sobre la cara de la grada: se reutiliza el mismo
                // patrón de las tribunas, alimentado con la cuerda del tramo.
                let face_height = ((top_a - base_a) + (top_b - base_b)) * 0.5;
                if face_height > 0.12 && (out_a - in_a) > 0.3 {
                    let depth = Vec3::new(
                        (quad[3].x + quad[2].x - quad[0].x - quad[1].x) * 0.5,
                        (quad[3].y + quad[2].y - quad[0].y - quad[1].y) * 0.5,
                        (top_a - base_a + top_b - base_b) * 0.5,
                    );
                    draw_crowd_face(
                        fb,
                        camera,
                        vp,
                        cutoff,
                        style,
                        500 + corner_index as u32 * 64 + tier as u32 * 8 + segment as u32,
                        quad[0],
                        quad[1],
                        depth,
                        corner_index as f32 * 1_000.0 + arc_length,
                        time_seconds,
                    );
                }
            }
            arc_length += arc;
        }
    }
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
    // Sombra dura pegada al alero...
    let hard = ((band as f32 * 0.45) as i32).max(1);
    for i in 0..hard {
        let t = i as f32 / hard as f32;
        fb.blend_rect(
            x0,
            base_y + i,
            width,
            1,
            Color::rgb(2, 4, 8),
            (1.0 - t).powf(1.2) * 0.34,
        );
    }
    // ...y penumbra larga que se desvanece sobre la platea.
    let soft = band * 2;
    for i in 0..soft {
        let t = i as f32 / soft as f32;
        let alpha = (1.0 - t).powf(2.2) * 0.11;
        if alpha < 0.004 {
            continue;
        }
        fb.blend_rect(x0, base_y + i, width, 1, Color::rgb(2, 4, 8), alpha);
    }
    // Filo del alero iluminado por los reflectores.
    fb.blend_rect(x0, base_y - 1, width, 1, Color::rgb(126, 136, 158), 0.32);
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
    let (y_start, z_start) = upper_deck_origin(style);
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
            project_px(
                camera,
                Vec3::new(column_x, y_start - 2.5, z_start - 1.2),
                vp,
                max_y,
            ),
        ) {
            fb.blend_line(top.0, top.1, base.0, base.1, Color::rgb(4, 5, 8), 0.45);
            fb.blend_line(
                top.0 + 1,
                top.1,
                base.0 + 1,
                base.1,
                Color::rgb(70, 78, 96),
                0.20,
            );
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
        // Celosía bajo el techo: diagonales entre la costilla delantera y la
        // trasera. Le da estructura al voladizo, que si no es una franja lisa.
        let mut truss_x = STAND_X0 + 6.0;
        while truss_x < STAND_X1 {
            let (Some(front), Some(back)) = (
                project_px(camera, Vec3::new(truss_x, roof_y, roof_z), vp, max_y),
                project_px(
                    camera,
                    Vec3::new(truss_x + 8.0, roof_y + 6.0, roof_z + 1.8),
                    vp,
                    max_y,
                ),
            ) else {
                truss_x += 16.0;
                continue;
            };
            fb.blend_line(
                front.0,
                front.1,
                back.0,
                back.1,
                Color::rgb(58, 64, 78),
                0.38,
            );
            fb.blend_line(
                front.0,
                front.1,
                back.0 - 8,
                back.1,
                Color::rgb(30, 34, 44),
                0.30,
            );
            truss_x += 16.0;
        }
        // Luces de pasillo en el borde del techo: puntos cálidos espaciados.
        let mut lamp_x = STAND_X0 + 4.0;
        while lamp_x < STAND_X1 {
            if let Some(p) = project_px(camera, Vec3::new(lamp_x, roof_y, roof_z), vp, max_y) {
                fb.blend_pixel(p.0, p.1 - 1, Color::rgb(255, 226, 170), 0.55);
                fb.blend_pixel(p.0, p.1, Color::rgb(255, 210, 140), 0.30);
            }
            lamp_x += 12.0;
        }
    }
}

/// Origen `(y, z)` de la platea alta: lo comparten el dibujo de la grada y el
/// jumbotrón, que se dibuja después de las gradas bajas para no quedar tapado.
fn upper_deck_origin(style: &StadiumStyle) -> (f32, f32) {
    let tiers = style.tiers.max(1) as usize;
    (
        STAND_BASE_Y + tiers as f32 * TIER_DEPTH + UPPER_DECK_GAP,
        STAND_BASE_Z + tiers as f32 * TIER_RISE + 2.5,
    )
}

/// Pantalla gigante (jumbotrón) en la platea alta.
///
/// Es un cuadrilátero en el plano de la tribuna, proyectado con la misma cámara
/// que el resto del estadio: se lee como un objeto 3D más de la cancha y no como
/// un cartel pegado a la pantalla. Muestra el resultado y el minuto.
fn draw_jumbotron(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
    y_start: f32,
    z_start: f32,
) {
    let Some(board) = style.scoreboard else {
        return;
    };
    let max_y = cutoff - 1;
    let center_x = PITCH_LENGTH * 0.5;
    // Montada en la cara de la platea alta, de cara a la cancha: por delante
    // de las filas (en y) y a media altura del segundo anillo (en z), así no
    // queda escondida detrás del techo en voladizo.
    let y = y_start + 0.2 * UPPER_TIER_DEPTH;
    let z = z_start + 0.8 * UPPER_TIER_RISE;
    let half_w = 10.0;
    let height = 2.4 * UPPER_TIER_RISE;
    let quad = [
        Vec3::new(center_x - half_w, y, z),
        Vec3::new(center_x + half_w, y, z),
        Vec3::new(center_x + half_w, y, z + height),
        Vec3::new(center_x - half_w, y, z + height),
    ];
    let Some(poly) = project_quad_px(camera, quad, vp, max_y) else {
        return;
    };
    let x0 = poly.iter().map(|p| p.0).min().unwrap_or(0);
    let x1 = poly.iter().map(|p| p.0).max().unwrap_or(0);
    let y0 = poly.iter().map(|p| p.1).min().unwrap_or(0);
    let y1 = poly.iter().map(|p| p.1).max().unwrap_or(0);
    if x1 - x0 < 26 || y1 - y0 < 14 {
        return;
    }
    // Marco metálico claro contra la tribuna oscura y pantalla.
    fb.fill_polygon(&poly, Color::rgb(104, 114, 134));
    for edge in 0..4 {
        let a = poly[edge];
        let b = poly[(edge + 1) % 4];
        fb.draw_line_aa(
            a.0 as f32,
            a.1 as f32,
            b.0 as f32,
            b.1 as f32,
            Color::rgb(158, 170, 190),
        );
    }
    // Pantalla interior: un recorte del cuadrilátero para dejar el marco.
    let inset = ((x1 - x0).min(y1 - y0) / 12).max(1);
    let screen = [
        (x0 + inset, y0 + inset),
        (x1 - inset, y0 + inset),
        (x1 - inset, y1 - inset),
        (x0 + inset, y1 - inset),
    ];
    fb.fill_polygon(&screen, Color::rgb(6, 16, 22));
    // Filo encendido de la pantalla: se lee como un panel LED.
    let glow = Color::rgb(84, 206, 216);
    fb.draw_line(screen[0].0, screen[0].1, screen[1].0, screen[1].1, glow);
    // Píxeles encendidos de la pantalla: grilla tenue para que se lea como LED.
    let dot = Color::rgb(18, 42, 46);
    let mut gx = screen[0].0 + 2;
    while gx < screen[1].0 - 2 {
        let mut gy = screen[0].1 + 2;
        while gy < screen[2].1 - 2 {
            fb.blend_pixel(gx, gy, dot, 0.35);
            gy += 3;
        }
        gx += 3;
    }
    // Resultado grande y minuto debajo, centrados en la pantalla.
    let inner_w = (x1 - x0 - inset * 4).max(1);
    let score = board.score_text();
    let scale = (inner_w / text::text_width(&score, 1).max(1)).clamp(1, 4);
    let score_x = (x0 + x1) / 2 - text::text_width(&score, scale) / 2;
    let score_y = (y0 + y1) / 2 - text::text_height(scale) / 2 - scale * 2;
    text::draw_text(fb, score_x, score_y, &score, Color::rgb(240, 246, 230), scale);
    let minute = board.minute_text();
    let minute_scale = (scale / 2).max(1);
    text::draw_text(
        fb,
        (x0 + x1) / 2 - text::text_width(&minute, minute_scale) / 2,
        score_y + text::text_height(scale) + scale * 2,
        &minute,
        Color::rgb(250, 210, 90),
        minute_scale,
    );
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
        // Escalones que suben desde el césped a la boca del túnel.
        for step in 0..3 {
            let y = bottom - 2 - step * ((height as f32 * 0.06) as i32).max(1);
            fb.blend_rect(
                left + width / 6,
                y,
                (width * 2 / 3).max(1),
                1,
                Color::rgb(48, 52, 60),
                0.55 - step as f32 * 0.12,
            );
        }
        // Baranda a media altura con sus postes.
        let rail_y = top + height / 2;
        fb.blend_line(
            left + 2,
            rail_y,
            right - 2,
            rail_y,
            Color::rgb(120, 128, 140),
            0.35,
        );
        for post in 1..5 {
            let px = left + width * post / 5;
            fb.blend_line(
                px,
                rail_y - 2,
                px,
                rail_y + 2,
                Color::rgb(120, 128, 140),
                0.30,
            );
        }
        // Luz del techo del túnel, apenas visible desde la tribuna.
        fb.blend_rect(
            left + width / 3,
            top + 1,
            (width / 3).max(1),
            2,
            Color::rgb(212, 220, 230),
            0.30,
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
        let min_x = poly.iter().map(|p| p.0).min().unwrap_or(0);
        let max_x = poly.iter().map(|p| p.0).max().unwrap_or(0);
        let min_y = poly.iter().map(|p| p.1).min().unwrap_or(0);
        let max_y_px = poly.iter().map(|p| p.1).max().unwrap_or(0);
        let label = "RUSTBALL";
        let text_w = text::text_width(label, 1);
        let text_h = text::text_height(1);
        if max_x - min_x > text_w + 4 && max_y_px - min_y > text_h && min_y > 0 {
            text::draw_text(
                fb,
                (min_x + max_x) / 2 - text_w / 2,
                (min_y + max_y_px) / 2 - text_h / 2,
                label,
                Color::rgb(236, 250, 240),
                1,
            );
        }
    }
    // Siluetas de jugadores saliendo del túnel, a distintas alturas.
    let kilos = [
        Color::rgb(200, 48, 48),
        Color::rgb(48, 96, 200),
        Color::rgb(226, 210, 96),
        Color::rgb(200, 48, 48),
    ];
    for (i, kit) in kilos.iter().enumerate() {
        let x = cx - 2.4 + i as f32 * 1.6;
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

/// Marcas de los carteles LED: nombre, color de marca y forma del emblema
/// (0 círculo, 1 triángulo, 2 barras, 3 rombo, 4 marca de SubQ, 5 marca de
/// DeepSeek). Las dos últimas son las del proyecto: SubQ (el modelo Savant)
/// y DeepSeek (la herramienta DeepSeek Harness).
const AD_BRANDS: [(&str, Color, u8); 10] = [
    ("RUSTBALL", Color::rgb(232, 74, 58), 0),
    ("SUBQ AIR", Color::rgb(86, 170, 238), 1),
    ("VOLT MOTORS", Color::rgb(240, 192, 48), 2),
    ("NOVA BANK", Color::rgb(96, 208, 152), 3),
    ("KICK COLA", Color::rgb(232, 92, 132), 1),
    ("TITAN TEL", Color::rgb(156, 132, 240), 2),
    ("AURORA TV", Color::rgb(120, 204, 232), 0),
    ("PAMPA OIL", Color::rgb(214, 152, 72), 3),
    ("SUBQ SAVANT", Color::rgb(126, 92, 255), 4),
    ("DEEPSEEK HARNESS", Color::rgb(77, 107, 254), 5),
];

/// Segundos que cada marca permanece en un cartel antes de rotar.
const AD_CYCLE: f32 = 5.5;
/// Fracción del ciclo en la que empieza la transición a la marca siguiente.
const AD_TRANSITION: f32 = 0.82;

/// Marca que muestra un cartel en el tiempo dado: actual, siguiente (si está
/// en transición) y mezcla 0..1 de la transición.
///
/// Determinista: el desfase por cartel sale de su índice y la semilla del
/// estadio, así dos carteles vecinos no cambian de marca al mismo tiempo.
fn ad_brand_phase(seed: u32, index: u32, time: f32) -> (usize, Option<usize>, f32) {
    let brands = AD_BRANDS.len();
    let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
    let offset = hash_unit(seed, index, 7, 3) * brands as f32;
    let t = time / AD_CYCLE + offset;
    let slot = t.floor();
    let frac = t - slot;
    let current = (slot as i64).rem_euclid(brands as i64) as usize;
    if frac < AD_TRANSITION {
        (current, None, 0.0)
    } else {
        let mix = ((frac - AD_TRANSITION) / (1.0 - AD_TRANSITION)).clamp(0.0, 1.0);
        (current, Some((current + 1) % brands), mix)
    }
}

/// Matriz de LEDs del cartel: puntos encendidos siguiendo el cuadrilátero
/// proyectado (perspectiva) con el color de la marca.
fn draw_ad_matrix(fb: &mut Framebuffer, poly: &[(i32, i32); 4], color: Color, seed: u32) {
    let width = ((poly[1].0 - poly[0].0).abs() + (poly[2].0 - poly[3].0).abs()) / 2;
    let height = ((poly[3].1 - poly[0].1).abs() + (poly[2].1 - poly[1].1).abs()) / 2;
    let cols = (width / 3).clamp(1, 40) as u32;
    let rows = (height / 2).clamp(1, 8) as u32;
    if width < 8 || height < 2 {
        return;
    }
    for row in 0..rows {
        let v = (row as f32 + 0.5) / rows as f32;
        let edge_t = (
            poly[0].0 as f32 + (poly[3].0 - poly[0].0) as f32 * v,
            poly[0].1 as f32 + (poly[3].1 - poly[0].1) as f32 * v,
        );
        let edge_b = (
            poly[1].0 as f32 + (poly[2].0 - poly[1].0) as f32 * v,
            poly[1].1 as f32 + (poly[2].1 - poly[1].1) as f32 * v,
        );
        for col in 0..cols {
            let u = (col as f32 + 0.5) / cols as f32;
            let x = edge_t.0 + (edge_b.0 - edge_t.0) * u;
            let y = edge_t.1 + (edge_b.1 - edge_t.1) * u;
            let dot = hash_unit(seed, col, row, 57);
            // Grilla LED: casi todos los puntos encendidos, algunos apagados.
            if dot < 0.18 {
                continue;
            }
            let level = 0.55 + 0.45 * dot;
            fb.put_pixel(x.round() as i32, y.round() as i32, color.shade(level));
        }
    }
}

fn draw_ad_boards(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
    time: f32,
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
        // Marca del sector: rota cada pocos segundos con una transición LED.
        // El desfase por cartel hace que la banda no cambie toda a la vez.
        let (brand, next_brand, mix) = ad_brand_phase(style.seed, i, time);
        let accent = style.ad_colors[i as usize % palette];
        let brand_color = AD_BRANDS[brand].1.lerp(accent, 0.22);
        let next = next_brand.map(|index| AD_BRANDS[index]);
        let color = match next {
            Some((_, next_color, _)) => brand_color.lerp(next_color, mix * 0.85),
            None => brand_color,
        };
        // Panel LED apagado: el fondo oscuro hace resaltar los puntos, pero
        // conserva el color de la marca para que la banda siga leyéndose.
        fb.fill_polygon(&poly, color.shade(0.38));
        draw_ad_matrix(fb, &poly, color, style.seed ^ i.wrapping_mul(0x9E37_79B9));
        // Sombra al pie del cartel: la cara inferior queda en penumbra.
        let foot = [
            (poly[0].0, poly[0].1),
            (poly[1].0, poly[1].1),
            (
                poly[1].0 + (poly[2].0 - poly[1].0) / 4,
                poly[1].1 + (poly[2].1 - poly[1].1) / 4,
            ),
            (
                poly[0].0 + (poly[3].0 - poly[0].0) / 4,
                poly[0].1 + (poly[3].1 - poly[0].1) / 4,
            ),
        ];
        fb.blend_polygon(&foot, Color::BLACK, 0.18);
        // Franja LED superior: el filo del cartel encendido.
        fb.blend_line(
            poly[2].0,
            poly[2].1,
            poly[3].0,
            poly[3].1,
            color.shade(2.0),
            0.55,
        );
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
        // Patas de sostén: dos por cartel, cortas y oscuras.
        for leg_x in [x0 + 0.6, x1 - 0.6] {
            if let (Some(a), Some(b)) = (
                project_px(camera, Vec3::new(leg_x, board_y, 0.0), vp, max_y),
                project_px(camera, Vec3::new(leg_x, board_y, -0.45), vp, max_y),
            ) {
                fb.blend_line(a.0, a.1, b.0, b.1, Color::rgb(10, 12, 16), 0.55);
            }
        }
        // Borde superior iluminado.
        fb.draw_line(poly[2].0, poly[2].1, poly[3].0, poly[3].1, color.shade(1.6));
        fb.blend_line(
            poly[0].0,
            poly[0].1,
            poly[1].0,
            poly[1].1,
            Color::BLACK,
            0.35,
        );
        // Barrido LED: una franja clara que recorre el cartel. El tiempo ya
        // viene cuantizado a la grilla de animación, así el patrón es estable.
        let sweep = ((time * 0.9 + i as f32 * 0.37) % 1.0).clamp(0.0, 1.0);
        let sweep_x = x0 + (x1 - x0) * sweep;
        if let (Some(a), Some(b)) = (
            project_px(camera, Vec3::new(sweep_x, board_y, 0.08), vp, max_y),
            project_px(
                camera,
                Vec3::new(sweep_x, board_y, board_h - 0.08),
                vp,
                max_y,
            ),
        ) {
            fb.blend_line(a.0, a.1, b.0, b.1, Color::WHITE, 0.16);
            fb.blend_line(a.0 - 1, a.1, b.0 - 1, b.1, color.shade(1.7), 0.12);
        }
        // Barrido de transición: una columna brillante cruza el cartel hacia la
        // marca siguiente, como el wipe de un panel LED real.
        if let Some((_, next_color, _)) = next {
            let wipe_x = x0 + (x1 - x0) * mix;
            if let (Some(a), Some(b)) = (
                project_px(camera, Vec3::new(wipe_x, board_y, 0.0), vp, max_y),
                project_px(camera, Vec3::new(wipe_x, board_y, board_h), vp, max_y),
            ) {
                fb.blend_line(a.0, a.1, b.0, b.1, next_color.shade(2.0), 0.55);
                fb.blend_line(a.0 + 1, a.1, b.0 + 1, b.1, next_color, 0.28);
            }
        }
        draw_ad_label(fb, &poly, brand, next_brand, mix, color);
    }
}

/// Rótulo de la marca sobre el cartel con su emblema.
///
/// Durante la transición el rótulo actual sale hacia la izquierda y el
/// siguiente entra desde la derecha, recortados al ancho útil del cartel.
fn draw_ad_label(
    fb: &mut Framebuffer,
    poly: &[(i32, i32); 4],
    brand: usize,
    next_brand: Option<usize>,
    mix: f32,
    color: Color,
) {
    let min_x = poly.iter().map(|p| p.0).min().unwrap_or(0);
    let max_x = poly.iter().map(|p| p.0).max().unwrap_or(0);
    let min_y = poly.iter().map(|p| p.1).min().unwrap_or(0);
    let max_y = poly.iter().map(|p| p.1).max().unwrap_or(0);
    let span = max_x - min_x;
    let text_h = text::text_height(1);
    if span < 12 || max_y - min_y < text_h + 2 || min_y < 0 {
        return;
    }
    let y = (min_y + max_y) / 2 - text_h / 2;
    // Emblema a la izquierda del rótulo: una forma simple por marca.
    let emblem_x = min_x + 5;
    let emblem_y = (min_y + max_y) / 2;
    let emblem_color = AD_BRANDS[brand].1.shade(1.5);
    match AD_BRANDS[brand].2 {
        0 => fb.fill_circle(emblem_x, emblem_y, 2, emblem_color),
        1 => fb.fill_polygon(
            &[
                (emblem_x, emblem_y - 3),
                (emblem_x + 3, emblem_y + 2),
                (emblem_x - 3, emblem_y + 2),
            ],
            emblem_color,
        ),
        2 => {
            fb.fill_rect(emblem_x - 3, emblem_y - 2, 2, 5, emblem_color);
            fb.fill_rect(emblem_x, emblem_y - 1, 2, 3, emblem_color.shade(0.8));
        }
        3 => fb.fill_polygon(
            &[
                (emblem_x, emblem_y - 3),
                (emblem_x + 3, emblem_y),
                (emblem_x, emblem_y + 3),
                (emblem_x - 3, emblem_y),
            ],
            emblem_color,
        ),
        // SubQ: la "Q" de la marca (anillo con su cola).
        4 => {
            let back = color.shade(0.38);
            fb.fill_circle(emblem_x, emblem_y - 1, 3, emblem_color);
            fb.fill_circle(emblem_x, emblem_y - 1, 1, back);
            fb.fill_polygon(
                &[
                    (emblem_x, emblem_y + 1),
                    (emblem_x + 4, emblem_y + 5),
                    (emblem_x + 2, emblem_y + 5),
                ],
                emblem_color,
            );
        }
        // DeepSeek: la ballena estilizada (cuerpo redondo, cola y aleta).
        _ => {
            fb.fill_circle(emblem_x - 1, emblem_y, 2, emblem_color);
            fb.fill_polygon(
                &[
                    (emblem_x + 1, emblem_y),
                    (emblem_x + 5, emblem_y - 3),
                    (emblem_x + 5, emblem_y + 2),
                ],
                emblem_color,
            );
            fb.fill_polygon(
                &[
                    (emblem_x - 1, emblem_y + 1),
                    (emblem_x - 3, emblem_y + 4),
                    (emblem_x + 1, emblem_y + 3),
                ],
                emblem_color.shade(0.85),
            );
            let back = color.shade(0.38);
            fb.put_pixel(emblem_x - 2, emblem_y - 1, back);
        }
    }
    let text_x = emblem_x + 6;
    let available = span - (text_x - min_x) - 3;
    if available < 6 {
        return;
    }
    // Rótulo actual: se corre a la izquierda durante la transición.
    let slide = (mix * available as f32) as i32;
    let stackable = max_y - min_y >= text_h * 2 + 4;
    draw_ad_text(
        fb,
        AD_BRANDS[brand].0,
        color.shade(1.9),
        text_x - slide,
        y,
        available,
        stackable,
    );
    // Rótulo siguiente: entra desde la derecha.
    if let Some(next) = next_brand {
        let next_x = text_x + available - slide;
        if next_x < max_x - 2 {
            draw_ad_text(
                fb,
                AD_BRANDS[next].0,
                AD_BRANDS[next].1.shade(1.9),
                next_x,
                y,
                available,
                stackable,
            );
        }
    }
}

/// Rótulo de una marca dentro del ancho útil del cartel.
///
/// Si el nombre no entra en una línea y hay alto suficiente, se parte en dos
/// (por ejemplo `DEEPSEEK` / `HARNESS`) centradas verticalmente alrededor de
/// `y`: es lo que permite leer el nombre completo en carteles angostos.
fn draw_ad_text(
    fb: &mut Framebuffer,
    name: &str,
    color: Color,
    x: i32,
    y: i32,
    available: i32,
    stackable: bool,
) {
    let text_h = text::text_height(1);
    if text::text_width(name, 1) <= available || !stackable {
        let label = text::truncate(name, available, 1);
        text::draw_text(fb, x, y, &label, color, 1);
        return;
    }
    let Some((first, second)) = name.split_once(' ') else {
        let label = text::truncate(name, available, 1);
        text::draw_text(fb, x, y, &label, color, 1);
        return;
    };
    let top = y - text_h / 2 - 1;
    text::draw_text(fb, x, top, &text::truncate(first, available, 1), color, 1);
    text::draw_text(
        fb,
        x,
        top + text_h + 2,
        &text::truncate(second, available, 1),
        color.shade(0.9),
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
            // Caída cuadrática sin raíz: el halo se ve igual de suave y se
            // ahorra una `sqrt` por píxel (miles por torre y por cuadro).
            let falloff = 1.0 - d2 / r2;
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
    time: f32,
) {
    if !style.floodlights {
        return;
    }
    let count = style.light_towers.max(1) as u32;
    let tower_y = PITCH_WIDTH + 85.0;
    let tower_h = 26.0;
    let thickness = ((fb.height() as i32) / 240).clamp(1, 4);
    let max_y = cutoff - 1;
    let lerp_i = |a: i32, b: i32, t: f32| a + ((b - a) as f32 * t) as i32;
    for i in 0..count {
        let x = PITCH_LENGTH * (i as f32 + 0.5) / count as f32;
        let Some(base) = project_px(camera, Vec3::new(x, tower_y, 0.0), vp, max_y) else {
            continue;
        };
        let Some(top) = project_px(camera, Vec3::new(x, tower_y, tower_h), vp, max_y) else {
            continue;
        };
        // Mástil de la torre: cara en sombra y filo iluminado para que tenga
        // volumen en vez de ser un palo plano.
        fb.draw_line_thick(
            base.0,
            base.1,
            top.0,
            top.1,
            thickness,
            Color::rgb(38, 44, 56),
        );
        if thickness > 1 {
            fb.draw_line_thick(
                base.0 + thickness,
                base.1,
                top.0 + thickness,
                top.1,
                (thickness / 2).max(1),
                Color::rgb(92, 100, 118),
            );
        }
        // Celosía: refuerzos cruzados entre los dos parantes del mástil.
        let braces = 8;
        let half = (thickness + 1).max(2);
        for k in 0..braces {
            let t0 = k as f32 / braces as f32;
            let t1 = (k + 1) as f32 / braces as f32;
            let (y0, y1) = (lerp_i(base.1, top.1, t0), lerp_i(base.1, top.1, t1));
            let (x0, x1) = (lerp_i(base.0, top.0, t0), lerp_i(base.0, top.0, t1));
            if k % 2 == 0 {
                fb.blend_line(x0 - half, y0, x1 + half, y1, Color::rgb(74, 82, 98), 0.40);
            } else {
                fb.blend_line(x0 + half, y0, x1 - half, y1, Color::rgb(74, 82, 98), 0.40);
            }
        }
        // Base ensanchada: dos patas cortas sobre el césped.
        fb.draw_line_thick(
            base.0 - half,
            base.1,
            base.0,
            base.1 - thickness,
            thickness,
            Color::rgb(50, 56, 70),
        );
        fb.draw_line_thick(
            base.0 + half,
            base.1,
            base.0,
            base.1 - thickness,
            thickness,
            Color::rgb(50, 56, 70),
        );

        let panel_w = ((fb.height() as f32) * 0.062).round().clamp(8.0, 40.0) as i32;
        let panel_h = (panel_w / 2).max(3);
        let core = (panel_w / 2).max(3);
        // Halo detrás del panel: bloom contenido en tres capas (derrame ancho
        if style.halo_strength > 0.0 {
            let halo = style.halo_strength.clamp(0.0, 1.0);
            draw_glow(
                fb,
                top.0,
                top.1,
                (core as f32 * 2.2) as i32,
                style.light_color.lerp(Color::rgb(140, 172, 255), 0.38),
                halo * 0.32,
            );
            draw_glow(
                fb,
                top.0,
                top.1,
                (core as f32 * 1.4) as i32,
                style.light_color,
                (halo * 0.85).min(1.0),
            );
            draw_glow(
                fb,
                top.0,
                top.1,
                (core as f32 * 0.6).max(2.0) as i32,
                Color::WHITE.lerp(style.light_color, 0.30),
                (halo * 1.6).min(1.0),
            );
            // Destello horizontal: el reflejo del panel en el aire, corto.
            let streak = panel_w * 2;
            fb.blend_line(
                top.0 - streak,
                top.1,
                top.0 + streak,
                top.1,
                style.light_color,
                halo * 0.09,
            );
            // Rayos hacia la cancha: tres líneas divergentes muy tenues. Dan
            // volumen sin el costo de rellenar el cono entero.
            let bottom = (top.1 + (fb.height() as f32 * 0.30) as i32).min(max_y);
            if bottom > top.1 {
                for ray in -1..=1 {
                    fb.blend_line(
                        top.0 + ray * panel_w / 2,
                        top.1 + panel_h / 2,
                        top.0 + ray * panel_w * 2,
                        bottom,
                        style.light_color,
                        halo * 0.045,
                    );
                }
            }
            // Derrame tenue de luz sobre la tribuna de abajo.
            fb.blend_ellipse(
                top.0,
                top.1 + panel_w,
                panel_w * 3 / 2,
                (panel_w as f32 * 1.2) as i32,
                style.light_color,
                halo * 0.04,
            );
        }
        // Niebla sobre el haz: con lluvia o aire húmedo el cono de luz se ve
        // como una bruma tenue. Se dibuja con dithering (filas alternas y
        // columnas salteadas) dentro de un cono que se ensancha hacia la cancha:
        // el volumen se insinúa sin rellenar el cono entero.
        let fog = if style.fog.is_finite() {
            style.fog.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if fog > 0.02 {
            let bottom = (top.1 + (fb.height() as f32 * 0.34) as i32).min(max_y);
            let height = (bottom - top.1).max(1);
            let mist = style.light_color.lerp(style.sky_horizon, 0.35);
            let mut step = 0;
            while step < height {
                let t = step as f32 / height as f32;
                let half = (panel_w as f32 * (0.6 + 2.4 * t)) as i32;
                let alpha = fog
                    * 0.10
                    * (1.0 - t)
                    * (0.55 + 0.45 * hash_unit(style.seed, i, step as u32, 61));
                // Deriva lateral lenta de la bruma con el tiempo.
                let drift =
                    ((time * 0.35 + step as f32 * 0.11 + i as f32).sin() * 2.0) as i32;
                let mut dx = -half;
                while dx <= half {
                    let falloff = 1.0 - (dx.abs() as f32 / half.max(1) as f32) * 0.55;
                    let a = alpha * falloff;
                    if a > 0.004 && (dx + step).rem_euclid(3) == 0 {
                        fb.blend_pixel(top.0 + dx + drift, top.1 + step, mist, a);
                    }
                    dx += 1;
                }
                step += 2;
            }
        }
        // Panel: marco oscuro, cara metálica y grilla de lámparas con núcleo
        // cálido. El tamaño se mantiene chico para no comerse el cielo.
        let px = top.0 - panel_w / 2;
        let py = top.1 - panel_h / 2;
        fb.fill_rect(
            px - 1,
            py - 1,
            panel_w + 2,
            panel_h + 2,
            Color::rgb(8, 10, 14),
        );
        fb.fill_rect(px, py, panel_w, panel_h, Color::rgb(30, 34, 42));
        let cols = (panel_w / 3).clamp(3, 10);
        let rows = 4;
        for row in 0..rows {
            for col in 0..cols {
                let lx = px + 1 + col * (panel_w - 2).max(1) / cols;
                let ly = py + 1 + row * (panel_h - 2).max(1) / rows;
                let warm = (col + row) % 3 == 0;
                let lamp = if warm {
                    style.light_color.lerp(Color::rgb(255, 238, 202), 0.55)
                } else {
                    style.light_color
                };
                fb.fill_rect(lx, ly, (panel_w / 16).max(1), 1, lamp);
            }
        }
        // Filo inferior del panel encendido: separa la torre de la tribuna.
        fb.blend_line(
            px,
            py + panel_h,
            px + panel_w,
            py + panel_h,
            style.light_color,
            0.45,
        );
    }
}

/// Bruma de ambiente sobre la tribuna: bandas horizontales muy tenues que
/// derivan con el tiempo. Con `fog = 0` no pinta nada (clima despejado).
fn draw_stadium_fog(
    fb: &mut Framebuffer,
    horizon: i32,
    cutoff: i32,
    style: &StadiumStyle,
    time: f32,
) {
    let fog = if style.fog.is_finite() {
        style.fog.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if fog <= 0.02 {
        return;
    }
    let top = horizon.max(0);
    let bottom = cutoff.max(top);
    if bottom - top < 4 {
        return;
    }
    let color = style.sky_horizon.lerp(Color::rgb(150, 164, 188), 0.55);
    let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
    let mut y = top;
    let mut row = 0u32;
    while y < bottom {
        let t = (y - top) as f32 / (bottom - top) as f32;
        // La bruma se apoya más abajo (sobre el público) que arriba (cielo).
        let alpha = fog * 0.085 * (0.35 + 0.65 * t);
        fb.blend_row_dithered(y, color, alpha);
        // Deriva vertical lenta: la banda se mece con el viento.
        let drift = ((time * 0.4 + row as f32 * 0.37).sin() * 1.5) as i32;
        y += 3 + drift.max(0);
        row += 1;
    }
}

// ---------------------------------------------------------------------------
// API pública
// ---------------------------------------------------------------------------

/// Grupo de tribuna a dibujar; se ordena por profundidad antes de pintarse.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StandGroup {
    Main,
    EndLeft,
    EndRight,
    /// Esquina del estadio, por índice en [`CORNERS`].
    Corner(usize),
}

/// Dibuja la tribuna lateral, las dos de fondo y las cuatro esquinas de lejos a
/// cerca.
///
/// El orden es el de la composición 3D: primero la estructura más lejana y al
/// final la más cercana, que tapa a las demás. La cancha se dibuja después de
/// todo el estadio, así que lo que cae por debajo del horizonte lo tapa el
/// césped; por eso cada capa se recorta a la franja de presentación.
fn draw_stand_groups(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    cutoff: i32,
    style: &StadiumStyle,
    time_seconds: f32,
) {
    let mut groups = [
        StandGroup::Main,
        StandGroup::EndLeft,
        StandGroup::EndRight,
        StandGroup::Corner(0),
        StandGroup::Corner(1),
        StandGroup::Corner(2),
        StandGroup::Corner(3),
    ];
    let center = |group: StandGroup| match group {
        StandGroup::Main => Vec3::new(PITCH_LENGTH * 0.5, STAND_BASE_Y + 12.0, 8.0),
        StandGroup::EndLeft => Vec3::new(-END_STAND_BASE_X - 8.0, PITCH_WIDTH * 0.5, 8.0),
        StandGroup::EndRight => Vec3::new(
            PITCH_LENGTH + END_STAND_BASE_X + 8.0,
            PITCH_WIDTH * 0.5,
            8.0,
        ),
        StandGroup::Corner(index) => {
            let corner = CORNERS[index.min(CORNERS.len() - 1)];
            let mid = corner.side_angle + (corner.end_angle - corner.side_angle) * 0.5;
            let radius = if style.corner_radius.is_finite() {
                style.corner_radius.clamp(2.0, 15.0) + 12.0
            } else {
                15.0
            };
            Vec3::new(
                corner.center.x + radius * mid.cos(),
                corner.center.y + radius * mid.sin(),
                8.0,
            )
        }
    };
    // De lejos a cerca.
    groups.sort_by(|a, b| {
        let da = (center(*a) - camera.eye).length();
        let db = (center(*b) - camera.eye).length();
        db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
    });
    // Las esquinas van al final: son el relleno que cierra la costura entre la
    // lateral y el fondo, y cualquiera de las dos puede taparlas por tramos.
    // El orden por profundidad se respeta igual: entre ellas conservan el que
    // les acaba de dar el sort (estable), y dentro de cada una los anillos van
    // de atrás hacia adelante.
    groups.sort_by_key(|group| u8::from(matches!(group, StandGroup::Corner(_))));
    for group in groups {
        match group {
            StandGroup::Main => {
                draw_upper_deck(fb, camera, vp, cutoff, style, time_seconds);
                draw_stands(fb, camera, vp, cutoff, style, time_seconds);
                draw_roof_shadow(fb, camera, vp, cutoff, style);
                draw_tunnel(fb, camera, vp, cutoff, style);
                draw_banners(fb, camera, vp, cutoff, style);
                // El jumbotrón va al final: cuelga de la platea alta y así ni
                // las gradas delanteras ni el túnel lo tapan.
                if style.upper_deck && style.scoreboard.is_some() {
                    let (y_start, z_start) = upper_deck_origin(style);
                    draw_jumbotron(fb, camera, vp, cutoff, style, y_start, z_start);
                }
            }
            StandGroup::EndLeft => {
                draw_end_stand(fb, camera, vp, cutoff, style, time_seconds, -1.0);
            }
            StandGroup::EndRight => {
                draw_end_stand(fb, camera, vp, cutoff, style, time_seconds, 1.0);
            }
            StandGroup::Corner(index) => {
                draw_corner_stand(fb, camera, vp, cutoff, style, time_seconds, index);
            }
        }
    }
}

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
    // El estadio está maquetado para la cancha reglamentaria. Para un partido
    // en cancha reducida se dibuja con la cámara reescalada: el mismo estadio
    // rodea al campo efectivo con la misma proporción (ver
    // [`Camera::scaled_to_standard`]).
    let scaled = camera.scaled_to_standard();
    let camera = &scaled;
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
    draw_stand_groups(fb, camera, vp, cutoff, style, time);
    draw_ad_boards(fb, camera, vp, cutoff, style, time);
    draw_floodlights(fb, camera, vp, cutoff, style, time);
    draw_stadium_fog(fb, horizon, cutoff, style, time);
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
    static STADIUM_BAND: RefCell<Option<StadiumBand>> = const { RefCell::new(None) };
    /// Clave del último cuadro dibujado, para no copiar la franja mientras la
    /// cámara se mueve.
    static STADIUM_LAST: RefCell<Option<(Camera, StadiumStyle, u32)>> = const { RefCell::new(None) };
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
fn store_band(fb: &Framebuffer, camera: &Camera, style: &StadiumStyle, tick: u32, cutoff: i32) {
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
    // Mismo criterio que el estadio: el terreno se maqueta para la cancha
    // reglamentaria y la cámara reescalada lo ajusta a la cancha efectiva.
    let scaled = camera.scaled_to_standard();
    let camera = &scaled;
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

/// Vista mínima para escenas de práctica (entrenamiento): estadio, terreno y
/// cancha con sus líneas, sin árbitro, banco técnico, banderines ni figuras de
/// periferia (cuarto árbitro, fotógrafos, recogepelotas). El llamador dibuja
/// sólo a los jugadores que participan del ejercicio.
pub fn draw_match_view_field_only(fb: &mut Framebuffer, camera: &Camera, style: &StadiumStyle) {
    draw_stadium_at(fb, camera, style, 0.0);
    draw_ground(fb, camera, style);
    crate::pitch::draw_pitch_field_styled(fb, camera, &SurfaceStyle::default());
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
        true,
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
        true,
    );
}

/// Igual que [`draw_match_view_full_without_referee`] pero tampoco dibuja los
/// banderines 2D: el llamador pone árbitro y banderines como mallas 3D. Es la
/// composición del partido y de la repetición, donde todo lo que se mueve va en
/// 3D y el dibujo 2D sería un duplicado.
#[allow(clippy::too_many_arguments)]
pub fn draw_match_view_full_without_referee_or_flags(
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
        false,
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
    corner_flags: bool,
) {
    draw_stadium_at(fb, camera, style, time_seconds);
    draw_ground(fb, camera, style);
    crate::pitch::draw_pitch_field_styled(fb, camera, surface);
    match (referee, corner_flags) {
        (Some(referee), _) => crate::pitch::draw_pitch_details_with(fb, camera, referee),
        (None, true) => crate::pitch::draw_pitch_details_without_referee_at(fb, camera, time_seconds),
        (None, false) => {
            crate::pitch::draw_pitch_details_without_referee_or_flags_at(fb, camera, time_seconds)
        }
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
        // Cancha reducida (4v4): el estadio se dibuja con la cámara reescalada
        // al espacio reglamentario, así que la tribuna sigue quedando detrás de
        // la línea de banda del campo efectivo.
        let small = rb_core::geometry::PitchGeometry::for_players(4);
        cameras.push(Camera::broadcast_in(small.center(), small));
        for kind in crate::pitch::SetPieceKind::ALL {
            cameras.push(Camera::set_piece_in(small.center(), kind, small));
        }
        for camera in cameras {
            // Contrato del módulo: el estadio se dibuja estrictamente arriba
            // de la proyección de la línea de banda lejana (el borde superior
            // del campo). La cancha se pinta después, así que nada del estadio
            // (tribunas, techo, túnel, carteles, torres) puede invadir el
            // césped, y la composición lo garantiza por orden de capas.
            let geometry = camera.pitch;
            let Some(far_line) = camera.project(
                Vec2::new(geometry.length * 0.5, geometry.width),
                vp,
            ) else {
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

    /// El jumbotrón se dibuja en la platea con el marcador y el minuto: cambia
    /// con el resultado y no aparece si el estilo no lo pide.
    #[test]
    fn jumbotron_shows_the_scoreboard_in_the_upper_deck() {
        let camera = test_camera();
        let render = |board: Option<Scoreboard>| {
            let mut fb = Framebuffer::new(1280, 720);
            draw_stadium_at(
                &mut fb,
                &camera,
                &StadiumStyle {
                    scoreboard: board,
                    ..StadiumStyle::default()
                },
                0.0,
            );
            fb
        };
        let shown = render(Some(Scoreboard::new(2, 1, 67)));
        let without = render(None);
        assert_ne!(shown.pixels(), without.pixels(), "el jumbotrón no se dibuja");
        // Sólo la tribuna (sin cancha): el texto del marcador queda encendido.
        let upper = |board: Option<Scoreboard>| {
            let mut fb = Framebuffer::new(1280, 720);
            draw_stand_groups(
                &mut fb,
                &camera,
                (1280, 720),
                200,
                &StadiumStyle {
                    scoreboard: board,
                    ..StadiumStyle::default()
                },
                0.0,
            );
            fb
        };
        let bright = |fb: &Framebuffer| {
            fb.pixels()
                .iter()
                .filter(|p| **p == Color::rgb(240, 246, 230).0)
                .count()
        };
        assert!(bright(&upper(Some(Scoreboard::new(2, 1, 67)))) > 20, "marcador ilegible");
        assert_eq!(bright(&upper(None)), 0, "marcador sin pedirlo");
        // Otro resultado cambia la pantalla.
        let other = render(Some(Scoreboard::new(0, 3, 12)));
        assert_ne!(shown.pixels(), other.pixels());
        // Determinista.
        assert_eq!(
            shown.pixels(),
            render(Some(Scoreboard::new(2, 1, 67))).pixels()
        );
        // El texto se arma con el guion y el minuto, y el minuto se acota.
        let board = Scoreboard::new(2, 1, 67);
        assert_eq!(board.score_text(), "2 - 1");
        assert_eq!(board.minute_text(), "67'");
        assert_eq!(Scoreboard::new(0, 0, 999).minute, 130);
    }

    /// El viento anima banderas y tifo de forma determinista: mismo tiempo y
    /// mismo viento dan el mismo cuadro; sin viento el cuadro es otro.
    #[test]
    fn wind_animates_the_stand_deterministically() {
        let camera = test_camera();
        let render = |wind: f32, time: f32| {
            let mut fb = Framebuffer::new(1280, 720);
            draw_stadium_at(
                &mut fb,
                &camera,
                &StadiumStyle {
                    wind,
                    ..StadiumStyle::default()
                },
                time,
            );
            fb.pixels().to_vec()
        };
        let still = render(0.0, 2.0);
        let breezy = render(1.0, 2.0);
        assert_ne!(still, breezy, "el viento no cambia la tribuna");
        assert_eq!(breezy, render(1.0, 2.0), "la animación no es determinista");
        // Valores rotos caen a calma en vez de romper el dibujo.
        let _ = render(f32::NAN, f32::NAN);
    }

    /// La ráfaga de flashes del gol ilumina más asientos que la tribuna normal.
    #[test]
    fn camera_flash_brightens_the_crowd() {
        let camera = test_camera();
        let render = |flash: f32| {
            let mut fb = Framebuffer::new(1280, 720);
            draw_stadium_at(
                &mut fb,
                &camera,
                &StadiumStyle {
                    camera_flash: flash,
                    ..StadiumStyle::default()
                },
                1.0,
            );
            fb
        };
        let normal = render(0.0);
        let burst = render(1.0);
        assert_ne!(normal.pixels(), burst.pixels());
        let bright = |fb: &Framebuffer| {
            fb.pixels()
                .iter()
                .filter(|p| **p == Color::WHITE.0 || **p == Color::rgb(255, 246, 214).0)
                .count()
        };
        assert!(
            bright(&burst) > bright(&normal),
            "el flash no ilumina más: {} vs {}",
            bright(&burst),
            bright(&normal)
        );
    }

    /// El jumbotrón sobrevive a la composición completa (estadio + cancha):
    /// el marcador queda encendido en la vista de partido.
    #[test]
    fn jumbotron_is_visible_in_the_composed_match_view() {
        let camera = test_camera();
        let mut fb = Framebuffer::new(1280, 720);
        draw_match_view_at(
            &mut fb,
            &camera,
            &StadiumStyle {
                scoreboard: Some(Scoreboard::new(3, 0, 12)),
                ..StadiumStyle::default()
            },
            0.0,
        );
        let bright = fb
            .pixels()
            .iter()
            .filter(|p| **p == Color::rgb(240, 246, 230).0)
            .count();
        assert!(bright > 20, "el marcador no sobrevive a la composición: {bright}");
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

        // Sin público (y con los carteles LED apagados, que también barren con
        // el tiempo) la animación es sólo tribuna: el tiempo no cambia nada.
        let empty = StadiumStyle {
            crowd_density: 0.0,
            ad_boards: false,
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

    #[test]
    fn field_only_view_keeps_the_pitch_but_drops_the_presenters() {
        // El entrenamiento dibuja sólo a los jugadores del ejercicio: sin
        // árbitro, banco técnico, fotógrafos, recogepelotas ni banderines.
        let camera = test_camera();
        let style = StadiumStyle::default();
        let mut full = Framebuffer::new(480, 270);
        draw_match_view(&mut full, &camera, &style);
        let mut field_only = Framebuffer::new(480, 270);
        field_only.clear(SENTINEL);
        draw_match_view_field_only(&mut field_only, &camera, &style);
        // Se dibujó el estadio y la cancha.
        assert!(field_only.pixels().iter().any(|pixel| *pixel != SENTINEL.0));
        // El cuadro cambia al quitar a los presentadores...
        assert_ne!(full.pixels(), field_only.pixels());
        // ...pero la mayoría del estadio y el césped siguen igual.
        let different = full
            .pixels()
            .iter()
            .zip(field_only.pixels())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            different > 0 && different < full.pixels().len() / 2,
            "demasiado cambió al quitar a los presentadores: {different}"
        );
        // Determinista y seguro en framebuffers chicos.
        let mut again = Framebuffer::new(480, 270);
        again.clear(SENTINEL);
        draw_match_view_field_only(&mut again, &camera, &style);
        assert_eq!(field_only.pixels(), again.pixels());
        for (w, h) in [(1, 1), (8, 8), (33, 17)] {
            let mut tiny = Framebuffer::new(w, h);
            draw_match_view_field_only(&mut tiny, &camera, &style);
        }
    }

    #[test]
    fn stadium_frame_is_not_empty_and_has_variety() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        let mut fb = Framebuffer::new(640, 360);
        fb.clear(SENTINEL);
        draw_stadium_at(&mut fb, &camera, &style, 3.0);

        let painted = fb
            .pixels()
            .iter()
            .filter(|pixel| **pixel != SENTINEL.0)
            .count();
        assert!(
            painted > (640 * 360) / 8,
            "la franja del estadio quedó casi vacía: {painted} px"
        );

        let mut colors = std::collections::HashSet::new();
        for pixel in fb.pixels() {
            colors.insert(*pixel);
        }
        assert!(
            colors.len() > 256,
            "poca variedad de color en el estadio: {}",
            colors.len()
        );

        // Torres de luz: tiene que haber algún píxel casi blanco en la franja.
        assert!(
            fb.pixels().iter().any(|pixel| {
                let color = Color(*pixel);
                color.r() > 200 && color.g() > 200 && color.b() > 210
            }),
            "no se ven las torres de luz"
        );
    }

    #[test]
    fn crowd_density_paints_more_public() {
        // Cámara cerca de la tribuna: los asientos quedan separados y la
        // densidad se mide como píxeles pintados, sin que unos tapen a otros.
        let camera = Camera::new(
            Vec3::new(PITCH_LENGTH * 0.5, 30.0, 1.5),
            Vec3::new(PITCH_LENGTH * 0.5, 90.0, 14.0),
            50f32.to_radians(),
        );
        let painted = |density: f32| {
            let mut fb = Framebuffer::new(960, 540);
            draw_crowd(
                &mut fb,
                &camera,
                (960, 540),
                540,
                &StadiumStyle {
                    crowd_density: density,
                    ..Default::default()
                },
                0,
                STAND_BASE_Y + 1.0,
                STAND_BASE_Y + 1.0 + TIER_DEPTH,
                STAND_BASE_Z,
                STAND_BASE_Z + TIER_RISE,
                2.0,
            );
            fb.pixels().iter().filter(|pixel| **pixel != 0).count()
        };
        let empty = painted(0.0);
        let low = painted(0.35);
        let high = painted(0.90);
        assert_eq!(empty, 0, "sin densidad no se pinta público");
        assert!(low > 0, "el público debe pintar");
        assert!(
            high > low,
            "más densidad debe pintar más público: {low} vs {high}"
        );
    }

    #[test]
    fn floodlight_bloom_is_contained() {
        let camera = test_camera();
        let mut lit = Framebuffer::new(640, 360);
        let mut dark = Framebuffer::new(640, 360);
        draw_stadium_at(&mut lit, &camera, &StadiumStyle::default(), 1.0);
        draw_stadium_at(
            &mut dark,
            &camera,
            &StadiumStyle {
                floodlights: false,
                ..Default::default()
            },
            1.0,
        );
        let changed = lit
            .pixels()
            .iter()
            .zip(dark.pixels())
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 0, "las torres de luz deben pintar");
        assert!(
            changed < lit.pixels().len() / 6,
            "el bloom no puede invadir el cuadro: {changed} px"
        );
    }

    #[test]
    fn stadium_cost_stays_bounded() {
        let camera = test_camera();
        let style = StadiumStyle::default();
        let mut fb = Framebuffer::new(1280, 720);
        let start = std::time::Instant::now();
        // Tres cuadros con tiempo distinto: sin caché, el trazado completo.
        for frame in 0..3 {
            draw_stadium_at(&mut fb, &camera, &style, frame as f32 * 0.7 + 0.5);
        }
        let elapsed = start.elapsed();
        // Presupuesto deliberadamente holgado: detecta un cambio de orden de
        // magnitud, no la variación de una máquina cargada.
        assert!(
            elapsed.as_millis() < 750,
            "el estadio se volvió demasiado caro: {elapsed:?}"
        );
    }

    /// Cámaras de banda que miran hacia cada arco: las tribunas de fondo
    /// tienen que verse detrás de la línea de fondo.
    fn end_stand_cameras() -> [Camera; 2] {
        [
            Camera::new(
                Vec3::new(30.0, -10.0, 7.0),
                Vec3::new(0.0, PITCH_WIDTH * 0.55, 1.0),
                48f32.to_radians(),
            ),
            Camera::new(
                Vec3::new(PITCH_LENGTH - 30.0, -10.0, 7.0),
                Vec3::new(PITCH_LENGTH, PITCH_WIDTH * 0.55, 1.0),
                48f32.to_radians(),
            ),
        ]
    }

    #[test]
    fn end_stands_draw_behind_both_goals() {
        let style = StadiumStyle::default();
        assert!(style.end_stands, "el estilo por defecto incluye los fondos");
        let no_ends = StadiumStyle {
            end_stands: false,
            ..style
        };
        for camera in end_stand_cameras() {
            let vp = (640u32, 360u32);
            let (_, cutoff) = presentation_band(&camera, vp).expect("cámara de banda válida");
            let render = |style: &StadiumStyle| {
                let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
                draw_stadium_at(&mut fb, &camera, style, 2.0);
                fb
            };
            let with = render(&style);
            let without = render(&no_ends);
            // Captura determinista: mismo cuadro, mismos píxeles.
            assert_eq!(with.pixels(), render(&style).pixels());
            let changed = with
                .pixels()
                .iter()
                .zip(without.pixels())
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                changed > 1500,
                "la tribuna de fondo no se ve detrás del arco: {changed} px"
            );
            assert!(
                changed < with.pixels().len() / 2,
                "la tribuna de fondo tapa el cuadro: {changed} px"
            );
            // No invade la cancha: el recorte de horizonte se respeta y todo lo
            // que agrega queda por encima del corte.
            for y in cutoff as usize..vp.1 as usize {
                for x in 0..vp.0 as usize {
                    assert_eq!(
                        with.get_pixel(x as i32, y as i32),
                        without.get_pixel(x as i32, y as i32),
                        "la tribuna de fondo invadió la cancha en ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn end_stand_crowd_stays_inside_the_structure() {
        let vp = (640u32, 360u32);
        let camera = Camera::new(
            Vec3::new(20.0, -20.0, 10.0),
            Vec3::new(-5.0, 40.0, 12.0),
            55f32.to_radians(),
        );
        let (_, cutoff) = presentation_band(&camera, vp).expect("cámara de banda válida");
        let render = |density: f32| {
            let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
            fb.clear(SENTINEL);
            draw_end_stand(
                &mut fb,
                &camera,
                vp,
                cutoff,
                &StadiumStyle {
                    crowd_density: density,
                    ..Default::default()
                },
                2.0,
                -1.0,
            );
            fb
        };
        let empty = render(0.0);
        let full = render(0.85);
        // Envolvente de la estructura sin público.
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for y in 0..vp.1 as i32 {
            for x in 0..vp.0 as i32 {
                if empty.get_pixel(x, y) != Some(SENTINEL) {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(max_x >= min_x, "la tribuna de fondo no se dibujó");
        let crowd_pixels = |fb: &Framebuffer| {
            let mut count = 0;
            for y in 0..vp.1 as i32 {
                for x in 0..vp.0 as i32 {
                    if fb.get_pixel(x, y) != empty.get_pixel(x, y) {
                        count += 1;
                        assert!(y < cutoff, "público fuera de la franja en ({x}, {y})");
                        assert!(
                            x >= min_x - 2 && x <= max_x + 2 && y >= min_y - 2 && y <= max_y + 2,
                            "público fuera de la estructura en ({x}, {y})"
                        );
                    }
                }
            }
            count
        };
        let full_crowd = crowd_pixels(&full);
        assert!(
            full_crowd > 200,
            "no se dibujó público en la tribuna de fondo: {full_crowd} px"
        );
        // Más densidad, más público.
        let sparse_crowd = crowd_pixels(&render(0.30));
        assert!(sparse_crowd > 0, "la densidad baja no pintó público");
        assert!(
            full_crowd > sparse_crowd,
            "más densidad debe pintar más público: {sparse_crowd} vs {full_crowd}"
        );
    }

    #[test]
    fn end_stands_are_configurable() {
        let camera = end_stand_cameras()[0];
        let render = |style: &StadiumStyle| {
            let mut fb = Framebuffer::new(480, 270);
            draw_stadium_at(&mut fb, &camera, style, 2.0);
            fb.pixels().to_vec()
        };
        let base = StadiumStyle::default();
        let full = render(&base);
        for (label, style) in [
            (
                "end_stands",
                StadiumStyle {
                    end_stands: false,
                    ..base
                },
            ),
            (
                "end_tiers",
                StadiumStyle {
                    end_tiers: 2,
                    ..base
                },
            ),
            (
                "end_tier_rise",
                StadiumStyle {
                    end_tier_rise: 3.5,
                    ..base
                },
            ),
        ] {
            assert_ne!(
                render(&style),
                full,
                "el parámetro {label} no cambia el cuadro"
            );
        }
    }

    #[test]
    fn led_brands_rotate_with_time_and_vary_by_sector() {
        // Determinista: misma semilla, índice y tiempo dan la misma fase.
        let phase = ad_brand_phase(7, 4, 12.0);
        assert_eq!(phase, ad_brand_phase(7, 4, 12.0));
        // Con el tiempo la marca cambia (ciclo completo de AD_CYCLE).
        let brands: Vec<usize> = (0..12)
            .map(|step| ad_brand_phase(7, 4, step as f32 * AD_CYCLE).0)
            .collect();
        assert!(
            brands.windows(2).any(|pair| pair[0] != pair[1]),
            "la marca no rota con el tiempo"
        );
        // Carteles vecinos no muestran todos la misma marca a la vez.
        let sectors: Vec<usize> = (0..8).map(|index| ad_brand_phase(7, index, 3.0).0).collect();
        assert!(sectors.windows(2).any(|pair| pair[0] != pair[1]));
        // En algún momento del ciclo hay transición: marca siguiente y mezcla
        // parcial 0..1.
        let transition = (0..60)
            .map(|step| ad_brand_phase(7, 4, step as f32 * AD_CYCLE / 60.0))
            .find(|(_, next, _)| next.is_some());
        let (_, next, mix) = transition.expect("el ciclo debe tener transición");
        assert!(next.is_some());
        assert!((0.0..=1.0).contains(&mix));
        // Tiempo no finito o negativo: se trata como cero.
        assert_eq!(ad_brand_phase(7, 4, f32::NAN), ad_brand_phase(7, 4, 0.0));
        assert_eq!(ad_brand_phase(7, 4, -3.0), ad_brand_phase(7, 4, 0.0));
    }

    #[test]
    fn fog_veils_the_scene_only_when_it_is_set_and_stays_off_the_pitch() {
        let camera = test_camera();
        let style = |fog: f32| StadiumStyle {
            fog,
            ..StadiumStyle::default()
        };
        let render = |fog: f32| {
            let mut fb = Framebuffer::new(320, 180);
            draw_stadium_at(&mut fb, &camera, &style(fog), 4.0);
            fb.pixels().to_vec()
        };
        let clear = render(0.0);
        let misty = render(0.7);
        assert_ne!(clear, misty, "la niebla debe cambiar el cuadro");
        assert_eq!(misty, render(0.7), "la niebla debe ser determinista");
        // El clima lluvioso/nevado trae más niebla que el despejado.
        assert!(
            StadiumStyle::for_weather(Weather::Rain).fog
                > StadiumStyle::for_weather(Weather::Clear).fog
        );
        // La niebla no invade la cancha: mismo recorte que el resto.
        let vp = (320u32, 180u32);
        let far = camera
            .project(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH), vp)
            .expect("línea de banda visible");
        let cutoff = (far.y.round() as i32).clamp(0, vp.1 as i32);
        let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
        fb.clear(SENTINEL);
        draw_stadium_at(&mut fb, &camera, &style(1.0), 4.0);
        for y in cutoff..vp.1 as i32 {
            for x in 0..vp.0 as i32 {
                assert_eq!(
                    fb.get_pixel(x, y),
                    Some(SENTINEL),
                    "la niebla invadió la cancha en ({x}, {y})"
                );
            }
        }
    }

    // ------------------------------------------------------------------
    // Esquinas
    // ------------------------------------------------------------------

    /// Cámaras que miran las esquinas: transmisión, una lateral desde adentro
    /// de la cancha y otra desde atrás de un arco.
    fn corner_cameras() -> [Camera; 3] {
        [
            Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5)),
            Camera::new(
                Vec3::new(40.0, 26.0, 6.0),
                Vec3::new(-8.0, 80.0, 9.0),
                55f32.to_radians(),
            ),
            Camera::new(
                Vec3::new(-26.0, 34.0, 8.0),
                Vec3::new(16.0, 74.0, 10.0),
                58f32.to_radians(),
            ),
        ]
    }

    /// Color de césped centinela: lo que quede de este color en una captura de
    /// sólo estadio es lo que después taparía la cancha.
    const GRASS: Color = Color::rgb(0, 255, 0);

    fn render_stadium_capture(camera: &Camera, vp: (u32, u32), style: &StadiumStyle) -> Framebuffer {
        let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
        fb.clear(GRASS);
        draw_stadium_at(&mut fb, camera, style, 2.0);
        fb
    }

    /// Sólo las estructuras de tribuna (sin cielo ni fondo): lo que quede con
    /// el color centinela es el hueco entre ellas.
    fn render_stand_capture(
        camera: &Camera,
        vp: (u32, u32),
        cutoff: i32,
        style: &StadiumStyle,
    ) -> Framebuffer {
        let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
        fb.clear(GRASS);
        draw_stand_groups(&mut fb, camera, vp, cutoff, style, 2.0);
        fb
    }

    #[test]
    fn corner_arc_meets_both_stands_without_a_step() {
        let style = StadiumStyle::default();
        let radius0 = 3.0f32;
        let end_rise = style.end_tier_rise;
        for tier in 0..style.tiers.max(style.end_tiers) as usize {
            // En el extremo de la lateral el anillo es el de draw_stands.
            let (in_side, out_side, z0_side, z1_side) =
                corner_ring(&style, radius0, tier, 0.0);
            assert!((in_side - (radius0 + tier as f32 * TIER_DEPTH)).abs() < 1e-4);
            assert!((out_side - in_side - TIER_DEPTH).abs() < 1e-4);
            assert!((z0_side - (STAND_BASE_Z + tier as f32 * TIER_RISE)).abs() < 1e-4);
            assert!((z1_side - z0_side - TIER_RISE).abs() < 1e-4);
            // En el extremo del fondo, el anillo es el de draw_end_stand (y el
            // anillo que sólo existe en la lateral se cierra en cuña).
            let (in_end, out_end, z0_end, z1_end) = corner_ring(&style, radius0, tier, 1.0);
            assert!(
                (in_end - (radius0 + tier as f32 * END_TIER_DEPTH)).abs() < 1e-4,
                "anillo {tier} desalineado del fondo"
            );
            assert!((out_end - in_end - END_TIER_DEPTH).abs() < 1e-4);
            assert!((z0_end - (STAND_BASE_Z + tier as f32 * end_rise)).abs() < 1e-4);
            if tier < style.end_tiers as usize {
                assert!((z1_end - z0_end - end_rise).abs() < 1e-4);
            } else {
                assert!(z1_end - z0_end < 1e-3, "la cuña del anillo {tier} no cierra");
            }
        }
    }

    #[test]
    fn corner_arc_closes_the_gap_and_respects_the_horizon() {
        let base = StadiumStyle::default();
        assert!(base.corner_segments > 0, "la esquina viene activada");
        assert!(
            (base.corner_radius - 3.0).abs() < f32::EPSILON,
            "el radio por defecto es continuo con las tribunas"
        );
        let stepped = StadiumStyle {
            corner_segments: 0,
            ..base
        };
        let vp = (640u32, 360u32);
        for camera in corner_cameras() {
            let (_, cutoff) = presentation_band(&camera, vp).expect("cámara de banda válida");
            let before = render_stand_capture(&camera, vp, cutoff, &stepped);
            let after = render_stand_capture(&camera, vp, cutoff, &base);
            // Determinista: mismo cuadro, mismos píxeles.
            assert_eq!(
                after.pixels(),
                render_stand_capture(&camera, vp, cutoff, &base).pixels()
            );
            let (mut exposed, mut visible_samples, mut filled_samples) = (0usize, 0usize, 0usize);
            for y in 0..vp.1 as i32 {
                for x in 0..vp.0 as i32 {
                    let was = before.get_pixel(x, y);
                    let now = after.get_pixel(x, y);
                    if was == now {
                        continue;
                    }
                    assert!(y < cutoff, "la esquina invadió la cancha en ({x}, {y})");
                    // El arco nunca descubre el hueco que antes estaba tapado.
                    assert_ne!(
                        now,
                        Some(GRASS),
                        "la esquina dejó un hueco a la vista en ({x}, {y})"
                    );
                    exposed += 1;
                }
            }
            assert!(
                exposed > 300,
                "la esquina no cambió el cuadro ({exposed} px)"
            );
            // Muestras sobre la cara de cada anillo: en la esquina ya no puede
            // haber hueco entre las tribunas.
            for corner in CORNERS {
                for tier in 0..base.tiers as usize {
                    for step in 1..12 {
                        let phi = step as f32 / 12.0;
                        let (r_in, r_out, z0, z1) = corner_ring(&base, 3.0, tier, phi);
                        let angle =
                            corner.side_angle + (corner.end_angle - corner.side_angle) * phi;
                        let point = corner_point(
                            corner.center,
                            angle,
                            (r_in + r_out) * 0.5,
                            (z0 + z1) * 0.5,
                        );
                        let Some(p) = camera.project_point(point, vp) else {
                            continue;
                        };
                        if !p.x.is_finite() || !p.y.is_finite() {
                            continue;
                        }
                        let (x, y) = (p.x.round() as i32, p.y.round() as i32);
                        if x < 0 || y < 0 || x >= vp.0 as i32 || y >= cutoff {
                            continue;
                        }
                        visible_samples += 1;
                        filled_samples += usize::from(after.get_pixel(x, y) != Some(GRASS));
                    }
                }
            }
            assert!(
                visible_samples >= 24,
                "la cámara no dejó suficientes muestras de esquina a la vista: {visible_samples}"
            );
            assert_eq!(
                filled_samples, visible_samples,
                "la cara de la esquina quedó con huecos: {} de {visible_samples} muestras",
                visible_samples - filled_samples
            );
        }
    }

    #[test]
    fn corner_stands_are_configurable() {
        let camera = corner_cameras()[1];
        let vp = (480u32, 270u32);
        let render = |style: &StadiumStyle| render_stadium_capture(&camera, vp, style).pixels().to_vec();
        let base = StadiumStyle::default();
        let full = render(&base);
        for (label, style) in [
            (
                "corner_segments",
                StadiumStyle {
                    corner_segments: 0,
                    ..base
                },
            ),
            (
                "corner_radius",
                StadiumStyle {
                    corner_radius: 8.0,
                    ..base
                },
            ),
        ] {
            assert_ne!(render(&style), full, "el parámetro {label} no cambia el cuadro");
        }
    }

    /// Milisegundos por cuadro de `work` (mínimo de varias corridas).
    fn time_ms(iterations: usize, mut work: impl FnMut()) -> f64 {
        work();
        let mut best = f64::INFINITY;
        for _ in 0..iterations {
            let start = std::time::Instant::now();
            work();
            best = best.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        best
    }

    /// Perfil por resolución de la vista de partido: cuánto cuesta cada capa a
    /// 720p y a 1080p, y cuánto se ahorra dibujando a 720p y escalando al
    /// presentar (la opción de escalado interno).
    ///
    /// `cargo test -p rb-render --offline resolution_profile_report -- --ignored --nocapture`
    #[test]
    #[ignore = "reporte de costo: correr con --ignored --nocapture"]
    fn resolution_profile_report() {
        use crate::post::{apply_edge_aa, apply_post, PostStyle};
        use crate::scale::scale_into;

        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let style = StadiumStyle::default();
        let surface = SurfaceStyle::default();
        let weather_style = WeatherStyle::default();
        let draw = |fb: &mut Framebuffer, time: f32| {
            draw_match_view_full(
                fb,
                &camera,
                &style,
                &surface,
                Weather::Clear,
                &weather_style,
                time,
                None,
            );
            crate::pitch::draw_hud(fb, &crate::HudState::new("Local", "Visitante"), &[], None);
        };
        let iterations = 6;
        println!("\nperfil por resolución (ms/cuadro):");
        println!(
            "{:<12}{:>9}{:>9}{:>9}{:>9}{:>12}",
            "resolución", "vista", "post", "AA", "total", "µs/Mpx"
        );
        let mut totals = Vec::new();
        for (width, height) in [(1280usize, 720usize), (1920, 1080)] {
            let mut fb = Framebuffer::new(width, height);
            let mut frame = 0u32;
            let view = time_ms(iterations, || {
                frame += 1;
                draw(&mut fb, frame as f32 / 18.0);
            });
            let post = time_ms(iterations, || apply_post(&mut fb, &PostStyle::default()));
            let aa = time_ms(iterations, || apply_edge_aa(&mut fb, 0.6));
            let total = view + post + aa;
            let megapixels = (width * height) as f64 / 1e6;
            println!(
                "{:<12}{:>9.2}{:>9.2}{:>9.2}{:>9.2}{:>12.0}",
                format!("{width}x{height}"),
                view,
                post,
                aa,
                total,
                total * 1000.0 / megapixels
            );
            totals.push(total);
        }
        // La resolución manda el costo: el doble de píxeles no es gratis.
        println!(
            "1080p/720p: {:.2}x (el área crece {:.2}x)",
            totals[1] / totals[0],
            1920.0 * 1080.0 / (1280.0 * 720.0)
        );

        // Escalado interno: dibujar el cuadro a 720p y estirarlo a 1080p contra
        // dibujarlo nativo a 1080p. El escalado final del juego lo hace el
        // presentador (GDI o GPU) al copiar el framebuffer a la ventana; acá se
        // suma además el escalador por software como peor caso.
        let mut low = Framebuffer::new(1280, 720);
        let mut native = Framebuffer::new(1920, 1080);
        let mut frame = 0u32;
        let native_ms = time_ms(iterations, || {
            frame += 1;
            draw(&mut native, frame as f32 / 18.0);
            apply_post(&mut native, &PostStyle::default());
        });
        let mut frame = 0u32;
        let low_ms = time_ms(iterations, || {
            frame += 1;
            draw(&mut low, frame as f32 / 18.0);
            apply_post(&mut low, &PostStyle::default());
        });
        let upscale_ms = time_ms(iterations, || scale_into(&mut native, &low));
        println!(
            "render 1080p nativo {native_ms:.2} ms vs render 720p {low_ms:.2} ms (+ escalado software {upscale_ms:.2} ms) → {:.2}x en render",
            native_ms / low_ms
        );
        assert!(
            low_ms < native_ms * 0.75,
            "el escalado interno no ahorra render: {low_ms:.2} vs {native_ms:.2} ms"
        );
    }

    /// Diferencia visual entre 1080p nativo y 1080p escalado desde 720p: es el
    /// precio de calidad que paga la opción de escalado interno.
    ///
    /// `cargo test -p rb-render --offline render_scale_quality_report -- --ignored --nocapture`
    #[test]
    #[ignore = "reporte de calidad: correr con --ignored --nocapture"]
    fn render_scale_quality_report() {
        use crate::scale::scale_into;

        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let style = StadiumStyle::default();
        let surface = SurfaceStyle::default();
        let weather_style = WeatherStyle::default();
        let draw = |fb: &mut Framebuffer| {
            draw_match_view_full(
                fb,
                &camera,
                &style,
                &surface,
                Weather::Clear,
                &weather_style,
                3.2,
                None,
            );
            crate::pitch::draw_hud(fb, &crate::HudState::new("Local", "Visitante"), &[], None);
        };
        let mut native = Framebuffer::new(1920, 1080);
        draw(&mut native);
        let mut low = Framebuffer::new(1280, 720);
        draw(&mut low);
        let mut upscaled = Framebuffer::new(1920, 1080);
        scale_into(&mut upscaled, &low);

        // Error medio absoluto por canal, PSNR y porcentaje de píxeles que
        // cambian de forma notoria.
        let compare = |a: &Framebuffer, b: &Framebuffer, label: &str| -> f64 {
            let mut error = 0f64;
            let mut squared = 0f64;
            let mut harsh = 0usize;
            let mut count = 0usize;
            for (pa, pb) in a.pixels().iter().zip(b.pixels()) {
                let mut worst = 0i32;
                for shift in [16, 8, 0] {
                    let ca = ((pa >> shift) & 0xFF) as i32;
                    let cb = ((pb >> shift) & 0xFF) as i32;
                    let diff = (ca - cb).abs();
                    error += diff as f64;
                    squared += (diff * diff) as f64;
                    worst = worst.max(diff);
                    count += 1;
                }
                if worst > 32 {
                    harsh += 1;
                }
            }
            let mae = error / count as f64;
            let mse = squared / count as f64;
            let psnr = if mse <= 1e-9 {
                f64::INFINITY
            } else {
                10.0 * (255.0 * 255.0 / mse).log10()
            };
            println!(
                "{label:<30} MAE {mae:5.2}  PSNR {psnr:5.2} dB  píxeles con Δ>32: {:.2}%",
                harsh as f64 * 100.0 / a.pixels().len() as f64
            );
            mae
        };
        println!("\ncalidad del escalado (cuadro de partido 1080p):");
        let reference = compare(&native, &native, "1080p nativo (referencia)");
        assert_eq!(reference, 0.0);
        let scaled = compare(&native, &upscaled, "1080p escalado desde 720p");
        // Capturas de las tres variantes para revisarlas a ojo.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/render-scale");
        let _ = std::fs::create_dir_all(&dir);
        for (name, frame) in [
            ("720p.bmp", &low),
            ("1080p.bmp", &native),
            ("1080p_desde_720p.bmp", &upscaled),
        ] {
            let _ = save_bmp(frame, &dir.join(name));
        }
        println!("capturas en {}", dir.display());
        // El escalado es una opción de calidad, no otra imagen: el error medio
        // queda en unos pocos niveles y no en decenas.
        assert!(
            scaled < 12.0,
            "el escalado se aleja demasiado del nativo: MAE {scaled:.2}"
        );
    }

    /// Guarda un framebuffer como BMP de 32 bits (BGRA, de abajo hacia arriba).
    ///
    /// Es sólo para las capturas de los reportes: el juego presenta por la
    /// ventana, no escribe imágenes.
    fn save_bmp(fb: &Framebuffer, path: &std::path::Path) -> std::io::Result<()> {
        let (width, height) = (fb.width(), fb.height());
        let image_size = (width * height * 4) as u32;
        let mut out = Vec::with_capacity(54 + image_size as usize);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(54 + image_size).to_le_bytes());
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
                let pixel = fb.get_pixel(x as i32, y as i32).unwrap_or(Color::BLACK);
                out.extend_from_slice(&[pixel.b(), pixel.g(), pixel.r(), 0]);
            }
        }
        std::fs::write(path, out)
    }

    /// Desglose del costo del estadio por capa a 720p y 1080p: es la capa más
    /// pesada del cuadro por software y la que más crece con la resolución.
    ///
    /// `cargo test -p rb-render --offline stadium_layer_cost_report -- --ignored --nocapture`
    #[test]
    #[ignore = "reporte de costo: correr con --ignored --nocapture"]
    fn stadium_layer_cost_report() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let style = StadiumStyle::default();
        let iterations = 6;
        let mut table: Vec<(&str, Vec<f64>)> = Vec::new();
        for (width, height) in [(1280usize, 720usize), (1920, 1080)] {
            let mut fb = Framebuffer::new(width, height);
            let vp = (width as u32, height as u32);
            let (horizon, cutoff) = presentation_band(&camera, vp).expect("cámara de banda");
            let mut rows: Vec<(&str, f64)> = Vec::new();
            rows.push(("cielo", time_ms(iterations, || draw_sky(&mut fb, horizon, &style))));
            rows.push((
                "nubes",
                time_ms(iterations, || draw_sky_clouds(&mut fb, horizon, &style)),
            ));
            rows.push((
                "estrellas",
                time_ms(iterations, || draw_sky_stars(&mut fb, horizon, &style)),
            ));
            rows.push((
                "luna",
                time_ms(iterations, || draw_sky_moon(&mut fb, horizon, &style)),
            ));
            rows.push((
                "fondo de tribuna",
                time_ms(iterations, || draw_stand_backdrop(&mut fb, horizon, cutoff, &style)),
            ));
            rows.push((
                "tribunas y público",
                time_ms(iterations, || {
                    draw_stand_groups(&mut fb, &camera, vp, cutoff, &style, 2.0)
                }),
            ));
            rows.push((
                "carteles",
                time_ms(iterations, || {
                    draw_ad_boards(&mut fb, &camera, vp, cutoff, &style, 2.0)
                }),
            ));
            rows.push((
                "torres de luz",
                time_ms(iterations, || {
                    draw_floodlights(&mut fb, &camera, vp, cutoff, &style, 2.0)
                }),
            ));
            rows.push((
                "niebla",
                time_ms(iterations, || {
                    draw_stadium_fog(&mut fb, horizon, cutoff, &style, 2.0)
                }),
            ));
            if table.is_empty() {
                table = rows
                    .iter()
                    .map(|(label, _)| (*label, Vec::new()))
                    .collect();
            }
            for ((_, values), (_, ms)) in table.iter_mut().zip(rows.iter()) {
                values.push(*ms);
            }
        }
        println!("\nestadio por capa (ms/cuadro):");
        println!("{:<20}{:>10}{:>10}{:>10}", "capa", "720p", "1080p", "×1080/720");
        let mut total = [0.0f64; 2];
        for (label, values) in &table {
            println!(
                "{label:<20}{:>10.2}{:>10.2}{:>10.2}",
                values[0],
                values[1],
                values[1] / values[0].max(1e-6)
            );
            for (slot, value) in total.iter_mut().zip(values.iter()) {
                *slot += value;
            }
        }
        println!(
            "{:<20}{:>10.2}{:>10.2}{:>10.2}",
            "total",
            total[0],
            total[1],
            total[1] / total[0].max(1e-6)
        );
    }
}
