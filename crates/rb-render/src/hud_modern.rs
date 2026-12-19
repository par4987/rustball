//! HUD híbrido moderno del partido.
//!
//! Tres piezas que se dibujan sobre la cancha, encima de los jugadores:
//!
//! - **Cursor del jugador controlado**: triángulo del color del equipo sobre la
//!   cabeza con el nombre flotante en una placa.
//! - **Anillo direccional**: aro en el césped alrededor de los pies, flecha en
//!   la dirección de mirada y barra de potencia debajo del jugador.
//! - **Radar translúcido**: minimapa que deja ver la cancha de abajo, con
//!   triángulos para el local, círculos para el visitante y el balón amarillo
//!   con su estela.
//!
//! Todo es software puro y determinista: mismas entradas => mismos píxeles. Las
//! medidas salen de la escala proyectada por la cámara, así el HUD se adapta a
//! cualquier resolución y a la profundidad de cada jugador.

use std::f32::consts::TAU;

use rb_core::math::Vec2;

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::pitch::{radar_geometry, radar_point_oriented, Camera, Vec3};
use crate::text;

/// Contorno oscuro de las piezas del HUD.
const OUTLINE: Color = Color::rgb(10, 12, 16);
/// Fondo de la placa de nombre.
const PLATE_BG: Color = Color::rgb(8, 14, 22);
/// Fondo de la barra de potencia.
const POWER_BG: Color = Color::rgb(12, 18, 24);
/// Amarillo del balón en el radar.
pub const RADAR_BALL: Color = Color::rgb(250, 214, 60);
/// Color de la estela del balón.
const RADAR_TRAIL: Color = Color::rgb(246, 206, 88);

/// Marcador de un jugador controlado por un humano.
#[derive(Debug, Clone, PartialEq)]
pub struct CursorMarker {
    /// Posición en la cancha (metros).
    pub position: Vec2,
    /// Dirección hacia la que mira el jugador (para la flecha del anillo).
    pub facing: Vec2,
    /// Color del equipo: triángulo, aro y flecha.
    pub color: Color,
    /// Nombre que flota sobre el cursor.
    pub label: String,
    /// Dorsal, a la izquierda del nombre.
    pub number: u8,
    /// Potencia cargada 0..1; con 0 no se dibuja la barra.
    pub power: f32,
    /// Tarjetas del jugador: 0 sin tarjeta, 1 amarilla (riesgo de expulsión),
    /// 2 roja (o doble amarilla). Se dibuja al lado de la placa del nombre.
    pub card: u8,
}

impl CursorMarker {
    pub fn new(position: Vec2, color: Color, label: impl Into<String>) -> Self {
        Self {
            position,
            facing: Vec2::new(0.0, 1.0),
            color,
            label: label.into(),
            number: 0,
            power: 0.0,
            card: 0,
        }
    }

    pub fn with_facing(mut self, facing: Vec2) -> Self {
        self.facing = facing.normalized_or(Vec2::new(0.0, 1.0));
        self
    }

    pub fn with_number(mut self, number: u8) -> Self {
        self.number = number;
        self
    }

    /// Potencia cargada (0..1). Un valor no finito apaga la barra.
    pub fn with_power(mut self, power: f32) -> Self {
        self.power = if power.is_finite() {
            power.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// Tarjetas del jugador: 0 ninguna, 1 amarilla, 2 roja. Cualquier otro
    /// valor se satura en roja.
    pub fn with_card(mut self, card: u8) -> Self {
        self.card = card.min(2);
        self
    }
}

/// Unidad de escala del cursor para una escala proyectada dada.
///
/// Satura entre 2 y 9 píxeles: en un plano general el cursor se lee y en un
/// primer plano (pelota parada) no tapa la figura del jugador.
fn cursor_unit(scale: f32) -> i32 {
    if !scale.is_finite() {
        return 2;
    }
    ((scale * 0.5).round() as i32).clamp(2, 9)
}

/// Color de la barra de potencia: verde, amarillo y rojo con la carga.
pub fn power_color(power: f32) -> Color {
    let power = if power.is_finite() {
        power.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if power < 0.5 {
        Color::rgb(40, 190, 90).lerp(Color::rgb(240, 210, 60), power * 2.0)
    } else {
        Color::rgb(240, 210, 60).lerp(Color::rgb(235, 64, 48), (power - 0.5) * 2.0)
    }
}

/// Dibuja el cursor completo de un jugador controlado.
///
/// Si el jugador queda fuera de cámara no se dibuja nada. El tamaño de cada
/// pieza deriva de la escala proyectada, así que el cursor respeta el LOD de
/// la escena sin tabla de tamaños por resolución.
pub fn draw_player_cursor(fb: &mut Framebuffer, camera: &Camera, marker: &CursorMarker) {
    if !marker.position.is_finite() {
        return;
    }
    let vp = (fb.width() as u32, fb.height() as u32);
    let Some(ground) = camera.project(marker.position, vp) else {
        return;
    };
    if !ground.x.is_finite() || !ground.y.is_finite() {
        return;
    }
    let unit = cursor_unit(ground.scale);
    draw_direction_ring(fb, camera, marker, unit);
    if marker.power > 0.01 {
        draw_power_bar(fb, ground.x, ground.y, unit, marker.power);
    }

    // Cabeza del jugador: el cursor flota un poco por encima.
    let head = camera
        .project_point(
            Vec3::new(marker.position.x, marker.position.y, 1.85),
            vp,
        )
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .unwrap_or(ground);
    let cx = head.x.round() as i32;
    let cy = head.y.round() as i32 - unit - 1;
    draw_triangle_cursor(fb, cx, cy, unit, marker.color);
    draw_name_plate(fb, cx, cy - unit * 2, marker, unit);
}

/// Aro en el césped alrededor de los pies del jugador.
///
/// Se proyecta un círculo del mundo de 2.2 m de diámetro: en perspectiva se ve
/// como una elipse que acompaña la inclinación de la cancha. La flecha marca
/// hacia dónde mira el jugador.
fn draw_direction_ring(
    fb: &mut Framebuffer,
    camera: &Camera,
    marker: &CursorMarker,
    unit: i32,
) {
    let vp = (fb.width() as u32, fb.height() as u32);
    const SEGMENTS: usize = 28;
    const RADIUS: f32 = 1.15;
    let ring = marker.color.lerp(Color::WHITE, 0.25);
    let mut previous: Option<(i32, i32)> = None;
    for i in 0..=SEGMENTS {
        let angle = TAU * i as f32 / SEGMENTS as f32;
        let world = marker.position + Vec2::new(angle.cos(), angle.sin()) * RADIUS;
        match camera.project(world, vp) {
            Some(p) if p.x.is_finite() && p.y.is_finite() => {
                let point = (p.x.round() as i32, p.y.round() as i32);
                if let Some(prev) = previous {
                    // El aro se apaga en la mitad lejana: sugiere profundidad.
                    let alpha = 0.45 + 0.25 * (angle.sin() * 0.5 + 0.5);
                    fb.blend_line_aa(
                        prev.0 as f32,
                        prev.1 as f32,
                        point.0 as f32,
                        point.1 as f32,
                        ring,
                        alpha,
                    );
                }
                previous = Some(point);
            }
            _ => previous = None,
        }
    }

    // Flecha de dirección: del centro hacia donde mira el jugador.
    let dir = marker.facing.normalized_or(Vec2::new(0.0, 1.0));
    let base_world = marker.position + dir * 0.35;
    let tip_world = marker.position + dir * (RADIUS + 0.55);
    let side = Vec2::new(-dir.y, dir.x);
    let head_left = tip_world - dir * 0.45 + side * 0.30;
    let head_right = tip_world - dir * 0.45 - side * 0.30;
    let project = |point: Vec2| {
        camera
            .project(point, vp)
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .map(|p| (p.x.round() as i32, p.y.round() as i32))
    };
    if let (Some(base), Some(tip), Some(left), Some(right)) = (
        project(base_world),
        project(tip_world),
        project(head_left),
        project(head_right),
    ) {
        fb.blend_line(base.0, base.1, tip.0, tip.1, marker.color, 0.8);
        fb.blend_line(tip.0, tip.1, left.0, left.1, marker.color, 0.85);
        fb.blend_line(tip.0, tip.1, right.0, right.1, marker.color, 0.85);
        // Punta más brillante para leer la dirección de un vistazo.
        fb.fill_circle(
            tip.0,
            tip.1,
            (unit / 2).max(1),
            marker.color.lerp(Color::WHITE, 0.4),
        );
    }
}

/// Triángulo del cursor apuntando hacia abajo (a la cabeza del jugador).
fn draw_triangle_cursor(fb: &mut Framebuffer, cx: i32, cy: i32, unit: i32, color: Color) {
    let half = unit.max(2);
    let tip = (cx, cy + half * 2);
    let left = (cx - half, cy - half);
    let right = (cx + half, cy - half);
    // Contorno: un triángulo un píxel más grande detrás del relleno.
    fb.fill_polygon(
        &[
            (tip.0, tip.1 + 1),
            (left.0 - 1, left.1 - 1),
            (right.0 + 1, right.1 - 1),
        ],
        OUTLINE,
    );
    fb.fill_polygon(&[tip, left, right], color);
    // Brillo interior: el cursor se lee como un indicador con volumen.
    let inner = color.lerp(Color::WHITE, 0.45);
    fb.fill_polygon(
        &[
            (tip.0, tip.1 - half),
            (cx - half / 2, cy),
            (cx + half / 2, cy),
        ],
        inner,
    );
}

/// Placa flotante con dorsal y nombre del jugador.
fn draw_name_plate(fb: &mut Framebuffer, cx: i32, base_y: i32, marker: &CursorMarker, unit: i32) {
    let scale = (unit / 3).clamp(1, 2);
    let label = if marker.number > 0 {
        format!("{} {}", marker.number, marker.label.to_uppercase())
    } else {
        marker.label.to_uppercase()
    };
    let max_width = (fb.width() as i32 / 3).max(40);
    let label = text::truncate(&label, max_width, scale);
    if label.is_empty() {
        return;
    }
    let pad = unit.max(3);
    let text_w = text::text_width(&label, scale);
    let text_h = text::text_height(scale);
    // Tarjeta al costado derecho de la placa: amarilla = riesgo de expulsión.
    let card_w = if marker.card > 0 { (pad * 2).max(6) } else { 0 };
    let plate_w = text_w + pad * 3 + card_w;
    let plate_h = text_h + pad;
    let x = (cx - plate_w / 2).clamp(0, (fb.width() as i32 - plate_w).max(0));
    let y = (base_y - plate_h - unit / 2).max(0);
    fb.fill_rounded_rect(x + 1, y + 2, plate_w, plate_h, unit, OUTLINE);
    fb.fill_rounded_rect(x, y, plate_w, plate_h, unit, PLATE_BG);
    // Franja del color del equipo a la izquierda.
    fb.fill_rect(x, y, (unit).max(2), plate_h, marker.color);
    text::draw_text(
        fb,
        x + pad * 2,
        y + (plate_h - text_h) / 2,
        &label,
        Color::WHITE,
        scale,
    );
    if card_w > 0 {
        let card_h = (plate_h - pad).max(4);
        let card_x = x + plate_w - card_w - pad / 2;
        let card_y = y + (plate_h - card_h) / 2;
        let color = if marker.card >= 2 {
            Color::rgb(226, 58, 48)
        } else {
            Color::rgb(250, 210, 56)
        };
        fb.fill_rounded_rect(card_x, card_y, card_w, card_h, 2, color);
        fb.draw_rect(card_x, card_y, card_w, card_h, OUTLINE);
    }
}

/// Barra de potencia debajo del jugador.
fn draw_power_bar(fb: &mut Framebuffer, cx: f32, cy: f32, unit: i32, power: f32) {
    let power = if power.is_finite() {
        power.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let width = (unit * 14).clamp(28, 160);
    let height = (unit).max(3);
    let x = cx.round() as i32 - width / 2;
    let y = cy.round() as i32 + unit * 3;
    // Fondo con marco: se lee sobre cualquier césped.
    fb.fill_rounded_rect(x - 1, y - 1, width + 2, height + 2, height / 2, OUTLINE);
    fb.fill_rounded_rect(x, y, width, height, height / 2, POWER_BG);
    let fill = ((width - 2) as f32 * power).round() as i32;
    if fill > 0 {
        fb.fill_rounded_rect(
            x + 1,
            y + 1,
            fill,
            (height - 2).max(1),
            ((height - 2).max(1)) / 2,
            power_color(power),
        );
    }
    // Marcas cada 25%: la potencia se lee de un vistazo.
    for mark in 1..4 {
        let mx = x + 1 + ((width - 2) * mark) / 4;
        fb.blend_rect(mx, y + 1, 1, (height - 2).max(1), Color::BLACK, 0.45);
    }
}

/// Tipo de pase del marcador de destino.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassTargetKind {
    /// Pase raso/contextual.
    Ground,
    /// Pase filtrado al espacio.
    Through,
}

impl PassTargetKind {
    /// Color del marcador: cian para el pase raso, ámbar para el filtrado.
    pub fn color(self) -> Color {
        match self {
            PassTargetKind::Ground => Color::rgb(80, 220, 255),
            PassTargetKind::Through => Color::rgb(255, 200, 60),
        }
    }

    /// Etiqueta corta para el marcador.
    pub fn label(self) -> &'static str {
        match self {
            PassTargetKind::Ground => "pase",
            PassTargetKind::Through => "filtrado",
        }
    }
}

/// Marcador del compañero al que irá el pase del jugador controlado: anillo en
/// el césped (continuo para el pase raso, cortado para el filtrado) y dorsal.
#[derive(Debug, Clone, PartialEq)]
pub struct PassTargetMarker {
    /// Posición del receptor en la cancha (metros).
    pub position: Vec2,
    /// Dorsal del receptor.
    pub number: u8,
    /// Tipo de pase que llegaría.
    pub kind: PassTargetKind,
}

impl PassTargetMarker {
    pub fn new(position: Vec2, number: u8, kind: PassTargetKind) -> Self {
        Self {
            position,
            number,
            kind,
        }
    }
}

/// Dibuja el marcador de destino del pase sobre el compañero elegido.
///
/// Si el receptor queda fuera de cámara no se dibuja nada; el tamaño sale de la
/// escala proyectada, como el resto del HUD.
pub fn draw_pass_target_marker(
    fb: &mut Framebuffer,
    camera: &Camera,
    marker: &PassTargetMarker,
) {
    if !marker.position.is_finite() {
        return;
    }
    let vp = (fb.width() as u32, fb.height() as u32);
    let Some(ground) = camera.project(marker.position, vp) else {
        return;
    };
    if !ground.x.is_finite() || !ground.y.is_finite() {
        return;
    }
    let unit = cursor_unit(ground.scale);
    draw_pass_target_ring(fb, camera, marker, vp);

    // Dorsal junto al anillo, con contorno oscuro para leerse en el césped.
    let scale = (unit / 3).clamp(1, 2);
    let label = marker.number.to_string();
    let text_w = text::text_width(&label, scale);
    let text_h = text::text_height(scale);
    let x = ground.x.round() as i32 - text_w / 2;
    let y = ground.y.round() as i32 - unit * 2 - text_h;
    text::draw_text(fb, x + 1, y + 1, &label, OUTLINE, scale);
    text::draw_text(fb, x, y, &label, marker.kind.color(), scale);
}

/// Anillo en el césped alrededor del receptor. El pase filtrado usa un anillo
/// más grande y cortado, para distinguirlo de un vistazo del pase raso.
fn draw_pass_target_ring(
    fb: &mut Framebuffer,
    camera: &Camera,
    marker: &PassTargetMarker,
    vp: (u32, u32),
) {
    const SEGMENTS: usize = 28;
    let radius = match marker.kind {
        PassTargetKind::Ground => 1.15,
        PassTargetKind::Through => 1.5,
    };
    let color = marker.kind.color();
    let mut previous: Option<(i32, i32)> = None;
    for i in 0..=SEGMENTS {
        let angle = TAU * i as f32 / SEGMENTS as f32;
        let world = marker.position + Vec2::new(angle.cos(), angle.sin()) * radius;
        match camera.project(world, vp) {
            Some(p) if p.x.is_finite() && p.y.is_finite() => {
                let point = (p.x.round() as i32, p.y.round() as i32);
                if let Some(prev) = previous {
                    // Filtrado: anillo cortado (un segmento sí, uno no).
                    let visible = marker.kind == PassTargetKind::Ground || i % 2 == 0;
                    if visible {
                        fb.blend_line_aa(
                            prev.0 as f32,
                            prev.1 as f32,
                            point.0 as f32,
                            point.1 as f32,
                            color,
                            0.85,
                        );
                    }
                }
                previous = Some(point);
            }
            _ => previous = None,
        }
    }
}

/// Datos del radar moderno.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarModern<'a> {
    /// Posiciones del equipo local (se dibujan como triángulos).
    pub home: &'a [Vec2],
    /// Posiciones del equipo visitante (círculos).
    pub away: &'a [Vec2],
    /// Balón, si está en juego.
    pub ball: Option<Vec2>,
    /// Estela del balón, de la posición más vieja a la más nueva.
    pub trail: &'a [Vec2],
    /// Sentido de ataque del local: 1 = derecha, -1 = izquierda.
    pub attack_direction: i8,
    /// Color del local.
    pub home_color: Color,
    /// Color del visitante.
    pub away_color: Color,
    /// Cancha efectiva del partido: escala las marcas del radar igual que la
    /// simulación.
    pub pitch: rb_core::geometry::PitchGeometry,
}

impl<'a> RadarModern<'a> {
    pub fn new(home: &'a [Vec2], away: &'a [Vec2]) -> Self {
        Self {
            home,
            away,
            ball: None,
            trail: &[],
            attack_direction: 1,
            home_color: Color::rgb(90, 170, 240),
            away_color: Color::rgb(240, 120, 90),
            pitch: rb_core::geometry::PitchGeometry::STANDARD,
        }
    }

    pub fn with_ball(mut self, ball: Vec2) -> Self {
        self.ball = Some(ball);
        self
    }

    pub fn with_trail(mut self, trail: &'a [Vec2]) -> Self {
        self.trail = trail;
        self
    }

    pub fn with_attack_direction(mut self, direction: i8) -> Self {
        self.attack_direction = if direction < 0 { -1 } else { 1 };
        self
    }

    pub fn with_colors(mut self, home: Color, away: Color) -> Self {
        self.home_color = home;
        self.away_color = away;
        self
    }

    /// Dibuja las marcas sobre la cancha efectiva del partido.
    pub fn with_pitch(mut self, pitch: rb_core::geometry::PitchGeometry) -> Self {
        self.pitch = pitch;
        self
    }
}

/// Dibuja el radar translúcido: cancha en miniatura, formas por equipo y balón
/// con estela.
///
/// No pinta un panel opaco: mezcla tintes sobre lo que ya hay en el framebuffer,
/// así el césped del partido se sigue viendo por debajo.
pub fn draw_radar_modern(fb: &mut Framebuffer, rect: (i32, i32, i32, i32), radar: &RadarModern) {
    let (x, y, w, h) = rect;
    if w < 8 || h < 8 || x >= fb.width() as i32 || y >= fb.height() as i32 {
        return;
    }
    // Panel translúcido: tinte + borde, sin rellenar de opaco.
    fb.blend_rect(x, y, w, h, Color::rgb(4, 12, 8), 0.62);
    fb.blend_rect(x + 1, y + 1, w - 2, 1, Color::rgb(150, 190, 160), 0.30);
    fb.blend_rect(x + 1, y + h - 2, w - 2, 1, Color::rgb(8, 20, 12), 0.50);
    fb.blend_rect(x, y, 1, h, Color::rgb(120, 160, 130), 0.25);
    fb.blend_rect(x + w - 1, y, 1, h, Color::rgb(120, 160, 130), 0.25);

    let (ox, oy, pw, ph) = radar_geometry(rect);
    // Césped en miniatura con franjas de corte, todo mezclado.
    let stripes = 8;
    for i in 0..stripes {
        let sx = ox + i * pw / stripes;
        let ex = ox + (i + 1) * pw / stripes;
        let base = if i % 2 == 0 {
            Color::rgb(30, 78, 42)
        } else {
            Color::rgb(22, 62, 34)
        };
        fb.blend_rect(sx, oy, (ex - sx).max(1), ph, base, 0.30);
    }
    let line = Color::rgb(140, 185, 150);
    fb.blend_line_aa(
        ox as f32,
        oy as f32,
        (ox + pw) as f32,
        oy as f32,
        line,
        0.45,
    );
    fb.blend_line_aa(
        (ox + pw) as f32,
        oy as f32,
        (ox + pw) as f32,
        (oy + ph) as f32,
        line,
        0.45,
    );
    fb.blend_line_aa(
        (ox + pw) as f32,
        (oy + ph) as f32,
        ox as f32,
        (oy + ph) as f32,
        line,
        0.45,
    );
    fb.blend_line_aa(
        ox as f32,
        (oy + ph) as f32,
        ox as f32,
        oy as f32,
        line,
        0.45,
    );
    fb.blend_line_aa(
        (ox + pw / 2) as f32,
        oy as f32,
        (ox + pw / 2) as f32,
        (oy + ph) as f32,
        line,
        0.25,
    );
    let center_r =
        ((radar.pitch.center_circle_radius * pw as f32 / radar.pitch.length).round() as i32).max(1);
    fb.draw_circle_aa(ox + pw / 2, oy + ph / 2, center_r, line);

    // Sentido de ataque del local: chevron sobre la línea media.
    let dir: i32 = if radar.attack_direction < 0 { -1 } else { 1 };
    let ax = ox + pw / 2;
    let ay = oy + ph / 2 - ((ph as f32) * 0.16) as i32;
    let arm = ((w.min(h) as f32) * 0.03).round().max(2.0) as i32;
    let accent = Color::rgb(240, 210, 90);
    fb.blend_line_aa(
        (ax - dir * arm) as f32,
        (ay - arm) as f32,
        (ax + dir * arm) as f32,
        ay as f32,
        accent,
        0.8,
    );
    fb.blend_line_aa(
        (ax - dir * arm) as f32,
        (ay + arm) as f32,
        (ax + dir * arm) as f32,
        ay as f32,
        accent,
        0.8,
    );

    let dot = ((w.min(h) as f32) * 0.012).round().max(1.0) as i32;
    let tri = (dot + 1).max(2);

    // Estela primero: queda debajo del balón y de los jugadores.
    let mut previous: Option<(i32, i32)> = None;
    for (index, point) in radar.trail.iter().enumerate() {
        let (px, py) = radar_point_oriented(*point, rect, radar.pitch);
        if let Some(prev) = previous {
            let t = (index + 1) as f32 / radar.trail.len().max(1) as f32;
            fb.blend_line_aa(
                prev.0 as f32,
                prev.1 as f32,
                px as f32,
                py as f32,
                RADAR_TRAIL,
                0.10 + 0.40 * t,
            );
        }
        previous = Some((px, py));
    }

    // Local: triángulos apuntando hacia arriba.
    for player in radar.home {
        let (px, py) = radar_point_oriented(*player, rect, radar.pitch);
        let triangle = [(px, py - tri), (px - tri, py + tri), (px + tri, py + tri)];
        fb.fill_polygon(&triangle, radar.home_color);
        for i in 0..3 {
            let a = triangle[i];
            let b = triangle[(i + 1) % 3];
            fb.draw_line(a.0, a.1, b.0, b.1, OUTLINE);
        }
    }
    // Visitante: círculos.
    for player in radar.away {
        let (px, py) = radar_point_oriented(*player, rect, radar.pitch);
        fb.fill_circle_aa(px, py, dot, radar.away_color);
        fb.draw_circle_aa(px, py, dot, OUTLINE);
    }
    // Balón: amarillo con brillo y contorno.
    if let Some(ball) = radar.ball {
        let (bx, by) = radar_point_oriented(ball, rect, radar.pitch);
        fb.fill_circle_aa(bx, by, dot + 1, RADAR_BALL);
        fb.draw_circle_aa(bx, by, dot + 1, Color::rgb(64, 44, 0));
        fb.fill_circle_aa(bx - 1, by - 1, (dot / 2).max(1), Color::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::{PITCH_LENGTH, PITCH_WIDTH};

    const W: usize = 1280;
    const H: usize = 720;

    fn camera() -> Camera {
        Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5))
    }

    fn count_color(fb: &Framebuffer, color: Color) -> usize {
        fb.pixels().iter().filter(|pixel| **pixel == color.0).count()
    }

    fn marker() -> CursorMarker {
        CursorMarker::new(
            Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5),
            Color::rgb(200, 60, 60),
            "Riquelme",
        )
        .with_number(10)
        .with_facing(Vec2::new(1.0, 0.0))
        .with_power(0.65)
    }

    #[test]
    fn cursor_draws_triangle_ring_power_and_name() {
        let mut fb = Framebuffer::new(W, H);
        draw_player_cursor(&mut fb, &camera(), &marker());
        assert!(count_color(&fb, Color::rgb(200, 60, 60)) > 0);
        assert!(count_color(&fb, PLATE_BG) > 0);
        assert!(count_color(&fb, power_color(0.65)) > 0);
    }

    #[test]
    fn power_bar_grows_with_charge_and_hides_at_zero() {
        let measure = |power: f32| {
            let mut fb = Framebuffer::new(W, H);
            draw_player_cursor(&mut fb, &camera(), &marker().with_power(power));
            count_color(&fb, power_color(power))
        };
        assert_eq!(measure(0.0), 0, "sin carga no hay barra");
        assert!(measure(0.3) > 0);
        assert!(measure(1.0) > measure(0.3));
        // La barra pasa de verde a rojo con la carga.
        assert!(power_color(0.1).g() > power_color(0.9).g());
        assert!(power_color(0.1).r() < power_color(0.9).r());
    }

    #[test]
    fn booked_cursor_shows_the_card_badge() {
        let render = |card: u8| {
            let mut fb = Framebuffer::new(W, H);
            draw_player_cursor(&mut fb, &camera(), &marker().with_card(card));
            fb.pixels().to_vec()
        };
        let clean = render(0);
        let yellow = render(1);
        let red = render(2);
        assert_ne!(clean, yellow, "la amarilla tiene que cambiar el dibujo");
        assert_ne!(yellow, red, "la roja se distingue de la amarilla");
        let mut fb = Framebuffer::new(W, H);
        draw_player_cursor(&mut fb, &camera(), &marker().with_card(1));
        assert!(count_color(&fb, Color::rgb(250, 210, 56)) > 0);
        // El builder satura en roja.
        assert_eq!(marker().with_card(9).card, 2);
    }

    #[test]
    fn cursor_is_deterministic_and_culled_offscreen() {
        let render = || {
            let mut fb = Framebuffer::new(W, H);
            draw_player_cursor(&mut fb, &camera(), &marker());
            fb.pixels().to_vec()
        };
        assert_eq!(render(), render());
        // Fuera de cámara (detrás del ojo) no se dibuja ni entra en pánico.
        let behind = CursorMarker::new(Vec2::new(-500.0, -500.0), Color::RED, "x");
        let mut fb = Framebuffer::new(W, H);
        draw_player_cursor(&mut fb, &camera(), &behind);
        assert!(fb.pixels().iter().all(|pixel| *pixel == 0));
        // Marcador con datos raros: no propaga NaN al dibujo.
        let weird = CursorMarker {
            position: Vec2::new(f32::NAN, 0.0),
            facing: Vec2::new(f32::NAN, f32::NAN),
            power: f32::NAN,
            ..marker()
        };
        draw_player_cursor(&mut fb, &camera(), &weird);
    }

    #[test]
    fn tiny_framebuffers_do_not_panic() {
        for (w, h) in [(1, 1), (3, 5), (16, 9), (64, 36), (320, 180)] {
            let mut fb = Framebuffer::new(w, h);
            draw_player_cursor(&mut fb, &camera(), &marker());
            let rect = (0, 0, w as i32, h as i32);
            draw_radar_modern(&mut fb, rect, &RadarModern::new(&[], &[]));
        }
    }

    #[test]
    fn cursor_scale_is_a_bounded_monotonic_lod() {
        // El cursor crece con la escala proyectada pero satura: ni invisible en
        // un plano general ni gigante en un primer plano.
        assert_eq!(cursor_unit(0.0), 2);
        assert_eq!(cursor_unit(f32::NAN), 2);
        assert_eq!(cursor_unit(1.0e6), 9);
        let mut previous = 0;
        for scale in [0.0, 1.0, 4.0, 8.0, 12.0, 20.0, 1.0e6] {
            let unit = cursor_unit(scale);
            assert!(unit >= previous, "no monótono en escala {scale}");
            assert!((2..=9).contains(&unit));
            previous = unit;
        }
    }

    #[test]
    fn pass_target_marker_ring_distinguishes_ground_and_through() {
        let center = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
        let render = |kind: PassTargetKind| {
            let mut fb = Framebuffer::new(W, H);
            draw_pass_target_marker(
                &mut fb,
                &camera(),
                &PassTargetMarker::new(center, 7, kind),
            );
            fb.pixels().to_vec()
        };
        let ground = render(PassTargetKind::Ground);
        let through = render(PassTargetKind::Through);
        assert!(ground.iter().any(|pixel| *pixel != 0), "el anillo raso no pinta");
        assert!(through.iter().any(|pixel| *pixel != 0), "el anillo filtrado no pinta");
        assert_ne!(ground, through, "raso y filtrado deben verse distintos");
        assert_ne!(
            PassTargetKind::Ground.color(),
            PassTargetKind::Through.color()
        );
    }

    #[test]
    fn pass_target_marker_is_deterministic_and_culled() {
        let center = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
        let render = || {
            let mut fb = Framebuffer::new(W, H);
            draw_pass_target_marker(
                &mut fb,
                &camera(),
                &PassTargetMarker::new(center, 9, PassTargetKind::Through),
            );
            fb.pixels().to_vec()
        };
        assert_eq!(render(), render());
        // Detrás del ojo no se dibuja ni entra en pánico.
        let mut fb = Framebuffer::new(W, H);
        draw_pass_target_marker(
            &mut fb,
            &camera(),
            &PassTargetMarker::new(Vec2::new(-500.0, -500.0), 9, PassTargetKind::Ground),
        );
        assert!(fb.pixels().iter().all(|pixel| *pixel == 0));
        // Datos raros: no propaga NaN.
        draw_pass_target_marker(
            &mut fb,
            &camera(),
            &PassTargetMarker::new(Vec2::new(f32::NAN, 0.0), 1, PassTargetKind::Ground),
        );
        // Framebuffer mínimo: tampoco rompe.
        let mut tiny = Framebuffer::new(3, 5);
        draw_pass_target_marker(
            &mut tiny,
            &camera(),
            &PassTargetMarker::new(center, 1, PassTargetKind::Ground),
        );
    }

    #[test]
    fn radar_uses_a_shape_per_team() {
        let mut fb = Framebuffer::new(W, H);
        fb.clear(Color::BLACK);
        let center = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
        let home = [center + Vec2::new(-15.0, -8.0), center + Vec2::new(-8.0, 10.0)];
        let away = [center + Vec2::new(12.0, -6.0), center + Vec2::new(20.0, 9.0)];
        let radar = RadarModern::new(&home, &away)
            .with_colors(Color::rgb(80, 160, 240), Color::rgb(240, 110, 80));
        draw_radar_modern(&mut fb, (40, 40, 320, 200), &radar);
        assert!(count_color(&fb, Color::rgb(80, 160, 240)) > 0, "faltan triángulos locales");
        assert!(count_color(&fb, Color::rgb(240, 110, 80)) > 0, "faltan círculos visitantes");
    }

    #[test]
    fn radar_ball_is_yellow_and_trail_paints() {
        let mut fb = Framebuffer::new(W, H);
        fb.clear(Color::BLACK);
        let ball = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
        let trail = [
            ball + Vec2::new(-12.0, 4.0),
            ball + Vec2::new(-6.0, 2.0),
            ball,
        ];
        draw_radar_modern(
            &mut fb,
            (40, 40, 320, 200),
            &RadarModern::new(&[], &[])
                .with_ball(ball)
                .with_trail(&trail),
        );
        assert!(count_color(&fb, RADAR_BALL) > 0, "el balón no es amarillo");
        let with_trail = fb.pixels().to_vec();
        let mut without = Framebuffer::new(W, H);
        without.clear(Color::BLACK);
        draw_radar_modern(
            &mut without,
            (40, 40, 320, 200),
            &RadarModern::new(&[], &[]).with_ball(ball),
        );
        assert_ne!(with_trail, without.pixels(), "la estela no pinta nada");
    }

    #[test]
    fn radar_is_translucent_not_opaque() {
        // Sobre fondo blanco, el panel mezcla: ni queda blanco ni negro puro.
        let mut fb = Framebuffer::new(W, H);
        fb.clear(Color::WHITE);
        draw_radar_modern(&mut fb, (40, 40, 320, 200), &RadarModern::new(&[], &[]));
        let inside = fb.get_pixel(200, 140).unwrap();
        assert_ne!(inside, Color::WHITE, "el panel no mezcla nada");
        assert_ne!(inside, Color::BLACK, "el panel es opaco");
        assert!(
            inside.r() > 0 && inside.r() < 255,
            "el blend no dio un tono intermedio: {inside:?}"
        );
    }

    #[test]
    fn radar_is_deterministic_and_bounded() {
        let render = || {
            let mut fb = Framebuffer::new(W, H);
            fb.clear(Color::rgb(20, 60, 30));
            let home = [Vec2::new(30.0, 20.0)];
            let away = [Vec2::new(70.0, 40.0)];
            draw_radar_modern(
                &mut fb,
                (10, 10, 200, 130),
                &RadarModern::new(&home, &away)
                    .with_ball(Vec2::new(50.0, 34.0))
                    .with_trail(&[Vec2::new(48.0, 33.0)]),
            );
            fb.pixels().to_vec()
        };
        assert_eq!(render(), render());
        // Un rectángulo degenerado no dibuja ni rompe.
        let mut fb = Framebuffer::new(64, 36);
        draw_radar_modern(&mut fb, (0, 0, 0, 0), &RadarModern::new(&[], &[]));
    }

    /// Costo del HUD moderno, a demanda: `cargo test -p rb-render --offline
    /// hud_modern_cost_report -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn hud_modern_cost_report() {
        let mut fb = Framebuffer::new(1280, 720);
        let camera = camera();
        let marker = marker();
        let home: Vec<Vec2> = (0..11)
            .map(|i| Vec2::new(10.0 + i as f32 * 8.0, 15.0 + (i % 5) as f32 * 9.0))
            .collect();
        let away: Vec<Vec2> = (0..11)
            .map(|i| Vec2::new(12.0 + i as f32 * 8.0, 20.0 + (i % 5) as f32 * 8.0))
            .collect();
        let trail: Vec<Vec2> = (0..8)
            .map(|i| Vec2::new(40.0 + i as f32, 30.0 + i as f32 * 0.4))
            .collect();
        let radar = RadarModern::new(&home, &away)
            .with_ball(Vec2::new(52.5, 34.0))
            .with_trail(&trail);
        let frames = 300;
        fn measure(frames: u32, mut run: impl FnMut()) -> f64 {
            for _ in 0..5 {
                run();
            }
            let start = std::time::Instant::now();
            for _ in 0..frames {
                run();
            }
            start.elapsed().as_secs_f64() * 1e6 / f64::from(frames)
        }
        let cursor = measure(frames, || {
            draw_player_cursor(&mut fb, &camera, &marker);
        });
        let radar_cost = measure(frames, || {
            draw_radar_modern(&mut fb, (620, 500, 300, 195), &radar);
        });
        println!("HUD moderno · cursor: {cursor:.2} µs");
        println!("HUD moderno · radar:  {radar_cost:.2} µs");
    }
}
