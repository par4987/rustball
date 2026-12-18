//! Sprites del partido: figura de jugador orientada y balón con parches que
//! giran con el movimiento.
//!
//! Se dibujan en espacio de pantalla, una vez proyectada la posición del mundo.
//! La orientación del jugador lleva `facing` del plano del césped al plano de
//! pantalla: la cámara de transmisión mira desde `y` negativa hacia `y`
//! positiva, así que el eje `y` del mundo se invierte en pantalla (arriba =
//! lejos de la cámara). Es una aproximación suficiente para leer la dirección
//! en una vista cenital/perspectiva.
//!
//! Todas las medidas derivan del radio proyectado del sprite, así la figura
//! escala con la profundidad sin tablas ni assets externos.

use rb_core::math::Vec2;

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::fx::contact_shadow_opacity;
use crate::pitch::{contrast_color, PlayerSprite, SHADOW};
use crate::text;

/// Contorno oscuro común a jugadores y balón.
const OUTLINE: Color = Color::rgb(18, 18, 20);
/// Color del pelo.
const HAIR: Color = Color::rgb(44, 30, 22);
/// Color de los botines.
const BOOT: Color = Color::rgb(20, 20, 22);
/// Color de los parches del balón.
const BALL_PATCH: Color = Color::rgb(52, 52, 58);
/// Brillo del balón (la luz no gira con el balón).
const BALL_HIGHLIGHT: Color = Color::rgb(246, 246, 246);
/// Costura entre paneles del balón.
const BALL_SEAM: Color = Color::rgb(118, 118, 126);
/// Cara del balón en penumbra (el casco opuesto a la luz).
const BALL_SHADE: Color = Color::rgb(156, 156, 164);

/// Vértices de un pentágono regular sobre la circunferencia unitaria,
/// empezando en el ángulo 0. Se rotan con una sola multiplicación por parche.
const PENTAGON: [Vec2; 5] = [
    Vec2::new(1.0, 0.0),
    Vec2::new(0.309_017, 0.951_057),
    Vec2::new(-0.809_017, 0.587_785),
    Vec2::new(-0.809_017, -0.587_785),
    Vec2::new(0.309_017, -0.951_057),
];

/// Redondea un punto flotante de pantalla a píxeles.
fn px(point: Vec2) -> (i32, i32) {
    (point.x.round() as i32, point.y.round() as i32)
}

/// Acota a `0..1`; un valor no finito cae a 0 (nunca propaga NaN al dibujo).
fn unit_value(value: f32) -> f32 {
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

/// Dirección de `facing` (mundo) en espacio de pantalla.
///
/// La cámara mira desde `y` negativa, así que el eje `y` del mundo se invierte:
/// un jugador que mira hacia la banda lejana (`y` positiva) se dibuja mirando
/// hacia arriba de la pantalla.
fn screen_facing(facing: Vec2) -> Vec2 {
    Vec2::new(facing.x, -facing.y).normalized_or(Vec2::new(0.0, -1.0))
}

/// Radio de sprite a partir de la escala proyectada por la cámara.
///
/// En vez de recortar en seco entre un mínimo y un máximo, satura con `tanh`:
/// el tamaño crece casi lineal en distancias medias y se aplana suavemente en
/// los extremos. Así no hay saltos de tamaño al cruzar un umbral y los sprites
/// lejanos dejan de quedar todos del mismo tamaño.
pub(crate) fn sprite_radius(projected_scale: f32, base: f32, min: f32, max: f32) -> i32 {
    let scale = if projected_scale.is_finite() {
        projected_scale.max(0.0)
    } else {
        0.0
    };
    let min = min.max(0.0);
    let max = max.max(min + 1e-3);
    let raw = (base * scale).max(0.0);
    let t = ((raw - min) / (max - min)).max(0.0);
    (min + (max - min) * t.tanh()).round() as i32
}

/// Sombra de contacto suave de una figura sobre el césped.
///
/// Seis capas concéntricas de baja opacidad (penumbra ancha → núcleo oscuro)
/// achatadas por la perspectiva. Cuanto más alto está el objeto (`lift` 0..1),
/// más ancha, larga y tenue queda la sombra: es la diferencia entre un jugador
/// apoyado y uno en el aire. La sombra se corre en la dirección opuesta a la luz
/// del estadio, que llega desde la tribuna (arriba y al frente).
pub(crate) fn draw_contact_shadow(fb: &mut Framebuffer, cx: i32, cy: i32, radius: i32, lift: f32) {
    draw_contact_shadow_with(fb, cx, cy, radius, lift, 1.0);
}

/// Igual que [`draw_contact_shadow`] pero escalando la opacidad final.
///
/// El balón lo usa para que la sombra se aclare de forma inversa a su altura
/// real en metros: [`contact_shadow_opacity`].
pub(crate) fn draw_contact_shadow_with(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    lift: f32,
    opacity: f32,
) {
    let lift = if lift.is_finite() {
        lift.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let opacity = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let core = radius.max(1);
    let spread = 1.0 + lift * 0.6;
    let fade = 1.0 - lift * 0.42;
    // Dirección de fuga de la sombra en pantalla (el mundo +y es hacia arriba).
    let dir = Vec2::new(0.35, -0.5).normalized_or(Vec2::new(0.0, -1.0));
    let reach = core as f32 * (0.18 + lift * 0.85);
    // De la capa más ancha y tenue a la más chica y oscura: el perfil se parece
    // a una gaussiana, así el borde no se ve como un óvalo recortado.
    for (factor, alpha) in [
        (2.4f32, 0.045f32),
        (1.9, 0.06),
        (1.45, 0.085),
        (1.05, 0.12),
        (0.72, 0.17),
        (0.42, 0.22),
    ] {
        let rx = ((core as f32 * factor * spread).round() as i32).max(1);
        let ry = ((rx as f32 * 0.42).round() as i32).max(1);
        let ox = (dir.x * reach * (1.0 + factor * 0.2)).round() as i32;
        let oy = (dir.y * reach * (1.0 + factor * 0.2)).round() as i32;
        fb.blend_ellipse(
            cx + core / 2 + ox,
            cy + core / 2 + oy,
            rx,
            ry,
            SHADOW,
            alpha * fade * opacity,
        );
    }
}

/// Dibuja un jugador como figura orientada: sombra, piernas animadas, torso,
/// brazos, cabeza con tono de piel y dorsal.
///
/// `radius` es el radio proyectado en píxeles; todas las proporciones salen de
/// él. La función es pura respecto del framebuffer: sólo escribe píxeles.
pub(crate) fn draw_player(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    player: &PlayerSprite,
) {
    draw_figure(fb, cx, cy, radius, player, FigureKit::player(player.kit));
}

/// Dibuja un árbitro con la misma figura humanoide que un jugador, pero con
/// indumentaria propia: camiseta contrastante, short y medias negros y sin
/// dorsal. La orientación y la zancada salen del [`PlayerSprite`] recibido.
pub(crate) fn draw_referee(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    referee: &PlayerSprite,
) {
    draw_figure(fb, cx, cy, radius, referee, FigureKit::referee(referee.kit));
}

/// Prendas de la figura: cada una con su color y si lleva dorsal.
#[derive(Debug, Clone, Copy)]
struct FigureKit {
    shirt: Color,
    shorts: Color,
    socks: Color,
    collar: Color,
    boot: Color,
    number: bool,
}

impl FigureKit {
    /// Kit de jugador: short, medias y cuello derivan del color de camiseta.
    fn player(kit: Color) -> Self {
        Self {
            shirt: kit,
            shorts: kit.shade(0.58),
            socks: kit.shade(1.05),
            collar: kit.shade(1.28),
            boot: BOOT,
            number: true,
        }
    }

    /// Kit de árbitro: camiseta a elección, resto negro reglamentario.
    fn referee(shirt: Color) -> Self {
        Self {
            shirt,
            shorts: Color::rgb(24, 24, 28),
            socks: Color::rgb(26, 26, 30),
            collar: Color::rgb(16, 16, 18),
            boot: BOOT,
            number: false,
        }
    }
}

/// Cuerpo común de la figura: las proporciones salen del radio y la paleta de
/// prendas decide los colores (jugador o árbitro).
fn draw_figure(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    player: &PlayerSprite,
    kit: FigureKit,
) {
    let radius = radius.max(1);
    let r = radius as f32;
    // Ejes de pantalla: `up` siempre mira arriba (el cuerpo es vertical aunque
    // el jugador mire hacia la cámara) y `facing` es hacia dónde mira.
    let up = Vec2::new(0.0, -1.0);
    let facing = screen_facing(player.facing);
    let side = facing.perp();

    // Sombra de contacto: se difumina y se agranda cuando el jugador salta.
    let lift = unit_value(player.lift);
    draw_contact_shadow(fb, cx, cy, radius, lift);

    let dive = signed_unit(player.dive);
    let lean = signed_unit(player.lean) * (r * 0.35);
    let arm_raise = unit_value(player.arm_raise);
    let stride = unit_value(player.stride);
    let step = r * 0.45 * stride;
    let kick = unit_value(player.kick);

    // Punto de apoyo: los pies quedan en el suelo (el salto sube la figura).
    let ground = Vec2::new(cx as f32, cy as f32 - r * lift * 1.2);
    // La estirada corre la figura de costado.
    let center = ground + side * (dive * r * 0.85);
    let hip = Vec2::new(center.x + lean * 0.25, center.y - r * 0.52);
    let shoulder = Vec2::new(center.x + lean, hip.y - r * 0.52);
    let torso_center = Vec2::new((hip.x + shoulder.x) * 0.5, (hip.y + shoulder.y) * 0.5);

    let shoulders = r * 0.78;
    let leg_lateral = r * 0.22;
    let limb_thickness = ((r / 6.0).round() as i32).max(1);
    let boot_radius = ((r * 0.13).round() as i32).max(1);

    // Piernas: una adelante y otra atrás según la zancada, con botín oscuro.
    // En una estirada, ambas piernas se extienden hacia el lado del salto.
    for sign in [-1.0f32, 1.0] {
        let hip_point = hip + side * (leg_lateral * sign);
        let foot = if dive.abs() > 0.05 {
            ground
                + side * (dive.signum() * r * (0.55 + dive.abs() * 0.65))
                + side * (leg_lateral * sign * 0.4)
        } else if sign > 0.0 && kick > 0.05 {
            // Pierna de remate: se estira hacia adelante.
            ground + facing * (r * (0.30 + kick * 0.75)) + side * (leg_lateral * 0.3)
        } else {
            ground + side * (leg_lateral * sign) - facing * (step * sign * 0.8)
        };
        let (hx, hy) = px(hip_point);
        let (fx, fy) = px(foot);
        // Rodilla: adelantada sobre la recta cadera-pie (la pierna se dobla).
        let knee = hip_point + (foot - hip_point) * 0.52 + facing * (r * 0.07);
        let (kx, ky) = px(knee);
        // Muslo: short encima, piel debajo.
        fb.draw_line_thick(hx, hy, kx, ky, limb_thickness, player.skin.shade(0.88));
        fb.draw_line_thick(
            hx,
            hy,
            (hx + kx) / 2,
            (hy + ky) / 2,
            limb_thickness,
            kit.shorts,
        );
        // Canilla, media del kit con banda clara y botín.
        let sock_top = knee + (foot - knee) * 0.35;
        let (sx, sy) = px(sock_top);
        fb.draw_line_thick(kx, ky, sx, sy, limb_thickness, player.skin.shade(0.95));
        fb.draw_line_thick(sx, sy, fx, fy, limb_thickness, kit.socks);
        // Sombra de contacto bajo el botín: se apaga cuando el pie se levanta.
        let boot_shadow = (1.0 - lift * 0.8).clamp(0.0, 1.0);
        if boot_shadow > 0.05 {
            fb.blend_ellipse(
                fx,
                fy + boot_radius,
                boot_radius * 2 + 1,
                boot_radius.max(1),
                SHADOW,
                0.20 * boot_shadow,
            );
        }
        fb.fill_circle(fx, fy, boot_radius, kit.boot);
        fb.fill_circle(fx, fy, (boot_radius / 2).max(1), kit.boot.shade(1.6));
    }

    // Torso: camiseta trapezoidal, hombros arriba y cadera abajo.
    let top = shoulder + up * (r * 0.06);
    let bottom = hip + up * (r * 0.04);
    let torso = [
        px(top + side * (shoulders * 0.86)),
        px(top - side * (shoulders * 0.86)),
        px(bottom - side * (shoulders * 0.55)),
        px(bottom + side * (shoulders * 0.55)),
    ];
    fb.fill_polygon(&torso, kit.shirt);
    for i in 0..torso.len() {
        let a = torso[i];
        let b = torso[(i + 1) % torso.len()];
        fb.draw_line(a.0, a.1, b.0, b.1, OUTLINE);
    }

    // Detalles del kit: short, hombreras, cuello y franja lateral.
    let (hip_x, hip_y) = px(hip + up * (r * 0.05));
    fb.fill_circle(hip_x, hip_y, ((r * 0.36).round() as i32).max(1), kit.shorts);
    for sign in [-1.0f32, 1.0] {
        let (sx, sy) = px(top + side * (shoulders * 0.78 * sign));
        fb.fill_circle(
            sx,
            sy,
            ((r * 0.18).round() as i32).max(1),
            kit.shirt.shade(1.12),
        );
    }
    let collar = px(top);
    fb.draw_line(
        collar.0,
        collar.1,
        px(torso_center).0,
        px(torso_center).1,
        kit.collar,
    );
    let (stripe_a, stripe_b) = (
        px(top + side * (shoulders * 0.45)),
        px(bottom + side * (shoulders * 0.3)),
    );
    fb.blend_line(
        stripe_a.0,
        stripe_a.1,
        stripe_b.0,
        stripe_b.1,
        kit.shirt.shade(1.35),
        0.55,
    );

    // Brazos: cuelgan del hombro y se balancean al contrario que las piernas.
    // La manga cubre el hombro y el resto es piel. Con `arm_raise` suben por
    // encima de la cabeza (festejo).
    let hand_radius = ((r * 0.12).round() as i32).max(1);
    for sign in [-1.0f32, 1.0] {
        let shoulder_point = top + side * (shoulders * 0.80 * sign);
        // Los brazos cuelgan hacia abajo (en pantalla, `-up`) y se balancean
        // al contrario que la pierna del mismo lado.
        let rest = shoulder_point - up * (r * 0.46) - facing * (step * 0.5 * sign)
            + side * (r * 0.10 * sign);
        // Manos arriba: por encima de la cabeza y abiertas hacia los costados.
        let raised = shoulder_point + up * (r * 0.55) + side * (r * 0.22 * sign);
        let hand = rest.lerp(raised, arm_raise);
        let elbow = shoulder_point + (hand - shoulder_point) * 0.5 + facing * (r * 0.05);
        let (sx, sy) = px(shoulder_point);
        let (ex, ey) = px(elbow);
        let (hx, hy) = px(hand);
        // Manga corta sobre el hombro.
        fb.draw_line_thick(sx, sy, ex, ey, limb_thickness, kit.shirt.shade(1.06));
        fb.draw_line_thick(ex, ey, hx, hy, limb_thickness, player.skin.shade(0.98));
        fb.fill_circle(hx, hy, hand_radius, player.skin);
    }

    // Cabeza: círculo de piel con pelo arriba y atrás. La inclinación por giro
    // arrastra la cabeza más que el torso.
    let head_radius = ((r * 0.27).round() as i32).max(1);
    let head_center = shoulder + up * (r * 0.40) + side * (lean * 0.3);
    let (head_x, head_y) = px(head_center);
    if head_radius >= 3 {
        let hair_center =
            px(head_center + up * (head_radius as f32 * 0.20)
                - facing * (head_radius as f32 * 0.35));
        fb.fill_circle(hair_center.0, hair_center.1, head_radius, HAIR);
    }
    fb.fill_circle(head_x, head_y, head_radius, player.skin);
    if head_radius >= 3 {
        // Gorro de pelo: sólo la franja superior de la cabeza.
        fb.fill_circle(
            head_x,
            head_y - head_radius + (head_radius / 2).max(1),
            (head_radius as f32 * 0.85) as i32,
            HAIR,
        );
    }
    if head_radius >= 2 {
        fb.draw_circle(head_x, head_y, head_radius, OUTLINE);
    }

    // Dorsal sobre el torso, con el color que contrasta con el kit. Sólo se
    // dibuja si entra en el ancho de los hombros: en sprites chicos el número
    // taparía toda la camiseta (y se saldría de la figura).
    if kit.number {
        let label = player.number.to_string();
        let scale = ((r / 9.0).round() as i32).clamp(1, 2);
        let text_w = text::text_width(&label, scale);
        let text_h = text::text_height(scale);
        if (text_w as f32) <= shoulders * 1.5 && radius >= 4 {
            let (tx, ty) = px(torso_center + up * (r * 0.05));
            text::draw_text(
                fb,
                tx - text_w / 2,
                ty - text_h / 2,
                &label,
                contrast_color(kit.shirt),
                scale,
            );
        }
    }
}

/// Disco relleno recortado a otro disco: los parches del balón no deben salir
/// de su silueta.
fn fill_clipped_circle(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    clip: (i32, i32, i32),
    color: Color,
) {
    let (clip_x, clip_y, clip_radius) = clip;
    let radius_sq = radius * radius;
    let clip_sq = clip_radius * clip_radius;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > radius_sq {
                continue;
            }
            let x = cx + dx;
            let y = cy + dy;
            let ox = x - clip_x;
            let oy = y - clip_y;
            if ox * ox + oy * oy <= clip_sq {
                fb.put_pixel(x, y, color);
            }
        }
    }
}

/// Igual que [`fill_clipped_circle`] pero mezclando: se usa para el sombreado
/// esférico del balón, que debe quedar dentro de su silueta.
fn blend_clipped_circle(
    fb: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    clip: (i32, i32, i32),
    color: Color,
    alpha: f32,
) {
    let (clip_x, clip_y, clip_radius) = clip;
    let radius_sq = radius * radius;
    let clip_sq = clip_radius * clip_radius;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > radius_sq {
                continue;
            }
            let x = cx + dx;
            let y = cy + dy;
            let ox = x - clip_x;
            let oy = y - clip_y;
            if ox * ox + oy * oy <= clip_sq {
                fb.blend_pixel(x, y, color, alpha);
            }
        }
    }
}

/// Dibuja el balón con su sombra en el césped y su patrón de parches girando.
///
/// `ball_y` es la altura en pantalla del centro del balón (ya descontado el
/// salto por `height`) y `ground_y` la proyección del punto en el césped, donde
/// cae la sombra. `rotation` va en radianes.
pub(crate) fn draw_ball(
    fb: &mut Framebuffer,
    cx: i32,
    ball_y: i32,
    ground_y: i32,
    radius: i32,
    rotation: f32,
    height: f32,
) {
    let radius = radius.max(1);

    // Sombra de contacto: se separa y se difumina si el balón está en el aire,
    // con opacidad inversa a la altura real (metros), no a la distancia en
    // píxeles: a 2 m de altura la sombra ya es apenas una mancha.
    let lift = ((ground_y - ball_y) as f32 / (radius.max(1) as f32 * 3.0)).clamp(0.0, 1.0);
    draw_contact_shadow_with(
        fb,
        cx,
        ground_y,
        radius,
        lift,
        contact_shadow_opacity(height),
    );

    fb.fill_circle_aa(cx, ball_y, radius, Color::WHITE);

    // Parches: pentágono que gira con el balón. Se rota el patrón unitario una
    // sola vez por parche, sin trigonometría dentro del bucle.
    let r = radius as f32;
    let (sin_r, cos_r) = rotation.sin_cos();
    let orbit = r * 0.54;
    let patch_radius = ((r * 0.24).round() as i32).max(1);

    // Sombreado esférico (LOD alto): dos cascos de penumbra del lado opuesto a
    // la luz. A radios chicos no se dibuja: serían un píxel gris sobre dos.
    if radius >= 7 {
        blend_clipped_circle(
            fb,
            cx + radius / 2,
            ball_y + radius / 2,
            radius + 1,
            (cx, ball_y, radius),
            BALL_SHADE,
            0.16,
        );
        blend_clipped_circle(
            fb,
            cx + radius / 3,
            ball_y + radius / 3,
            radius,
            (cx, ball_y, radius),
            BALL_SHADE,
            0.10,
        );
    }

    // LOD de parches: a radios chicos cinco manchas taparían todo el blanco; de
    // lejos alcanza con una o dos. A partir de 5 se ve el pentágono completo.
    let patch_count = if radius >= 5 {
        PENTAGON.len()
    } else if radius >= 3 {
        2
    } else {
        1
    };
    let mut centers = [(0i32, 0i32); 5];
    for (index, corner) in PENTAGON.iter().take(patch_count).enumerate() {
        let rotated = Vec2::new(
            corner.x * cos_r - corner.y * sin_r,
            corner.x * sin_r + corner.y * cos_r,
        );
        let patch_x = cx + (rotated.x * orbit).round() as i32;
        let patch_y = ball_y + (rotated.y * orbit).round() as i32;
        centers[index] = (patch_x, patch_y);
        fill_clipped_circle(
            fb,
            patch_x,
            patch_y,
            patch_radius,
            (cx, ball_y, radius),
            BALL_PATCH,
        );
    }

    // Detalle fino (LOD máximo): costuras entre paneles y paneles secundarios
    // más claros en los huecos. Sólo se paga en primeros planos.
    if radius >= 8 {
        for i in 0..patch_count {
            let next = (i + 1) % patch_count;
            fb.blend_line_aa(
                centers[i].0 as f32,
                centers[i].1 as f32,
                centers[next].0 as f32,
                centers[next].1 as f32,
                BALL_SEAM,
                0.35,
            );
        }
        for i in 0..patch_count {
            let corner = PENTAGON[i];
            let next = PENTAGON[(i + 1) % PENTAGON.len()];
            let mid =
                Vec2::new(corner.x + next.x, corner.y + next.y).normalized_or(Vec2::new(0.0, 1.0));
            let rotated = Vec2::new(mid.x * cos_r - mid.y * sin_r, mid.x * sin_r + mid.y * cos_r);
            let panel_x = cx + (rotated.x * orbit * 1.12).round() as i32;
            let panel_y = ball_y + (rotated.y * orbit * 1.12).round() as i32;
            fill_clipped_circle(
                fb,
                panel_x,
                panel_y,
                (patch_radius * 3 / 5).max(1),
                (cx, ball_y, radius),
                BALL_PATCH.shade(1.55),
            );
        }
    }

    // Brillo fijo y contorno: la luz no gira con el balón.
    if radius >= 4 {
        fb.fill_circle_aa(
            cx - radius / 3,
            ball_y - radius / 3,
            (radius / 4).max(1),
            BALL_HIGHLIGHT,
        );
    }
    if radius >= 2 {
        fb.draw_circle_aa(cx, ball_y, radius, OUTLINE);
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;
    use crate::pitch::{self, BallSprite, Camera, Vec3, PITCH_LENGTH};

    const W: usize = 640;
    const H: usize = 360;

    /// Cámara cercana: sprites grandes para poder comparar detalles.
    fn close_camera() -> Camera {
        Camera::new(
            Vec3::new(PITCH_LENGTH * 0.5, 20.0, 6.0),
            Vec3::new(PITCH_LENGTH * 0.5, 34.0, 0.0),
            45f32.to_radians(),
        )
    }

    fn render_players(camera: &Camera, players: &[PlayerSprite]) -> Vec<u32> {
        let mut fb = Framebuffer::new(W, H);
        pitch::draw_players(&mut fb, camera, players);
        fb.pixels().to_vec()
    }

    fn render_ball(camera: &Camera, ball: &BallSprite) -> Vec<u32> {
        let mut fb = Framebuffer::new(W, H);
        pitch::draw_ball(&mut fb, camera, ball);
        fb.pixels().to_vec()
    }

    #[test]
    fn facing_maps_to_screen_up_by_default() {
        assert_eq!(screen_facing(Vec2::new(0.0, 1.0)), Vec2::new(0.0, -1.0));
        assert_eq!(screen_facing(Vec2::new(0.0, 0.0)), Vec2::new(0.0, -1.0));
        assert_eq!(screen_facing(Vec2::new(-2.0, 0.0)), Vec2::new(-1.0, 0.0));
    }

    #[test]
    fn sprites_do_not_panic_on_tiny_framebuffers() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, 34.0));
        let players = [
            PlayerSprite::new(Vec2::new(52.5, 34.0), 9, Color::RED),
            PlayerSprite::new(Vec2::new(0.0, 0.0), 1, Color::BLUE)
                .with_facing(Vec2::new(-1.0, 0.0))
                .with_stride(1.0)
                .with_skin(Color::rgb(80, 50, 30)),
        ];
        let ball = BallSprite::ground(Vec2::new(52.5, 34.0)).with_rotation(1.2);
        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17), (320, 180)] {
            let mut fb = Framebuffer::new(w, h);
            pitch::draw_players(&mut fb, &camera, &players);
            pitch::draw_ball(&mut fb, &camera, &ball);
            assert_eq!(fb.width(), w);
            assert_eq!(fb.height(), h);
        }

        // Cámara rara: casi todo queda fuera de pantalla, sin pánico.
        let odd = Camera::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 10.0, 5.0),
            45f32.to_radians(),
        );
        let mut fb = Framebuffer::new(64, 64);
        pitch::draw_players(&mut fb, &odd, &players);
        pitch::draw_ball(&mut fb, &odd, &ball);
    }

    #[test]
    fn player_figure_handles_every_radius_and_stride() {
        let base = PlayerSprite::new(Vec2::ZERO, 10, Color::RED);
        for radius in 1..=48 {
            for stride in [0.0, 0.5, 1.0] {
                for facing in [
                    Vec2::new(1.0, 0.0),
                    Vec2::new(0.0, 1.0),
                    Vec2::new(-0.6, -0.8),
                ] {
                    let player = base.with_stride(stride).with_facing(facing);
                    let mut fb = Framebuffer::new(97, 97);
                    draw_player(&mut fb, 48, 48, radius, &player);
                }
            }
        }
        // Valores fuera de rango puestos a mano: la figura no debe entrar en
        // pánico (los builders los acotan, pero el struct es público).
        let weird = PlayerSprite {
            stride: f32::NAN,
            facing: Vec2::new(f32::NAN, f32::NAN),
            ..base
        };
        let mut fb = Framebuffer::new(41, 41);
        draw_player(&mut fb, 20, 20, 7, &weird);
    }

    #[test]
    fn facing_changes_player_pixels() {
        let camera = close_camera();
        let base = PlayerSprite::new(Vec2::new(52.5, 30.0), 10, Color::RED);
        let right = render_players(&camera, &[base.with_facing(Vec2::new(1.0, 0.0))]);
        let up = render_players(&camera, &[base.with_facing(Vec2::new(0.0, 1.0))]);
        assert_ne!(right, up, "distinto facing debe cambiar los píxeles");
    }

    #[test]
    fn stride_changes_player_pixels() {
        let camera = close_camera();
        let base = PlayerSprite::new(Vec2::new(52.5, 30.0), 10, Color::RED)
            .with_facing(Vec2::new(1.0, 0.0));
        let still = render_players(&camera, &[base.with_stride(0.0)]);
        let running = render_players(&camera, &[base.with_stride(1.0)]);
        assert_ne!(still, running, "distinta zancada debe cambiar los píxeles");
    }

    #[test]
    fn kick_changes_player_pixels() {
        let camera = close_camera();
        let base = PlayerSprite::new(Vec2::new(52.5, 30.0), 10, Color::RED)
            .with_facing(Vec2::new(1.0, 0.0));
        let idle = render_players(&camera, &[base]);
        let kicking = render_players(&camera, &[base.with_kick(1.0)]);
        assert_ne!(idle, kicking, "la patada debe cambiar los píxeles");
    }

    #[test]
    fn lift_changes_player_pixels() {
        let camera = close_camera();
        let base = PlayerSprite::new(Vec2::new(52.5, 30.0), 10, Color::RED);
        let ground = render_players(&camera, &[base]);
        let jumping = render_players(&camera, &[base.with_lift(1.0)]);
        assert_ne!(ground, jumping, "el salto debe cambiar los píxeles");
    }

    #[test]
    fn lean_changes_player_pixels_and_side() {
        let camera = close_camera();
        let base = PlayerSprite::new(Vec2::new(52.5, 30.0), 10, Color::RED)
            .with_facing(Vec2::new(1.0, 0.0));
        let upright = render_players(&camera, &[base]);
        let left = render_players(&camera, &[base.with_lean(-1.0)]);
        let right = render_players(&camera, &[base.with_lean(1.0)]);
        assert_ne!(upright, left, "la inclinación debe cambiar los píxeles");
        assert_ne!(left, right, "los dos lados deben diferir");
        // El default no altera el dibujo existente.
        assert_eq!(upright, render_players(&camera, &[base.with_lean(0.0)]));
    }

    #[test]
    fn arm_raise_changes_player_pixels() {
        let camera = close_camera();
        let base = PlayerSprite::new(Vec2::new(52.5, 30.0), 10, Color::RED)
            .with_facing(Vec2::new(1.0, 0.0));
        let down = render_players(&camera, &[base]);
        let up = render_players(&camera, &[base.with_arm_raise(1.0)]);
        let half = render_players(&camera, &[base.with_arm_raise(0.5)]);
        assert_ne!(down, up, "los brazos arriba deben cambiar los píxeles");
        assert_ne!(up, half, "la animación debe ser gradual");
    }

    #[test]
    fn dive_changes_player_pixels_and_side() {
        let camera = close_camera();
        let base = PlayerSprite::new(Vec2::new(52.5, 30.0), 1, Color::GREEN)
            .with_facing(Vec2::new(1.0, 0.0));
        let standing = render_players(&camera, &[base]);
        let left = render_players(&camera, &[base.with_dive(-1.0)]);
        let right = render_players(&camera, &[base.with_dive(1.0)]);
        assert_ne!(standing, left, "la estirada debe cambiar los píxeles");
        assert_ne!(left, right, "los dos lados deben diferir");
        assert!(
            (PlayerSprite::new(Vec2::ZERO, 1, Color::RED)
                .with_dive(9.0)
                .dive
                - 1.0)
                .abs()
                < 1e-5
        );
    }

    #[test]
    fn skin_tone_changes_player_pixels() {
        let camera = close_camera();
        let base = PlayerSprite::new(Vec2::new(52.5, 30.0), 10, Color::RED);
        let light = render_players(&camera, &[base]);
        let dark = render_players(&camera, &[base.with_skin(Color::rgb(70, 44, 28))]);
        assert_ne!(light, dark, "el tono de piel debe ser configurable");
        assert_eq!(base.skin, crate::pitch::DEFAULT_SKIN_TONE);
    }

    #[test]
    fn number_is_painted_over_the_torso() {
        let camera = close_camera();
        // Kit casi negro: el dorsal se dibuja en blanco por contraste.
        let player = PlayerSprite::new(Vec2::new(52.5, 30.0), 9, Color::rgb(12, 12, 12))
            .with_facing(Vec2::new(0.0, 1.0));
        let pixels = render_players(&camera, &[player]);
        assert!(
            pixels.contains(&Color::WHITE.0),
            "el dorsal debe quedar visible sobre el torso"
        );
    }

    #[test]
    fn player_drawing_is_deterministic() {
        let camera = close_camera();
        let player = PlayerSprite::new(Vec2::new(52.5, 30.0), 7, Color::BLUE)
            .with_facing(Vec2::new(0.7, -0.7))
            .with_stride(0.4);
        assert_eq!(
            render_players(&camera, &[player]),
            render_players(&camera, &[player]),
            "el mismo sprite debe dar el mismo cuadro"
        );
    }

    #[test]
    fn ball_rotation_changes_pixels() {
        let camera = close_camera();
        let ball = BallSprite::new(Vec2::new(52.5, 30.0), 0.0);
        let still = render_ball(&camera, &ball);
        let turned = render_ball(&camera, &ball.with_rotation(0.7));
        assert_ne!(still, turned, "la rotación debe cambiar los parches");
        // Un giro completo vuelve al dibujo original.
        assert_eq!(still, render_ball(&camera, &ball.with_rotation(TAU)));
    }

    #[test]
    fn ball_drawing_is_deterministic() {
        let camera = close_camera();
        let ball = BallSprite::new(Vec2::new(52.5, 30.0), 0.8).with_rotation(1.1);
        assert_eq!(render_ball(&camera, &ball), render_ball(&camera, &ball));
    }

    #[test]
    fn ball_rotation_is_bounded() {
        let ball = BallSprite::ground(Vec2::ZERO);
        assert_eq!(ball.rotation, 0.0);
        assert!((ball.with_rotation(TAU + 0.5).rotation - 0.5).abs() < 1e-4);
        assert!((ball.with_rotation(-0.25).rotation - (TAU - 0.25)).abs() < 1e-4);
        assert_eq!(ball.with_rotation(f32::NAN).rotation, 0.0);
    }

    #[test]
    fn sprite_radius_saturates_smoothly() {
        let (min, max) = (3.0, 26.0);
        let mut prev = -1;
        for scale in [0.0, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 100.0, 1.0e6] {
            let radius = sprite_radius(scale, 0.72, min, max);
            assert!(radius >= min as i32 && radius <= max as i32, "r = {radius}");
            assert!(radius >= prev, "debe ser monótona");
            prev = radius;
        }
        assert_eq!(sprite_radius(f32::NAN, 0.72, min, max), min as i32);
        assert_eq!(sprite_radius(f32::INFINITY, 0.72, min, max), min as i32);
        // En la zona media no está saturada: escalas cercanas difieren.
        assert_ne!(
            sprite_radius(6.0, 0.72, min, max),
            sprite_radius(8.0, 0.72, min, max)
        );
    }

    #[test]
    fn contact_shadow_softens_with_lift() {
        let mut grounded = Framebuffer::new(81, 41);
        let mut jumping = Framebuffer::new(81, 41);
        draw_contact_shadow(&mut grounded, 40, 20, 12, 0.0);
        draw_contact_shadow(&mut jumping, 40, 20, 12, 1.0);
        assert_ne!(grounded.pixels(), jumping.pixels());
        // En el aire la sombra se agranda y se aclara, pero toca más píxeles.
        let painted = |fb: &Framebuffer| fb.pixels().iter().filter(|p| **p != 0).count();
        assert!(painted(&jumping) > painted(&grounded));
        // Radios chicos y valores raros no entran en pánico.
        for radius in 0..=4 {
            let mut fb = Framebuffer::new(9, 9);
            draw_contact_shadow(&mut fb, 4, 4, radius, f32::NAN);
            draw_contact_shadow(&mut fb, -5, -5, radius, 5.0);
        }
    }

    #[test]
    fn ball_patches_stay_inside_the_ball() {
        for radius in 2..=10 {
            for rotation in [0.0, 0.4, 1.3, 2.9] {
                let mut fb = Framebuffer::new(41, 41);
                draw_ball(&mut fb, 20, 20, 20, radius, rotation, 0.0);
                let radius_sq = radius * radius;
                for y in 0..41 {
                    for x in 0..41 {
                        if fb.get_pixel(x, y) == Some(BALL_PATCH) {
                            let dx = x - 20;
                            let dy = y - 20;
                            assert!(
                                dx * dx + dy * dy <= radius_sq,
                                "parche fuera del balón en ({x}, {y}), radio {radius}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn ball_detail_grows_with_radius_lod() {
        let colors = |fb: &Framebuffer| {
            let mut set = std::collections::HashSet::new();
            for pixel in fb.pixels() {
                set.insert(*pixel);
            }
            set.len()
        };
        let mut small = Framebuffer::new(41, 41);
        let mut large = Framebuffer::new(41, 41);
        draw_ball(&mut small, 20, 20, 20, 3, 0.8, 0.0);
        draw_ball(&mut large, 20, 20, 20, 9, 0.8, 0.0);
        assert!(
            colors(&large) > colors(&small),
            "el LOD grande debe tener más detalle que el chico"
        );
        // El mismo LOD es determinista y la rotación sigue cambiando paneles.
        let mut again = Framebuffer::new(41, 41);
        draw_ball(&mut again, 20, 20, 20, 9, 0.8, 0.0);
        assert_eq!(large.pixels(), again.pixels());
        let mut turned = Framebuffer::new(41, 41);
        draw_ball(&mut turned, 20, 20, 20, 9, 1.9, 0.0);
        assert_ne!(large.pixels(), turned.pixels());
    }
}
