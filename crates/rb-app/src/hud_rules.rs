//! Indicadores del HUD para tiempos añadidos y eventos de reglas.
//!
//! Concentra el formateo y el dibujo de lo que el motor de `rb-sim` agregó en
//! las reglas (tiempo añadido, gol anulado, retoma de penal, balón a tierra,
//! doble toque, mano) para que el partido y las capturas de QA usen el mismo
//! camino y se pueda testear sin abrir ventana.

use rb_core::math::Rect;
use rb_render::{text, Color, Framebuffer};
use rb_sim::{GoalDisallowedReason, MatchEngine, MatchEventKind};

use crate::controls::ControlProfile;

/// Segundos que vive una línea del feed antes de desaparecer.
pub const FEED_LIFETIME: f32 = 9.0;
/// Líneas del feed que se dibujan a la vez.
pub const FEED_LINES: usize = 5;

/// Indicador junto al reloj, estilo PES: `+2` para 120 segundos.
///
/// Devuelve `None` cuando no hay descuento que mostrar.
pub fn added_time_badge(seconds: u16) -> Option<String> {
    if seconds == 0 {
        return None;
    }
    Some(format!("+{}", (seconds as u32).div_ceil(60)))
}

/// Cartel del cuarto árbitro al anunciarse el tiempo añadido.
pub fn added_time_banner(seconds: u16) -> String {
    match added_time_badge(seconds) {
        Some(badge) => format!("Tiempo añadido: {badge}"),
        None => "Tiempo añadido".to_string(),
    }
}

/// Motivo de un gol anulado, en castellano y corto para el feed.
pub fn goal_disallowed_reason_label(reason: GoalDisallowedReason) -> &'static str {
    match reason {
        GoalDisallowedReason::Handball => "mano",
        GoalDisallowedReason::Foul => "falta",
        GoalDisallowedReason::IndirectFreeKick => "tiro libre indirecto",
    }
}

/// Duración reglamentaria de una mitad, en minutos, según las reglas del
/// partido (el alargue es siempre de 15 minutos).
fn half_duration_minutes(engine: &MatchEngine, half: u8) -> f32 {
    match half {
        1 | 2 => engine.config.rules.match_minutes.max(10) as f32 / 2.0,
        3 | 4 => 15.0,
        _ => 0.0,
    }
}

/// Segundos de juego del inicio de la mitad en curso.
///
/// `MatchClock::elapsed` acumula todo el partido (con los descuentos de las
/// mitades anteriores), así que se reconstruye el inicio sumando las mitades
/// ya cerradas y su descuento anunciado (evento `AddedTime`).
fn half_start_elapsed(engine: &MatchEngine) -> f32 {
    let half = engine.clock.half.clamp(1, 4);
    let added: Vec<f32> = engine
        .events()
        .iter()
        .filter_map(|event| match event.kind {
            MatchEventKind::AddedTime { seconds } => Some(seconds as f32),
            _ => None,
        })
        .collect();
    let mut start = 0.0;
    for previous in 1..half {
        start += half_duration_minutes(engine, previous) * 60.0;
        start += added.get(previous as usize - 1).copied().unwrap_or(0.0);
    }
    start
}

/// Segundos jugados de la mitad en curso (descontando mitades anteriores).
pub fn seconds_into_half(engine: &MatchEngine) -> f32 {
    (engine.clock.elapsed - half_start_elapsed(engine)).max(0.0)
}

/// Valor para el indicador `+N` del reloj: sólo al entrar al descuento (cuando
/// ya se jugó el tiempo reglamentario de la mitad), como el tablero de PES.
pub fn clock_added_time(engine: &MatchEngine) -> u32 {
    let half = engine.clock.half.clamp(1, 4);
    let regulation = half_duration_minutes(engine, half) * 60.0;
    if seconds_into_half(engine) >= regulation {
        engine.added_time_seconds() as u32
    } else {
        0
    }
}

/// Cartel central de eventos (mismo estilo que el resto del HUD).
pub fn draw_event_banner(fb: &mut Framebuffer, text_value: &str) {
    let scale = 3;
    let width = text::text_width(text_value, scale);
    let x = (fb.width() as i32 - width) / 2;
    // Debajo de la barra de momentos del HUD.
    let y = 150;
    fb.fill_rounded_rect(
        x - 18,
        y - 10,
        width + 36,
        text::text_height(scale) + 20,
        8,
        Color::rgb(8, 14, 18),
    );
    text::draw_text(fb, x, y, text_value, Color::rgb(255, 220, 60), scale);
}

/// Feed de eventos abajo a la izquierda; el más nuevo abajo y los viejos se
/// apagan a medida que envejecen.
pub fn draw_event_feed(fb: &mut Framebuffer, feed: &[(String, f32)]) {
    let mut y = fb.height() as i32 - 48;
    for (text_value, age) in feed.iter().rev().take(FEED_LINES) {
        let fade = (1.0 - (age / FEED_LIFETIME)).clamp(0.0, 1.0);
        let color = Color::rgb(40, 70, 55).lerp(Color::rgb(235, 244, 240), fade);
        text::draw_text(fb, 16, y, text_value, color, 1);
        y -= 14;
    }
}

// ---------------------------------------------------------------------------
// Pelota parada y penal
// ---------------------------------------------------------------------------

/// Fondo del panel de pelota parada.
const SET_PIECE_BG: Color = Color::rgb(8, 14, 20);
/// Borde del panel.
const SET_PIECE_EDGE: Color = Color::rgb(78, 116, 136);
/// Texto secundario del panel.
const SET_PIECE_MUTED: Color = Color::rgb(176, 196, 206);
/// Marca del apuntado / palo elegido.
const SET_PIECE_AIM: Color = Color::rgb(255, 220, 60);

/// Color de la barra del temporizador según lo que queda de la ventana.
pub fn timer_color(fraction: f32) -> Color {
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.5 {
        Color::rgb(90, 220, 120)
    } else if fraction > 0.2 {
        Color::rgb(250, 210, 60)
    } else {
        Color::rgb(240, 80, 60)
    }
}

/// Dibuja el panel de decisión de una pelota parada humana: temporizador,
/// arco con la zona elegida, potencia y teclas de confirmación.
///
/// `charge` es la potencia que se está cargando en este instante (0 si no se
/// mantiene el botón de remate): se muestra en lugar de la última confirmada.
pub fn draw_set_piece_hud(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    profile: ControlProfile,
    charge: f32,
) {
    let Some(hud) = rb_ui::SetPieceHud::from_engine(engine, engine.human_team()) else {
        return;
    };
    let layout = rb_ui::set_piece_layout(
        fb.width() as i32,
        fb.height() as i32,
        hud.human_is_keeper,
    );
    draw_set_piece_panel(fb, &hud, &layout, profile, charge);
}

fn draw_set_piece_panel(
    fb: &mut Framebuffer,
    hud: &rb_ui::SetPieceHud,
    layout: &rb_ui::SetPieceLayout,
    profile: ControlProfile,
    charge: f32,
) {
    let panel = layout.panel;
    let (px, py) = (panel.min.x as i32, panel.min.y as i32);
    let (pw, ph) = (panel.width() as i32, panel.height() as i32);
    fb.fill_rounded_rect(px, py, pw, ph, 10, SET_PIECE_BG);
    fb.draw_rect(px, py, pw, ph, SET_PIECE_EDGE);

    // Título de la jugada y temporizador de la ventana de decisión.
    text::draw_text(fb, px + 14, py + 9, &hud.title(), Color::WHITE, 2);
    let timer = rb_ui::timer_label(hud.remaining);
    let timer_color = timer_color(hud.timer_fraction());
    text::draw_text(
        fb,
        px + pw - text::text_width(&timer, 2) - 14,
        py + 9,
        &timer,
        timer_color,
        2,
    );
    let bar_w = pw - 28;
    fb.fill_rect(px + 14, py + 29, bar_w, 5, Color::rgb(24, 32, 40));
    fb.fill_rect(
        px + 14,
        py + 29,
        (bar_w as f32 * hud.timer_fraction()) as i32,
        5,
        timer_color,
    );

    draw_goal_zones(fb, hud, layout);
    if hud.human_is_keeper {
        draw_keeper_help(fb, hud, layout);
    } else {
        draw_shooter_controls(fb, hud, layout, profile, charge);
    }
}

/// Arco con la red, las tres zonas y el marcador del rol (mira o arquero).
fn draw_goal_zones(
    fb: &mut Framebuffer,
    hud: &rb_ui::SetPieceHud,
    layout: &rb_ui::SetPieceLayout,
) {
    let goal = layout.goal;
    let (gx, gy) = (goal.min.x as i32, goal.min.y as i32);
    let (gw, gh) = (goal.width() as i32, goal.height() as i32);
    fb.fill_rect(gx, gy, gw, gh, Color::rgb(14, 26, 34));

    // Zona elegida: palo del arquero o lado del remate.
    let zone = layout.zone(hud.zone());
    let tint = if hud.human_is_keeper {
        Color::rgb(36, 82, 108)
    } else {
        Color::rgb(74, 88, 28)
    };
    fb.fill_rect(
        zone.min.x as i32,
        zone.min.y as i32,
        zone.width() as i32,
        zone.height() as i32,
        tint,
    );

    // Red del arco.
    for x in (gx..gx + gw).step_by(10) {
        fb.draw_line(x, gy, x, gy + gh, Color::rgb(30, 48, 58));
    }
    for y in (gy..gy + gh).step_by(10) {
        fb.draw_line(gx, y, gx + gw, y, Color::rgb(30, 48, 58));
    }
    // Marco y separadores de zonas.
    fb.draw_rect(gx, gy, gw, gh, Color::rgb(230, 240, 240));
    for index in 1..3 {
        let divider = layout.zone(index);
        fb.draw_line(
            divider.min.x as i32,
            gy,
            divider.min.x as i32,
            gy + gh,
            Color::rgb(60, 84, 96),
        );
    }

    // Marcador del rol: guante del arquero o mira del pateador.
    let center = zone.center();
    let (cx, cy) = (center.x as i32, center.y as i32);
    if hud.human_is_keeper {
        fb.fill_circle(cx, cy, 7, Color::rgb(80, 190, 255));
        fb.draw_line(cx, cy + 7, cx - 6, cy + 17, Color::rgb(80, 190, 255));
        fb.draw_line(cx, cy + 7, cx + 6, cy + 17, Color::rgb(80, 190, 255));
    } else {
        fb.draw_circle(cx, cy, 8, SET_PIECE_AIM);
        fb.draw_line(cx - 13, cy, cx + 13, cy, SET_PIECE_AIM);
        fb.draw_line(cx, cy - 13, cx, cy + 13, SET_PIECE_AIM);
    }
}

/// Potencia del remate y botones de confirmación del pateador.
fn draw_shooter_controls(
    fb: &mut Framebuffer,
    hud: &rb_ui::SetPieceHud,
    layout: &rb_ui::SetPieceLayout,
    profile: ControlProfile,
    charge: f32,
) {
    let power = if charge > 0.0 { charge } else { hud.power };
    let bar = layout.power;
    let (bx, by) = (bar.min.x as i32, bar.min.y as i32);
    let (bw, bh) = (bar.width() as i32, bar.height() as i32);
    text::draw_text(fb, bx, by - 12, &rb_ui::power_label(power), SET_PIECE_MUTED, 1);
    fb.fill_rounded_rect(bx, by, bw, bh, 4, Color::rgb(20, 26, 32));
    let fill = (bw as f32 * power.clamp(0.0, 1.0)) as i32;
    let tint = Color::rgb(255, 150, 40).lerp(Color::rgb(255, 230, 90), power);
    fb.fill_rect(bx + 2, by + 2, fill.max(0), bh - 4, tint);

    draw_set_piece_button(
        fb,
        layout.shoot,
        &format!("{} rematar", profile.key_shoot_label()),
        Color::rgb(128, 36, 36),
    );
    draw_set_piece_button(
        fb,
        layout.pass,
        &format!("{} pasar", profile.key_pass_label()),
        Color::rgb(30, 70, 120),
    );
    text::draw_text(
        fb,
        bx,
        layout.shoot.max.y as i32 + 8,
        profile.pad_pass_shoot_label(),
        SET_PIECE_MUTED,
        1,
    );
}

/// Palo elegido por el arquero humano y cómo cambiarlo.
fn draw_keeper_help(
    fb: &mut Framebuffer,
    hud: &rb_ui::SetPieceHud,
    layout: &rb_ui::SetPieceLayout,
) {
    let cx = layout.panel.center().x as i32;
    let label = format!(
        "Palo: {}",
        rb_ui::dive_label(hud.keeper_dive.y, hud.attacking_dir)
    );
    text::draw_text_centered(fb, cx, layout.goal.max.y as i32 + 8, &label, SET_PIECE_AIM, 2);
    text::draw_text_centered(
        fb,
        cx,
        layout.goal.max.y as i32 + 26,
        "A/D o stick: cambiar · mouse: click en el arco",
        SET_PIECE_MUTED,
        1,
    );
}

fn draw_set_piece_button(fb: &mut Framebuffer, rect: Rect, label: &str, tint: Color) {
    let (x, y) = (rect.min.x as i32, rect.min.y as i32);
    let (w, h) = (rect.width() as i32, rect.height() as i32);
    fb.fill_rounded_rect(x, y, w, h, 5, tint);
    fb.draw_rect(x, y, w, h, tint.lerp(Color::WHITE, 0.45));
    text::draw_text_centered(
        fb,
        rect.center().x as i32,
        rect.center().y as i32 - text::text_height(1) / 2,
        label,
        Color::WHITE,
        1,
    );
}

/// Ayuda de pie del HUD durante una pelota parada (reemplaza la genérica).
pub fn set_piece_hint(engine: &MatchEngine, profile: ControlProfile) -> Option<String> {
    let hud = rb_ui::SetPieceHud::from_engine(engine, engine.human_team())?;
    let move_label = match profile {
        ControlProfile::Classic => "WASD",
        ControlProfile::Pes => "flechas",
    };
    Some(if hud.human_is_keeper {
        format!(
            "Penal (arquero): {move_label} o stick elegir palo · mouse: click en el arco · {} · Esc pausa",
            rb_ui::dive_label(hud.keeper_dive.y, hud.attacking_dir)
        )
    } else {
        format!(
            "{move_label} apuntar · {} pasar · {} rematar (mantener) · mouse: arco/potencia · Esc pausa",
            profile.key_pass_label(),
            profile.key_shoot_label()
        )
    })
}

/// Cartel breve mientras el penal rematado está en ejecución.
pub fn draw_penalty_execution(fb: &mut Framebuffer, engine: &MatchEngine) {
    if !engine.penalty_in_play() {
        return;
    }
    let label = "PENAL EN JUEGO";
    let width = text::text_width(label, 2);
    let x = (fb.width() as i32 - width) / 2;
    fb.fill_rounded_rect(x - 16, 92, width + 32, 30, 8, Color::rgb(8, 14, 18));
    text::draw_text(fb, x, 100, label, SET_PIECE_AIM, 2);
}

/// Cartel del resultado de un penal, coherente con lo que resolvió el motor.
///
/// `age` es el tiempo desde que apareció: se desvanece solo.
pub fn draw_penalty_result(
    fb: &mut Framebuffer,
    kind: rb_ui::PenaltyResultKind,
    age: f32,
) {
    let seconds = kind.seconds();
    if age < 0.0 || age > seconds {
        return;
    }
    let color = match kind {
        rb_ui::PenaltyResultKind::Goal => Color::rgb(255, 220, 60),
        rb_ui::PenaltyResultKind::Saved => Color::rgb(90, 200, 255),
        rb_ui::PenaltyResultKind::Missed => Color::rgb(240, 90, 70),
        rb_ui::PenaltyResultKind::Retake => Color::rgb(250, 210, 60),
    };
    let headline = kind.headline();
    let scale = 4;
    let text_h = text::text_height(scale);
    let width = text::text_width(headline, scale);
    let x = (fb.width() as i32 - width) / 2;
    let y = 210;
    let box_h = text_h + 46;
    fb.fill_rounded_rect(
        x - 24,
        y - 16,
        width + 48,
        box_h,
        10,
        Color::rgb(8, 14, 18),
    );
    fb.draw_rect(x - 24, y - 16, width + 48, box_h, color);
    text::draw_text(fb, x, y, headline, color, scale);
    text::draw_text_centered(
        fb,
        fb.width() as i32 / 2,
        y + text_h + 10,
        kind.detail(),
        SET_PIECE_MUTED,
        1,
    );
    // Barra de vida del cartel.
    let bar_w = 300;
    let fraction = (1.0 - age / seconds).clamp(0.0, 1.0);
    let bar_x = (fb.width() as i32 - bar_w) / 2;
    fb.fill_rect(bar_x, y + text_h + 24, bar_w, 4, Color::rgb(30, 40, 48));
    fb.fill_rect(
        bar_x,
        y + text_h + 24,
        (bar_w as f32 * fraction) as i32,
        4,
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{CompetitionRules, World};
    use rb_render::HudState;
    fn engine_for_rules() -> MatchEngine {
        let world = World::sample();
        let ids: Vec<rb_data::TeamId> = world.teams.keys().copied().collect();
        let config = rb_sim::MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed: 11,
        };
        MatchEngine::new(&world, config)
    }

    #[test]
    fn added_time_badge_rounds_up_to_minutes() {
        assert_eq!(added_time_badge(0), None);
        assert_eq!(added_time_badge(30).as_deref(), Some("+1"));
        assert_eq!(added_time_badge(60).as_deref(), Some("+1"));
        assert_eq!(added_time_badge(61).as_deref(), Some("+2"));
        assert_eq!(added_time_badge(120).as_deref(), Some("+2"));
        assert_eq!(added_time_badge(300).as_deref(), Some("+5"));
    }

    #[test]
    fn added_time_banner_shows_the_board_value() {
        assert_eq!(added_time_banner(120), "Tiempo añadido: +2");
        assert_eq!(added_time_banner(0), "Tiempo añadido");
    }

    #[test]
    fn goal_disallowed_reasons_are_distinct_and_short() {
        let reasons = [
            GoalDisallowedReason::Handball,
            GoalDisallowedReason::Foul,
            GoalDisallowedReason::IndirectFreeKick,
        ];
        let labels: Vec<&str> = reasons
            .iter()
            .map(|reason| goal_disallowed_reason_label(*reason))
            .collect();
        assert!(labels.iter().all(|label| !label.is_empty()));
        let mut unique = labels.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), reasons.len());
    }

    #[test]
    fn clock_added_time_waits_for_the_close_of_the_half() {
        let mut engine = engine_for_rules();
        engine.clock.half = 1;
        engine.clock.elapsed = 43.0 * 60.0;
        assert_eq!(clock_added_time(&engine), 0, "todavía no hay indicador");
        engine.clock.elapsed = 44.0 * 60.0 + 1.0;
        assert_eq!(clock_added_time(&engine), 0, "el último minuto no lo muestra");
        engine.clock.elapsed = 45.0 * 60.0 + 1.0;
        assert!(clock_added_time(&engine) > 0, "aparece al entrar al descuento");
        // Ya en el descuento sigue visible.
        engine.clock.elapsed = 46.0 * 60.0;
        assert!(clock_added_time(&engine) > 0);
    }

    #[test]
    fn clock_added_time_ignores_previous_halves_added_time() {
        let mut engine = engine_for_rules();
        // La primera mitad jugó dos minutos de descuento: el reloj total de la
        // segunda mitad arranca en 47'.
        engine.events.push(rb_sim::MatchEvent {
            minute: 47.0,
            kind: MatchEventKind::AddedTime { seconds: 120 },
        });
        engine.clock.half = 2;
        // 89' del reloj total = 42' de la segunda mitad: falta para el cierre.
        engine.clock.elapsed = 89.0 * 60.0;
        assert_eq!(clock_added_time(&engine), 0);
        // 91' del reloj total = 44' de la segunda mitad: todavía no.
        engine.clock.elapsed = 91.0 * 60.0;
        assert_eq!(clock_added_time(&engine), 0);
        // 92' del reloj total = 45' de la segunda mitad: indicador visible.
        engine.clock.elapsed = 92.0 * 60.0 + 1.0;
        assert!(clock_added_time(&engine) > 0);
    }

    #[test]
    fn short_matches_use_their_own_half_length() {
        let mut engine = engine_for_rules();
        engine.config.rules.match_minutes = 10;
        engine.clock.half = 1;
        engine.clock.elapsed = 3.0 * 60.0;
        assert_eq!(clock_added_time(&engine), 0);
        engine.clock.elapsed = 4.0 * 60.0 + 1.0;
        assert_eq!(clock_added_time(&engine), 0);
        engine.clock.elapsed = 5.0 * 60.0 + 1.0;
        assert!(clock_added_time(&engine) > 0);
    }

    #[test]
    fn banner_and_feed_render_without_window() {
        let mut fb = Framebuffer::new(640, 360);
        fb.clear(Color::BLACK);
        draw_event_banner(&mut fb, &added_time_banner(120));
        draw_event_feed(
            &mut fb,
            &[
                ("Tiempo añadido: +2".to_string(), 0.4),
                ("Gol anulado: SUR (mano)".to_string(), 1.6),
                ("Balón a tierra: NORTE".to_string(), 5.0),
            ],
        );
        let drawn = fb.pixels().iter().filter(|pixel| **pixel != 0).count();
        assert!(drawn > 0, "el cartel y el feed deben dibujar algo");

        // Determinista: mismo estado, mismos píxeles.
        let first = fb.pixels().to_vec();
        let mut again = Framebuffer::new(640, 360);
        again.clear(Color::BLACK);
        draw_event_banner(&mut again, &added_time_banner(120));
        draw_event_feed(
            &mut again,
            &[
                ("Tiempo añadido: +2".to_string(), 0.4),
                ("Gol anulado: SUR (mano)".to_string(), 1.6),
                ("Balón a tierra: NORTE".to_string(), 5.0),
            ],
        );
        assert_eq!(first, again.pixels());
    }

    #[test]
    fn feed_draws_inside_the_hud_area() {
        let mut fb = Framebuffer::new(640, 360);
        fb.clear(Color::BLACK);
        draw_event_feed(&mut fb, &[("Evento".to_string(), 0.0)]);
        // La línea nace abajo a la izquierda, por encima de la ayuda del HUD.
        let mut min_y = usize::MAX;
        let mut max_y = 0usize;
        for y in 0..fb.height() {
            for x in 0..fb.width() {
                if fb.get_pixel(x as i32, y as i32) != Some(Color::BLACK) {
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(min_y < max_y);
        assert!(max_y < fb.height() - 20, "no invade el pie del HUD");
    }

    #[test]
    fn hud_badge_appears_only_with_stoppage() {
        let mut hud = HudState::new("LOCAL", "VISITANTE");
        hud.clock_seconds = 46 * 60;
        hud.half = 1;
        let mut without = Framebuffer::new(1280, 720);
        rb_render::draw_hud(&mut without, &hud, &[], None);
        hud.stoppage_seconds = 120;
        let mut with = Framebuffer::new(1280, 720);
        rb_render::draw_hud(&mut with, &hud, &[], None);
        assert_ne!(
            without.pixels(),
            with.pixels(),
            "el indicador +2 debe cambiar lo dibujado junto al reloj"
        );
    }

    fn penalty_engine(human_team: usize) -> MatchEngine {
        let mut engine = engine_for_rules();
        engine.set_human_team(Some(human_team));
        engine.begin_penalty(0);
        for _ in 0..600 {
            engine.step(1.0 / 60.0);
            if engine.set_piece_kind() == Some(rb_sim::RestartKind::Penalty) {
                break;
            }
        }
        engine
    }

    #[test]
    fn timer_color_goes_from_green_to_red() {
        assert_eq!(timer_color(1.0), Color::rgb(90, 220, 120));
        assert_eq!(timer_color(0.6), Color::rgb(90, 220, 120));
        assert_eq!(timer_color(0.4), Color::rgb(250, 210, 60));
        assert_eq!(timer_color(0.1), Color::rgb(240, 80, 60));
        assert_eq!(timer_color(-1.0), Color::rgb(240, 80, 60));
    }

    #[test]
    fn set_piece_hud_draws_for_shooter_and_keeper() {
        // Pateador humano.
        let engine = penalty_engine(0);
        let mut fb = Framebuffer::new(1280, 720);
        fb.clear(Color::BLACK);
        draw_set_piece_hud(&mut fb, &engine, ControlProfile::Classic, 0.0);
        assert!(fb.pixels().iter().any(|pixel| *pixel != 0), "el panel dibuja");
        // Arquero humano.
        let mut keeper = penalty_engine(1);
        keeper.apply_input(rb_sim::PlayerInput::move_towards(
            rb_core::math::Vec2::new(0.0, 1.0),
        ));
        keeper.step(1.0 / 60.0);
        let mut keeper_fb = Framebuffer::new(1280, 720);
        keeper_fb.clear(Color::BLACK);
        draw_set_piece_hud(&mut keeper_fb, &keeper, ControlProfile::Pes, 0.0);
        assert!(keeper_fb.pixels().iter().any(|pixel| *pixel != 0));
        assert_ne!(fb.pixels(), keeper_fb.pixels(), "pateador y arquero no son el mismo panel");
    }

    #[test]
    fn penalty_result_and_execution_draw_without_window() {
        let mut fb = Framebuffer::new(1280, 720);
        fb.clear(Color::BLACK);
        draw_penalty_result(&mut fb, rb_ui::PenaltyResultKind::Goal, 0.2);
        assert!(fb.pixels().iter().any(|pixel| *pixel != 0));
        // Determinista.
        let first = fb.pixels().to_vec();
        let mut again = Framebuffer::new(1280, 720);
        again.clear(Color::BLACK);
        draw_penalty_result(&mut again, rb_ui::PenaltyResultKind::Goal, 0.2);
        assert_eq!(first, again.pixels());
        // Fuera de su vida útil no dibuja nada.
        let mut expired = Framebuffer::new(1280, 720);
        expired.clear(Color::BLACK);
        draw_penalty_result(&mut expired, rb_ui::PenaltyResultKind::Goal, 99.0);
        assert!(expired.pixels().iter().all(|pixel| *pixel == 0));

        // Remate en ejecución: sólo dibuja mientras el penal está en juego.
        let mut engine = penalty_engine(0);
        let mut idle = Framebuffer::new(1280, 720);
        idle.clear(Color::BLACK);
        draw_penalty_execution(&mut idle, &engine);
        assert!(idle.pixels().iter().all(|pixel| *pixel == 0));
        engine.apply_input(rb_sim::PlayerInput {
            shoot: true,
            shot_power: 0.8,
            ..Default::default()
        });
        engine.step(1.0 / 60.0);
        assert!(engine.penalty_in_play());
        let mut playing = Framebuffer::new(1280, 720);
        playing.clear(Color::BLACK);
        draw_penalty_execution(&mut playing, &engine);
        assert!(playing.pixels().iter().any(|pixel| *pixel != 0));
    }

    #[test]
    fn set_piece_hint_describes_role_and_keys() {
        let shooter = penalty_engine(0);
        let hint = set_piece_hint(&shooter, ControlProfile::Classic).expect("hay penal");
        assert!(hint.contains("Espacio") && hint.contains('J'), "{hint}");
        let keeper = penalty_engine(1);
        let hint = set_piece_hint(&keeper, ControlProfile::Pes).expect("hay penal");
        assert!(hint.contains("arquero") && hint.contains("palo"), "{hint}");
    }
}
