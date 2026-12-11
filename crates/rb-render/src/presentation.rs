//! Piezas de presentación del partido: festejo de gol, tarjetas, cartel de
//! sustitución, flash de gol y puerta de transición.
//!
//! Todo es **determinista y sin estado**: cada animación se parametriza por
//! tiempo o progreso y se calcula con funciones puras. El mismo instante
//! siempre produce el mismo cuadro, sin RNG ni acumuladores, así que se puede
//! testear sin abrir ventana y repetir exactamente en un replay.

use std::f32::consts::PI;

use rb_core::math::Vec2;

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::pitch::{self, Camera, PlayerSprite};
use crate::text;

// ---------------------------------------------------------------------------
// Utilidades numéricas
// ---------------------------------------------------------------------------

/// Acota a `0..1`; un valor no finito cae a 0.
fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Acota a `-1..1`; un valor no finito cae a 0.
fn signed_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Tiempo en segundos saneado: negativo o no finito => 0.
fn non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// Curva suave `0..1` (smoothstep) para que las animaciones no corten en seco.
fn smooth(t: f32) -> f32 {
    let t = unit(t);
    t * t * (3.0 - 2.0 * t)
}

fn viewport(fb: &Framebuffer) -> (u32, u32) {
    (fb.width() as u32, fb.height() as u32)
}

// ---------------------------------------------------------------------------
// Festejo de gol
// ---------------------------------------------------------------------------

/// Estilo de festejo de gol de un jugador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CelebrationStyle {
    /// Brazos arriba, saltando y meciéndose en el lugar.
    ArmsUp,
    /// Corre en círculo alrededor de su posición, inclinado hacia el centro.
    RunInCircle,
}

impl CelebrationStyle {
    /// Todas las variantes, para recorrerlas en tests o en un menú.
    pub const ALL: [CelebrationStyle; 2] =
        [CelebrationStyle::ArmsUp, CelebrationStyle::RunInCircle];

    /// Nombre legible (UI / HUD).
    pub fn label(self) -> &'static str {
        match self {
            CelebrationStyle::ArmsUp => "Brazos arriba",
            CelebrationStyle::RunInCircle => "Correr en círculo",
        }
    }
}

/// Pose de festejo de un jugador en un instante dado.
///
/// Es puramente derivada de `(estilo, tiempo, índice)`: no hay estado ni RNG,
/// así que el mismo instante siempre produce el mismo cuadro.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CelebrationPose {
    /// Desplazamiento en la cancha respecto de la posición base (metros).
    pub offset: Vec2,
    /// Saltos 0..1 (se aplica a [`PlayerSprite::lift`]).
    pub hop: f32,
    /// Brazos levantados 0..1.
    pub arm_raise: f32,
    /// Dirección hacia la que mira el jugador.
    pub facing: Vec2,
    /// Inclinación del torso -1..1.
    pub lean: f32,
    /// Zancada de carrera 0..1.
    pub stride: f32,
}

/// Radio del círculo que recorre un jugador en [`CelebrationStyle::RunInCircle`].
const CELEBRATION_CIRCLE_RADIUS: f32 = 2.2;

/// Pose de festejo en un instante: función pura y tolerante a valores raros.
///
/// `index` desfasa la fase de cada jugador para que el grupo no se mueva como
/// un bloque. Un tiempo negativo o no finito se trata como 0.
pub fn celebration_pose(style: CelebrationStyle, time: f32, index: u32) -> CelebrationPose {
    let time = non_negative(time);
    let phase = index as f32 * 0.73;
    match style {
        CelebrationStyle::ArmsUp => {
            let wave = (time * 6.0 + phase).sin();
            CelebrationPose {
                // Vaivén corto de un lado al otro, sin salirse del lugar.
                offset: Vec2::new(0.22 * (time * 2.4 + phase).sin(), 0.0),
                hop: (time * 5.0 + phase).sin().abs() * 0.6,
                arm_raise: 0.85 + 0.15 * wave.abs(),
                // Mira hacia la cámara/tribuna, con una leve oscilación.
                facing: Vec2::from_angle(-PI * 0.5 + 0.35 * (time * 1.7 + phase).sin()),
                lean: 0.12 * wave,
                stride: 0.0,
            }
        }
        CelebrationStyle::RunInCircle => {
            let angle = time * 3.6 + phase;
            CelebrationPose {
                offset: Vec2::from_angle(angle) * CELEBRATION_CIRCLE_RADIUS,
                hop: 0.12 + 0.12 * (time * 11.0 + phase).sin().abs(),
                arm_raise: 0.35 + 0.25 * (time * 8.0 + phase).sin().abs(),
                // Mira hacia la tangente del círculo (como quien corre).
                facing: Vec2::from_angle(angle + PI * 0.5),
                // El costado del sprite apunta al centro: se inclina hacia adentro.
                lean: 0.55,
                stride: 0.8 + 0.2 * (time * 12.0 + phase).sin().abs(),
            }
        }
    }
}

/// Aplica una pose de festejo a un sprite base y devuelve el sprite listo para
/// dibujar. La posición base no finita se deja intacta (no se propaga NaN).
pub fn celebrate_player(
    base: PlayerSprite,
    style: CelebrationStyle,
    time: f32,
    index: u32,
) -> PlayerSprite {
    let pose = celebration_pose(style, time, index);
    let mut sprite = base;
    if sprite.position.is_finite() {
        sprite.position += pose.offset;
    }
    sprite.facing = pose.facing;
    sprite.stride = unit(pose.stride);
    sprite.lift = unit(pose.hop);
    sprite.arm_raise = unit(pose.arm_raise);
    sprite.lean = signed_unit(pose.lean);
    sprite
}

/// Dibuja el festejo de un grupo de jugadores: aplica la pose de cada uno
/// (con su índice de fase) y los pinta respetando el orden de profundidad.
pub fn draw_celebration(
    fb: &mut Framebuffer,
    camera: &Camera,
    players: &[PlayerSprite],
    style: CelebrationStyle,
    time: f32,
) {
    let posed: Vec<PlayerSprite> = players
        .iter()
        .enumerate()
        .map(|(index, player)| celebrate_player(*player, style, time, index as u32))
        .collect();
    pitch::draw_players(fb, camera, &posed);
}

// ---------------------------------------------------------------------------
// Tarjetas disciplinarias
// ---------------------------------------------------------------------------

/// Tipo de tarjeta que levanta el árbitro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    Yellow,
    Red,
}

impl CardKind {
    /// Todas las variantes.
    pub const ALL: [CardKind; 2] = [CardKind::Yellow, CardKind::Red];

    /// Color de la tarjeta.
    pub fn color(self) -> Color {
        match self {
            CardKind::Yellow => Color::rgb(244, 208, 32),
            CardKind::Red => Color::rgb(220, 36, 40),
        }
    }

    /// Nombre legible (UI / HUD).
    pub fn label(self) -> &'static str {
        match self {
            CardKind::Yellow => "Amarilla",
            CardKind::Red => "Roja",
        }
    }
}

/// Progreso de la tarjeta acotado a `0..1`; no finito => 0.
pub fn card_progress(progress: f32) -> f32 {
    unit(progress)
}

/// Dibuja al árbitro levantando una tarjeta.
///
/// `position` es la posición del árbitro en el plano de la cancha (metros) y
/// `progress` anima el gesto: 0 = tarjeta guardada en el bolsillo, 1 = tarjeta
/// en lo alto. `color` es el color de la tarjeta ([`CardKind::color`]).
pub fn draw_card(
    fb: &mut Framebuffer,
    camera: &Camera,
    position: Vec2,
    color: Color,
    progress: f32,
) {
    if !position.is_finite() {
        return;
    }
    let progress = card_progress(progress);
    let vp = viewport(fb);
    let Some(p) = camera.project(position, vp) else {
        return;
    };
    if !p.x.is_finite() || !p.y.is_finite() {
        return;
    }
    let cx = p.x.round() as i32;
    let cy = p.y.round() as i32;
    let radius = (0.68 * p.scale).clamp(3.0, 22.0) as i32;

    // El árbitro de base (camiseta oscura con vivos amarillos), mirando a cámara.
    pitch::draw_referee(fb, camera, position, Vec2::new(0.0, -1.0));

    let reach = radius as f32;
    // Brazo: del hombro a la mano; la mano sube del bolsillo a lo alto.
    let shoulder = (cx + radius / 3, cy - radius / 2);
    let hand = (
        cx + (reach * (0.55 + 0.30 * progress)).round() as i32,
        cy + (reach * (0.35 - 1.80 * progress)).round() as i32,
    );
    let arm_color = pitch::DEFAULT_SKIN_TONE;
    fb.draw_line_thick(
        shoulder.0,
        shoulder.1,
        hand.0,
        hand.1,
        (radius / 3).max(1),
        arm_color.shade(0.95),
    );
    let hand_radius = (radius / 5).max(1);
    fb.fill_circle(hand.0, hand.1, hand_radius, arm_color);

    // La tarjeta aparece al despegarse del bolsillo; crece y se endereza.
    if progress <= 0.02 {
        return;
    }
    let card_w = ((reach * (0.30 + 0.28 * progress)).round() as i32).max(2);
    let card_h = ((card_w as f32 * 1.45).round() as i32).max(3);
    let center = (hand.0, hand.1 - card_h / 2 - hand_radius);
    // Halo tenue detrás: refuerza el momento de la amonestación.
    fb.blend_ellipse(
        center.0,
        center.1,
        card_w * 2,
        card_h,
        color,
        0.22 * progress,
    );

    // Rectángulo inclinado: se endereza a medida que sube.
    let tilt = (1.0 - progress) * 0.6;
    let (sin_t, cos_t) = tilt.sin_cos();
    let corners = [(-0.5f32, -0.5f32), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
    let poly: Vec<(i32, i32)> = corners
        .iter()
        .map(|(ux, uy)| {
            let lx = ux * card_w as f32;
            let ly = uy * card_h as f32;
            (
                center.0 + (lx * cos_t - ly * sin_t).round() as i32,
                center.1 + (lx * sin_t + ly * cos_t).round() as i32,
            )
        })
        .collect();
    fb.fill_polygon(&poly, color);
    // Borde claro y brillo: la tarjeta se lee incluso en tamaños chicos.
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        fb.draw_line(a.0, a.1, b.0, b.1, color.shade(1.7));
    }
    fb.fill_rect(
        center.0 - card_w / 4,
        center.1 - card_h / 3,
        (card_w / 3).max(1),
        (card_h / 5).max(1),
        color.shade(1.55),
    );
}

/// Igual que [`draw_card`] pero eligiendo el color por tipo de tarjeta.
pub fn draw_card_kind(
    fb: &mut Framebuffer,
    camera: &Camera,
    position: Vec2,
    kind: CardKind,
    progress: f32,
) {
    draw_card(fb, camera, position, kind.color(), progress);
}

// ---------------------------------------------------------------------------
// Sustitución
// ---------------------------------------------------------------------------

/// Desplazamientos verticales del dorsal que sale y del que entra.
///
/// Se devuelven en fracción de la altura del casillero: `0` = centrado,
/// `1` = una casilla abajo, `-1` = una casilla arriba. El que sale sube y el
/// que entra aparece desde abajo; la animación es determinista y acotada.
pub fn substitution_slide(progress: f32) -> (f32, f32) {
    let p = unit(progress);
    // El saliente arranca enseguida; el entrante se suma a mitad de camino.
    let outgoing = smooth(p / 0.55);
    let incoming = smooth((p - 0.45) / 0.55);
    (-outgoing, 1.0 - incoming)
}

/// Cartel digital del cuarto árbitro: dos casilleros con el dorsal que sale
/// (rojo) y el que entra (verde), animados por [`substitution_slide`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubstitutionBoard {
    /// Dorsal del jugador que sale.
    pub out_number: u8,
    /// Dorsal del jugador que entra.
    pub in_number: u8,
    /// Color del dorsal saliente.
    pub out_color: Color,
    /// Color del dorsal entrante.
    pub in_color: Color,
    /// Color del panel.
    pub panel: Color,
    /// Progreso de la animación 0..1 (se acota al dibujar).
    pub progress: f32,
}

impl Default for SubstitutionBoard {
    fn default() -> Self {
        Self {
            out_number: 0,
            in_number: 0,
            out_color: Color::rgb(226, 72, 64),
            in_color: Color::rgb(84, 206, 120),
            panel: Color::rgb(12, 22, 16),
            progress: 0.0,
        }
    }
}

impl SubstitutionBoard {
    /// Cartel con los dos dorsales; la animación arranca en 0.
    pub fn new(out_number: u8, in_number: u8) -> Self {
        Self {
            out_number,
            in_number,
            ..Default::default()
        }
    }

    /// Fija el progreso de la animación.
    pub fn with_progress(mut self, progress: f32) -> Self {
        self.progress = progress;
        self
    }

    /// Fija los colores de los dorsales.
    pub fn with_colors(mut self, out_color: Color, in_color: Color) -> Self {
        self.out_color = out_color;
        self.in_color = in_color;
        self
    }

    /// Progreso efectivo: acotado y tolerante a `NaN`.
    pub fn progress(&self) -> f32 {
        unit(self.progress)
    }

    /// Dibuja el cartel con su esquina superior izquierda en `(x, y)`.
    pub fn draw(&self, fb: &mut Framebuffer, x: i32, y: i32) {
        const NUMBER_SCALE: i32 = 2;
        let slot_w = text::text_width("255", NUMBER_SCALE) + 8;
        let slot_h = text::text_height(NUMBER_SCALE) + 6;
        let gap = 8;
        let pad = 6;
        let label_h = text::text_height(1) + 4;
        let panel_w = slot_w * 2 + gap + pad * 2;
        let panel_h = pad + slot_h + label_h + pad;

        // Sombra para despegar el cartel de la escena del partido.
        fb.fill_rounded_rect(x + 2, y + 3, panel_w, panel_h, 6, Color::rgb(3, 6, 4));
        fb.fill_rounded_rect(x, y, panel_w, panel_h, 6, self.panel);
        fb.draw_rect(x, y, panel_w, panel_h, Color::rgb(96, 128, 108));

        let slots_y = y + pad;
        let out_x = x + pad;
        let in_x = out_x + slot_w + gap;
        let (out_dy, in_dy) = substitution_slide(self.progress());

        for (slot_x, number, color, offset) in [
            (out_x, self.out_number, self.out_color, out_dy),
            (in_x, self.in_number, self.in_color, in_dy),
        ] {
            fb.fill_rect(slot_x, slots_y, slot_w, slot_h, Color::rgb(5, 9, 7));
            draw_clipped_number(fb, (slot_x, slots_y, slot_w, slot_h), number, color, offset);
            fb.draw_rect(slot_x, slots_y, slot_w, slot_h, color.shade(0.45));
        }

        // Etiquetas fijas debajo de cada casillero.
        let label_color = Color::rgb(176, 196, 184);
        for (slot_x, label) in [(out_x, "SALE"), (in_x, "ENTRA")] {
            let label_w = text::text_width(label, 1);
            text::draw_text(
                fb,
                slot_x + (slot_w - label_w) / 2,
                slots_y + slot_h + 3,
                label,
                label_color,
                1,
            );
        }
    }
}

/// Dibuja un dorsal desplazado verticalmente y **recortado** al casillero.
///
/// Se dibuja primero en un buffer temporal del tamaño del casillero y se copian
/// sólo los píxeles pintados: así el número que sale/entra no invade el panel
/// ni la escena que queda debajo.
fn draw_clipped_number(
    fb: &mut Framebuffer,
    slot: (i32, i32, i32, i32),
    number: u8,
    color: Color,
    offset: f32,
) {
    const NUMBER_SCALE: i32 = 2;
    const TRANSPARENT: Color = Color(0x00DE_ADBE);
    let (x, y, w, h) = slot;
    let (w, h) = (w.max(1), h.max(1));
    let mut scratch = Framebuffer::new(w as usize, h as usize);
    scratch.clear(TRANSPARENT);

    let label = text::truncate(&number.to_string(), w - 4, NUMBER_SCALE);
    let text_w = text::text_width(&label, NUMBER_SCALE);
    let text_h = text::text_height(NUMBER_SCALE);
    let tx = (w - text_w) / 2;
    let ty = (h - text_h) / 2 + (signed_unit(offset) * h as f32).round() as i32;
    text::draw_text(&mut scratch, tx, ty, &label, color, NUMBER_SCALE);

    for dy in 0..h {
        for dx in 0..w {
            match scratch.get_pixel(dx, dy) {
                Some(pixel) if pixel != TRANSPARENT => fb.put_pixel(x + dx, y + dy, pixel),
                _ => {}
            }
        }
    }
}

/// Atajo: dibuja el cartel de sustitución con los colores por defecto.
pub fn draw_substitution_overlay(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    out_number: u8,
    in_number: u8,
    progress: f32,
) {
    SubstitutionBoard::new(out_number, in_number)
        .with_progress(progress)
        .draw(fb, x, y);
}

// ---------------------------------------------------------------------------
// Flash de gol y puerta de transición
// ---------------------------------------------------------------------------

/// Factor `0..1` del flash de gol: 1 en el instante del gol y se apaga rápido.
///
/// `duration` es la duración en segundos del fogonazo. Fuera de la ventana
/// (o con valores no finitos) devuelve 0, así nunca pinta un flash eterno.
pub fn goal_flash(elapsed: f32, duration: f32) -> f32 {
    if !elapsed.is_finite() || elapsed < 0.0 {
        return 0.0;
    }
    let duration = non_negative(duration);
    if duration <= 1e-6 || elapsed >= duration {
        return 0.0;
    }
    let t = elapsed / duration;
    // Caída rápida al principio y suave al final, como el fogonazo de cámara.
    (1.0 - t).powf(2.2)
}

/// Puerta de transición `0..1`: sube de 0 a 1 en la primera mitad y vuelve a 0
/// en la segunda. Sirve para fundir a negro (o a otro color) y salir sin salto
/// en un corte de cámara. En los extremos y fuera de la ventana vale 0.
pub fn transition_gate(elapsed: f32, duration: f32) -> f32 {
    if !elapsed.is_finite() || elapsed < 0.0 {
        return 0.0;
    }
    let duration = non_negative(duration);
    if duration <= 1e-6 || elapsed >= duration {
        return 0.0;
    }
    let t = elapsed / duration;
    // Triangular suavizada: 0 en los bordes, 1 en el medio.
    let x = 1.0 - (2.0 * t - 1.0).abs();
    smooth(x)
}

/// Pinta el flash de gol sobre toda la pantalla (mezclado, no reemplaza).
pub fn draw_goal_flash(fb: &mut Framebuffer, elapsed: f32, duration: f32, color: Color) {
    let factor = goal_flash(elapsed, duration);
    if factor <= 0.001 {
        return;
    }
    let w = fb.width() as i32;
    let h = fb.height() as i32;
    fb.blend_rect(0, 0, w, h, color, factor);
}

/// Pinta el velo de una transición (fade out/in) sobre toda la pantalla.
pub fn draw_transition_veil(fb: &mut Framebuffer, elapsed: f32, duration: f32, color: Color) {
    let factor = transition_gate(elapsed, duration);
    if factor <= 0.001 {
        return;
    }
    let w = fb.width() as i32;
    let h = fb.height() as i32;
    fb.blend_rect(0, 0, w, h, color, factor);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::{Vec3, PITCH_LENGTH, PITCH_WIDTH};

    /// Cámara de transmisión centrada en la cancha.
    fn camera() -> Camera {
        Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5))
    }

    /// Cámara cercana para que las figuras tengan tamaño comparable.
    fn close_camera() -> Camera {
        Camera::new(
            Vec3::new(PITCH_LENGTH * 0.5, 20.0, 6.0),
            Vec3::new(PITCH_LENGTH * 0.5, 34.0, 0.0),
            45f32.to_radians(),
        )
    }

    fn player() -> PlayerSprite {
        PlayerSprite::new(
            Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5),
            10,
            Color::RED,
        )
        .with_facing(Vec2::new(1.0, 0.0))
    }

    fn diff_count(a: &Framebuffer, b: &Framebuffer) -> usize {
        a.pixels()
            .iter()
            .zip(b.pixels())
            .filter(|(pa, pb)| pa != pb)
            .count()
    }

    // -- Festejo -----------------------------------------------------------

    #[test]
    fn celebration_pose_is_deterministic_and_bounded() {
        for style in CelebrationStyle::ALL {
            for index in [0u32, 1, 7] {
                for time in [0.0, 0.1, 0.75, 3.2] {
                    let pose = celebration_pose(style, time, index);
                    assert_eq!(pose, celebration_pose(style, time, index));
                    assert!(pose.offset.is_finite());
                    assert!(pose.offset.length() <= CELEBRATION_CIRCLE_RADIUS + 1e-3);
                    assert!((0.0..=1.0).contains(&pose.hop));
                    assert!((0.0..=1.0).contains(&pose.arm_raise));
                    assert!((0.0..=1.0).contains(&pose.stride));
                    assert!((-1.0..=1.0).contains(&pose.lean));
                    assert!(pose.facing.is_finite());
                    assert!((pose.facing.length() - 1.0).abs() < 1e-4);
                    assert!(!style.label().is_empty());
                }
            }
        }
    }

    #[test]
    fn celebration_pose_changes_with_time_and_style() {
        for style in CelebrationStyle::ALL {
            let start = celebration_pose(style, 0.0, 0);
            let later = celebration_pose(style, 0.4, 0);
            assert_ne!(start, later, "{style:?} debe animarse con el tiempo");
        }
        assert_ne!(
            celebration_pose(CelebrationStyle::ArmsUp, 0.5, 0),
            celebration_pose(CelebrationStyle::RunInCircle, 0.5, 0),
            "los estilos deben diferir"
        );
        // El índice desfasa a los jugadores.
        assert_ne!(
            celebration_pose(CelebrationStyle::RunInCircle, 0.5, 0),
            celebration_pose(CelebrationStyle::RunInCircle, 0.5, 1)
        );
        // Tiempo no finito o negativo: se trata como 0, sin NaN.
        assert_eq!(
            celebration_pose(CelebrationStyle::ArmsUp, f32::NAN, 2),
            celebration_pose(CelebrationStyle::ArmsUp, 0.0, 2)
        );
        assert_eq!(
            celebration_pose(CelebrationStyle::ArmsUp, -5.0, 2),
            celebration_pose(CelebrationStyle::ArmsUp, 0.0, 2)
        );
    }

    #[test]
    fn celebrate_player_applies_the_pose() {
        let base = player();
        let pose = celebration_pose(CelebrationStyle::RunInCircle, 1.3, 4);
        let celebrated = celebrate_player(base, CelebrationStyle::RunInCircle, 1.3, 4);
        assert!((celebrated.position - (base.position + pose.offset)).length() < 1e-4);
        assert_eq!(celebrated.facing, pose.facing);
        assert!((celebrated.arm_raise - unit(pose.arm_raise)).abs() < 1e-6);
        assert!((celebrated.lean - signed_unit(pose.lean)).abs() < 1e-6);
        // Posición no finita: no se propaga NaN al sprite.
        let odd = PlayerSprite::new(Vec2::new(f32::NAN, 0.0), 3, Color::BLUE);
        let after = celebrate_player(odd, CelebrationStyle::ArmsUp, 0.3, 0);
        assert!(after.position.x.is_nan());
        assert!(after.position.y.is_finite());
    }

    #[test]
    fn draw_celebration_changes_pixels_with_time() {
        let camera = camera();
        let players = [player(), player().with_facing(Vec2::new(0.0, 1.0))];
        let render = |style, time: f32| {
            let mut fb = Framebuffer::new(320, 180);
            draw_celebration(&mut fb, &camera, &players, style, time);
            fb.pixels().to_vec()
        };
        for style in CelebrationStyle::ALL {
            assert_eq!(render(style, 0.2), render(style, 0.2), "determinista");
            assert_ne!(
                render(style, 0.0),
                render(style, 0.8),
                "{style:?} debe cambiar píxeles con el tiempo"
            );
        }
        assert_ne!(
            render(CelebrationStyle::ArmsUp, 0.4),
            render(CelebrationStyle::RunInCircle, 0.4)
        );
    }

    #[test]
    fn draw_celebration_matches_manual_poses() {
        let camera = camera();
        let players = [player()];
        let mut animated = Framebuffer::new(320, 180);
        draw_celebration(
            &mut animated,
            &camera,
            &players,
            CelebrationStyle::ArmsUp,
            0.6,
        );
        let posed = [celebrate_player(
            players[0],
            CelebrationStyle::ArmsUp,
            0.6,
            0,
        )];
        let mut manual = Framebuffer::new(320, 180);
        pitch::draw_players(&mut manual, &camera, &posed);
        assert_eq!(animated.pixels(), manual.pixels());
    }

    // -- Tarjetas ----------------------------------------------------------

    #[test]
    fn card_progress_is_bounded_and_nan_safe() {
        assert_eq!(card_progress(-1.0), 0.0);
        assert_eq!(card_progress(2.0), 1.0);
        assert_eq!(card_progress(f32::NAN), 0.0);
        assert_eq!(card_progress(f32::INFINITY), 0.0);
        assert_eq!(card_progress(0.4), 0.4);
        assert_eq!(CardKind::ALL.len(), 2);
        assert_ne!(CardKind::Yellow.color(), CardKind::Red.color());
        assert!(!CardKind::Red.label().is_empty());
    }

    #[test]
    fn draw_card_animates_and_is_deterministic() {
        let camera = close_camera();
        let position = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
        let render = |color, progress: f32| {
            let mut fb = Framebuffer::new(320, 180);
            draw_card(&mut fb, &camera, position, color, progress);
            fb.pixels().to_vec()
        };
        assert_eq!(
            render(CardKind::Yellow.color(), 0.5),
            render(CardKind::Yellow.color(), 0.5)
        );
        assert_ne!(
            render(CardKind::Yellow.color(), 0.1),
            render(CardKind::Yellow.color(), 1.0),
            "el progreso debe animar el gesto"
        );
        assert_ne!(
            render(CardKind::Yellow.color(), 1.0),
            render(CardKind::Red.color(), 1.0),
            "amarilla y roja deben diferir"
        );
        // Continuo: dos progresos cercanos ya cambian el cuadro.
        assert_ne!(
            render(CardKind::Red.color(), 0.6),
            render(CardKind::Red.color(), 0.7)
        );
    }

    #[test]
    fn draw_card_handles_odd_values_and_tiny_framebuffers() {
        let camera = camera();
        let position = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17), (320, 180)] {
            let mut fb = Framebuffer::new(w, h);
            for progress in [f32::NAN, -3.0, 0.0, 0.5, 1.0, 9.0, f32::INFINITY] {
                draw_card(&mut fb, &camera, position, Color::YELLOW, progress);
                draw_card_kind(&mut fb, &camera, position, CardKind::Red, progress);
            }
            // Posición inválida: no dibuja y no entra en pánico.
            draw_card(&mut fb, &camera, Vec2::new(f32::NAN, 0.0), Color::RED, 0.5);
            // Cámara rara: casi todo fuera de pantalla.
            let odd = Camera::new(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 10.0, 5.0),
                45f32.to_radians(),
            );
            draw_card(&mut fb, &odd, position, Color::RED, 0.5);
        }
    }

    // -- Sustitución -------------------------------------------------------

    #[test]
    fn substitution_slide_is_bounded_monotone_and_nan_safe() {
        assert_eq!(substitution_slide(0.0), (0.0, 1.0));
        assert_eq!(substitution_slide(1.0), (-1.0, 0.0));
        let mut prev_out = 0.0;
        let mut prev_in = 1.0;
        for step in 0..=20 {
            let (out, incoming) = substitution_slide(step as f32 / 20.0);
            assert!((-1.0..=0.0).contains(&out));
            assert!((0.0..=1.0).contains(&incoming));
            assert!(out <= prev_out + 1e-6, "el saliente sube sin volver");
            assert!(incoming <= prev_in + 1e-6, "el entrante baja sin volver");
            prev_out = out;
            prev_in = incoming;
        }
        // Valores raros: se acotan, nunca NaN.
        for odd in [f32::NAN, f32::INFINITY, -2.0, 7.0] {
            let (out, incoming) = substitution_slide(odd);
            assert!(out.is_finite() && incoming.is_finite());
            assert!((-1.0..=0.0).contains(&out));
            assert!((0.0..=1.0).contains(&incoming));
        }
    }

    #[test]
    fn substitution_board_animates_and_is_deterministic() {
        let render = |progress: f32| {
            let mut fb = Framebuffer::new(160, 80);
            SubstitutionBoard::new(7, 11)
                .with_progress(progress)
                .draw(&mut fb, 10, 10);
            fb.pixels().to_vec()
        };
        assert_eq!(render(0.25), render(0.25), "determinista");
        assert_ne!(render(0.0), render(0.5));
        assert_ne!(render(0.5), render(1.0));
        // El progreso se acota: fuera de rango equivale a los extremos.
        assert_eq!(render(-1.0), render(0.0));
        assert_eq!(render(3.0), render(1.0));
        assert_eq!(render(f32::NAN), render(0.0));
        // La API corta coincide con el struct.
        let mut a = Framebuffer::new(160, 80);
        let mut b = Framebuffer::new(160, 80);
        draw_substitution_overlay(&mut a, 10, 10, 7, 11, 0.5);
        SubstitutionBoard::new(7, 11)
            .with_progress(0.5)
            .draw(&mut b, 10, 10);
        assert_eq!(a.pixels(), b.pixels());
        // Colores configurables: al arrancar se ve el saliente, a mitad de
        // camino el entrante ya asoma.
        let mut start = Framebuffer::new(160, 80);
        SubstitutionBoard::new(7, 11)
            .with_progress(0.0)
            .with_colors(Color::WHITE, Color::BLUE)
            .draw(&mut start, 10, 10);
        assert!(start.pixels().contains(&Color::WHITE.0));
        let mut late = Framebuffer::new(160, 80);
        SubstitutionBoard::new(7, 11)
            .with_progress(0.9)
            .with_colors(Color::WHITE, Color::BLUE)
            .draw(&mut late, 10, 10);
        assert!(late.pixels().contains(&Color::BLUE.0));
    }

    #[test]
    fn substitution_board_clips_numbers_and_handles_tiny_framebuffers() {
        // Con el número a mitad de salida, no debe invadir el panel fuera del
        // casillero: el recorte copia sólo lo que entra en el casillero.
        let board = SubstitutionBoard::new(99, 1).with_progress(0.3);
        let mut fb = Framebuffer::new(160, 80);
        board.draw(&mut fb, 10, 10);
        let slot_w = text::text_width("255", 2) + 8;
        let slot_h = text::text_height(2) + 6;
        let slots_y = 10 + 6;
        let out_x = 10 + 6;
        for y in 0..fb.height() as i32 {
            for x in 0..fb.width() as i32 {
                if fb.get_pixel(x, y) == Some(board.out_color) {
                    let inside =
                        x >= out_x && x < out_x + slot_w && y >= slots_y && y < slots_y + slot_h;
                    assert!(inside, "dorsal saliente fuera de su casillero: ({x}, {y})");
                }
            }
        }

        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17)] {
            let mut fb = Framebuffer::new(w, h);
            board.draw(&mut fb, -40, -40);
            board.draw(&mut fb, 1000, 1000);
            SubstitutionBoard::new(255, 0)
                .with_progress(f32::NAN)
                .draw(&mut fb, 0, 0);
        }
    }

    // -- Flash y transición ------------------------------------------------

    #[test]
    fn goal_flash_starts_full_and_fades() {
        assert_eq!(goal_flash(0.0, 1.0), 1.0);
        assert_eq!(goal_flash(1.0, 1.0), 0.0);
        assert_eq!(goal_flash(2.0, 1.0), 0.0);
        let mid = goal_flash(0.35, 1.0);
        assert!(mid > 0.0 && mid < 1.0, "mid = {mid}");
        let mut prev = 1.0;
        for step in 0..=10 {
            let value = goal_flash(step as f32 * 0.1, 1.0);
            assert!(value <= prev + 1e-6, "el flash sólo se apaga");
            prev = value;
        }
        // Valores raros: sin pánico y sin flash eterno.
        for odd in [f32::NAN, f32::INFINITY, -1.0, 1.0e9] {
            let value = goal_flash(odd, 1.0);
            assert!(value.is_finite() && (0.0..=1.0).contains(&value));
        }
        assert_eq!(goal_flash(0.0, f32::NAN), 0.0);
        assert_eq!(goal_flash(0.0, 0.0), 0.0);
        assert_eq!(goal_flash(0.0, -2.0), 0.0);
    }

    #[test]
    fn transition_gate_opens_and_closes() {
        assert_eq!(transition_gate(0.0, 1.0), 0.0);
        assert!((transition_gate(0.5, 1.0) - 1.0).abs() < 1e-6);
        assert_eq!(transition_gate(1.0, 1.0), 0.0);
        assert_eq!(transition_gate(1.5, 1.0), 0.0);
        // Sube en la primera mitad y baja en la segunda.
        assert!(transition_gate(0.2, 1.0) < transition_gate(0.4, 1.0));
        assert!(transition_gate(0.6, 1.0) > transition_gate(0.8, 1.0));
        for odd in [f32::NAN, f32::INFINITY, -1.0, 1.0e9] {
            let value = transition_gate(odd, 1.0);
            assert!(value.is_finite() && (0.0..=1.0).contains(&value));
        }
        assert_eq!(transition_gate(0.2, f32::NAN), 0.0);
        assert_eq!(transition_gate(0.2, 0.0), 0.0);
    }

    /// Brillo total de un cuadro: sirve para comparar intensidades cuando el
    /// flash tenue ya cubrió todos los píxeles (el conteo de cambios satura).
    fn brightness(fb: &Framebuffer) -> u64 {
        fb.pixels()
            .iter()
            .map(|p| (p & 0xFF) as u64 + ((p >> 8) & 0xFF) as u64 + ((p >> 16) & 0xFF) as u64)
            .sum()
    }

    #[test]
    fn flash_and_veil_paint_and_fade() {
        let base = Framebuffer::new(64, 36);
        let mut full = Framebuffer::new(64, 36);
        draw_goal_flash(&mut full, 0.0, 1.0, Color::WHITE);
        assert!(diff_count(&base, &full) > 0);
        let mut faded = Framebuffer::new(64, 36);
        draw_goal_flash(&mut faded, 0.9, 1.0, Color::WHITE);
        assert!(
            brightness(&faded) < brightness(&full),
            "el flash debe apagarse: {} vs {}",
            brightness(&faded),
            brightness(&full)
        );

        let mut veil = Framebuffer::new(64, 36);
        draw_transition_veil(&mut veil, 0.5, 1.0, Color::BLACK);
        // Velo negro sobre negro: no cambia nada; con blanco sí pinta.
        assert_eq!(diff_count(&base, &veil), 0);
        let mut white_veil = Framebuffer::new(64, 36);
        draw_transition_veil(&mut white_veil, 0.5, 1.0, Color::WHITE);
        assert!(diff_count(&base, &white_veil) > 0);

        // Deterministas y seguros en framebuffers chicos / tiempos raros.
        let mut a = Framebuffer::new(7, 3);
        let mut b = Framebuffer::new(7, 3);
        draw_goal_flash(&mut a, 0.3, 0.8, Color::YELLOW);
        draw_goal_flash(&mut b, 0.3, 0.8, Color::YELLOW);
        assert_eq!(a.pixels(), b.pixels());
        for time in [f32::NAN, -1.0, 0.0, 5.0] {
            draw_goal_flash(&mut a, time, 0.8, Color::WHITE);
            draw_transition_veil(&mut a, time, 0.8, Color::BLACK);
        }
    }
}
