//! Indicadores del HUD para tiempos añadidos y eventos de reglas.
//!
//! Concentra el formateo y el dibujo de lo que el motor de `rb-sim` agregó en
//! las reglas (tiempo añadido, gol anulado, retoma de penal, balón a tierra,
//! doble toque, mano) para que el partido y las capturas de QA usen el mismo
//! camino y se pueda testear sin abrir ventana.

use rb_render::{text, Color, Framebuffer};
use rb_sim::{GoalDisallowedReason, MatchEngine, MatchEventKind};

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
}
