//! Efectos visuales de clima: lluvia diagonal y nieve con vaivén.
//!
//! Las partículas son procedurales y deterministas: cada una se deriva de un
//! hash de su índice, sin RNG con estado, así que el mismo estilo y el mismo
//! tiempo producen siempre exactamente el mismo cuadro. Al salir de la pantalla
//! se reciclan por módulo del tamaño del framebuffer (no se acumula estado).
//!
//! Se dibujan **encima** de lo que ya haya (estadio, cancha) y nunca limpian ni
//! tiñen la pantalla completa: sólo agregan partículas y salpicaduras.
//!
//! Orden de capas típico:
//!
//! ```text
//! draw_match_view(&mut fb, &camera, &StadiumStyle::default());
//! draw_weather(&mut fb, Weather::Rain, &WeatherStyle::default(), time);
//! draw_hud(&mut fb, &hud, &players, Some(ball));
//! ```

use rb_core::math::Vec2;
use rb_core::weather::Weather;

use crate::color::Color;
use crate::framebuffer::Framebuffer;

/// Tope duro de partículas por capa, para que un estilo absurdo no cuelgue el
/// render.
const MAX_PARTICLES_PER_LAYER: u32 = 512;

/// Estilo configurable de los efectos de clima.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherStyle {
    /// Intensidad global (0..1): escala la cantidad de partículas.
    pub intensity: f32,
    /// Densidad relativa (0..1), multiplica a la intensidad.
    pub density: f32,
    /// Máximo de partículas a intensidad y densidad 1.
    pub max_particles: u32,
    /// Viento en píxeles por segundo: `x` inclina la lluvia y arrastra la nieve,
    /// `y` se suma a la velocidad de caída.
    pub wind: Vec2,
    /// Color base de las gotas de lluvia.
    pub rain_color: Color,
    /// Color de las salpicaduras de la lluvia.
    pub splash_color: Color,
    /// Color base de los copos de nieve.
    pub snow_color: Color,
    /// Velocidad de caída de la lluvia en píxeles por segundo.
    pub rain_speed: f32,
    /// Velocidad de caída de la nieve en píxeles por segundo.
    pub snow_speed: f32,
    /// Largo del segmento de cada gota de lluvia.
    pub rain_length: f32,
    /// Radio base de los copos de nieve.
    pub snow_radius: i32,
    /// Amplitud del vaivén horizontal de la nieve.
    pub snow_sway: f32,
    /// Semilla del patrón determinista de partículas.
    pub seed: u32,
}

impl Default for WeatherStyle {
    fn default() -> Self {
        Self {
            intensity: 0.7,
            density: 1.0,
            max_particles: 160,
            wind: Vec2::new(70.0, 0.0),
            rain_color: Color::rgb(172, 200, 228),
            splash_color: Color::rgb(204, 226, 246),
            snow_color: Color::rgb(240, 246, 255),
            rain_speed: 540.0,
            snow_speed: 42.0,
            rain_length: 12.0,
            snow_radius: 1,
            snow_sway: 7.0,
            seed: 0x5EED_2017,
        }
    }
}

impl WeatherStyle {
    /// Cantidad de partículas que se dibujan con este estilo.
    ///
    /// Es determinista y acotada: intensidad o densidad nulas dan cero, y el
    /// resultado nunca supera [`MAX_PARTICLES_PER_LAYER`].
    pub fn particle_count(&self) -> u32 {
        let intensity = unit_or(self.intensity, 0.0);
        let density = unit_or(self.density, 1.0);
        let max = self.max_particles.min(MAX_PARTICLES_PER_LAYER);
        if intensity <= 0.0 || density <= 0.0 || max == 0 {
            return 0;
        }
        ((max as f32 * intensity * density).round() as u32).min(max)
    }
}

/// Humedad que deja cada clima en el césped (0..1).
///
/// Alimenta a [`crate::fx::SurfaceStyle`]: con lluvia la cancha se oscurece,
/// brilla y junta charcos; con nieve queda apenas húmeda.
pub fn weather_wetness(weather: Weather) -> f32 {
    match weather {
        Weather::Clear => 0.0,
        Weather::Rain => 0.85,
        Weather::Snow => 0.35,
    }
}

/// Viento de la escena, compartido por la lluvia, las banderas, la red del arco
/// y el tifo.
///
/// Es un valor puro y acotado: no hay RNG con estado, así que el mismo clima y
/// el mismo tiempo producen siempre el mismo movimiento en el rasterizador por
/// software y en el pipeline GPU (que recibe las mallas ya deformadas en CPU).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Wind {
    /// Fuerza 0..1 (0 = calma).
    pub strength: f32,
    /// Dirección en el plano de la cancha (radianes).
    pub direction: f32,
}

impl Wind {
    /// Sin viento: las mallas quedan exactamente en reposo.
    pub const CALM: Wind = Wind {
        strength: 0.0,
        direction: 0.0,
    };

    pub fn new(strength: f32, direction: f32) -> Self {
        Self {
            strength: if strength.is_finite() {
                strength.clamp(0.0, 1.0)
            } else {
                0.0
            },
            direction: if direction.is_finite() { direction } else { 0.0 },
        }
    }

    /// Viento característico del clima: la lluvia trae más viento que un día
    /// claro y la nieve queda en el medio.
    pub fn for_weather(weather: Weather) -> Self {
        match weather {
            Weather::Clear => Self::new(0.22, 0.4),
            Weather::Rain => Self::new(0.62, -0.7),
            Weather::Snow => Self::new(0.38, 1.1),
        }
    }

    /// Componente del viento en una dirección del plano.
    pub fn along(self, direction: f32) -> f32 {
        self.strength * (self.direction - direction).cos()
    }

    /// Ráfaga suave y determinista: multiplica la fuerza entre ~0.7 y ~1.3.
    pub fn gust(self, time: f32, seed: u32) -> f32 {
        let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
        let phase = time * 1.7 + seed as f32 * 0.37;
        1.0 + 0.3 * (phase.sin() * 0.6 + (phase * 0.37 + 1.3).sin() * 0.4)
    }

    /// Desplazamiento (metros) de una tela en `time`: fuerza por ráfaga por una
    /// oscilación lenta. Acotado y determinista.
    pub fn sway(self, time: f32, seed: u32) -> f32 {
        let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
        self.strength * self.gust(time, seed) * (0.10 + 0.06 * (time * 2.3 + seed as f32 * 0.7).sin())
    }

    /// Sin fuerza: no hay nada que deformar.
    pub fn is_calm(self) -> bool {
        self.strength <= 1e-4
    }
}

/// Carácter atmosférico del clima: el que decide el color de la escena.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherMood {
    /// Día despejado y cálido: luz dorada.
    WarmClear,
    /// Lluvia fría: ambiente azulado y especular marcado.
    ColdRain,
    /// Nieve: aire gris claro y frío, sin brillo.
    ColdSnow,
}

impl WeatherMood {
    /// Carácter que corresponde a un clima del motor.
    pub fn for_weather(weather: Weather) -> Self {
        match weather {
            Weather::Clear => WeatherMood::WarmClear,
            Weather::Rain => WeatherMood::ColdRain,
            Weather::Snow => WeatherMood::ColdSnow,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WeatherMood::WarmClear => "despejado cálido",
            WeatherMood::ColdRain => "lluvia fría",
            WeatherMood::ColdSnow => "nieve fría",
        }
    }

    /// Tinte de la capa atmosférica y su opacidad máxima.
    pub fn tint(self) -> (Color, f32) {
        match self {
            WeatherMood::WarmClear => (Color::rgb(255, 184, 96), 0.18),
            WeatherMood::ColdRain => (Color::rgb(64, 102, 138), 0.18),
            WeatherMood::ColdSnow => (Color::rgb(176, 196, 216), 0.08),
        }
    }

    /// Fuerza especular que deja en el césped: la lluvia moja y brilla.
    pub fn specular(self) -> f32 {
        match self {
            WeatherMood::WarmClear => 0.9,
            WeatherMood::ColdRain => 1.8,
            WeatherMood::ColdSnow => 0.7,
        }
    }

    /// Calidez que deja en la paleta del césped: el sol cálido, la lluvia fría.
    pub fn warmth(self) -> f32 {
        match self {
            WeatherMood::WarmClear => 1.0,
            WeatherMood::ColdRain => -0.7,
            WeatherMood::ColdSnow => -0.4,
        }
    }
}

/// Estilo de superficie sugerido para un clima (seco, mojado o nevado).
pub fn surface_for_weather(weather: Weather) -> crate::fx::SurfaceStyle {
    crate::fx::SurfaceStyle::wet(weather_wetness(weather))
        .with_specular(WeatherMood::for_weather(weather).specular())
        .with_warmth(WeatherMood::for_weather(weather).warmth())
}

impl crate::raster3d::Lighting {
    /// Luz del estadio según el clima.
    ///
    /// Con lluvia la luz se enfría y se aplana (menos direccional, más
    /// ambiente) y la niebla entra antes; con nieve el ambiente sube y la luz
    /// queda gris. En seco se usa la luz nocturna de estadio por defecto.
    pub fn for_weather(weather: Weather) -> Self {
        let base = Self::default();
        match weather {
            Weather::Clear => base,
            Weather::Rain => Self {
                ambient: 0.46,
                diffuse: 0.58,
                fog_color: Color::rgb(38, 52, 70),
                fog_start: 58.0,
                fog_end: 225.0,
                ..base
            },
            Weather::Snow => Self {
                ambient: 0.58,
                diffuse: 0.50,
                fog_color: Color::rgb(66, 74, 88),
                fog_start: 45.0,
                fog_end: 200.0,
                ..base
            },
        }
    }
}

/// Aplica el carácter del clima sobre la escena ya dibujada.
///
/// El grueso del grado va en la paleta de origen (cielo del estadio y césped),
/// que no cuesta ningún pase extra. Acá sólo se tiñen los bordes superior e
/// inferior con unas pocas filas: atmósfera en el horizonte y en el terreno sin
/// repintar la pantalla. Determinista y acotado: nunca tapa la escena.
pub fn draw_weather_mood(fb: &mut Framebuffer, weather: Weather, time_seconds: f32) {
    let mood = WeatherMood::for_weather(weather);
    let (tint, alpha) = mood.tint();
    if alpha <= 0.0 {
        return;
    }
    let time = if time_seconds.is_finite() {
        time_seconds.max(0.0)
    } else {
        0.0
    };
    // Respiración lenta del sol cálido; la lluvia y la nieve quedan estables.
    let breathe = match mood {
        WeatherMood::WarmClear => 0.92 + 0.08 * (time * 0.35).sin(),
        _ => 1.0,
    };
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    // Fila a fila sólo en los bordes: el cielo y el campo ya vienen teñidos.
    let top_rows = (height / 12).clamp(2, 96);
    for row in 0..top_rows {
        let t = row as f32 / top_rows as f32;
        let weight = match mood {
            WeatherMood::WarmClear => (1.0 - t) * (1.0 - t),
            WeatherMood::ColdRain => 0.55 + 0.45 * t,
            WeatherMood::ColdSnow => 0.6 + 0.4 * (1.0 - t),
        };
        // Se apaga al final de la banda: sin corte horizontal visible.
        let weight = weight * (1.0 - t);
        fb.blend_rect(0, row, width, 1, tint, alpha * weight * breathe);
    }
    // Borde inferior: el terreno devuelve apenas el color del clima.
    let bottom_rows = (height / 32).clamp(1, 32);
    for row in 0..bottom_rows {
        let t = row as f32 / bottom_rows as f32;
        fb.blend_rect(
            0,
            height - 1 - row,
            width,
            1,
            tint,
            alpha * 0.45 * (1.0 - t) * breathe,
        );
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
/// No usa estado ni RNG: la misma semilla y la misma celda siempre dan el mismo
/// valor, en cualquier orden de dibujo.
fn hash_unit(seed: u32, a: u32, b: u32, c: u32) -> f32 {
    let h = mix32(seed ^ mix32(a) ^ mix32(b.rotate_left(11)) ^ mix32(c.rotate_left(22)));
    (h >> 8) as f32 / 16_777_216.0
}

// ---------------------------------------------------------------------------
// Saneamiento
// ---------------------------------------------------------------------------

/// Clampea a `0..1`; un valor no finito se reemplaza por `fallback`.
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

/// Envuelve `value` en `0..span` (reciclado de partículas al salir de pantalla).
fn wrap(value: f32, span: f32) -> f32 {
    if span <= 0.0 || !value.is_finite() {
        return 0.0;
    }
    value.rem_euclid(span)
}

fn wind_of(style: &WeatherStyle) -> Vec2 {
    if style.wind.is_finite() {
        style.wind
    } else {
        Vec2::ZERO
    }
}

// ---------------------------------------------------------------------------
// Lluvia
// ---------------------------------------------------------------------------

/// Salpicadura mínima en el borde inferior para una gota que llega al suelo.
///
/// Corona de 3-4 píxeles: centro brillante, gotas laterales y un par de
/// partículas levantadas. Semitransparente para no manchar el césped.
fn draw_splash(fb: &mut Framebuffer, x: f32, bottom: f32, color: Color, tint: f32) {
    let px = x.round() as i32;
    let py = (bottom - 1.0).round().max(0.0) as i32;
    let spread = 2 + (tint * 3.0) as i32;
    fb.blend_pixel(px, py, color, 0.85);
    for d in [-spread, spread] {
        fb.blend_pixel(px + d, py, color, 0.55);
        fb.blend_pixel(px + d + d.signum(), py - 1, color, 0.40);
        fb.blend_pixel(px + d / 2, py - 1, color, 0.28);
    }
}

fn draw_rain(fb: &mut Framebuffer, style: &WeatherStyle, count: u32, time: f32) {
    let w = fb.width() as f32;
    let h = fb.height() as f32;
    let wind = wind_of(style);
    let speed = finite_or(style.rain_speed, 540.0).abs().max(1.0);
    let length = finite_or(style.rain_length, 12.0).clamp(1.0, 96.0);

    for i in 0..count {
        // Cada gota deriva su forma y su fase sólo de su índice + hash.
        let base_x = hash_unit(style.seed, i, 0, 1);
        let base_y = hash_unit(style.seed, i, 1, 2);
        let variation = hash_unit(style.seed, i, 2, 3);
        let tint = hash_unit(style.seed, i, 3, 4);

        // Ráfaga: la velocidad de caída respira con el tiempo (determinista).
        let gust = 0.88 + 0.12 * (time * 0.9 + variation * std::f32::consts::TAU).sin();
        let fall = speed * (0.75 + 0.6 * variation) * gust;
        // Módulo del tamaño de pantalla: la gota reaparece al salir.
        let x = wrap(base_x * w + wind.x * time, w);
        let y = wrap(base_y * h + (fall + wind.y) * time, h);

        // Trayectoria inclinada por el viento, en la dirección de caída.
        let dir = Vec2::new(wind.x, fall + wind.y).normalized_or(Vec2::Y);
        // Gotas de largo variable: las hay cortas y finas y largas y tenues.
        let drop_length = length * (0.55 + 0.9 * variation);
        let tail = Vec2::new(x, y) - dir * drop_length;
        let color = style.rain_color.shade(0.7 + 0.5 * tint);
        // Semitransparente: la lluvia no debe tapar la escena. Las gotas
        // cercanas (más claras) pesan más que las lejanas.
        let alpha = (0.30 + 0.38 * tint) * (0.8 + 0.2 * variation);
        fb.blend_line_aa(tail.x, tail.y, x, y, color, alpha);
        // Gotas cercanas: segundo trazo paralelo que les da grosor.
        if variation > 0.86 {
            fb.blend_line_aa(tail.x + 1.0, tail.y, x + 1.0, y, color, alpha * 0.45);
        }
        // Cabeza de la gota, un poco más brillante.
        fb.blend_pixel(
            x.round() as i32,
            y.round() as i32,
            style.rain_color.shade(1.3),
            (alpha + 0.25).min(1.0),
        );

        // Algunas gotas que llegan al borde inferior salpican.
        if y > h - 4.0 && tint > 0.35 {
            draw_splash(fb, x, h, style.splash_color, tint);
        }
    }
}

// ---------------------------------------------------------------------------
// Nieve
// ---------------------------------------------------------------------------

fn draw_snow(fb: &mut Framebuffer, style: &WeatherStyle, count: u32, time: f32) {
    let w = fb.width() as f32;
    let h = fb.height() as f32;
    let wind = wind_of(style);
    let speed = finite_or(style.snow_speed, 42.0).abs().max(1.0);
    let sway = finite_or(style.snow_sway, 7.0).clamp(0.0, 64.0);
    let radius = style.snow_radius.clamp(0, 8);

    for i in 0..count {
        let base_x = hash_unit(style.seed, i, 0, 1);
        let base_y = hash_unit(style.seed, i, 1, 2);
        let variation = hash_unit(style.seed, i, 2, 3);
        let tint = hash_unit(style.seed, i, 3, 4);
        let phase = hash_unit(style.seed, i, 4, 5) * std::f32::consts::TAU;
        let big = hash_unit(style.seed, i, 5, 6) > 0.72;

        let fall = speed * (0.6 + 0.8 * variation);
        // Vaivén sinusoidal lento + arrastre del viento.
        let sway_x = (time * (0.6 + variation) + phase).sin() * sway;
        let x = wrap(base_x * w + wind.x * time + sway_x, w);
        let y = wrap(base_y * h + (fall + wind.y) * time, h);

        let r = if big { radius + 1 } else { radius };
        let color = style.snow_color.shade(0.72 + 0.38 * tint);
        let px = x.round() as i32;
        let py = y.round() as i32;
        // Copos con borde suave; los chicos son un punto mezclado.
        if r <= 1 {
            fb.blend_pixel(px, py, color, 0.75 + 0.25 * tint);
        } else {
            fb.fill_circle_aa(px, py, r, color);
        }
        if big && r > 0 {
            // Núcleo brillante del copo grande.
            fb.blend_pixel(px, py, style.snow_color, 0.9);
            // Destello ocasional: el copo gira y atrapa la luz.
            if tint > 0.8 {
                fb.blend_pixel(px + 1, py - 1, style.snow_color, 0.5);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// API pública
// ---------------------------------------------------------------------------

/// Dibuja las partículas de clima sobre el contenido existente del framebuffer.
///
/// - `Clear`: no dibuja nada.
/// - `Rain`: gotas en diagonal según el viento, con salpicaduras abajo.
/// - `Snow`: copos lentos con vaivén sinusoidal.
///
/// Es determinista: mismo estilo y mismo `time_seconds` => mismos píxeles. Un
/// tiempo negativo o no finito se trata como `0`, y una intensidad de `0` no
/// dibuja nada.
pub fn draw_weather(
    fb: &mut Framebuffer,
    weather: Weather,
    style: &WeatherStyle,
    time_seconds: f32,
) {
    if weather == Weather::Clear {
        return;
    }
    let count = style.particle_count();
    if count == 0 {
        return;
    }
    let time = if time_seconds.is_finite() {
        time_seconds.max(0.0)
    } else {
        0.0
    };
    match weather {
        Weather::Clear => {}
        Weather::Rain => draw_rain(fb, style, count, time),
        Weather::Snow => draw_snow(fb, style, count, time),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fondo oscuro para detectar qué píxeles tocó el clima.
    const BG: Color = Color::rgb(16, 48, 24);

    fn render(weather: Weather, style: &WeatherStyle, time: f32, w: usize, h: usize) -> Vec<u32> {
        let mut fb = Framebuffer::new(w, h);
        fb.clear(BG);
        draw_weather(&mut fb, weather, style, time);
        fb.pixels().to_vec()
    }

    fn painted(pixels: &[u32]) -> usize {
        pixels.iter().filter(|p| **p != BG.0).count()
    }

    #[test]
    fn default_style_is_sane() {
        let style = WeatherStyle::default();
        assert!(style.intensity > 0.0 && style.intensity <= 1.0);
        assert!(style.density > 0.0 && style.density <= 1.0);
        assert!(style.particle_count() > 0);
        // Un estilo absurdo queda acotado.
        let absurd = WeatherStyle {
            intensity: 10.0,
            max_particles: u32::MAX,
            ..Default::default()
        };
        assert!(absurd.particle_count() <= MAX_PARTICLES_PER_LAYER);
    }

    #[test]
    fn tiny_framebuffers_and_odd_times_do_not_panic() {
        let style = WeatherStyle::default();
        for weather in Weather::ALL {
            for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17), (320, 180)] {
                for t in [
                    -5.0,
                    0.0,
                    0.016,
                    33.3,
                    1.0e6,
                    f32::NAN,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                ] {
                    let mut fb = Framebuffer::new(w, h);
                    draw_weather(&mut fb, weather, &style, t);
                }
            }
        }
    }

    #[test]
    fn clear_draws_nothing() {
        let style = WeatherStyle::default();
        let pixels = render(Weather::Clear, &style, 3.0, 64, 36);
        assert_eq!(painted(&pixels), 0);
    }

    /// El viento es determinista, acotado y más fuerte con lluvia que en un día
    /// claro; en calma no mueve nada y las entradas rotas se sanean.
    #[test]
    fn wind_is_bounded_deterministic_and_ordered_by_weather() {
        assert!(Wind::CALM.is_calm());
        assert_eq!(Wind::CALM.sway(3.0, 1), 0.0);
        let rain = Wind::for_weather(Weather::Rain);
        let clear = Wind::for_weather(Weather::Clear);
        assert!(rain.strength > clear.strength);
        for weather in Weather::ALL {
            let wind = Wind::for_weather(weather);
            assert!((0.0..=1.0).contains(&wind.strength));
            assert_eq!(wind, Wind::for_weather(weather));
            assert!((0.7..=1.3).contains(&wind.gust(2.3, 5)));
            for step in 0..200 {
                let sway = wind.sway(step as f32 * 0.1, 7);
                assert!(sway.is_finite() && sway.abs() <= 0.5, "{sway}");
            }
        }
        // Entradas rotas no rompen el viento.
        let odd = Wind::new(f32::NAN, f32::INFINITY);
        assert!(odd.is_calm());
        assert!(odd.sway(f32::NAN, 0).is_finite());
        assert!(Wind::new(5.0, f32::NAN).strength == 1.0);
    }

    #[test]
    fn rain_and_snow_paint_particles_only() {
        let style = WeatherStyle::default();
        for weather in [Weather::Rain, Weather::Snow] {
            let pixels = render(weather, &style, 1.25, 96, 54);
            let changed = painted(&pixels);
            assert!(changed > 0, "{weather:?} no dibujó nada");
            // No tiñe la pantalla: el fondo sigue siendo mayoría.
            assert!(
                changed < pixels.len() / 2,
                "{weather:?} pintó {changed} de {} píxeles",
                pixels.len()
            );
        }
    }

    #[test]
    fn rendering_is_deterministic() {
        let style = WeatherStyle::default();
        for weather in [Weather::Rain, Weather::Snow] {
            for t in [0.0, 0.37, 5.5] {
                assert_eq!(
                    render(weather, &style, t, 80, 45),
                    render(weather, &style, t, 80, 45),
                    "{weather:?} no fue determinista en t={t}"
                );
            }
        }
    }

    #[test]
    fn time_animates_particles() {
        let style = WeatherStyle::default();
        for weather in [Weather::Rain, Weather::Snow] {
            assert_ne!(
                render(weather, &style, 0.0, 80, 45),
                render(weather, &style, 0.37, 80, 45),
                "{weather:?} no cambió con el tiempo"
            );
        }
    }

    #[test]
    fn zero_intensity_or_density_draws_nothing() {
        for weather in [Weather::Rain, Weather::Snow] {
            let no_intensity = WeatherStyle {
                intensity: 0.0,
                ..Default::default()
            };
            assert_eq!(painted(&render(weather, &no_intensity, 2.0, 64, 36)), 0);

            let no_density = WeatherStyle {
                density: 0.0,
                ..Default::default()
            };
            assert_eq!(painted(&render(weather, &no_density, 2.0, 64, 36)), 0);
        }
    }

    #[test]
    fn rain_and_snow_differ() {
        let style = WeatherStyle::default();
        assert_ne!(
            render(Weather::Rain, &style, 1.0, 96, 54),
            render(Weather::Snow, &style, 1.0, 96, 54)
        );
    }

    #[test]
    fn weather_mood_is_warm_for_clear_and_cold_for_rain() {
        assert_eq!(
            WeatherMood::for_weather(Weather::Clear),
            WeatherMood::WarmClear
        );
        assert_eq!(
            WeatherMood::for_weather(Weather::Rain),
            WeatherMood::ColdRain
        );
        let (warm, warm_alpha) = WeatherMood::WarmClear.tint();
        let (cold, cold_alpha) = WeatherMood::ColdRain.tint();
        assert!(warm.r() > warm.b(), "el despejado debe ser cálido");
        assert!(cold.b() > cold.r(), "la lluvia debe ser fría");
        assert!(warm_alpha > 0.0 && cold_alpha > 0.0);
        // La lluvia deja el césped más especular que el despejado.
        assert!(WeatherMood::ColdRain.specular() > WeatherMood::WarmClear.specular());
        assert!(
            surface_for_weather(Weather::Rain).specular()
                > surface_for_weather(Weather::Clear).specular()
        );
        assert!(surface_for_weather(Weather::Snow).specular() < 1.0);
    }

    #[test]
    fn mood_grading_is_deterministic_and_warms_or_cools() {
        let grade = |weather: Weather, time: f32| {
            let mut fb = Framebuffer::new(96, 54);
            fb.clear(BG);
            draw_weather_mood(&mut fb, weather, time);
            fb.pixels().to_vec()
        };
        let clear = grade(Weather::Clear, 1.0);
        assert_eq!(clear, grade(Weather::Clear, 1.0), "no determinista");
        assert_ne!(clear, grade(Weather::Rain, 1.0));

        // En el borde superior el despejado tira a rojo y la lluvia a azul.
        let top = |pixels: &[u32]| Color(pixels[48]);
        let warm = top(&clear);
        let cold = top(&grade(Weather::Rain, 1.0));
        assert!(
            warm.r() as i32 - warm.b() as i32 > cold.r() as i32 - cold.b() as i32,
            "el despejado no quedó más cálido: {warm:?} vs {cold:?}"
        );

        // El césped también cambia de temperatura con el clima.
        let grass = Color::rgb(46, 132, 60);
        let warm_grass = surface_for_weather(Weather::Clear).grass_color(grass);
        let cold_grass = surface_for_weather(Weather::Rain).grass_color(grass);
        assert!(
            warm_grass.r() as i32 - warm_grass.b() as i32
                > cold_grass.r() as i32 - cold_grass.b() as i32,
            "césped cálido {warm_grass:?} vs frío {cold_grass:?}"
        );

        // Tamaños chicos y tiempos raros: seguro.
        for (w, h) in [(1, 1), (3, 5), (320, 180)] {
            let mut fb = Framebuffer::new(w, h);
            for weather in Weather::ALL {
                draw_weather_mood(&mut fb, weather, f32::NAN);
            }
        }
    }

    #[test]
    fn intensity_scales_amount_of_particles() {
        let low = WeatherStyle {
            intensity: 0.2,
            ..Default::default()
        };
        let high = WeatherStyle {
            intensity: 1.0,
            ..Default::default()
        };
        for weather in [Weather::Rain, Weather::Snow] {
            let count_low = painted(&render(weather, &low, 0.5, 96, 54));
            let count_high = painted(&render(weather, &high, 0.5, 96, 54));
            assert!(
                count_high > count_low,
                "{weather:?}: intensidad alta ({count_high}) debería pintar más que baja ({count_low})"
            );
        }
    }

    #[test]
    fn weather_wetness_matches_conditions() {
        assert_eq!(weather_wetness(Weather::Clear), 0.0);
        assert!(weather_wetness(Weather::Rain) > weather_wetness(Weather::Snow));
        assert!(weather_wetness(Weather::Rain) <= 1.0);
        assert_eq!(surface_for_weather(Weather::Clear).wetness(), 0.0);
        assert!(surface_for_weather(Weather::Rain).wetness() > 0.0);
    }

    #[test]
    fn wind_slants_rain() {
        let calm = WeatherStyle {
            wind: Vec2::ZERO,
            ..Default::default()
        };
        let windy = WeatherStyle {
            wind: Vec2::new(220.0, 0.0),
            ..Default::default()
        };
        assert_ne!(
            render(Weather::Rain, &calm, 0.8, 96, 54),
            render(Weather::Rain, &windy, 0.8, 96, 54)
        );
    }

    /// Costo del grado de clima, a demanda: `cargo test -p rb-render --offline
    /// mood_cost_report -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn mood_cost_report() {
        let mut fb = Framebuffer::new(1280, 720);
        fb.clear(BG);
        let frames = 200;
        for weather in [Weather::Clear, Weather::Rain] {
            let start = std::time::Instant::now();
            for _ in 0..frames {
                draw_weather_mood(&mut fb, weather, 1.0);
            }
            let per = start.elapsed().as_secs_f64() * 1e6 / f64::from(frames);
            println!("grado de clima {weather:?} 1280x720: {per:.2} µs/cuadro");
        }
    }
}
