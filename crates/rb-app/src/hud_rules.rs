//! Indicadores del HUD para tiempos añadidos y eventos de reglas.
//!
//! Concentra el formateo y el dibujo de lo que el motor de `rb-sim` agregó en
//! las reglas (tiempo añadido, gol anulado, retoma de penal, balón a tierra,
//! doble toque, mano) para que el partido y las capturas de QA usen el mismo
//! camino y se pueda testear sin abrir ventana.

use rb_render::{text, CardTally, Color, ControlledPlayer, Framebuffer, HudEvent, HudState};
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

/// Segundos jugados de la mitad en curso (descontando mitades anteriores).
///
/// La cuenta la lleva el motor ([`MatchEngine::seconds_into_half`]): conoce
/// la duración efectiva de cada mitad y el descuento que jugó.
pub fn seconds_into_half(engine: &MatchEngine) -> f32 {
    engine.seconds_into_half()
}

/// Mitad y segundos que corresponden mostrar en el reloj del HUD.
///
/// En un descanso el reloj queda congelado al cierre de la mitad anterior: se
/// sigue mostrando esa mitad con su descuento (`45+`, `90+`, `105+`) en vez de
/// adelantar la mitad que todavía no empezó. Fuera de los descansos es la
/// mitad en curso con los segundos jugados de ella.
pub fn hud_clock(engine: &MatchEngine) -> (u8, u32) {
    use rb_sim::MatchPhase;
    let shown_half = match engine.phase {
        MatchPhase::HalfTime => 1,
        MatchPhase::ExtraTimeBreak if engine.clock.half <= 3 => 2,
        MatchPhase::ExtraTimeBreak => 3,
        _ => engine.clock.half.clamp(1, 4),
    };
    if shown_half < engine.clock.half {
        let seconds = engine.half_regulation_seconds(shown_half)
            + engine.announced_added_seconds(shown_half);
        (shown_half, seconds.max(0.0) as u32)
    } else {
        (shown_half, seconds_into_half(engine) as u32)
    }
}

/// Valor para el indicador `+N` del reloj: sólo al entrar al descuento (cuando
/// ya se jugó el tiempo reglamentario de la mitad), como el tablero de PES.
pub fn clock_added_time(engine: &MatchEngine) -> u32 {
    let half = engine.clock.half.clamp(1, 4);
    let regulation = engine.half_regulation_seconds(half);
    if engine.seconds_into_half() >= regulation {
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
        // Cumplida la vida del aviso ya no se dibuja nada: el feed conserva la
        // entrada un rato más pero el texto apagado era una mancha permanente.
        if fade <= 0.0 {
            continue;
        }
        let color = Color::rgb(40, 70, 55).lerp(Color::rgb(235, 244, 240), fade);
        text::draw_text(fb, 16, y, text_value, color, 1);
        y -= 14;
    }
}

/// Zona del feed de eventos abajo a la izquierda, si tiene líneas visibles.
///
/// Misma geometría que [`draw_event_feed`]: una línea cada 14 píxeles desde el
/// pie, con el ancho de la línea más larga que se va a dibujar.
pub fn event_feed_rect(fb: &Framebuffer, feed: &[(String, f32)]) -> Option<(i32, i32, i32, i32)> {
    let lines: Vec<&(String, f32)> = feed
        .iter()
        .rev()
        .take(FEED_LINES)
        .filter(|(_, age)| *age < FEED_LIFETIME)
        .collect();
    if lines.is_empty() {
        return None;
    }
    let width = lines
        .iter()
        .map(|(text_value, _)| text::text_width(text_value, 1))
        .max()
        .unwrap_or(0);
    let bottom = fb.height() as i32 - 48;
    let top = bottom - (lines.len() as i32 - 1) * 14;
    Some((
        12,
        top - 2,
        width + 8,
        bottom - top + text::text_height(1) + 4,
    ))
}

/// Completa el HUD del partido con el estado rico por widgets: jugador
/// controlado (dorsal, nombre y stamina), tarjetas acumuladas por equipo y el
/// último evento.
///
/// El HUD se arma en un solo lugar para que el partido jugable, las
/// repeticiones y las capturas de QA muestren lo mismo.
pub fn fill_hud(hud: &mut HudState, engine: &MatchEngine) {
    hud.controlled = controlled_player(hud, engine);
    hud.cards = team_cards(engine);
    hud.event = latest_event(engine);
    // Momentum de cada equipo para el indicador del HUD (el motor lo mueve
    // con los goles y lo decae con el tiempo).
    hud.momentum = [engine.momentum(0), engine.momentum(1)];
}

/// Jugador controlado por la ranura humana 1 (el primero si hay varias).
pub fn controlled_player(hud: &HudState, engine: &MatchEngine) -> Option<ControlledPlayer> {
    let team = engine.human_team_slot(0)?;
    let index = engine.controlled_index_slot(0)?;
    let player = engine.teams.get(team)?.players.get(index)?;
    Some(ControlledPlayer {
        number: player.number,
        name: player.short_name.clone(),
        stamina: if player.stamina.is_finite() {
            player.stamina.clamp(0.0, 1.0)
        } else {
            0.0
        },
        color: if team == 0 {
            hud.home_color
        } else {
            hud.away_color
        },
    })
}

/// Tarjetas acumuladas de cada equipo: amarillas por jugador y expulsiones.
///
/// Cuenta las amarillas de todos los jugadores (incluidos los ya expulsados) y
/// marca roja si hay algún expulsado: la segunda amarilla también expulsa.
pub fn team_cards(engine: &MatchEngine) -> [CardTally; 2] {
    [0usize, 1].map(|team| {
        let players = &engine.teams[team].players;
        CardTally {
            // La placa muestra como mucho tres amarillas (estados `_y3`).
            yellows: players
                .iter()
                .map(|player| player.yellow_cards as u16)
                .sum::<u16>()
                .min(3) as u8,
            red: players.iter().any(|player| player.sent_off),
        }
    })
}

/// Segundos que un evento de juego queda en el ticker del HUD antes de
/// apagarse. Los descansos no usan esto: se muestran por fase.
pub const EVENT_TICKER_LIFE: f32 = 7.0;

/// Cartel que corresponde a la fase actual cuando el reloj no corre.
///
/// El entretiempo sólo existe entre mitades: si el partido se juega, aunque el
/// último evento haya sido el descanso, no se muestra. El alargue tiene dos
/// descansos distintos (fin del tiempo reglamentario y descanso entre partes),
/// que se distinguen por la mitad del reloj.
fn phase_event_label(engine: &MatchEngine) -> Option<&'static str> {
    use rb_sim::MatchPhase;
    // Textos cortos: el ticker del HUD mide ~13 caracteres por línea.
    match engine.phase {
        MatchPhase::HalfTime => Some("Entretiempo"),
        MatchPhase::ExtraTimeBreak if engine.clock.half <= 3 => Some("Fin de los 90"),
        MatchPhase::ExtraTimeBreak => Some("Descanso ET"),
        MatchPhase::Shootout => Some("Penales"),
        MatchPhase::Finished => Some("Final"),
        _ => None,
    }
}

/// Último evento del partido con texto en el HUD.
///
/// En los descansos manda la fase (entretiempo, fin del tiempo reglamentario,
/// descanso del alargue) en vez del último evento jugado. Fuera de ellos el
/// cartel envejece con el reloj: un gol de hace un minuto ya no se muestra y,
/// sobre todo, el cartel del entretiempo no sobrevive al segundo tiempo.
pub fn latest_event(engine: &MatchEngine) -> Option<HudEvent> {
    if let Some(label) = phase_event_label(engine) {
        return Some(HudEvent::new(label, 1.0));
    }
    let (label, minute) = engine.events().iter().rev().find_map(|event| {
        // Los hitos de descanso/final los dibuja la fase, no el ticker.
        if matches!(
            event.kind,
            MatchEventKind::HalfTime
                | MatchEventKind::ExtraTime
                | MatchEventKind::FullTime
                | MatchEventKind::AddedTime { .. }
        ) {
            return None;
        }
        crate::window_ui::describe_event(engine, &event.kind).map(|(label, _)| (label, event.minute))
    })?;
    let age_seconds = ((engine.clock.minute() - minute) * 60.0).max(0.0);
    let life = 1.0 - age_seconds / EVENT_TICKER_LIFE;
    (life > 0.0).then(|| HudEvent::new(label, life))
}

// ---------------------------------------------------------------------------
// Pelota parada y penal
// ---------------------------------------------------------------------------

/// Límite legal de retención del arquero con las manos en su área.
///
/// Ley 12.2: si el arquero controla el balón con las manos más de ocho
/// segundos, el rival saca de esquina. El motor lleva la cuenta
/// ([`rb_sim::MatchEngine::keeper_hold_seconds`]) y el HUD la muestra.
pub const KEEPER_HOLD_LIMIT_SECONDS: f32 = 8.0;

/// Aviso en pantalla de la regla de los ocho segundos del arquero.
#[derive(Debug, Clone, PartialEq)]
pub struct KeeperHoldWarning {
    /// Equipo del arquero (0 local, 1 visitante).
    pub team: usize,
    /// Nombre corto del equipo, para el texto.
    pub team_name: String,
    /// Segundos que lleva reteniendo el balón.
    pub held: f32,
    /// Segundos que le quedan antes de que el rival saque de esquina.
    pub remaining: f32,
    /// Fracción retenida de los ocho segundos, en `[0, 1]`.
    pub fraction: f32,
    /// Texto listo para el HUD.
    pub text: String,
    /// Queda poco tiempo: el aviso se pinta en rojo.
    pub urgent: bool,
}

/// Aviso del arquero que está reteniendo el balón con las manos, si hay uno.
///
/// Sólo un arquero puede tener el balón en las manos a la vez: se recorren los
/// dos equipos y se devuelve el primero con retención en curso.
pub fn keeper_hold_warning(engine: &MatchEngine) -> Option<KeeperHoldWarning> {
    (0..2).find_map(|team| {
        keeper_hold_warning_for(team, &engine.teams[team].short_name, engine.keeper_hold_seconds(team))
    })
}

/// Aviso para un equipo y una retención dados, sin motor: se puede probar sin
/// abrir ventana. `None` si el arquero no tiene el balón en las manos.
pub fn keeper_hold_warning_for(
    team: usize,
    team_name: &str,
    held: f32,
) -> Option<KeeperHoldWarning> {
    if !held.is_finite() || held <= 0.0 {
        return None;
    }
    let held = held.min(KEEPER_HOLD_LIMIT_SECONDS);
    let remaining = (KEEPER_HOLD_LIMIT_SECONDS - held).max(0.0);
    Some(KeeperHoldWarning {
        team,
        team_name: team_name.to_string(),
        held,
        remaining,
        fraction: held / KEEPER_HOLD_LIMIT_SECONDS,
        text: format!("ARQUERO {team_name}: {remaining:.1} s para sacar"),
        urgent: remaining <= 2.0,
    })
}

/// Dibuja el aviso de los ocho segundos encima del HUD del partido.
///
/// Va centrado arriba de la placa del jugador controlado, con una barra que
/// avanza hacia el límite y pasa a rojo cuando queda poco tiempo.
pub fn draw_keeper_hold_warning(fb: &mut Framebuffer, engine: &MatchEngine) {
    if let Some(warning) = keeper_hold_warning(engine) {
        draw_keeper_hold_card(fb, &warning);
    }
}

/// Dibuja un aviso del arquero ya calculado.
///
/// Separado del motor para que las capturas de QA puedan mostrar el aviso sin
/// tener que simular una retención real.
pub fn draw_keeper_hold_card(fb: &mut Framebuffer, warning: &KeeperHoldWarning) {
    let layout = rb_render::HudLayout::for_framebuffer(fb);
    let scale = layout.text_scale.max(1);
    let (x, y, width, height) = keeper_hold_card_box(fb, warning);
    let bar_h = (layout.unit / 2).max(3);
    let edge = if warning.urgent {
        Color::rgb(240, 80, 60)
    } else {
        Color::rgb(250, 210, 60)
    };
    fb.fill_rounded_rect(x, y, width, height, 6, Color::rgb(8, 14, 18));
    fb.draw_rect(x, y, width, height, edge);
    text::draw_text_centered(
        fb,
        x + width / 2,
        y + layout.pad,
        &warning.text,
        Color::WHITE,
        scale,
    );
    // Barra: lo retenido avanza hacia el límite y el color es lo que queda.
    let bar_w = width - layout.pad * 2;
    let bar_y = y + height - bar_h - layout.pad / 2;
    fb.fill_rect(
        x + layout.pad,
        bar_y,
        bar_w,
        bar_h,
        Color::rgb(24, 32, 40),
    );
    fb.fill_rect(
        x + layout.pad,
        bar_y,
        (bar_w as f32 * warning.fraction) as i32,
        bar_h,
        timer_color(1.0 - warning.fraction),
    );
}

/// Caja del aviso del arquero `(x, y, ancho, alto)`.
///
/// La comparten el dibujo y el recorte de mallas 3D.
fn keeper_hold_card_box(fb: &Framebuffer, warning: &KeeperHoldWarning) -> (i32, i32, i32, i32) {
    let layout = rb_render::HudLayout::for_framebuffer(fb);
    let scale = layout.text_scale.max(1);
    let bar_h = (layout.unit / 2).max(3);
    let width = (text::text_width(&warning.text, scale) + layout.pad * 2).max(layout.unit * 40);
    let height = text::text_height(scale) + bar_h + layout.pad * 2;
    let (_, plate_y, _, _) = layout.name_plate();
    (
        (fb.width() as i32 - width) / 2,
        plate_y - height - layout.unit,
        width,
        height,
    )
}

/// Zona del aviso del arquero, para que las figuras 3D no lo tapen.
pub fn keeper_hold_rect(fb: &Framebuffer, engine: &MatchEngine) -> Option<(i32, i32, i32, i32)> {
    keeper_hold_warning(engine).map(|warning| keeper_hold_card_box(fb, &warning))
}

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

/// Dibuja el panel de decisión de una pelota parada humana.
///
/// El panel muestra la jugada, quién la ejecuta, la mira, la potencia, las
/// opciones y las teclas de cada dispositivo. El dibujo y la lógica viven en
/// [`crate::setpiece_ui`], compartidos con las capturas de QA.
///
/// `charge` es la potencia que se está cargando en este instante (0 si no se
/// mantiene el botón de remate): se muestra en lugar de la última confirmada.
#[allow(dead_code)] // Atajo para tests y capturas: el partido pasa los dispositivos reales.
pub fn draw_set_piece_hud(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    profile: ControlProfile,
    charge: f32,
) {
    draw_set_piece_hud_with_devices(
        fb,
        engine,
        profile,
        charge,
        crate::setpiece_ui::SetPieceDevices::all(),
    );
}

/// Igual que [`draw_set_piece_hud`] pero indicando qué dispositivos están
/// conectados (teclado, mouse, gamepad) para mostrar sus teclas.
pub fn draw_set_piece_hud_with_devices(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    profile: ControlProfile,
    charge: f32,
    devices: crate::setpiece_ui::SetPieceDevices,
) {
    let Some(view) = crate::setpiece_ui::SetPieceView::from_engine(
        engine,
        engine.human_team(),
        charge,
        devices,
    ) else {
        return;
    };
    let actions: Vec<rb_sim::SetPieceAction> =
        view.options.iter().map(|option| option.action).collect();
    let layout = crate::setpiece_ui::layout(
        fb.width() as i32,
        fb.height() as i32,
        view.role == crate::setpiece_ui::SetPieceRoleView::Keeper,
        &actions,
        view.power_matters,
    );
    crate::setpiece_ui::draw(fb, &view, &layout, profile);
}

/// Rectángulo del panel de pelota parada `(x, y, ancho, alto)`, si hay uno.
///
/// El panel se dibuja opaco encima de la escena: la capa de ventana lo usa
/// para no dejar que las figuras 3D se pinten encima (en el camino GPU las
/// mallas se presentan después del framebuffer 2D).
pub fn set_piece_panel_rect(
    engine: &MatchEngine,
    _profile: ControlProfile,
    devices: crate::setpiece_ui::SetPieceDevices,
    width: i32,
    height: i32,
) -> Option<(i32, i32, i32, i32)> {
    let view = crate::setpiece_ui::SetPieceView::from_engine(
        engine,
        engine.human_team(),
        0.0,
        devices,
    )?;
    let actions: Vec<rb_sim::SetPieceAction> =
        view.options.iter().map(|option| option.action).collect();
    let layout = crate::setpiece_ui::layout(
        width,
        height,
        view.role == crate::setpiece_ui::SetPieceRoleView::Keeper,
        &actions,
        view.power_matters,
    );
    let panel = layout.panel;
    Some((
        panel.min.x as i32,
        panel.min.y as i32,
        panel.width() as i32,
        panel.height() as i32,
    ))
}

/// Ayuda de pie del HUD durante una pelota parada (reemplaza la genérica).
pub fn set_piece_hint(
    engine: &MatchEngine,
    profile: ControlProfile,
    devices: crate::setpiece_ui::SetPieceDevices,
) -> Option<String> {
    use crate::setpiece_ui::{SetPieceRoleView, SetPieceView};
    let view = SetPieceView::from_engine(engine, engine.human_team(), 0.0, devices)?;
    let move_label = profile.move_label();
    Some(match view.role {
        SetPieceRoleView::Keeper => format!(
            "Penal (arquero): {move_label} o stick elegir palo · Palo: {} · Esc pausa",
            view.zone_label
        ),
        SetPieceRoleView::Shooter => {
            // Las teclas son las mismas del chip de cada opción del panel.
            let keys: Vec<String> = view
                .options
                .iter()
                .map(|option| {
                    format!(
                        "{} {}",
                        devices.option_key_label(profile, option.action),
                        option.label
                    )
                })
                .collect();
            // Altura del remate: modificadores del remate (o stick derecho).
            let height = if view.has_shot() {
                let modifiers = match profile {
                    ControlProfile::Classic => "Ctrl/Shift",
                    ControlProfile::Pes => "Q/Shift",
                };
                format!(" · {modifiers} o stick der. altura ({})", view.height_label())
            } else {
                String::new()
            };
            format!(
                "{move_label} apuntar · {}{height} · Esc pausa",
                keys.join(" · ")
            )
        }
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

/// Zona del cartel del resultado de un penal, si está visible.
///
/// Misma caja que [`draw_penalty_result`] (el texto va adentro): el recorte de
/// mallas 3D la usa para que las figuras no tapen el cartel.
pub fn penalty_result_rect(
    fb: &Framebuffer,
    kind: rb_ui::PenaltyResultKind,
    age: f32,
) -> Option<(i32, i32, i32, i32)> {
    if age < 0.0 || age > kind.seconds() {
        return None;
    }
    let width = text::text_width(kind.headline(), 4).max(text::text_width(kind.detail(), 1));
    let box_h = text::text_height(4) + 46;
    Some(((fb.width() as i32 - width) / 2 - 24, 210 - 16, width + 48, box_h))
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
        let hint =
            set_piece_hint(&shooter, ControlProfile::Classic, crate::setpiece_ui::SetPieceDevices::all())
                .expect("hay penal");
        assert!(hint.contains('J') && hint.contains("Rematar"), "{hint}");
        let keeper = penalty_engine(1);
        let hint =
            set_piece_hint(&keeper, ControlProfile::Pes, crate::setpiece_ui::SetPieceDevices::all())
                .expect("hay penal");
        assert!(hint.contains("arquero") && hint.contains("palo"), "{hint}");
    }

    #[test]
    fn subtitles_never_overlap_the_set_piece_panel() {
        let engine = penalty_engine(0);
        let profile = ControlProfile::Classic;
        let devices = crate::setpiece_ui::SetPieceDevices::all();
        for (width, height) in [(640, 360), (1280, 720), (1920, 1080)] {
            let panel = set_piece_panel_rect(&engine, profile, devices, width, height)
                .expect("panel de pelota parada");
            let fb = Framebuffer::new(width as usize, height as usize);
            let mut feed = crate::match_wire::SubtitleFeed::default();
            let mut subtitle = crate::match_wire::Subtitle::new(
                "Un centro al área",
                rb_audio::NarrativeCategory::Style,
            );
            subtitle.age = 0.5;
            feed.push(subtitle);
            let settings = crate::match_wire::CommentarySettings::default();
            let (x, y, w, h) =
                crate::match_wire::subtitles_rect(&fb, &feed, settings, Some(panel.1))
                    .expect("subtítulo visible");
            let overlap_x = x < panel.0 + panel.2 && x + w > panel.0;
            let overlap_y = y < panel.1 + panel.3 && y + h > panel.1;
            assert!(
                !(overlap_x && overlap_y),
                "{width}x{height}: subtítulos {y}+{h} pisan el panel {panel:?}"
            );
            assert!(y >= 0, "{width}x{height}: subtítulo fuera de pantalla");
        }
    }

    #[test]
    fn fill_hud_brings_controlled_player_cards_and_event() {
        let mut engine = engine_for_rules();
        engine.set_human_team(Some(0));
        // Un par de cuadros para que el motor asiente el jugador controlado.
        engine.step(1.0 / 60.0);
        let mut hud = HudState::new("Local", "Visitante");
        hud.home_color = Color::rgb(200, 40, 40);
        fill_hud(&mut hud, &engine);
        let controlled = hud.controlled.as_ref().expect("hay jugador controlado");
        assert!(!controlled.name.is_empty());
        assert!(controlled.number <= 99);
        assert!((0.0..=1.0).contains(&controlled.stamina));
        assert_eq!(controlled.color, hud.home_color);
        // El momentum del HUD es el del motor, listo para el indicador.
        assert_eq!(hud.momentum, [engine.momentum(0), engine.momentum(1)]);
        assert!(hud.momentum.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn team_cards_count_yellows_and_sendings_off() {
        let mut engine = engine_for_rules();
        assert_eq!(team_cards(&engine), [CardTally::default(); 2]);
        engine.teams[0].players[3].yellow_cards = 1;
        engine.teams[0].players[5].yellow_cards = 2;
        engine.teams[1].players[4].sent_off = true;
        let cards = team_cards(&engine);
        assert_eq!(cards[0].yellows, 3, "la placa satura en tres amarillas");
        assert!(!cards[0].red);
        assert!(cards[1].red);
        // Más de tres amarillas no rompe el estado de placa de PES.
        engine.teams[0].players[6].yellow_cards = 2;
        assert_eq!(team_cards(&engine)[0].yellows, 3);
    }

    #[test]
    fn latest_event_uses_the_last_described_event() {
        let mut engine = engine_for_rules();
        // Sin eventos no hay cartel.
        assert_eq!(latest_event(&engine), None);
        // Un partido completo genera eventos con texto: el cartel toma el
        // último que se puede describir (al final manda la fase).
        engine.set_time_scale(rb_sim::DEFAULT_TIME_SCALE);
        engine.simulate_to_end();
        let event = latest_event(&engine).expect("el partido generó eventos");
        assert!(!event.label.is_empty());
        assert_eq!(event.label, "Final");
        assert_eq!(event.life, 1.0);
    }

    #[test]
    fn half_time_banner_only_shows_between_halves() {
        use rb_sim::{MatchEvent, MatchPhase};
        let mut engine = engine_for_rules();
        // Entretiempo: la fase manda aunque el reloj ya marque la 2.ª mitad.
        engine.clock.half = 2;
        engine.clock.elapsed = 45.0 * 60.0 + 60.0;
        engine.phase = MatchPhase::HalfTime;
        engine.events.push(MatchEvent {
            minute: 46.0,
            kind: MatchEventKind::HalfTime,
        });
        let banner = latest_event(&engine).expect("cartel del entretiempo");
        assert_eq!(banner.label, "Entretiempo");
        // Ya en juego, 2T 52': el cartel del entretiempo no puede sobrevivir.
        engine.phase = MatchPhase::Playing;
        engine.clock.elapsed = 52.0 * 60.0;
        assert_eq!(latest_event(&engine), None);
        // Un evento reciente sí se muestra, y se apaga con el correr del reloj.
        engine.events.push(MatchEvent {
            minute: 52.0,
            kind: MatchEventKind::PenaltyAwarded {
                team: engine.teams[0].team_id,
            },
        });
        let fresh = latest_event(&engine).expect("evento reciente");
        assert!(fresh.life > 0.9, "recién ocurrido: {}", fresh.life);
        engine.clock.elapsed = 58.0 * 60.0;
        assert_eq!(latest_event(&engine), None, "a los 7 s el cartel se apagó");
    }

    #[test]
    fn extra_time_breaks_announce_their_own_phase() {
        use rb_sim::MatchPhase;
        let mut engine = engine_for_rules();
        // Fin del tiempo reglamentario: descanso previo a la 1.ª parte del alargue.
        engine.clock.half = 3;
        engine.clock.elapsed = 90.0 * 60.0 + 180.0;
        engine.phase = MatchPhase::ExtraTimeBreak;
        assert_eq!(latest_event(&engine).unwrap().label, "Fin de los 90");
        // Descanso entre las dos partes del alargue.
        engine.clock.half = 4;
        engine.clock.elapsed = 105.0 * 60.0 + 240.0;
        assert_eq!(latest_event(&engine).unwrap().label, "Descanso ET");
        // Jugando el alargue no hay cartel de descanso.
        engine.phase = MatchPhase::Playing;
        assert_ne!(
            latest_event(&engine).map(|event| event.label),
            Some("Entretiempo".to_string())
        );
    }

    #[test]
    fn seconds_into_half_discounts_closed_halves_and_their_stoppage() {
        use rb_sim::MatchEvent;
        let mut engine = engine_for_rules();
        engine.clock.half = 2;
        // Segundo tiempo: 45 minutos de la 1.ª mitad + 2 de descuento + 5 jugados.
        engine.events.push(MatchEvent {
            minute: 45.0,
            kind: MatchEventKind::AddedTime { seconds: 120 },
        });
        engine.clock.elapsed = 45.0 * 60.0 + 120.0 + 5.0 * 60.0;
        assert!((seconds_into_half(&engine) - 5.0 * 60.0).abs() < 0.01);
        assert_eq!(clock_added_time(&engine), 0, "todavía no hay descuento en 2T");
        engine.clock.elapsed += 40.0 * 60.0;
        let added = clock_added_time(&engine);
        assert!(added > 0, "en el final de la mitad se anuncia el descuento");
    }

    #[test]
    fn hud_clock_labels_every_phase() {
        use rb_sim::{MatchEvent, MatchPhase};
        let mut engine = engine_for_rules();
        // Descuentos anunciados: 1T +2 y 2T +3.
        for seconds in [120u16, 180] {
            engine.events.push(MatchEvent {
                minute: 0.0,
                kind: MatchEventKind::AddedTime { seconds },
            });
        }
        let label = |engine: &MatchEngine| {
            let (half, seconds) = hud_clock(engine);
            format!(
                "{} {}",
                rb_render::half_label(half),
                rb_render::format_match_minute(seconds, half, engine.half_clock())
            )
        };
        // 2T en juego: minuto 52, no un acumulado de 97.
        engine.clock.half = 2;
        engine.clock.elapsed = 45.0 * 60.0 + 120.0 + 7.0 * 60.0;
        engine.phase = MatchPhase::Playing;
        assert_eq!(label(&engine), "2T 52'");
        // Entretiempo: el reloj queda en el cierre de la 1.ª mitad.
        engine.clock.elapsed = 45.0 * 60.0 + 120.0;
        engine.phase = MatchPhase::HalfTime;
        assert_eq!(label(&engine), "1T 45+2'");
        // Fin del tiempo reglamentario: 2.ª mitad cerrada en 90+3.
        engine.clock.half = 3;
        engine.clock.elapsed = 90.0 * 60.0 + 300.0;
        engine.phase = MatchPhase::ExtraTimeBreak;
        assert_eq!(label(&engine), "2T 90+3'");
        // Descanso entre las partes del alargue: 1.ª parte cerrada en 105+.
        engine.events.push(MatchEvent {
            minute: 0.0,
            kind: MatchEventKind::AddedTime { seconds: 60 },
        });
        engine.clock.half = 4;
        engine.clock.elapsed = 105.0 * 60.0 + 360.0;
        engine.phase = MatchPhase::ExtraTimeBreak;
        assert_eq!(label(&engine), "ET1 105+1'");
        // Jugando el alargue el reloj sigue sumando sobre 105 y 120.
        engine.clock.half = 3;
        engine.clock.elapsed = 90.0 * 60.0 + 300.0 + 10.0 * 60.0;
        engine.phase = MatchPhase::Playing;
        assert_eq!(label(&engine), "ET1 100'");
        engine.clock.half = 4;
        engine.clock.elapsed = 105.0 * 60.0 + 360.0 + 15.0 * 60.0 + 95.0;
        assert_eq!(label(&engine), "ET2 120+2'");

        // Mitades cortas: con 5' por tiempo el segundo tiempo arranca en 5' y
        // el descuento se marca sobre 10', no sobre 45/90.
        engine.config.rules.match_minutes = 10;
        engine.events.clear();
        engine.clock.half = 1;
        engine.clock.elapsed = 2.0 * 60.0;
        engine.phase = MatchPhase::Playing;
        assert_eq!(label(&engine), "1T 2'");
        engine.clock.half = 2;
        engine.clock.elapsed = 5.0 * 60.0 + 3.0 * 60.0;
        assert_eq!(label(&engine), "2T 8'");
        engine.clock.elapsed = 5.0 * 60.0 + 5.0 * 60.0 + 31.0;
        assert_eq!(label(&engine), "2T 10+1'");
    }

    #[test]
    fn keeper_hold_warning_counts_down_the_eight_seconds() {
        assert_eq!(keeper_hold_warning_for(0, "Local", 0.0), None);
        assert_eq!(keeper_hold_warning_for(0, "Local", -1.0), None);
        let warning = keeper_hold_warning_for(0, "Local", 3.0).expect("aviso");
        assert_eq!(warning.held, 3.0);
        assert_eq!(warning.remaining, 5.0);
        assert!((warning.fraction - 0.375).abs() < 1e-6);
        assert_eq!(warning.text, "ARQUERO Local: 5.0 s para sacar");
        assert!(!warning.urgent);
        // Queda poco: el aviso se vuelve urgente (rojo).
        let urgent = keeper_hold_warning_for(1, "Visita", 7.5).unwrap();
        assert!(urgent.urgent);
        assert_eq!(urgent.remaining, 0.5);
        // Pasado el límite no se muestran números negativos.
        let late = keeper_hold_warning_for(0, "Local", 9.9).unwrap();
        assert_eq!(late.fraction, 1.0);
        assert_eq!(late.remaining, 0.0);
    }

    #[test]
    fn keeper_hold_warning_reads_the_engine() {
        let engine = engine_for_rules();
        // Sin arquero reteniendo el balón no hay aviso.
        assert_eq!(keeper_hold_warning(&engine), None);
        assert_eq!(engine.keeper_hold_seconds(0), 0.0);
        assert_eq!(engine.keeper_hold_seconds(1), 0.0);
    }

    #[test]
    fn keeper_hold_card_draws_over_the_hud() {
        let mut fb = Framebuffer::new(1280, 720);
        fb.clear(Color::BLACK);
        let before: Vec<u32> = fb.pixels().to_vec();
        let warning = keeper_hold_warning_for(0, "Local", 3.0).expect("aviso");
        draw_keeper_hold_card(&mut fb, &warning);
        assert_ne!(fb.pixels(), before.as_slice(), "el aviso se pinta");
    }

    #[test]
    fn event_feed_rect_follows_the_drawn_lines() {
        let fb = Framebuffer::new(1280, 720);
        assert_eq!(event_feed_rect(&fb, &[]), None);
        let feed = vec![
            ("GOL · 63' J. Pérez".to_string(), 0.5),
            ("ATAJADA · R. Gómez".to_string(), 1.0),
        ];
        let (x, y, w, h) = event_feed_rect(&fb, &feed).expect("hay feed");
        assert_eq!(x, 12);
        // Dos líneas: la de abajo en el pie y la de arriba 14 px más arriba.
        assert_eq!(y, 720 - 48 - 14 - 2);
        assert_eq!(h, 14 + text::text_height(1) + 4);
        // El ancho cubre la línea más larga.
        assert!(w >= text::text_width("ATAJADA · R. Gómez", 1));
        assert!(x + w < 1280);
        // Muchas líneas: se recortan a las que se dibujan.
        let crowded: Vec<(String, f32)> = (0..12)
            .map(|index| (format!("Evento {index}"), index as f32 * 0.1))
            .collect();
        let (_, y2, _, h2) = event_feed_rect(&fb, &crowded).unwrap();
        assert_eq!(h2, (FEED_LINES as i32 - 1) * 14 + text::text_height(1) + 4);
        assert_eq!(y2, 720 - 48 - (FEED_LINES as i32 - 1) * 14 - 2);
        // Una entrada que ya cumplió su vida no se dibuja ni agranda el rect.
        let expired = vec![
            ("Viejo".to_string(), FEED_LIFETIME),
            ("Nuevo".to_string(), 0.0),
        ];
        let (_, y3, _, h3) = event_feed_rect(&fb, &expired).unwrap();
        assert_eq!(h3, text::text_height(1) + 4);
        assert_eq!(y3, 720 - 48 - 2);
    }

    #[test]
    fn penalty_result_rect_is_visible_only_while_the_card_lives() {
        let fb = Framebuffer::new(1280, 720);
        let kind = rb_ui::PenaltyResultKind::Goal;
        assert_eq!(penalty_result_rect(&fb, kind, -0.1), None);
        assert_eq!(penalty_result_rect(&fb, kind, kind.seconds() + 0.1), None);
        let (x, y, w, h) = penalty_result_rect(&fb, kind, 0.5).expect("cartel visible");
        assert!(x > 0 && x + w < 1280, "centrado y dentro de pantalla");
        assert_eq!(y, 210 - 16);
        assert_eq!(h, text::text_height(4) + 46);
        // El ancho cubre también el detalle, que se dibuja en escala 1.
        assert!(w >= text::text_width(kind.detail(), 1) + 48);
    }

    #[test]
    fn keeper_hold_rect_covers_the_warning_card() {
        let fb = Framebuffer::new(1280, 720);
        let warning = keeper_hold_warning_for(0, "Local", 3.0).expect("aviso");
        let (x, y, w, h) = keeper_hold_card_box(&fb, &warning);
        assert!(x > 0 && x + w < 1280, "el aviso entra a lo ancho");
        assert!(y > 0 && y + h < 720, "el aviso entra a lo alto");
        // Sin retención del arquero no hay zona que recortar.
        let engine = engine_for_rules();
        assert_eq!(keeper_hold_rect(&fb, &engine), None);
    }
}
