//! Piezas de presentación del partido: festejo de gol, tarjetas, cartel de
//! sustitución, flash de gol y puerta de transición.
//!
//! Todo es **determinista y sin estado**: cada animación se parametriza por
//! tiempo o progreso y se calcula con funciones puras. El mismo instante
//! siempre produce el mismo cuadro, sin RNG ni acumuladores, así que se puede
//! testear sin abrir ventana y repetir exactamente en un replay.

use std::f32::consts::PI;

use rb_core::geometry::PitchGeometry;
use rb_core::math::Vec2;
use rb_core::weather::Weather;

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::pitch::{self, Camera, PlayerSprite, Vec3};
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
    // Mismo radio que la figura del árbitro: el brazo y la tarjeta quedan
    // pegados a su cuerpo en cualquier plano.
    let radius = crate::sprite::sprite_radius(p.scale, 0.72, 3.0, 96.0);

    // El árbitro de base (camiseta oscura con vivos amarillos), mirando a cámara.
    pitch::draw_referee(fb, camera, position, Vec2::new(0.0, -1.0));

    let reach = radius as f32;
    // Brazo: del hombro de la figura a la mano; la mano sube del bolsillo a lo
    // alto. El hombro queda a la altura del torso del árbitro dibujado.
    let shoulder = (cx + radius / 4, cy - radius);
    let hand = (
        cx + (reach * (0.45 + 0.35 * progress)).round() as i32,
        cy - (reach * (0.85 + 1.05 * progress)).round() as i32,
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
    let card_w = ((reach * (0.30 + 0.28 * progress)).round() as i32).max(2);
    let card_h = ((card_w as f32 * 1.45).round() as i32).max(3);
    draw_card_shape(fb, hand, hand_radius, card_w, card_h, color, progress);
}

/// Dibuja solo el gesto de la tarjeta (brazo y tarjeta) desde un hombro ya
/// proyectado en pantalla.
///
/// Sirve para superponerlo a un árbitro que dibuja el llamador, por ejemplo su
/// malla 3D en el partido. `scale` es la escala proyectada de la cámara
/// (píxeles por metro): el brazo y la tarjeta mantienen proporción humana.
pub fn draw_card_gesture(
    fb: &mut Framebuffer,
    shoulder: (i32, i32),
    scale: f32,
    color: Color,
    progress: f32,
) {
    let progress = card_progress(progress);
    let scale = if scale.is_finite() {
        scale.clamp(1.0, 400.0)
    } else {
        8.0
    };
    let hand = (
        shoulder.0 + (scale * (0.16 + 0.16 * progress)).round() as i32,
        shoulder.1 - (scale * (0.05 + 0.55 * progress)).round() as i32,
    );
    let arm_color = pitch::DEFAULT_SKIN_TONE;
    fb.draw_line_thick(
        shoulder.0,
        shoulder.1,
        hand.0,
        hand.1,
        ((scale * 0.05).round() as i32).max(1),
        arm_color.shade(0.95),
    );
    let hand_radius = ((scale * 0.04).round() as i32).max(1);
    fb.fill_circle(hand.0, hand.1, hand_radius, arm_color);
    let card_w = ((scale * (0.16 + 0.08 * progress)).round() as i32).max(2);
    let card_h = ((card_w as f32 * 1.45).round() as i32).max(3);
    draw_card_shape(fb, hand, hand_radius, card_w, card_h, color, progress);
}

/// Tarjeta en la mano ya resuelta: halo, rectángulo inclinado, borde y brillo.
fn draw_card_shape(
    fb: &mut Framebuffer,
    hand: (i32, i32),
    hand_radius: i32,
    card_w: i32,
    card_h: i32,
    color: Color,
    progress: f32,
) {
    // La tarjeta aparece al despegarse del bolsillo; crece y se endereza.
    if progress <= 0.02 {
        return;
    }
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

// ---------------------------------------------------------------------------
// Transición entre escenas
// ---------------------------------------------------------------------------

/// Pico de opacidad del velo en una transición suave.
///
/// Volver al juego desde un festejo, una repetición o la presentación no debe
/// tapar la escena con negro pleno: alcanza con un velo parcial para que el
/// corte de cámara no salte.
pub const SOFT_TRANSITION_PEAK: f32 = 0.45;

/// Fundido de transición entre juego, festejo y repetición.
///
/// Guarda el tiempo transcurrido y la duración; el velo se calcula con
/// [`transition_gate`], así que arranca y termina en 0 (sin salto).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SceneTransition {
    elapsed: f32,
    duration: f32,
    /// Opacidad máxima del velo (1 = negro pleno).
    peak: f32,
}

impl SceneTransition {
    /// Transición inactiva.
    pub fn new() -> Self {
        Self::default()
    }

    /// Arranca una transición de `duration` segundos que llega a negro pleno.
    pub fn trigger(&mut self, duration: f32) {
        self.start(duration, 1.0);
    }

    /// Arranca una transición suave: el velo nunca llega a negro pleno.
    ///
    /// Se usa al volver al juego (reinicio desde el círculo central, fin de una
    /// repetición): un instante de pantalla negra no aporta nada.
    pub fn trigger_soft(&mut self, duration: f32) {
        self.start(duration, SOFT_TRANSITION_PEAK);
    }

    fn start(&mut self, duration: f32, peak: f32) {
        self.elapsed = 0.0;
        self.duration = if duration.is_finite() {
            duration.max(0.0)
        } else {
            0.0
        };
        self.peak = if peak.is_finite() {
            peak.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Avanza el tiempo de la transición.
    pub fn update(&mut self, dt: f32) {
        if self.is_active() {
            let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
            self.elapsed += dt;
        }
    }

    /// La transición sigue dibujando velo.
    pub fn is_active(&self) -> bool {
        self.duration > 1e-6 && self.elapsed < self.duration
    }

    /// Intensidad del velo 0..1.
    pub fn factor(&self) -> f32 {
        (transition_gate(self.elapsed, self.duration) * self.peak).clamp(0.0, 1.0)
    }

    /// Pico de opacidad configurado para esta transición.
    pub fn peak(&self) -> f32 {
        self.peak
    }

    /// Dibuja el velo sobre toda la pantalla.
    pub fn draw(&self, fb: &mut Framebuffer, color: Color) {
        let factor = self.factor();
        if factor <= 0.001 {
            return;
        }
        let (w, h) = (fb.width() as i32, fb.height() as i32);
        fb.blend_rect(0, 0, w, h, color, factor);
    }

    /// Tiempo transcurrido (segundos).
    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }

    /// Duración configurada (segundos).
    pub fn duration(&self) -> f32 {
        self.duration
    }
}

// ---------------------------------------------------------------------------
// Intro del partido (cartel VS estilo PES)
// ---------------------------------------------------------------------------

/// Curva de entrada suave `0..1` (smoothstep), para animar escenas.
pub fn smoothstep(t: f32) -> f32 {
    smooth(t)
}

/// Datos del cartel de presentación de un partido.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchIntro<'a> {
    /// Nombre del equipo local.
    pub home_name: &'a str,
    /// Nombre del equipo visitante.
    pub away_name: &'a str,
    /// Color de la camiseta local.
    pub home_color: Color,
    /// Color de la camiseta visitante.
    pub away_color: Color,
    /// Formación local (p. ej. `4-4-2`).
    pub home_formation: &'a str,
    /// Formación visitante.
    pub away_formation: &'a str,
    /// Nombre del estadio; vacío = no se muestra.
    pub stadium: &'a str,
    /// Clima del partido.
    pub weather: Weather,
}

/// Icono chico del clima: sol, nube con lluvia o nube con nieve.
fn draw_weather_icon(fb: &mut Framebuffer, x: i32, y: i32, weather: Weather, alpha: f32) {
    let alpha = unit(alpha);
    if alpha <= 0.02 {
        return;
    }
    let fade = |color: Color| color.lerp(Color::rgb(10, 18, 30), 1.0 - alpha);
    let sun = fade(Color::rgb(255, 214, 90));
    let cloud = fade(Color::rgb(210, 224, 236));
    let rain = fade(Color::rgb(120, 190, 255));
    let snow = fade(Color::rgb(235, 245, 255));
    match weather {
        Weather::Clear => {
            fb.fill_circle(x + 6, y, 6, sun);
            for step in 0..8 {
                let dir = Vec2::from_angle(step as f32 * PI / 4.0);
                fb.draw_line(
                    x + 6 + (dir.x * 8.0).round() as i32,
                    y + (dir.y * 8.0).round() as i32,
                    x + 6 + (dir.x * 11.0).round() as i32,
                    y + (dir.y * 11.0).round() as i32,
                    sun,
                );
            }
        }
        Weather::Rain | Weather::Snow => {
            fb.fill_circle(x + 4, y - 1, 5, cloud);
            fb.fill_circle(x + 11, y - 4, 6, cloud);
            fb.fill_circle(x + 18, y - 1, 5, cloud);
            fb.fill_rect(x - 1, y - 1, 24, 6, cloud);
            match weather {
                Weather::Rain => {
                    for step in 0..3 {
                        let dx = step * 7;
                        fb.draw_line(x + 3 + dx, y + 8, x + 1 + dx, y + 13, rain);
                    }
                }
                _ => {
                    for step in 0..3 {
                        let dx = step * 7;
                        fb.fill_circle(x + 3 + dx, y + 10, 1, snow);
                        fb.fill_circle(x + 3 + dx, y + 14, 1, snow);
                    }
                }
            }
        }
    }
}

/// Glifo chico de estadio: tribunas alrededor del campo.
fn draw_stadium_icon(fb: &mut Framebuffer, x: i32, y: i32, tint: Color) {
    fb.fill_ellipse(x + 9, y + 2, 11, 6, tint.shade(0.30));
    fb.fill_ellipse(x + 9, y + 2, 8, 4, tint.shade(0.55));
    fb.fill_ellipse(x + 9, y + 2, 5, 2, Color::rgb(24, 86, 42));
    fb.draw_line(x + 9, y - 6, x + 9, y - 2, tint);
}

/// Dibuja el cartel de presentación con entrada animada por `progress` (0..1).
///
/// `progress = 0` deja el cartel casi vacío y `1` lo muestra completo; los
/// valores fuera de rango o no finitos se acotan.
pub fn draw_match_intro(fb: &mut Framebuffer, intro: &MatchIntro, progress: f32) {
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    if width < 8 || height < 8 {
        return;
    }
    let p = unit(progress);

    // Fondo: degradado vertical oscuro.
    for y in 0..height {
        let t = y as f32 / height as f32;
        fb.fill_rect(
            0,
            y,
            width,
            1,
            Color::rgb(5, 9, 17).lerp(Color::rgb(15, 26, 42), t),
        );
    }
    // Franjas diagonales de cada equipo, que entran desde los costados.
    let band = smooth(p / 0.5);
    let band_w = (width as f32 * 0.36 * band) as i32;
    if band_w > 2 {
        let skew = height / 3;
        fb.fill_polygon(
            &[(0, 0), (band_w, 0), (band_w - skew, height), (0, height)],
            intro.home_color.shade(0.24),
        );
        fb.fill_polygon(
            &[
                (width, 0),
                (width - band_w, 0),
                (width - band_w + skew, height),
                (width, height),
            ],
            intro.away_color.shade(0.24),
        );
    }
    fb.blend_rect(
        width / 2 - width / 5,
        0,
        width * 2 / 5,
        height,
        Color::BLACK,
        0.35,
    );
    fb.fill_rect(0, 0, width, 3, Color::rgb(255, 205, 72));

    // Etiqueta superior.
    let label = "PRESENTACIÓN · RUSTBALL";
    text::draw_text(
        fb,
        width / 2 - text::text_width(label, 1) / 2,
        (height as f32 * 0.04) as i32,
        label,
        Color::rgb(150, 172, 190),
        1,
    );

    // Escudos: entran desde los costados; nombres y formaciones en cascada.
    let crest = (height / 5).clamp(40, 132);
    let crest_y = (height as f32 * 0.17) as i32;
    let slide = smooth((p - 0.05) / 0.45);
    let home_target = width / 4 - crest / 2;
    let away_target = width * 3 / 4 - crest / 2;
    let home_x = (-crest as f32 + (home_target + crest) as f32 * slide) as i32;
    let away_x = (width as f32 - (width - away_target) as f32 * slide) as i32;
    crate::crest::draw_team_crest(
        fb,
        home_x,
        crest_y,
        crest,
        intro.home_name,
        intro.home_color,
        Color::WHITE,
    );
    crate::crest::draw_team_crest(
        fb,
        away_x,
        crest_y,
        crest,
        intro.away_name,
        intro.away_color,
        Color::WHITE,
    );

    // VS central: el círculo crece y el texto aparece al final.
    let vs = smooth((p - 0.10) / 0.30);
    if vs > 0.01 {
        let center = (width / 2, crest_y + crest / 2);
        let radius = (46.0 * vs) as i32;
        fb.fill_circle(center.0, center.1, radius, Color::rgb(10, 16, 26));
        fb.draw_circle(center.0, center.1, radius, Color::rgb(255, 205, 72));
        if radius > 12 {
            fb.draw_circle(
                center.0,
                center.1,
                (radius as f32 * 0.86) as i32,
                Color::rgb(255, 205, 72).shade(0.7),
            );
        }
        if vs > 0.55 {
            let vs_label = "VS";
            text::draw_text(
                fb,
                center.0 - text::text_width(vs_label, 3) / 2,
                center.1 - text::text_height(3) / 2,
                vs_label,
                Color::rgb(255, 205, 72),
                3,
            );
        }
    }

    // Nombres de los equipos.
    let names = smooth((p - 0.22) / 0.33);
    let name_y = crest_y + crest + (height / 40).max(8);
    let max_name = (width / 2 - 90).max(10);
    let name_color = Color::rgb(60, 74, 88).lerp(Color::rgb(240, 246, 250), names);
    for (x, name) in [
        (width / 4, intro.home_name),
        (width * 3 / 4, intro.away_name),
    ] {
        let upper = name.to_uppercase();
        let label = text::truncate(&upper, max_name, 3);
        text::draw_text(
            fb,
            x - text::text_width(&label, 3) / 2,
            name_y,
            &label,
            name_color,
            3,
        );
    }

    // Formaciones.
    let chips = smooth((p - 0.40) / 0.30);
    let chip_y = name_y + text::text_height(3) + 14;
    if chips > 0.02 {
        for (x, color, formation) in [
            (width / 4, intro.home_color, intro.home_formation),
            (width * 3 / 4, intro.away_color, intro.away_formation),
        ] {
            fb.blend_rect(x - 80, chip_y, 160, 6, color, chips);
            let chip_w = text::text_width(formation, 2) + 28;
            let panel = Color::rgb(18, 28, 40).lerp(Color::rgb(34, 50, 66), chips);
            fb.fill_rounded_rect(x - chip_w / 2, chip_y + 16, chip_w, 28, 6, panel);
            text::draw_text(
                fb,
                x - text::text_width(formation, 2) / 2,
                chip_y + 25,
                formation,
                Color::rgb(90, 108, 124).lerp(Color::rgb(235, 244, 250), chips),
                2,
            );
        }
    }

    // Barra inferior: estadio y clima, que sube al final.
    let bar = smooth((p - 0.32) / 0.38);
    let bar_h = 52;
    let bar_y = height - 126 + ((1.0 - bar) * 48.0) as i32;
    let bar_w = (width as f32 * 0.68) as i32;
    let bar_x = (width - bar_w) / 2;
    let bar_bg = Color::rgb(8, 14, 22);
    fb.blend_rect(bar_x, bar_y, bar_w, bar_h, bar_bg, 0.82 * bar);
    fb.fill_rect(
        bar_x,
        bar_y,
        ((bar_w as f32) * bar) as i32,
        2,
        Color::rgb(255, 205, 72),
    );
    let dim = Color::rgb(140, 160, 180).lerp(bar_bg, 1.0 - bar);
    let bright = Color::rgb(235, 244, 250).lerp(bar_bg, 1.0 - bar);
    draw_stadium_icon(fb, bar_x + 18, bar_y + bar_h / 2, bright);
    if !intro.stadium.is_empty() {
        let stadium = text::truncate(intro.stadium, bar_w / 2 - 60, 2);
        text::draw_text(fb, bar_x + 42, bar_y + 14, "ESTADIO", dim, 1);
        text::draw_text(fb, bar_x + 42, bar_y + 26, &stadium, bright, 2);
    }
    let weather_label = intro.weather.label();
    let weather_w = text::text_width(weather_label, 2);
    let weather_x = bar_x + bar_w - 20 - weather_w;
    draw_weather_icon(fb, weather_x - 30, bar_y + bar_h / 2, intro.weather, bar);
    text::draw_text(fb, weather_x, bar_y + 14, "CLIMA", dim, 1);
    text::draw_text(fb, weather_x, bar_y + 26, weather_label, bright, 2);

    // Ayuda para continuar.
    let hint = "ENTER / A PARA COMENZAR";
    let pulse = 0.65 + 0.35 * (p * PI * 4.0).sin().abs();
    let hint_color = Color::rgb(160, 176, 190)
        .lerp(Color::rgb(255, 220, 90), pulse * smooth((p - 0.5) / 0.3));
    text::draw_text(
        fb,
        width / 2 - text::text_width(hint, 2) / 2,
        height - 40,
        hint,
        hint_color,
        2,
    );
}

// ---------------------------------------------------------------------------
// Repetición del gol
// ---------------------------------------------------------------------------

/// Cantidad de planos de cámara que recorre una repetición.
///
/// Son planos con corte seco entre ellos (no un paneo continuo): detrás del
/// arco, plano corto del goleador, lateral de transmisión y plano de tribuna.
pub const REPLAY_ANGLES: usize = 4;

/// Velocidad de reproducción según el avance `0..1`.
///
/// Arranca a velocidad normal y frena hacia el final, donde está el gol, para
/// que la definición se vea en cámara lenta.
pub fn replay_speed(progress: f32) -> f32 {
    1.0 - 0.65 * smooth(progress)
}

/// Índice de ángulo de cámara para el avance dado.
pub fn replay_angle_index(progress: f32) -> usize {
    ((unit(progress) * REPLAY_ANGLES as f32) as usize).min(REPLAY_ANGLES - 1)
}

/// Nombre legible de un ángulo de repetición.
pub fn replay_angle_label(index: usize) -> &'static str {
    match index % REPLAY_ANGLES {
        0 => "ÁNGULO 1 · ARCO",
        1 => "ÁNGULO 2 · CERCA",
        2 => "ÁNGULO 3 · LATERAL",
        _ => "ÁNGULO 4 · TRIBUNA",
    }
}

/// Punto finito acotado a la cancha efectiva `pitch`; un valor no finito cae
/// al centro.
fn pitch_point_in(point: Vec2, pitch: PitchGeometry) -> Vec2 {
    if point.is_finite() {
        Vec2::new(
            point.x.clamp(0.0, pitch.length),
            point.y.clamp(0.0, pitch.width),
        )
    } else {
        pitch.center()
    }
}

/// Gira un vector del plano `angle` radianes.
fn rotate(vector: Vec2, angle: f32) -> Vec2 {
    let (sin, cos) = angle.sin_cos();
    Vec2::new(
        vector.x * cos - vector.y * sin,
        vector.x * sin + vector.y * cos,
    )
}

/// Cámara cercana que mira al foco desde adentro de la cancha.
///
/// El ojo se ubica hacia el centro del campo, girado `swing` radianes: así la
/// cámara nunca queda detrás de las tribunas. `radius` es la distancia,
/// `height` la altura y `fov_deg` el campo de visión. Todo se sanea: valores no
/// finitos caen a un default y el resultado siempre es una cámara válida.
fn framing_camera(
    focus: Vec2,
    swing: f32,
    radius: f32,
    height: f32,
    fov_deg: f32,
    pitch: PitchGeometry,
) -> Camera {
    let focus = pitch_point_in(focus, pitch);
    let center = pitch.center();
    let to_center = (center - focus).normalized_or(Vec2::new(0.0, 1.0));
    let direction = rotate(to_center, if swing.is_finite() { swing } else { 0.0 });
    let radius = if radius.is_finite() {
        radius.clamp(4.0, 30.0)
    } else {
        14.0
    };
    let height = if height.is_finite() {
        height.clamp(1.5, 16.0)
    } else {
        5.0
    };
    let fov = if fov_deg.is_finite() {
        fov_deg.clamp(20.0, 70.0)
    } else {
        38.0
    };
    let eye = focus + direction * radius;
    Camera::in_pitch(
        pitch,
        Vec3::new(eye.x, eye.y, height),
        Vec3::new(focus.x, focus.y, 1.0),
        fov.to_radians(),
    )
}

/// Cámara de repetición: sigue al autor del gol (o al balón) con planos de
/// transmisión y **corte seco** entre ellos.
///
/// El plano cambia con [`replay_angle_index`]: cada corte reinicia el progreso
/// local del plano, así el ojo salta de una posición a otra como en un montaje
/// de TV en vez de paneo continuo.
pub fn replay_camera(ball: Vec2, scorer: Option<Vec2>, progress: f32) -> Camera {
    replay_camera_in(PitchGeometry::STANDARD, ball, scorer, progress)
}

/// Igual que [`replay_camera`] sobre la cancha efectiva `pitch`.
pub fn replay_camera_in(
    pitch: PitchGeometry,
    ball: Vec2,
    scorer: Option<Vec2>,
    progress: f32,
) -> Camera {
    let p = unit(progress);
    let ball = pitch_point_in(ball, pitch);
    let focus = match scorer {
        Some(scorer) if scorer.is_finite() => {
            let scorer = pitch_point_in(scorer, pitch);
            ball + (scorer - ball) * 0.6
        }
        _ => ball,
    };
    let shot = replay_angle_index(p);
    // Progreso dentro del plano 0..1: cada corte arranca de cero.
    let local = (p * REPLAY_ANGLES as f32 - shot as f32).clamp(0.0, 1.0);
    let camera = match shot {
        // Detrás del arco: cámara baja sobre la línea de fondo del lado del
        // que se ataca, mirando la jugada de frente (plano de gol).
        0 => {
            let behind_goal = if focus.x < pitch.length * 0.5 {
                -5.5
            } else {
                pitch.length + 5.5
            };
            let eye = Vec3::new(
                behind_goal,
                focus.y.clamp(6.0, pitch.width - 6.0),
                3.2 + local * 1.0,
            );
            Camera::in_pitch(pitch, eye, Vec3::new(focus.x, focus.y, 1.0), 32f32.to_radians())
        }
        // Plano corto del autor del gol, cerrando hacia el final.
        1 => framing_camera(focus, -0.35 - local * 0.08, 8.0 - local * 1.0, 2.6, 32.0, pitch),
        // Lateral de transmisión, un poco más abierto.
        2 => framing_camera(focus, 0.55 + local * 0.10, 15.0 - local * 2.0, 5.2, 40.0, pitch),
        // Plano de tribuna con teleobjetivo: la jugada vista desde la platea.
        _ => {
            let eye = Vec3::new(focus.x + local * 2.0 - 1.0, -26.0, 13.0);
            Camera::in_pitch(pitch, eye, Vec3::new(focus.x, focus.y, 1.0), 22f32.to_radians())
        }
    };
    clamp_replay_camera(pitch, camera)
}

/// Límites del ojo de una cámara de repetición.
///
/// Ningún plano puede quedar debajo del césped ni perderse lejos del recinto:
/// si la geometría del encuadre lo empuja, se acota en vez de dejar el cuadro
/// sin cancha. Los valores actuales de los cuatro planos ya caen dentro, así que
/// el acotado sólo actúa como red de seguridad ante cambios futuros.
fn clamp_replay_camera(pitch: PitchGeometry, camera: Camera) -> Camera {
    let eye = Vec3::new(
        camera.eye.x.clamp(-30.0, pitch.length + 30.0),
        camera.eye.y.clamp(-30.0, pitch.width + 30.0),
        camera.eye.z.clamp(1.6, 40.0),
    );
    Camera { eye, ..camera }
}

/// Cámara de repetición que además encuadra el tamaño del grupo.
///
/// `spread` es el radio (metros) que ocupa la jugada alrededor del foco: con
/// una jugada desparramada la cámara se aleja lo justo para que los jugadores
/// entren en el cuadro horizontal 16:9, y con una jugada compacta se queda en
/// el plano cerrado de [`replay_camera`]. Nunca se acerca más que la base.
pub fn replay_camera_framed(
    ball: Vec2,
    scorer: Option<Vec2>,
    progress: f32,
    spread: f32,
) -> Camera {
    replay_camera_framed_in(PitchGeometry::STANDARD, ball, scorer, progress, spread)
}

/// Igual que [`replay_camera_framed`] sobre la cancha efectiva `pitch`.
pub fn replay_camera_framed_in(
    pitch: PitchGeometry,
    ball: Vec2,
    scorer: Option<Vec2>,
    progress: f32,
    spread: f32,
) -> Camera {
    let base = replay_camera_in(pitch, ball, scorer, progress);
    let spread = if spread.is_finite() {
        spread.clamp(2.0, 60.0)
    } else {
        8.0
    };
    let tan_v = (base.fov_y * 0.5).tan().max(0.05);
    let tan_h = tan_v * (16.0 / 9.0);
    // Un 10% de margen para que nadie quede pegado al borde.
    let needed = spread / tan_h * 1.10;
    let current = (base.eye - base.target).length().max(0.1);
    if needed <= current {
        return base;
    }
    let direction = (base.eye - base.target) * (1.0 / current);
    clamp_replay_camera(pitch, Camera {
        eye: base.target + direction * needed.min(80.0),
        target: base.target,
        fov_y: base.fov_y,
        near: base.near,
        pitch,
    })
}

/// Datos del cartel de repetición.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReplayBadge<'a> {
    /// Nombre del goleador (vacío = no se muestra).
    pub scorer: &'a str,
    /// Nombre del equipo.
    pub team: &'a str,
    /// Color del equipo.
    pub team_color: Color,
    /// Minuto del gol.
    pub minute: f32,
    /// Ángulo actual (ver [`replay_angle_label`]).
    pub angle: usize,
    /// Velocidad de reproducción (ver [`replay_speed`]).
    pub speed: f32,
    /// Motivo del clip ("AMARILLA · falta", "ROJA · doble amarilla"): vacío en
    /// la repetición de un gol.
    pub note: &'a str,
    /// Color del motivo: el de la tarjeta (dorado en un gol).
    pub note_color: Color,
}

/// Dibuja el cartel "REP" con goleador, minuto, ángulo y velocidad, y el motivo
/// de la jugada cuando lo hay (tarjetas).
pub fn draw_replay_badge(fb: &mut Framebuffer, badge: &ReplayBadge, time: f32) {
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    if width < 8 || height < 8 {
        return;
    }
    let time = non_negative(time);
    let blink = (time * 3.0).sin() > -0.35;
    let gold = Color::rgb(255, 210, 60);
    let rep_color = if blink { gold } else { gold.shade(0.55) };
    // Debajo del marcador del HUD para no taparlo.
    let top = (height / 7).clamp(14, 96);

    // Insignia REP arriba a la izquierda, con el icono de repetición.
    let panel_w = text::text_width("REP", 3) + 56;
    let panel_h = 40;
    fb.fill_rounded_rect(14, top, panel_w, panel_h, 8, Color::rgb(8, 12, 16));
    fb.draw_rect(14, top, panel_w, panel_h, rep_color.shade(0.55));
    fb.draw_circle(38, top + 20, 11, rep_color);
    fb.draw_circle(38, top + 20, 7, Color::rgb(8, 12, 16));
    fb.fill_polygon(&[(44, top + 6), (52, top + 10), (44, top + 14)], rep_color);
    text::draw_text(fb, 58, top + 10, "REP", rep_color, 3);

    // Franja del goleador (o del jugador sancionado) debajo.
    if !badge.scorer.is_empty() || !badge.team.is_empty() {
        let strip_y = top + 48;
        let has_note = !badge.note.is_empty();
        let strip_h = if has_note { 48 } else { 34 };
        // Media pantalla a lo sumo: no tapa el marcador del HUD.
        let strip_w = (width / 3).max(120);
        fb.blend_rect(14, strip_y, strip_w, strip_h, Color::rgb(6, 10, 14), 0.78);
        fb.fill_rect(14, strip_y, 6, strip_h, badge.team_color);
        let team = text::truncate(badge.team, strip_w - 24, 1);
        text::draw_text(fb, 28, strip_y + 5, &team, badge.team_color.shade(1.4), 1);
        let scorer = text::truncate(badge.scorer, strip_w - 24, 2);
        text::draw_text(fb, 28, strip_y + 16, &scorer, Color::rgb(240, 246, 250), 2);
        if has_note {
            // Motivo con la tarjeta dibujada al lado: se lee de un vistazo si
            // fue amarilla o roja, y el texto dice por qué.
            fb.fill_rounded_rect(28, strip_y + 34, 9, 12, 2, badge.note_color);
            let note = text::truncate(badge.note, strip_w - 52, 1);
            text::draw_text(fb, 43, strip_y + 36, &note, badge.note_color, 1);
        }
        let minute = format!("{:.0}'", if badge.minute.is_finite() { badge.minute.max(0.0) } else { 0.0 });
        let minute_w = text::text_width(&minute, 2);
        fb.fill_rounded_rect(
            14 + strip_w - minute_w - 20,
            strip_y + 6,
            minute_w + 12,
            22,
            4,
            gold.shade(0.35),
        );
        text::draw_text(
            fb,
            14 + strip_w - minute_w - 14,
            strip_y + 11,
            &minute,
            gold,
            2,
        );
    }

    // Ángulo y velocidad abajo a la derecha.
    let angle = replay_angle_label(badge.angle);
    let speed_value = if badge.speed.is_finite() {
        badge.speed.clamp(0.0, 9.0)
    } else {
        1.0
    };
    let speed = format!("x{speed_value:.1}");
    let angle_w = text::text_width(angle, 1);
    let speed_w = text::text_width(&speed, 2);
    let total = angle_w.max(speed_w);
    let x = width - total - 18;
    let y = height - 42;
    fb.blend_rect(x - 8, y - 6, total + 16, 38, Color::rgb(6, 10, 14), 0.72);
    text::draw_text(fb, x, y, angle, Color::rgb(180, 200, 214), 1);
    text::draw_text(fb, x, y + 12, &speed, gold, 2);
}

// ---------------------------------------------------------------------------
// Festejo de gol (cámara y cartel)
// ---------------------------------------------------------------------------

/// Cámara de festejo: se acerca al autor del gol y va meciéndose a su alrededor.
pub fn celebration_camera(scorer: Vec2, time: f32) -> Camera {
    celebration_camera_in(PitchGeometry::STANDARD, scorer, time)
}

/// Igual que [`celebration_camera`] sobre la cancha efectiva `pitch`.
pub fn celebration_camera_in(pitch: PitchGeometry, scorer: Vec2, time: f32) -> Camera {
    let time = non_negative(time);
    let swing = 0.35 + 0.55 * (time * 0.55).sin();
    // Plano medio del grupo que festeja: afuera del círculo de jugadores, a
    // altura de transmisión, para que nadie quede cortado por el borde ni por
    // la banda inferior del cartel de gol.
    let radius = 15.0 - 2.0 * smooth(time / 3.0);
    let height = 6.0 - 0.8 * smooth(time / 3.0);
    framing_camera(scorer, swing, radius, height, 38.0, pitch)
}

/// Dibuja el cartel del festejo: banda inferior con "¡GOL!", equipo, goleador
/// y minuto. `elapsed` anima la entrada y el latido del texto.
pub fn draw_celebration_overlay(
    fb: &mut Framebuffer,
    team_name: &str,
    color: Color,
    scorer: &str,
    minute: f32,
    elapsed: f32,
) {
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    if width < 8 || height < 8 {
        return;
    }
    let elapsed = non_negative(elapsed);
    let enter = smooth(elapsed / 0.35);
    let band_h = (height / 4).clamp(70, 200);
    let band_y = height - band_h;

    // Banda con degradado hacia abajo: deja ver la escena arriba.
    for row in 0..band_h {
        let t = row as f32 / band_h as f32;
        fb.blend_rect(
            0,
            band_y + row,
            width,
            1,
            Color::rgb(3, 6, 10),
            (0.20 + 0.72 * t) * enter,
        );
    }
    // Franja diagonal del color del equipo.
    let streak = (width as f32 * 0.46 * enter) as i32;
    if streak > 2 {
        fb.blend_polygon(
            &[
                (0, band_y),
                (streak, band_y),
                (streak - band_h / 2, height),
                (0, height),
            ],
            color,
            0.55,
        );
    }
    fb.fill_rect(0, band_y, width, 2, color);

    // "¡GOL!" que entra desde la izquierda y late.
    let title = "¡GOL!";
    let title_scale = ((band_h / 26).clamp(3, 8)) as i32;
    let title_w = text::text_width(title, title_scale);
    let title_x = 34 - ((1.0 - enter) * title_w as f32) as i32;
    let beat = 0.85 + 0.15 * (elapsed * 8.0).sin().abs();
    let title_color = Color::rgb(255, 240, 180).lerp(Color::rgb(255, 210, 60), beat);
    text::draw_text(fb, title_x, band_y + 18, title, title_color, title_scale);

    // Equipo, goleador y minuto, en cascada.
    let team = text::truncate(&team_name.to_uppercase(), width - 80, 2);
    text::draw_text(
        fb,
        36,
        band_y + 30 + text::text_height(title_scale),
        &team,
        Color::rgb(236, 244, 250),
        2,
    );
    let scorer_y = band_y + 38 + text::text_height(title_scale) + 18;
    if !scorer.is_empty() {
        let scorer = text::truncate(scorer, width - 260, 3);
        text::draw_text(fb, 36, scorer_y, &scorer, color.shade(1.5), 3);
    }
    let minute_value = if minute.is_finite() { minute.max(0.0) } else { 0.0 };
    let minute_text = format!("{minute_value:.0}'");
    let minute_w = text::text_width(&minute_text, 3);
    let box_w = minute_w + 24;
    let box_h = text::text_height(3) + 12;
    fb.fill_rounded_rect(
        width - box_w - 28,
        scorer_y - 6,
        box_w,
        box_h,
        6,
        Color::rgb(8, 12, 18),
    );
    fb.draw_rect(width - box_w - 28, scorer_y - 6, box_w, box_h, color);
    text::draw_text(
        fb,
        width - box_w - 16,
        scorer_y,
        &minute_text,
        Color::rgb(255, 220, 90),
        3,
    );
}

// ---------------------------------------------------------------------------
// Momentos destacados (HUD estilo PES)
// ---------------------------------------------------------------------------

/// Tipo de momento destacado del partido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MomentKind {
    Goal,
    Save,
    Foul,
    Card,
    Woodwork,
    Offside,
    Penalty,
    Substitution,
    Injury,
}

impl MomentKind {
    /// Todas las variantes.
    pub const ALL: [MomentKind; 9] = [
        MomentKind::Goal,
        MomentKind::Save,
        MomentKind::Foul,
        MomentKind::Card,
        MomentKind::Woodwork,
        MomentKind::Offside,
        MomentKind::Penalty,
        MomentKind::Substitution,
        MomentKind::Injury,
    ];

    /// Etiqueta corta para el HUD.
    pub fn label(self) -> &'static str {
        match self {
            MomentKind::Goal => "GOL",
            MomentKind::Save => "ATAJADA",
            MomentKind::Foul => "FALTA",
            MomentKind::Card => "TARJETA",
            MomentKind::Woodwork => "PALO",
            MomentKind::Offside => "OFFSIDE",
            MomentKind::Penalty => "PENAL",
            MomentKind::Substitution => "CAMBIO",
            MomentKind::Injury => "LESIÓN",
        }
    }

    /// Color del momento en el HUD.
    pub fn color(self) -> Color {
        match self {
            MomentKind::Goal => Color::rgb(255, 210, 60),
            MomentKind::Save => Color::rgb(90, 200, 255),
            MomentKind::Foul => Color::rgb(255, 130, 70),
            MomentKind::Card => Color::rgb(244, 208, 32),
            MomentKind::Woodwork => Color::rgb(230, 110, 220),
            MomentKind::Offside => Color::rgb(150, 190, 220),
            MomentKind::Penalty => Color::rgb(255, 90, 90),
            MomentKind::Substitution => Color::rgb(120, 220, 140),
            MomentKind::Injury => Color::rgb(255, 100, 120),
        }
    }
}

/// Entrada de la barra de momentos.
#[derive(Debug, Clone, PartialEq)]
pub struct Moment {
    /// Tipo del momento.
    pub kind: MomentKind,
    /// Texto corto (goleador, minuto, equipo...).
    pub text: String,
    /// Segundos en pantalla.
    pub age: f32,
    /// Vida total en segundos.
    pub life: f32,
}

impl Moment {
    /// Momento recién ocurrido, con la vida por defecto.
    pub fn new(kind: MomentKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            age: 0.0,
            life: 9.0,
        }
    }

    /// Ajusta cuánto dura en pantalla.
    pub fn with_life(mut self, life: f32) -> Self {
        self.life = if life.is_finite() { life.max(0.1) } else { 9.0 };
        self
    }

    /// Envejece el momento.
    pub fn tick(&mut self, dt: f32) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.age += dt;
    }

    /// Opacidad 0..1: entra rápido y se apaga al final de su vida.
    pub fn opacity(&self) -> f32 {
        let life = if self.life.is_finite() {
            self.life.max(0.1)
        } else {
            0.1
        };
        let age = non_negative(self.age);
        if age >= life {
            0.0
        } else {
            // Entra casi enseguida (un evento se anuncia al instante) y se
            // apaga suave al final de su vida.
            let fade_in = smooth((age + 0.08) / 0.2);
            let fade_out = 1.0 - smooth((age - (life - 1.2)) / 1.2);
            (fade_in * fade_out).clamp(0.0, 1.0)
        }
    }

    /// Sigue vivo en pantalla.
    pub fn alive(&self) -> bool {
        let life = if self.life.is_finite() {
            self.life.max(0.1)
        } else {
            0.1
        };
        non_negative(self.age) < life
    }
}

/// Dibuja la barra de momentos destacados (el más nuevo arriba).
///
/// `moments` se recorre en orden; cada entrada se desvanece según su edad y se
/// apila hacia abajo desde `(x, y)`.
pub fn draw_moment_bar(fb: &mut Framebuffer, moments: &[Moment], x: i32, y: i32) {
    // Se limita el ancho para no invadir el cartel central de eventos.
    let max_text = (fb.width() as i32 - x - 80).clamp(20, 360);
    let mut offset = 0;
    for moment in moments.iter().take(4) {
        let opacity = moment.opacity();
        if opacity <= 0.02 {
            continue;
        }
        let label = moment.kind.label();
        let label_w = text::text_width(label, 1);
        let body = text::truncate(&moment.text, max_text, 1);
        let body_w = text::text_width(&body, 1);
        let chip_h = 20;
        let bg = Color::rgb(6, 10, 14);
        fb.blend_rect(x, y + offset, label_w + body_w + 26, chip_h, bg, 0.78 * opacity);
        fb.fill_rect(x, y + offset, 4, chip_h, moment.kind.color());
        text::draw_text(fb, x + 9, y + offset + 7, label, moment.kind.color(), 1);
        text::draw_text(
            fb,
            x + 9 + label_w + 7,
            y + offset + 7,
            &body,
            Color::rgb(235, 244, 250).lerp(bg, 1.0 - opacity),
            1,
        );
        offset += chip_h + 4;
    }
}

/// Cartel grande de un momento: fondo oscuro con el color del tipo y barrido
/// de entrada/salida según `progress` (0..1 de su vida).
pub fn draw_moment_banner(fb: &mut Framebuffer, kind: MomentKind, label: &str, progress: f32) {
    if fb.width() < 8 || fb.height() < 8 {
        return;
    }
    let p = unit(progress);
    let scale = 3;
    let width = text::text_width(label, scale);
    let x = (fb.width() as i32 - width) / 2;
    let y = 150;
    let height = text::text_height(scale) + 20;
    let enter = smooth(p / 0.15) * (1.0 - smooth((p - 0.85) / 0.15));
    fb.fill_rounded_rect(x - 18, y - 10, width + 36, height, 8, Color::rgb(8, 14, 18));
    let sweep = ((width + 36) as f32 * enter) as i32;
    if sweep > 1 {
        fb.fill_rounded_rect(x - 18, y - 10, sweep, height, 8, kind.color().shade(0.30));
    }
    fb.fill_rect(x - 18, y - 10, 6, height, kind.color());
    text::draw_text(fb, x, y, label, kind.color().lerp(Color::WHITE, 0.35), scale);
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

    // -- Transición --------------------------------------------------------

    #[test]
    fn scene_transition_triggers_fades_and_finishes() {
        let mut transition = SceneTransition::new();
        assert!(!transition.is_active());
        assert_eq!(transition.factor(), 0.0);
        transition.trigger(1.0);
        assert_eq!(transition.peak(), 1.0);
        assert!(transition.is_active());
        transition.update(0.25);
        let early = transition.factor();
        transition.update(0.25);
        let middle = transition.factor();
        assert!(middle > early, "el velo se cierra: {middle} vs {early}");
        assert!((middle - 1.0).abs() < 1e-6, "negro pleno en el medio: {middle}");
        transition.update(0.3);
        assert!(transition.factor() < middle, "y se vuelve a abrir");
        transition.update(1.0);
        assert!(!transition.is_active());
        assert_eq!(transition.factor(), 0.0);
        assert_eq!(transition.duration(), 1.0);
        // Valores raros: sin NaN ni velo eterno.
        transition.trigger(f32::NAN);
        assert!(!transition.is_active());
        transition.trigger(0.5);
        transition.update(f32::INFINITY);
        assert!(transition.factor().is_finite());
        let mut fb = Framebuffer::new(4, 4);
        transition.draw(&mut fb, Color::BLACK);
    }

    #[test]
    fn soft_transition_never_goes_fully_black() {
        // La vuelta al juego (kickoff desde el círculo central) usa un velo
        // parcial: nunca tapa la escena con negro pleno.
        let mut transition = SceneTransition::new();
        transition.trigger_soft(0.45);
        assert_eq!(transition.peak(), SOFT_TRANSITION_PEAK);
        let mut peak = 0.0f32;
        for _ in 0..=90 {
            transition.update(0.005);
            peak = peak.max(transition.factor());
        }
        assert!(
            peak <= SOFT_TRANSITION_PEAK + 1e-6,
            "el velo suave llegó a {peak}"
        );
        assert!(peak > 0.2, "el velo suave no se vio: {peak}");
        assert!(!transition.is_active());
        // Un pico inválido no deja un velo eterno ni fuera de rango.
        transition.trigger_soft(f32::NAN);
        assert!(!transition.is_active());
        transition.trigger_soft(0.5);
        transition.update(f32::INFINITY);
        assert!(transition.factor().is_finite());
    }

    // -- Intro -------------------------------------------------------------

    fn sample_intro<'a>() -> MatchIntro<'a> {
        MatchIntro {
            home_name: "Atlético del Sur",
            away_name: "Deportivo Ribera",
            home_color: Color::rgb(200, 48, 48),
            away_color: Color::rgb(48, 96, 200),
            home_formation: "4-4-2",
            away_formation: "4-3-3",
            stadium: "Estadio del Sur",
            weather: Weather::Rain,
        }
    }

    #[test]
    fn match_intro_is_deterministic_and_animated() {
        let intro = sample_intro();
        let render = |progress: f32| {
            let mut fb = Framebuffer::new(640, 360);
            draw_match_intro(&mut fb, &intro, progress);
            fb.pixels().to_vec()
        };
        assert_eq!(render(0.5), render(0.5), "determinista");
        assert_ne!(render(0.0), render(0.4), "la entrada se anima");
        assert_ne!(render(0.4), render(1.0));
        // Fuera de rango se acota: NaN equivale a 0 y 9 a 1.
        assert_eq!(render(f32::NAN), render(0.0));
        assert_eq!(render(9.0), render(1.0));
    }

    #[test]
    fn match_intro_handles_tiny_framebuffers_and_every_weather() {
        for (w, h) in [(1, 1), (2, 2), (8, 8), (33, 17), (320, 180)] {
            let mut fb = Framebuffer::new(w, h);
            for weather in Weather::ALL {
                let intro = MatchIntro {
                    weather,
                    stadium: "",
                    ..sample_intro()
                };
                for progress in [f32::NAN, -1.0, 0.0, 0.35, 0.75, 1.0, 5.0] {
                    draw_match_intro(&mut fb, &intro, progress);
                }
            }
        }
    }

    // -- Repetición --------------------------------------------------------

    #[test]
    fn replay_speed_slows_towards_the_goal() {
        assert!((replay_speed(0.0) - 1.0).abs() < 1e-6);
        assert!(replay_speed(1.0) < replay_speed(0.0));
        let mut previous = replay_speed(0.0);
        for step in 1..=10 {
            let value = replay_speed(step as f32 / 10.0);
            assert!(value <= previous + 1e-6, "la velocidad no debe subir");
            assert!((0.3..=1.0).contains(&value), "{value}");
            previous = value;
        }
        for odd in [f32::NAN, f32::INFINITY, -2.0, 7.0] {
            let value = replay_speed(odd);
            assert!(value.is_finite() && (0.3..=1.0).contains(&value));
        }
    }

    #[test]
    fn replay_angles_cycle_through_all_views() {
        let mut seen = Vec::new();
        for step in 0..=30 {
            let index = replay_angle_index(step as f32 / 30.0);
            assert!(index < REPLAY_ANGLES);
            if !seen.contains(&index) {
                seen.push(index);
            }
        }
        assert_eq!(seen.len(), REPLAY_ANGLES, "deben aparecer los tres ángulos");
        let mut labels: Vec<&str> = (0..REPLAY_ANGLES).map(replay_angle_label).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), REPLAY_ANGLES);
        assert_eq!(replay_angle_index(f32::NAN), 0);
        assert_eq!(replay_angle_index(9.0), REPLAY_ANGLES - 1);
    }

    #[test]
    fn replay_camera_is_closer_than_broadcast_and_frames_the_action() {
        let viewport = (1280u32, 720u32);
        let ball = Vec2::new(101.0, 34.0);
        let scorer = Vec2::new(98.0, 33.0);
        for progress in [0.0, 0.33, 0.66, 1.0] {
            let camera = replay_camera(ball, Some(scorer), progress);
            assert_eq!(camera, replay_camera(ball, Some(scorer), progress));
            let focus = ball + (scorer - ball) * 0.6;
            let projected = camera
                .project(focus, viewport)
                .expect("el foco debe estar en pantalla");
            assert!(projected.x >= 0.0 && projected.x <= viewport.0 as f32);
            assert!(projected.y >= 0.0 && projected.y <= viewport.1 as f32);
            let broadcast = Camera::broadcast(focus).project(focus, viewport).unwrap();
            assert!(
                projected.scale > broadcast.scale,
                "la repetición debe estar más cerca",
            );
        }
    }

    #[test]
    fn replay_camera_is_nan_safe() {
        for ball in [Vec2::new(f32::NAN, 0.0), Vec2::new(-1e9, 1e9), Vec2::ZERO] {
            for scorer in [
                None,
                Some(Vec2::new(f32::NAN, f32::NAN)),
                Some(Vec2::new(30.0, 20.0)),
            ] {
                for progress in [f32::NAN, -1.0, 0.5, 7.0] {
                    let camera = replay_camera(ball, scorer, progress);
                    let clamped_ball = pitch_point_in(ball, PitchGeometry::STANDARD);
                    let focus = match scorer {
                        Some(scorer) if scorer.is_finite() => {
                            let scorer = pitch_point_in(scorer, PitchGeometry::STANDARD);
                            clamped_ball + (scorer - clamped_ball) * 0.6
                        }
                        _ => clamped_ball,
                    };
                    assert!(camera.project(focus, (320, 180)).is_some());
                }
            }
        }
    }

    #[test]
    fn replay_camera_cuts_between_plans_instead_of_panning() {
        let ball = Vec2::new(30.0, 20.0);
        let scorer = Some(Vec2::new(31.0, 21.0));
        // Justo a cada lado de un corte el ojo salta: es un corte seco.
        for shot in 1..REPLAY_ANGLES {
            let boundary = shot as f32 / REPLAY_ANGLES as f32;
            let before = replay_camera(ball, scorer, boundary - 0.001);
            let after = replay_camera(ball, scorer, boundary + 0.001);
            assert!(
                (before.eye - after.eye).length() > 1.0,
                "el plano {shot} no corta: {:?} vs {:?}",
                before.eye,
                after.eye
            );
        }
        // Dentro de un mismo plano la cámara se mueve suave.
        let a = replay_camera(ball, scorer, 0.05);
        let b = replay_camera(ball, scorer, 0.10);
        assert!((a.eye - b.eye).length() < 3.0);
        // El plano de arco pone la cámara detrás de la línea de fondo.
        let behind = replay_camera(Vec2::new(100.0, 34.0), None, 0.02);
        assert!(behind.eye.x > PITCH_LENGTH, "detrás del arco derecho: {:?}", behind.eye);
    }

    #[test]
    fn replay_camera_framed_pulls_back_for_a_spread_group() {
        let ball = Vec2::new(52.5, 34.0);
        let distance = |camera: &Camera| (camera.eye - camera.target).length();
        let base = replay_camera(ball, None, 0.5);
        // Un grupo chico no aleja la cámara; uno desparramado sí.
        let tight = replay_camera_framed(ball, None, 0.5, 4.0);
        let wide = replay_camera_framed(ball, None, 0.5, 25.0);
        assert!(distance(&tight) <= distance(&base) + 1e-3);
        assert!(distance(&wide) > distance(&base) + 1.0);
        // Determinista, con el mismo foco y sin valores raros.
        assert_eq!(wide, replay_camera_framed(ball, None, 0.5, 25.0));
        assert_eq!(wide.target, base.target);
        for spread in [f32::NAN, -5.0, 0.0, 1.0e9] {
            let camera = replay_camera_framed(ball, Some(Vec2::new(30.0, 20.0)), 0.3, spread);
            assert!(
                camera.eye.x.is_finite()
                    && camera.eye.y.is_finite()
                    && camera.eye.z.is_finite(),
                "spread {spread}: ojo {:?}",
                camera.eye
            );
            assert!(camera.project_point(camera.target, (320, 180)).is_some());
        }
    }

    #[test]
    fn replay_badge_draws_and_animates() {
        let badge = ReplayBadge {
            scorer: "Julián Pérez",
            team: "Atlético del Sur",
            team_color: Color::RED,
            minute: 63.0,
            angle: 1,
            speed: 0.7,
            note: "",
            note_color: Color::rgb(255, 210, 60),
        };
        let render = |time: f32, angle: usize| {
            let mut fb = Framebuffer::new(640, 360);
            draw_replay_badge(&mut fb, &ReplayBadge { angle, ..badge }, time);
            fb.pixels().to_vec()
        };
        assert_eq!(render(0.0, 0), render(0.0, 0), "determinista");
        assert_ne!(render(0.0, 0), render(0.0, 1), "el ángulo cambia el cartel");
        // En 1.2 s el parpadeo del REP está apagado: cambia el dibujo.
        assert_ne!(render(0.0, 0), render(1.2, 0), "el REP parpadea");
        // Un motivo (tarjeta) agranda la franja y cambia el dibujo.
        let card_badge = ReplayBadge {
            note: "AMARILLA · falta",
            note_color: Color::rgb(250, 210, 40),
            ..badge
        };
        let mut plain = Framebuffer::new(640, 360);
        draw_replay_badge(&mut plain, &badge, 0.0);
        let mut card = Framebuffer::new(640, 360);
        draw_replay_badge(&mut card, &card_badge, 0.0);
        let changed = plain
            .pixels()
            .iter()
            .zip(card.pixels().iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 200, "el motivo no se dibuja: {changed} píxeles");
        // Un motivo vacío no dibuja la segunda línea de la franja.
        let mut empty_note = Framebuffer::new(640, 360);
        draw_replay_badge(
            &mut empty_note,
            &ReplayBadge {
                note: "",
                ..card_badge
            },
            0.0,
        );
        assert_eq!(empty_note.pixels(), plain.pixels());
        for (w, h) in [(1, 1), (8, 8), (33, 17)] {
            let mut fb = Framebuffer::new(w, h);
            draw_replay_badge(&mut fb, &badge, f32::NAN);
            draw_replay_badge(
                &mut fb,
                &ReplayBadge {
                    scorer: "",
                    team: "",
                    note: "ROJA · juego brusco grave",
                    ..badge
                },
                1.0,
            );
        }
    }

    // -- Festejo -----------------------------------------------------------

    #[test]
    fn celebration_camera_orbits_and_stays_close() {
        let scorer = Vec2::new(60.0, 30.0);
        let viewport = (1280u32, 720u32);
        let mut eyes = Vec::new();
        for step in 0..=8 {
            let camera = celebration_camera(scorer, step as f32 * 0.4);
            let projected = camera
                .project(scorer, viewport)
                .expect("el goleador debe estar en pantalla");
            assert!(projected.x >= 0.0 && projected.x <= viewport.0 as f32);
            assert!(projected.y >= 0.0 && projected.y <= viewport.1 as f32);
            eyes.push(camera.eye);
        }
        assert_ne!(eyes[0], eyes[4], "la cámara de festejo debe moverse");
        let close = celebration_camera(scorer, 0.5)
            .project(scorer, viewport)
            .unwrap();
        let broadcast = Camera::broadcast(scorer).project(scorer, viewport).unwrap();
        assert!(close.scale > broadcast.scale, "el festejo es un primer plano");
        for odd in [f32::NAN, f32::INFINITY, -3.0] {
            let camera = celebration_camera(Vec2::new(f32::NAN, f32::NAN), odd);
            assert!(camera.project(scorer, viewport).is_some());
        }
    }

    #[test]
    fn celebration_overlay_is_deterministic_and_animated() {
        let render = |elapsed: f32| {
            let mut fb = Framebuffer::new(640, 360);
            draw_celebration_overlay(
                &mut fb,
                "Atlético del Sur",
                Color::rgb(200, 48, 48),
                "Julián Pérez",
                63.0,
                elapsed,
            );
            fb.pixels().to_vec()
        };
        assert_eq!(render(0.5), render(0.5), "determinista");
        assert_ne!(render(0.0), render(0.5), "la entrada se anima");
        assert_ne!(render(0.5), render(1.5), "el texto late con el tiempo");
        // Sin goleador también dibuja (penal) y tolera valores raros.
        let mut fb = Framebuffer::new(320, 180);
        draw_celebration_overlay(&mut fb, "SUR", Color::BLUE, "", 90.0, f32::NAN);
    }

    // -- Momentos ----------------------------------------------------------

    #[test]
    fn moment_kinds_have_distinct_labels_and_colors() {
        assert_eq!(MomentKind::ALL.len(), 9);
        let mut labels: Vec<&str> = MomentKind::ALL.iter().map(|kind| kind.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), MomentKind::ALL.len());
        let mut colors: Vec<u32> = MomentKind::ALL.iter().map(|kind| kind.color().0).collect();
        colors.sort_unstable();
        colors.dedup();
        assert_eq!(colors.len(), MomentKind::ALL.len());
    }

    #[test]
    fn moment_fades_in_and_out() {
        let mut moment = Moment::new(MomentKind::Goal, "GOL · 63'").with_life(4.0);
        assert_eq!(moment.age, 0.0);
        assert!(moment.opacity() > 0.0, "se anuncia desde el primer cuadro");
        moment.tick(0.25);
        let visible = moment.opacity();
        assert!(visible > 0.0);
        moment.tick(3.0);
        assert!(moment.opacity() < visible, "se apaga con la edad");
        assert!(moment.alive());
        moment.tick(5.0);
        assert_eq!(moment.opacity(), 0.0);
        assert!(!moment.alive());
        // Valores raros: sin NaN.
        moment.tick(f32::NAN);
        moment.tick(-3.0);
        assert!(moment.opacity().is_finite());
    }

    #[test]
    fn moment_bar_draws_and_changes_with_age() {
        let moments = [
            Moment::new(MomentKind::Goal, "GOL · 63' J. Pérez"),
            Moment::new(MomentKind::Save, "ATAJADA · R. Gómez"),
            Moment::new(MomentKind::Foul, "FALTA · NORTE"),
        ];
        let mut fresh = Framebuffer::new(640, 360);
        draw_moment_bar(&mut fresh, &moments, 16, 64);
        assert!(fresh.pixels().iter().any(|pixel| *pixel != 0));
        let mut again = Framebuffer::new(640, 360);
        draw_moment_bar(&mut again, &moments, 16, 64);
        assert_eq!(fresh.pixels(), again.pixels(), "determinista");
        let mut aged = moments.clone();
        for moment in aged.iter_mut() {
            moment.tick(8.5);
        }
        let mut faded = Framebuffer::new(640, 360);
        draw_moment_bar(&mut faded, &aged, 16, 64);
        assert_ne!(faded.pixels(), fresh.pixels(), "la edad cambia el dibujo");
        // Framebuffer chico y posiciones raras: sin pánico.
        let mut tiny = Framebuffer::new(3, 3);
        draw_moment_bar(&mut tiny, &moments, -10, -10);
    }

    #[test]
    fn moment_banner_sweeps_and_handles_odd_progress() {
        let render = |progress: f32| {
            let mut fb = Framebuffer::new(640, 360);
            draw_moment_banner(&mut fb, MomentKind::Save, "ATAJADA · R. Gómez", progress);
            fb.pixels().to_vec()
        };
        assert_eq!(render(0.5), render(0.5), "determinista");
        assert_ne!(render(0.1), render(0.5), "el barrido entra");
        assert_eq!(render(f32::NAN), render(0.0));
        let mut tiny = Framebuffer::new(2, 2);
        draw_moment_banner(&mut tiny, MomentKind::Goal, "GOL", 1.0);
    }
}
