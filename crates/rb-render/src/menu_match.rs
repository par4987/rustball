//! Fondo animado de fútbol para los menús.
//!
//! Dibuja una cancha en perspectiva detrás del panel del menú: jugadores en
//! movimiento (pases, un remate, el arquero y un festejo), balón animado y una
//! tribuna con público que se mueve y recibe un barrido de luces. Rota tres
//! escenas (contraataque, tiro libre y penal) con una transición suave.
//!
//! Costo: es LOD bajo a propósito (siluetas de trazo simple, público acotado,
//! sin anti-aliasing en la cancha) y la animación se actualiza a
//! [`MATCH_FPS`] cuadros por segundo, no a los 60 del menú. Todo el estado sale
//! de una función pura del tiempo, así que las capturas son repetibles.

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::menu::{draw_radial_glow, draw_vertical_gradient, draw_vignette, Motion};
use crate::ui::Theme;

/// Cuadros por segundo de la animación del fondo (el menú corre a 60).
pub const MATCH_FPS: f32 = 12.0;
/// Segundos de cada escena antes de rotar.
pub const SCENE_SECONDS: f32 = 12.0;
/// Segundos que dura el fundido entre escenas.
pub const SCENE_FADE: f32 = 1.4;

/// Escenas que rota el fondo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchScene {
    Counterattack,
    FreeKick,
    Penalty,
}

impl MatchScene {
    pub const ALL: [MatchScene; 3] = [
        MatchScene::Counterattack,
        MatchScene::FreeKick,
        MatchScene::Penalty,
    ];

    /// Nombre corto para depuración y capturas.
    pub fn label(self) -> &'static str {
        match self {
            MatchScene::Counterattack => "contraataque",
            MatchScene::FreeKick => "tiro libre",
            MatchScene::Penalty => "penal",
        }
    }
}

/// Estado del fondo en un instante: escena actual, anterior y mezcla.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchBackdropState {
    pub scene: MatchScene,
    pub previous: MatchScene,
    /// Segundos desde el comienzo de la escena actual.
    pub scene_time: f32,
    /// 0 = sólo la escena anterior, 1 = sólo la actual.
    pub blend: f32,
}

/// Estado del fondo para un tiempo dado (puro y determinista).
pub fn state_at(time: f32) -> MatchBackdropState {
    // Tiempo saneado: NaN o infinito caen al cuadro inicial en vez de
    // propagarse a las posiciones y a la mezcla.
    let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
    let count = MatchScene::ALL.len();
    let index = (time / SCENE_SECONDS) as usize % count;
    let scene_time = time - (time / SCENE_SECONDS).floor() * SCENE_SECONDS;
    let raw = (scene_time / SCENE_FADE).clamp(0.0, 1.0);
    MatchBackdropState {
        scene: MatchScene::ALL[index],
        previous: MatchScene::ALL[(index + count - 1) % count],
        scene_time,
        blend: raw * raw * (3.0 - 2.0 * raw),
    }
}

/// Dibuja el fondo animado completo.
pub fn draw_match_backdrop(fb: &mut Framebuffer, theme: &Theme, motion: Motion) {
    let w = fb.width() as i32;
    let h = fb.height() as i32;
    if w < 80 || h < 60 {
        return;
    }
    // La animación se congela en cuadros: menos FPS que el menú.
    let raw_time = if motion.time.is_finite() {
        motion.time.max(0.0)
    } else {
        0.0
    };
    let time = (raw_time * MATCH_FPS).floor() / MATCH_FPS;
    let state = state_at(time);
    let prev_time =
        (state.scene_time + SCENE_SECONDS - SCENE_FADE).rem_euclid(SCENE_SECONDS);
    let view = View::new(w, h);
    let kits = KitColors::from_theme(theme);
    let hype = lerp(
        scene_hype(state.previous, prev_time),
        scene_hype(state.scene, state.scene_time),
        state.blend,
    );
    draw_stands(fb, &view, theme, time, hype);
    draw_pitch(fb, &view);
    draw_goal(fb, &view);
    if state.blend < 0.999 {
        draw_scene(fb, &view, kits, state.previous, prev_time, 1.0 - state.blend);
    }
    if state.blend > 0.001 {
        draw_scene(fb, &view, kits, state.scene, state.scene_time, state.blend);
    }
    // Velo y viñeta: el fondo no compite con la legibilidad del menú. El velo
    // cubre sólo la cancha (donde van las figuras y el panel): la tribuna ya
    // está oscura y así no se paga un pase por pantalla completa.
    fb.blend_polygon(
        &quad(&view, 0.0, 0.0, 1.0, 1.0),
        Color::rgb(4, 8, 16),
        0.38,
    );
    draw_vignette(fb, Color::BLACK, 0.55);
    fb.fill_rect(0, h - 3, w, 3, theme.accent.shade(0.75));
}

// ---------------------------------------------------------------------------
// Perspectiva
// ---------------------------------------------------------------------------

/// Cámara fija detrás del arco cercano mirando hacia la cancha.
#[derive(Debug, Clone, Copy)]
struct View {
    w: i32,
    h: i32,
    cx: f32,
    far_y: f32,
    near_y: f32,
    far_half: f32,
    near_half: f32,
}

impl View {
    fn new(w: i32, h: i32) -> Self {
        Self {
            w,
            h,
            cx: w as f32 * 0.5,
            // Línea del fondo: donde termina la tribuna y empieza el césped.
            far_y: h as f32 * 0.52,
            // Borde cercano fuera de pantalla: la cámara está casi en la cancha.
            near_y: h as f32 * 1.04,
            far_half: w as f32 * 0.30,
            near_half: w as f32 * 0.68,
        }
    }

    /// Progreso perspectiva 0 (fondo) .. 1 (cerca).
    fn perspective(&self, depth: f32) -> f32 {
        let d = depth.clamp(0.0, 1.0);
        d / (0.45 + 0.55 * d)
    }

    /// Proyecta un punto de la cancha: `x` 0..1 a lo ancho, `depth` 0..1 hacia
    /// la cámara. Devuelve (pantalla x, pantalla y, escala).
    fn project(&self, x: f32, depth: f32) -> (i32, i32, f32) {
        let p = self.perspective(depth);
        let y = self.far_y + (self.near_y - self.far_y) * p;
        let half = self.far_half + (self.near_half - self.far_half) * p;
        let sx = self.cx + (x - 0.5) * 2.0 * half;
        (sx.round() as i32, y.round() as i32, 0.32 + 0.68 * p)
    }

    fn half_width(&self, depth: f32) -> f32 {
        let p = self.perspective(depth);
        self.far_half + (self.near_half - self.far_half) * p
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Ruido determinista 0..1 para variar público y zancadas.
fn hash01(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    x = (x ^ (x >> 15)).wrapping_mul(2_246_822_519);
    x = (x ^ (x >> 13)).wrapping_mul(3_266_489_917);
    x ^= x >> 16;
    (x & 0xFFFF) as f32 / 65535.0
}

// ---------------------------------------------------------------------------
// Tribuna y público
// ---------------------------------------------------------------------------

fn draw_stands(fb: &mut Framebuffer, view: &View, theme: &Theme, time: f32, hype: f32) {
    let w = view.w;
    let ground = view.far_y.round() as i32 + 1;
    draw_vertical_gradient(
        fb,
        0,
        0,
        w,
        ground.max(1),
        Color::rgb(9, 16, 32),
        Color::rgb(3, 6, 13),
    );
    // Torres de luz respirando.
    let breathe = 0.85 + 0.15 * (time * 0.9).sin();
    draw_radial_glow(
        fb,
        (view.w as f32 * 0.16) as i32,
        (view.h as f32 * 0.07) as i32,
        (view.w / 4).max(48),
        theme.accent,
        0.10 * breathe,
    );
    draw_radial_glow(
        fb,
        (view.w as f32 * 0.84) as i32,
        (view.h as f32 * 0.07) as i32,
        (view.w / 4).max(48),
        theme.accent,
        0.10 * breathe,
    );

    // Público: filas de puntos que se agrandan hacia la cancha. Se limita la
    // cantidad (LOD bajo) para que dibujar la tribuna sea barato.
    let top = (view.h as f32 * 0.10) as i32;
    let bottom = ground - (view.h / 22).max(8);
    let rows = 6;
    let home = theme.accent;
    let away = Color::rgb(255, 176, 64);
    let neutral = Color::rgb(206, 218, 232);
    for row in 0..rows {
        let f = row as f32 / (rows - 1) as f32;
        let y = top + ((bottom - top) as f32 * f) as i32;
        let dot = 1 + (f * 2.0) as i32;
        let spacing = dot * 2 + 3;
        let mut col = 0;
        let mut x = -((row as i32 * 7) % spacing);
        while x < w {
            let noise = hash01(col as u32 * 37 + row as u32 * 211);
            let wave = (time * (1.4 + noise) + col as f32 * 0.23 + row as f32).sin() * 0.5
                + 0.5;
            let bright = (0.24 + 0.42 * wave + 0.30 * hype).clamp(0.0, 0.95);
            let color = if noise < 0.45 {
                home
            } else if noise < 0.72 {
                away
            } else {
                neutral
            };
            fb.blend_rect(x, y, dot, dot, color, bright);
            x += spacing;
            col += 1;
        }
    }

    // Barrido de luces sobre la tribuna.
    let sweep = (time * 0.20).rem_euclid(1.6) - 0.3;
    let sx = (sweep * w as f32) as i32;
    fb.blend_polygon(
        &[
            (sx, top),
            (sx + w / 7, top),
            (sx + w / 5, bottom),
            (sx - w / 9, bottom),
        ],
        Color::WHITE,
        0.035,
    );

    // Techo y cartel LED que separa la tribuna del campo.
    fb.blend_rect(0, 0, w, 2, Color::WHITE, 0.05);
    fb.fill_rect(0, ground - 4, w, 4, Color::rgb(5, 10, 18));
    fb.blend_rect(0, ground - 4, w, 1, theme.accent, 0.55);
}

// ---------------------------------------------------------------------------
// Cancha
// ---------------------------------------------------------------------------

fn quad(view: &View, x0: f32, d0: f32, x1: f32, d1: f32) -> [(i32, i32); 4] {
    let a = view.project(x0, d0);
    let b = view.project(x1, d0);
    let c = view.project(x1, d1);
    let d = view.project(x0, d1);
    [(a.0, a.1), (b.0, b.1), (c.0, c.1), (d.0, d.1)]
}

fn draw_pitch(fb: &mut Framebuffer, view: &View) {
    // Alrededor de la cancha (bandas y fondo) en vez de negro puro.
    let far_y = view.far_y.round() as i32;
    fb.fill_rect(
        0,
        far_y,
        view.w,
        (view.h - far_y).max(1),
        Color::rgb(5, 10, 15),
    );
    let base = Color::rgb(16, 54, 30);
    fb.fill_polygon(&quad(view, 0.0, 0.0, 1.0, 1.0), base);
    // Franjas de corte: color ya mezclado (opaco) en vez de un blend por píxel.
    let stripe = base.lerp(Color::rgb(44, 112, 62), 0.55);
    let bands = 10;
    for band in (0..bands).step_by(2) {
        let d0 = band as f32 / bands as f32;
        let d1 = (band + 1) as f32 / bands as f32;
        fb.fill_polygon(&quad(view, 0.0, d0, 1.0, d1), stripe);
    }
    let line = Color::rgb(214, 230, 220);
    let alpha = 0.28;
    let far_l = view.project(0.0, 0.0);
    let far_r = view.project(1.0, 0.0);
    let near_l = view.project(0.0, 1.0);
    let near_r = view.project(1.0, 1.0);
    // Bandas y línea del medio.
    fb.blend_line(far_l.0, far_l.1, near_l.0, near_l.1, line, alpha);
    fb.blend_line(far_r.0, far_r.1, near_r.0, near_r.1, line, alpha);
    let mid_l = view.project(0.0, 0.5);
    let mid_r = view.project(1.0, 0.5);
    fb.blend_line(mid_l.0, mid_l.1, mid_r.0, mid_r.1, line, alpha);
    // Círculo central, en perspectiva: aro segmentado (no hay elipse hueca).
    let center = view.project(0.5, 0.5);
    let rx = (view.half_width(0.5) * 0.22) as i32;
    draw_ring(fb, center.0, center.1, rx, (rx as f32 * 0.28) as i32, line, alpha);
    // Áreas y punto penal: arco lejano y área cercana.
    for (d0, d1, x0, x1) in [(0.0, 0.17, 0.20, 0.80), (0.83, 1.0, 0.20, 0.80)] {
        let corners = quad(view, x0, d0, x1, d1);
        for i in 0..4 {
            let a = corners[i];
            let b = corners[(i + 1) % 4];
            fb.blend_line(a.0, a.1, b.0, b.1, line, alpha);
        }
    }
    let small = quad(view, 0.36, 0.0, 0.64, 0.06);
    for i in 0..4 {
        let a = small[i];
        let b = small[(i + 1) % 4];
        fb.blend_line(a.0, a.1, b.0, b.1, line, alpha);
    }
    let spot = view.project(0.5, 0.12);
    fb.blend_ellipse(spot.0, spot.1, 2, 1, line, 0.4);
}

/// Aro elíptico aproximado con segmentos rectos (para el círculo central).
fn draw_ring(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    rx: i32,
    ry: i32,
    color: Color,
    alpha: f32,
) {
    if rx <= 0 || ry <= 0 {
        return;
    }
    let segments = 40;
    let mut previous = (cx + rx, cy);
    for i in 1..=segments {
        let angle = i as f32 / segments as f32 * std::f32::consts::TAU;
        let point = (
            cx + (rx as f32 * angle.cos()) as i32,
            cy + (ry as f32 * angle.sin()) as i32,
        );
        fb.blend_line(previous.0, previous.1, point.0, point.1, color, alpha);
        previous = point;
    }
}

fn draw_goal(fb: &mut Framebuffer, view: &View) {
    let left = view.project(0.44, 0.0);
    let right = view.project(0.56, 0.0);
    let height = (view.h as f32 * 0.032) as i32;
    let bar_y = left.1 - height;
    let frame = Color::rgb(235, 240, 245);
    let width = (right.0 - left.0).max(4);
    fb.blend_rect(left.0, bar_y, width, 2, frame, 0.75);
    fb.blend_rect(left.0, bar_y, 2, height, frame, 0.75);
    fb.blend_rect(right.0 - 2, bar_y, 2, height, frame, 0.75);
    // Red: líneas tenues dentro del arco.
    for i in 1..8 {
        let x = left.0 + width * i / 8;
        fb.blend_line(x, bar_y + 2, x, left.1, Color::WHITE, 0.14);
    }
    for j in 1..4 {
        let y = bar_y + height * j / 4;
        fb.blend_line(left.0, y, right.0, y, Color::WHITE, 0.14);
    }
}

// ---------------------------------------------------------------------------
// Jugadores y balón
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kit {
    Home,
    Away,
    Keeper,
}

#[derive(Debug, Clone, Copy)]
struct KitColors {
    home: Color,
    away: Color,
    keeper: Color,
}

impl KitColors {
    fn from_theme(theme: &Theme) -> Self {
        Self {
            home: theme.accent,
            away: Color::rgb(255, 176, 64),
            keeper: Color::rgb(120, 230, 160),
        }
    }

    fn get(self, kit: Kit) -> Color {
        match kit {
            Kit::Home => self.home,
            Kit::Away => self.away,
            Kit::Keeper => self.keeper,
        }
    }
}

/// Qué hace un jugador además de correr. Se combinan (remate y festejo).
#[derive(Debug, Clone, Copy, Default)]
struct Action {
    kick_at: Option<f32>,
    dive: Option<(f32, f32)>,
    celebrate_from: Option<f32>,
}

impl Action {
    const RUN: Self = Self {
        kick_at: None,
        dive: None,
        celebrate_from: None,
    };

    fn dive(at: f32, dir: f32) -> Self {
        Self {
            dive: Some((at, dir)),
            ..Self::RUN
        }
    }

    fn celebrate(from: f32) -> Self {
        Self {
            celebrate_from: Some(from),
            ..Self::RUN
        }
    }

    fn kick_then_celebrate(kick: f32, celebrate: f32) -> Self {
        Self {
            kick_at: Some(kick),
            celebrate_from: Some(celebrate),
            ..Self::RUN
        }
    }
}

/// Postura simplificada de la silueta.
#[derive(Debug, Clone, Copy)]
struct Pose {
    leg: f32,
    arm: f32,
    lean: f32,
    crouch: f32,
    arms_up: f32,
    hop: f32,
}

fn pose_for(action: Action, t: f32, seed: u8) -> Pose {
    let phase = t * 9.0 + seed as f32 * 1.7;
    let mut pose = Pose {
        leg: phase.sin(),
        arm: -phase.sin(),
        lean: 0.0,
        crouch: 0.0,
        arms_up: 0.0,
        hop: phase.cos().abs() * 0.02,
    };
    if let Some(at) = action.kick_at {
        if t > at && t < at + 0.6 {
            let p = ((t - at) / 0.5).clamp(0.0, 1.0);
            let s = (p * std::f32::consts::PI).sin();
            pose.leg = s * 1.5;
            pose.lean = s * 0.35;
            pose.arm = -0.9;
            pose.hop = s * 0.05;
        }
    }
    if let Some((at, dir)) = action.dive {
        if t > at {
            let p = ((t - at) / 0.7).clamp(0.0, 1.0);
            pose.lean = dir * p * 1.5;
            pose.crouch = p;
            pose.hop = p * 0.20;
            pose.arms_up = p;
            pose.leg = -p;
        }
    }
    if let Some(from) = action.celebrate_from {
        if t > from {
            let p = ((t - from) / 0.4).clamp(0.0, 1.0);
            pose.arms_up = p;
            pose.hop = (t * 7.0).sin().abs() * 0.10 * p;
            pose.leg = (t * 7.0).sin() * 0.35 * p;
            pose.arm = 0.0;
        }
    }
    pose
}

/// Posición (x, profundidad) de un recorrido con tramos suavizados.
fn sample_path(t: f32, path: &[(f32, f32, f32)]) -> (f32, f32) {
    let Some(first) = path.first() else {
        return (0.5, 0.5);
    };
    if t <= first.0 {
        return (first.1, first.2);
    }
    for pair in path.windows(2) {
        let (t0, x0, d0) = pair[0];
        let (t1, x1, d1) = pair[1];
        if t <= t1 {
            let f = smooth((t - t0) / (t1 - t0).max(0.001));
            return (lerp(x0, x1, f), lerp(d0, d1, f));
        }
    }
    let last = path[path.len() - 1];
    (last.1, last.2)
}

/// Dibuja un jugador siguiendo un recorrido.
#[allow(clippy::too_many_arguments)]
fn draw_moving(
    fb: &mut Framebuffer,
    view: &View,
    path: &[(f32, f32, f32)],
    kit: Kit,
    seed: u8,
    action: Action,
    t: f32,
    alpha: f32,
    kits: KitColors,
) {
    if alpha <= 0.01 {
        return;
    }
    let (x, depth) = sample_path(t, path);
    let pose = pose_for(action, t, seed);
    draw_figure(fb, view, x, depth, kits.get(kit), &pose, alpha);
}

/// Silueta de jugador: sombra, piernas, torso, brazos y cabeza.
fn draw_figure(
    fb: &mut Framebuffer,
    view: &View,
    x: f32,
    depth: f32,
    kit: Color,
    pose: &Pose,
    alpha: f32,
) {
    let (sx, sy, scale) = view.project(x, depth);
    let sx = sx as f32;
    let sy = sy as f32;
    let h = (54.0 * scale).max(8.0);
    let hop = pose.hop * h;
    let hip_y = sy - h * (0.42 - pose.crouch * 0.16) - hop;
    let shoulder_y = hip_y - h * 0.30;
    let head_y = shoulder_y - h * 0.15;
    let lean = pose.lean * h * 0.12;
    let skin = Color::rgb(214, 178, 148);
    let shorts = kit.shade(0.55);
    // Sombra en el césped.
    fb.blend_ellipse(
        sx as i32,
        sy as i32,
        (h * 0.20).max(2.0) as i32,
        (h * 0.06).max(1.0) as i32,
        Color::BLACK,
        0.32 * alpha,
    );
    // Piernas.
    let stride = h * 0.16;
    fb.blend_line_aa(sx, hip_y, sx + pose.leg * stride, sy, shorts, alpha * 0.95);
    fb.blend_line_aa(sx, hip_y, sx - pose.leg * stride, sy, shorts, alpha * 0.95);
    // Torso.
    let top = sx + lean;
    let half = (h * 0.075).max(1.0);
    fb.blend_polygon(
        &[
            ((top - half) as i32, shoulder_y as i32),
            ((top + half) as i32, shoulder_y as i32),
            ((sx + half * 1.15) as i32, hip_y as i32),
            ((sx - half * 1.15) as i32, hip_y as i32),
        ],
        kit,
        alpha,
    );
    // Brazos.
    let hand_y = shoulder_y + h * 0.24 - pose.arms_up * h * 0.55;
    let hand_dx = pose.arm * h * 0.14 + pose.arms_up * h * 0.18;
    fb.blend_line_aa(top, shoulder_y, top + hand_dx, hand_y, skin, alpha * 0.85);
    fb.blend_line_aa(top, shoulder_y, top - hand_dx, hand_y, skin, alpha * 0.85);
    // Cabeza y pelo.
    let head_r = (h * 0.10).max(1.0);
    fb.blend_ellipse(
        top as i32,
        head_y as i32,
        head_r as i32,
        head_r as i32,
        skin,
        alpha,
    );
    fb.blend_ellipse(
        top as i32,
        (head_y - head_r * 0.4) as i32,
        head_r as i32,
        (head_r * 0.7).max(1.0) as i32,
        Color::rgb(36, 28, 24),
        alpha * 0.9,
    );
}

/// Posición del balón (x, profundidad, altura) en un tiempo.
fn sample_ball(t: f32, track: &[(f32, f32, f32, f32)]) -> (f32, f32, f32) {
    let Some(first) = track.first() else {
        return (0.5, 0.2, 0.0);
    };
    if t <= first.0 {
        return (first.1, first.2, first.3);
    }
    for pair in track.windows(2) {
        let (t0, x0, d0, l0) = pair[0];
        let (t1, x1, d1, l1) = pair[1];
        if t <= t1 {
            let f = smooth((t - t0) / (t1 - t0).max(0.001));
            return (lerp(x0, x1, f), lerp(d0, d1, f), lerp(l0, l1, f));
        }
    }
    let last = track[track.len() - 1];
    (last.1, last.2, last.3)
}

fn draw_ball_track(fb: &mut Framebuffer, view: &View, t: f32, track: &[(f32, f32, f32, f32)], alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    // Estela corta: tres muestras anteriores cada vez más tenues.
    for k in (1..=3).rev() {
        let (px, pd, pl) = sample_ball((t - k as f32 * 0.05).max(0.0), track);
        let (ex, ey, es) = view.project(px, pd);
        let ey = ey - (pl * es * 90.0) as i32;
        fb.blend_ellipse(ex, ey, (es * 2.0) as i32, 1, Color::WHITE, alpha * 0.10);
    }
    let (x, depth, lift) = sample_ball(t, track);
    let (sx, sy, scale) = view.project(x, depth);
    let r = (4.0 * scale).max(1.0);
    let cy = sy - (lift * scale * 90.0) as i32;
    // Sombra en el piso y balón con una mancha oscura.
    fb.blend_ellipse(
        sx,
        sy,
        (r * 1.2) as i32,
        (r * 0.5).max(1.0) as i32,
        Color::BLACK,
        0.30 * alpha,
    );
    fb.blend_ellipse(sx, cy, r as i32, r as i32, Color::WHITE, alpha * 0.95);
    fb.blend_ellipse(
        sx,
        cy,
        (r * 0.35).max(1.0) as i32,
        (r * 0.35).max(1.0) as i32,
        Color::BLACK,
        alpha * 0.55,
    );
}

// ---------------------------------------------------------------------------
// Escenas
// ---------------------------------------------------------------------------

fn draw_scene(
    fb: &mut Framebuffer,
    view: &View,
    kits: KitColors,
    scene: MatchScene,
    t: f32,
    alpha: f32,
) {
    if alpha <= 0.01 {
        return;
    }
    match scene {
        MatchScene::Counterattack => draw_counterattack(fb, view, kits, t, alpha),
        MatchScene::FreeKick => draw_free_kick(fb, view, kits, t, alpha),
        MatchScene::Penalty => draw_penalty(fb, view, kits, t, alpha),
    }
}

/// Cuánto festeja la escena en un tiempo (0..1): el público acompaña.
fn scene_hype(scene: MatchScene, t: f32) -> f32 {
    let (goal, end) = match scene {
        MatchScene::Counterattack => (8.1, 11.2),
        MatchScene::FreeKick => (5.2, 8.6),
        MatchScene::Penalty => (5.7, 9.2),
    };
    if t < goal || t > end {
        return 0.0;
    }
    let entry = ((t - goal) / 0.4).clamp(0.0, 1.0);
    let exit = ((end - t) / 1.0).clamp(0.0, 1.0);
    entry * exit
}

/// Escena 1: contraataque con pases, remate, arquero y festejo.
fn draw_counterattack(fb: &mut Framebuffer, view: &View, kits: KitColors, t: f32, alpha: f32) {
    // Defensa y arquero.
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.62, 0.34),
            (3.0, 0.58, 0.32),
            (6.5, 0.52, 0.30),
            (8.2, 0.56, 0.28),
            (12.0, 0.60, 0.30),
        ],
        Kit::Away,
        2,
        Action::RUN,
        t,
        alpha,
        kits,
    );
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.48, 0.42),
            (4.0, 0.54, 0.38),
            (7.5, 0.60, 0.32),
            (12.0, 0.56, 0.34),
        ],
        Kit::Away,
        5,
        Action::RUN,
        t,
        alpha,
        kits,
    );
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.50, 0.06),
            (6.0, 0.47, 0.06),
            (7.4, 0.52, 0.07),
            (12.0, 0.50, 0.06),
        ],
        Kit::Keeper,
        9,
        Action::dive(7.7, 1.0),
        t,
        alpha,
        kits,
    );
    // Ataque.
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.22, 0.74),
            (2.0, 0.26, 0.68),
            (5.0, 0.30, 0.58),
            (8.0, 0.34, 0.52),
            (12.0, 0.36, 0.55),
        ],
        Kit::Home,
        0,
        Action::celebrate(8.5),
        t,
        alpha,
        kits,
    );
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.30, 0.62),
            (2.5, 0.40, 0.58),
            (5.5, 0.50, 0.50),
            (8.0, 0.54, 0.48),
            (12.0, 0.56, 0.50),
        ],
        Kit::Home,
        3,
        Action::RUN,
        t,
        alpha,
        kits,
    );
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.14, 0.50),
            (3.5, 0.22, 0.44),
            (6.0, 0.46, 0.38),
            (7.8, 0.62, 0.34),
            (12.0, 0.64, 0.36),
        ],
        Kit::Home,
        6,
        Action::celebrate(8.7),
        t,
        alpha,
        kits,
    );
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.40, 0.40),
            (3.0, 0.48, 0.36),
            (6.0, 0.62, 0.32),
            (7.3, 0.72, 0.28),
            (8.4, 0.74, 0.28),
            (12.0, 0.70, 0.30),
        ],
        Kit::Home,
        8,
        Action::kick_then_celebrate(7.3, 8.3),
        t,
        alpha,
        kits,
    );
    draw_ball_track(
        fb,
        view,
        t,
        &[
            (0.0, 0.22, 0.74, 0.0),
            (1.2, 0.28, 0.66, 0.05),
            (2.4, 0.38, 0.58, 0.03),
            (3.6, 0.46, 0.48, 0.02),
            (5.0, 0.52, 0.42, 0.02),
            (6.4, 0.60, 0.34, 0.02),
            (7.3, 0.72, 0.28, 0.0),
            (7.8, 0.62, 0.12, 0.55),
            (8.1, 0.55, 0.04, 0.25),
            (9.0, 0.55, 0.04, 0.0),
            (12.0, 0.55, 0.04, 0.0),
        ],
        alpha,
    );
}

/// Escena 2: tiro libre con barrera, comba, estirada del arquero y festejo.
fn draw_free_kick(fb: &mut Framebuffer, view: &View, kits: KitColors, t: f32, alpha: f32) {
    // Barrera.
    for (seed, x) in [(1u8, 0.44f32), (4, 0.50), (7, 0.56)] {
        draw_moving(
            fb,
            view,
            &[
                (0.0, x, 0.20),
                (5.0, x, 0.20),
                (6.0, x + 0.01, 0.19),
                (12.0, x, 0.20),
            ],
            Kit::Away,
            seed,
            Action::RUN,
            t,
            alpha,
            kits,
        );
    }
    // Arquero que se estira al remate.
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.47, 0.05),
            (1.5, 0.53, 0.05),
            (3.0, 0.47, 0.05),
            (4.5, 0.53, 0.05),
            (5.0, 0.52, 0.05),
            (12.0, 0.52, 0.05),
        ],
        Kit::Keeper,
        11,
        Action::dive(4.5, -1.0),
        t,
        alpha,
        kits,
    );
    // Otro defensor cubriendo.
    draw_moving(
        fb,
        view,
        &[(0.0, 0.66, 0.30), (6.0, 0.70, 0.28), (12.0, 0.68, 0.30)],
        Kit::Away,
        13,
        Action::RUN,
        t,
        alpha,
        kits,
    );
    // Pateador y compañero.
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.30, 0.30),
            (3.0, 0.36, 0.28),
            (4.2, 0.42, 0.26),
            (12.0, 0.42, 0.26),
        ],
        Kit::Home,
        0,
        Action::kick_then_celebrate(4.2, 5.8),
        t,
        alpha,
        kits,
    );
    draw_moving(
        fb,
        view,
        &[(0.0, 0.20, 0.45), (6.0, 0.26, 0.42), (12.0, 0.24, 0.44)],
        Kit::Home,
        4,
        Action::celebrate(6.0),
        t,
        alpha,
        kits,
    );
    draw_ball_track(
        fb,
        view,
        t,
        &[
            (0.0, 0.40, 0.27, 0.0),
            (4.2, 0.44, 0.26, 0.0),
            (4.6, 0.48, 0.16, 0.50),
            (5.2, 0.58, 0.04, 0.35),
            (6.0, 0.58, 0.04, 0.0),
            (12.0, 0.58, 0.04, 0.0),
        ],
        alpha,
    );
}

/// Escena 3: penal con amague del arquero, remate y festejo.
fn draw_penalty(fb: &mut Framebuffer, view: &View, kits: KitColors, t: f32, alpha: f32) {
    // Arquero que amaga y se lanza al otro palo.
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.44, 0.05),
            (1.5, 0.56, 0.05),
            (3.0, 0.44, 0.05),
            (4.5, 0.56, 0.05),
            (5.0, 0.52, 0.05),
            (12.0, 0.52, 0.05),
        ],
        Kit::Keeper,
        10,
        Action::dive(5.0, -1.0),
        t,
        alpha,
        kits,
    );
    // Defensor afuera del área.
    draw_moving(
        fb,
        view,
        &[(0.0, 0.28, 0.52), (5.0, 0.30, 0.50), (12.0, 0.28, 0.52)],
        Kit::Away,
        12,
        Action::RUN,
        t,
        alpha,
        kits,
    );
    // Pateador y compañero que festeja.
    draw_moving(
        fb,
        view,
        &[
            (0.0, 0.36, 0.46),
            (3.0, 0.40, 0.40),
            (4.6, 0.48, 0.32),
            (5.0, 0.50, 0.30),
            (12.0, 0.50, 0.30),
        ],
        Kit::Home,
        0,
        Action::kick_then_celebrate(5.0, 6.0),
        t,
        alpha,
        kits,
    );
    draw_moving(
        fb,
        view,
        &[(0.0, 0.68, 0.48), (6.0, 0.62, 0.44), (12.0, 0.66, 0.46)],
        Kit::Home,
        6,
        Action::celebrate(6.2),
        t,
        alpha,
        kits,
    );
    draw_ball_track(
        fb,
        view,
        t,
        &[
            (0.0, 0.50, 0.22, 0.0),
            (5.0, 0.50, 0.22, 0.0),
            (5.4, 0.58, 0.08, 0.35),
            (5.7, 0.62, 0.03, 0.15),
            (12.0, 0.62, 0.03, 0.0),
        ],
        alpha,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> Theme {
        Theme {
            background: Color::rgb(7, 12, 24),
            panel: Color::rgb(13, 23, 41),
            panel_border: Color::rgb(36, 62, 102),
            accent: Color::rgb(0, 208, 255),
            text: Color::rgb(238, 245, 253),
            dim: Color::rgb(134, 156, 184),
            error: Color::rgb(255, 96, 96),
            success: Color::rgb(76, 222, 152),
        }
    }

    fn draw(time: f32) -> Framebuffer {
        let mut fb = Framebuffer::new(1280, 720);
        draw_match_backdrop(&mut fb, &theme(), Motion::at(time));
        fb
    }

    #[test]
    fn scenes_rotate_with_a_smooth_blend() {
        let start = state_at(0.0);
        assert_eq!(start.scene, MatchScene::Counterattack);
        assert_eq!(start.blend, 0.0);
        let middle = state_at(SCENE_FADE * 0.5);
        assert_eq!(middle.scene, MatchScene::Counterattack);
        assert!(middle.blend > 0.0 && middle.blend < 1.0);
        let next = state_at(SCENE_SECONDS);
        assert_eq!(next.scene, MatchScene::FreeKick);
        assert_eq!(next.previous, MatchScene::Counterattack);
        assert_eq!(next.scene_time, 0.0);
        assert_eq!(state_at(SCENE_SECONDS * 2.0).scene, MatchScene::Penalty);
        // Vuelve a empezar.
        assert_eq!(state_at(SCENE_SECONDS * 3.0).scene, MatchScene::Counterattack);
    }

    #[test]
    fn animation_updates_at_a_lower_frame_rate_than_the_menu() {
        // Dos tiempos dentro del mismo cuadro de 12 FPS: idéntico dibujo.
        assert_eq!(draw(1.00).pixels(), draw(1.02).pixels());
        // Un cuadro después: cambia.
        assert_ne!(draw(1.00).pixels(), draw(1.10).pixels());
    }

    #[test]
    fn backdrop_is_deterministic() {
        assert_eq!(draw(3.4).pixels(), draw(3.4).pixels());
        assert_ne!(draw(3.4).pixels(), draw(7.9).pixels());
    }

    #[test]
    fn every_scene_paints_its_own_frame() {
        // Tiempos con la mezcla completa: una captura por escena.
        let counter = draw(6.0);
        let free = draw(18.0);
        let penalty = draw(30.0);
        for fb in [&counter, &free, &penalty] {
            assert!(fb.pixels().iter().any(|pixel| *pixel != 0), "no dibuja");
        }
        assert_ne!(counter.pixels(), free.pixels());
        assert_ne!(free.pixels(), penalty.pixels());
        assert_ne!(counter.pixels(), penalty.pixels());
    }

    #[test]
    fn every_scene_draws_players_and_ball() {
        // Se dibuja sólo la escena sobre negro: lo pintado son las siluetas,
        // la estela y el balón, sin tribuna ni velo que ensucien la cuenta.
        let view = View::new(1280, 720);
        let kits = KitColors::from_theme(&theme());
        for (scene, time) in [
            (MatchScene::Counterattack, 4.0),
            (MatchScene::FreeKick, 5.0),
            (MatchScene::Penalty, 5.2),
        ] {
            let mut fb = Framebuffer::new(1280, 720);
            draw_scene(&mut fb, &view, kits, scene, time, 1.0);
            let painted = fb.pixels().iter().filter(|pixel| **pixel != 0).count();
            assert!(
                painted > 400,
                "{} en {time}: sin jugadores ni balón ({painted})",
                scene.label()
            );
        }
    }

    #[test]
    fn veil_keeps_the_center_dark_for_the_menu_panel() {
        let fb = draw(6.0);
        let w = fb.width();
        let h = fb.height();
        let mut sum = 0u64;
        let mut count = 0u64;
        for y in (h / 4)..(h * 3 / 4) {
            for x in (w / 3)..(w * 2 / 3) {
                let color = fb.get_pixel(x as i32, y as i32).unwrap_or(Color::BLACK);
                sum += (color.r() as u64 + color.g() as u64 + color.b() as u64) / 3;
                count += 1;
            }
        }
        let average = sum as f32 / count.max(1) as f32;
        assert!(average < 80.0, "el fondo tapa el panel: {average}");
    }

    #[test]
    fn tiny_framebuffers_and_odd_times_do_not_panic() {
        for (w, h) in [(1usize, 1usize), (8, 8), (64, 48), (320, 180), (800, 600)] {
            for time in [-1.0, 0.0, 0.5, 12.0, 123.4, f32::INFINITY] {
                let mut fb = Framebuffer::new(w, h);
                draw_match_backdrop(&mut fb, &theme(), Motion::at(time));
            }
        }
    }

    #[test]
    fn scene_hype_peaks_after_the_goal() {
        assert_eq!(scene_hype(MatchScene::Counterattack, 2.0), 0.0);
        assert!(scene_hype(MatchScene::Counterattack, 9.0) > 0.5);
        assert_eq!(scene_hype(MatchScene::Counterattack, 11.5), 0.0);
        for scene in MatchScene::ALL {
            assert_eq!(scene_hype(scene, 0.0), 0.0);
        }
    }
}
