//! HUD de partido por widgets.
//!
//! PES 2017 no tiene "un HUD": tiene 54 clases del namespace `match2D`
//! (reloj, tanteo, tanteo de penales, placa de nombre, cursor, stamina, radar,
//! carteles de tarjeta y evento...). Rustball dibujaba todo en una sola
//! función; acá se parte en widgets que se dibujan por separado y los compone
//! [`MatchHud`]. Cada widget recibe el mismo [`HudLayout`] (escala derivada del
//! framebuffer) y lee sólo la parte de [`HudState`] que le corresponde.
//!
//! La captura "antes/después" del QA visual sale de la misma composición: con
//! el estado mínimo (marcador y reloj) el HUD se ve como antes; con placa de
//! nombre, stamina, tarjetas y evento se ve el HUD rico.

use rb_core::math::Vec2;

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::hud_modern::{draw_radar_modern, RadarModern};
use crate::pitch::{
    draw_radar, format_match_clock, half_label, half_progress, HudState, PlayerSprite,
};
use crate::text;

// ---------------------------------------------------------------------------
// Estado de los widgets nuevos
// ---------------------------------------------------------------------------

/// Jugador controlado que muestran la placa de nombre y la barra de stamina.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlledPlayer {
    pub number: u8,
    pub name: String,
    /// Energía restante 0..1.
    pub stamina: f32,
    /// Color del equipo del jugador.
    pub color: Color,
}

/// Tarjetas de un equipo: amarillas acumuladas y roja(s).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CardTally {
    pub yellows: u8,
    pub red: bool,
}

/// Placa de tarjetas que dibuja el HUD, alineada con los estados de PES
/// (`penaltyCard_none`, `_yellow`, `_red`, `_y1`, `_r1`, `_y2`, `_y1r1`,
/// `_y3`, `_y2r1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardState {
    None,
    Yellow,
    Red,
    /// Dos amarillas (el jugador ya está expulsado).
    Yellow2,
    /// Amarilla + roja (segunda amarilla mostrada como roja).
    YellowRed,
    /// Tres amarillas.
    Yellow3,
    /// Dos amarillas + roja.
    Yellow2Red,
}

impl CardState {
    /// Estado de la placa a partir de las tarjetas acumuladas.
    ///
    /// La segunda amarilla expulsa: la placa lo muestra como amarilla + roja
    /// (`y1r1`) igual que PES, sin esperar a que la simulación sume la roja.
    pub fn from_tally(tally: CardTally) -> Self {
        let yellows = tally.yellows;
        match (yellows, tally.red) {
            (0, false) => CardState::None,
            (0, true) => CardState::Red,
            (1, false) => CardState::Yellow,
            (1, true) => CardState::YellowRed,
            (2, false) => CardState::Yellow2,
            (2, true) => CardState::Yellow2Red,
            (_, false) => CardState::Yellow3,
            (_, true) => CardState::Yellow2Red,
        }
    }

    /// Amarillas que muestra la placa (máximo 3).
    pub fn yellow_marks(self) -> u8 {
        match self {
            CardState::None | CardState::Red => 0,
            CardState::Yellow | CardState::YellowRed => 1,
            CardState::Yellow2 | CardState::Yellow2Red => 2,
            CardState::Yellow3 => 3,
        }
    }

    /// La placa muestra además una roja.
    pub fn shows_red(self) -> bool {
        matches!(
            self,
            CardState::Red | CardState::YellowRed | CardState::Yellow2Red
        )
    }
}

/// Evento breve que muestra el ticker del HUD.
#[derive(Debug, Clone, PartialEq)]
pub struct HudEvent {
    pub label: String,
    /// Vida restante 0..1: a 0 el cartel desaparece y en el medio se apaga.
    pub life: f32,
}

impl HudEvent {
    pub fn new(label: impl Into<String>, life: f32) -> Self {
        Self {
            label: label.into(),
            life: if life.is_finite() {
                life.clamp(0.0, 1.0)
            } else {
                0.0
            },
        }
    }

    /// Opacidad del cartel: entra rápido y se apaga en el último tercio.
    pub fn opacity(&self) -> f32 {
        (self.life / 0.35).clamp(0.0, 1.0)
    }
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

/// Rectángulo de pantalla `(x, y, ancho, alto)`.
pub type HudRect = (i32, i32, i32, i32);

/// Escala y regiones del HUD para un framebuffer.
///
/// Todas las piezas derivan del mismo `unit` (alto / 180) para que el HUD se
/// adapte a cualquier resolución sin tocar la lógica de cada widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudLayout {
    pub width: i32,
    pub height: i32,
    pub unit: i32,
    pub pad: i32,
    pub text_scale: i32,
    pub minute_scale: i32,
}

impl HudLayout {
    pub fn for_framebuffer(fb: &Framebuffer) -> Self {
        let width = fb.width() as i32;
        let height = fb.height() as i32;
        let unit = (height / 180).clamp(2, 8);
        Self {
            width,
            height,
            unit,
            pad: unit * 3,
            text_scale: (unit / 2).max(1),
            minute_scale: (unit * 2 / 3).max(1),
        }
    }

    /// Marcador arriba a la izquierda.
    pub fn scoreboard(&self) -> HudRect {
        let board_w = (self.unit * 80).min((self.width - self.pad * 2).max(self.unit * 16));
        (self.pad, self.pad, board_w, self.unit * 16)
    }

    /// Reloj arriba al centro.
    pub fn clock(&self) -> HudRect {
        let clock_w = (self.unit * 30).min(self.width - self.pad * 2);
        ((self.width - clock_w) / 2, self.pad, clock_w, self.unit * 11)
    }

    /// Placa de tarjetas justo debajo del marcador.
    pub fn cards(&self) -> HudRect {
        let (bx, by, _, bh) = self.scoreboard();
        (bx, by + bh + self.unit, self.unit * 30, self.unit * 4)
    }

    /// Ticker de evento debajo del reloj.
    pub fn event_ticker(&self) -> HudRect {
        let (cx, cy, cw, ch) = self.clock();
        let width = (self.unit * 44).min(self.width - self.pad * 2);
        (cx + (cw - width) / 2, cy + ch + self.unit, width, self.unit * 5)
    }

    /// Indicador de momentum debajo del ticker de evento.
    pub fn momentum(&self) -> HudRect {
        let (ex, ey, ew, eh) = self.event_ticker();
        let width = (self.unit * 30).min(self.width - self.pad * 2);
        (
            ex + (ew - width) / 2,
            ey + eh + self.unit / 2,
            width,
            (self.unit * 2).max(4),
        )
    }

    /// Placa del jugador controlado abajo al centro.
    pub fn name_plate(&self) -> HudRect {
        let width = (self.unit * 38).min(self.width - self.pad * 2);
        let height = self.unit * 5;
        let x = (self.width - width) / 2;
        let y = self.height - self.pad - height * 3;
        (x, y, width, height)
    }

    /// Barra de stamina debajo de la placa de nombre.
    pub fn stamina(&self) -> HudRect {
        let (nx, ny, nw, nh) = self.name_plate();
        (nx, ny + nh + self.unit / 2, nw, (self.unit * 3 / 2).max(2))
    }

    /// Radar (minimapa) abajo a la derecha.
    pub fn radar(&self) -> HudRect {
        let radar_w = self.unit * 36;
        let radar_h = (radar_w as f32 * crate::pitch::PITCH_WIDTH
            / crate::pitch::PITCH_LENGTH) as i32;
        (
            self.width - radar_w - self.pad,
            self.height - radar_h - self.pad,
            radar_w,
            radar_h,
        )
    }

    /// Regiones del HUD con nombre, para verificar que no se pisen.
    pub fn regions(&self) -> [(&'static str, HudRect); 8] {
        [
            ("scoreboard", self.scoreboard()),
            ("clock", self.clock()),
            ("cards", self.cards()),
            ("event", self.event_ticker()),
            ("momentum", self.momentum()),
            ("name_plate", self.name_plate()),
            ("stamina", self.stamina()),
            ("radar", self.radar()),
        ]
    }
}

// ---------------------------------------------------------------------------
// Widgets
// ---------------------------------------------------------------------------

/// Contrato mínimo de una pieza del HUD: se dibuja sola sobre el framebuffer.
pub trait HudWidget {
    fn draw(&self, fb: &mut Framebuffer, layout: &HudLayout);
}

const PANEL_BG: Color = Color::rgb(16, 22, 30);
const PANEL_SHADOW: Color = Color::rgb(4, 8, 12);
const CARD_YELLOW: Color = Color::rgb(250, 208, 48);
const CARD_RED: Color = Color::rgb(226, 54, 44);
const ADDED_TIME_COLOR: Color = Color::rgb(240, 210, 90);

/// Marcador: escudos, nombres, tanteo y barra partida de colores.
pub struct ScoreboardWidget<'a> {
    pub hud: &'a HudState,
}

impl HudWidget for ScoreboardWidget<'_> {
    fn draw(&self, fb: &mut Framebuffer, layout: &HudLayout) {
        let hud = self.hud;
        let unit = layout.unit;
        let (bx, by, board_w, board_h) = layout.scoreboard();
        // Sombra del panel para despegarlo del césped.
        fb.fill_rounded_rect(
            bx + 1,
            by + 2,
            board_w,
            board_h,
            unit * 2,
            PANEL_SHADOW,
        );
        fb.fill_rounded_rect(bx, by, board_w, board_h, unit * 2, PANEL_BG);
        // Brillo arriba y sombra abajo: el panel gana volumen sin dejar de ser plano.
        fb.blend_rect(
            bx + unit,
            by + 1,
            board_w - unit * 2,
            (unit / 2).max(1),
            Color::WHITE,
            0.08,
        );
        fb.blend_rect(
            bx + unit,
            by + board_h - (unit / 2).max(1) - 1,
            board_w - unit * 2,
            (unit / 2).max(1),
            Color::BLACK,
            0.28,
        );
        // Franjas de color de cada equipo en los extremos.
        fb.fill_rect(bx, by, unit * 2, board_h, hud.home_color);
        fb.fill_rect(
            bx + board_w - unit * 2,
            by,
            unit * 2,
            board_h,
            hud.away_color,
        );

        // Escudos de cada equipo: estilo determinista por nombre de club.
        let crest_size = (unit * 6).max(4);
        let crest_y = by + unit * 2;
        crate::crest::draw_team_crest(
            fb,
            bx + unit * 4,
            crest_y,
            crest_size,
            &hud.home_name,
            hud.home_color,
            hud.home_color.lerp(Color::WHITE, 0.6),
        );
        crate::crest::draw_team_crest(
            fb,
            bx + board_w - unit * 4 - crest_size,
            crest_y,
            crest_size,
            &hud.away_name,
            hud.away_color,
            hud.away_color.lerp(Color::WHITE, 0.6),
        );

        // Nombres junto a cada escudo.
        let name_max = (board_w / 2 - unit * 14).max(unit * 4);
        let home = text::truncate(&hud.home_name.to_uppercase(), name_max, layout.text_scale);
        let away = text::truncate(&hud.away_name.to_uppercase(), name_max, layout.text_scale);
        text::draw_text_shadowed(
            fb,
            bx + unit * 4 + crest_size + unit * 2,
            by + unit * 4,
            &home,
            Color::WHITE,
            layout.text_scale,
        );
        let away_w = text::text_width(&away, layout.text_scale);
        text::draw_text_shadowed(
            fb,
            bx + board_w - unit * 4 - crest_size - unit * 2 - away_w,
            by + unit * 4,
            &away,
            Color::WHITE,
            layout.text_scale,
        );

        // Separador y marcador grande.
        let div_y = by + unit * 8;
        fb.blend_rect(
            bx + unit * 3,
            div_y,
            board_w - unit * 6,
            1,
            Color::WHITE,
            0.16,
        );
        let score = format!("{} - {}", hud.home_score, hud.away_score);
        let score_scale = unit.max(1);
        let score_w = text::text_width(&score, score_scale);
        text::draw_text_shadowed(
            fb,
            bx + board_w / 2 - score_w / 2,
            by + unit * 9,
            &score,
            Color::WHITE,
            score_scale,
        );

        // Barra partida con los colores de cada equipo al pie del marcador.
        let bar_y = by + board_h - unit * 2;
        fb.blend_rect(
            bx + unit * 2,
            bar_y,
            board_w / 2 - unit * 2,
            unit / 2,
            hud.home_color,
            0.85,
        );
        fb.blend_rect(
            bx + board_w / 2,
            bar_y,
            board_w / 2 - unit * 2,
            unit / 2,
            hud.away_color,
            0.85,
        );
    }
}

/// Tiempo añadido que corresponde mostrar junto al reloj.
///
/// El cartel aparece recién en el último minuto de la mitad (PRE-03): el cuarto
/// árbitro lo anuncia al final, no durante todo el partido.
pub fn added_time_badge(hud: &HudState) -> Option<String> {
    if hud.stoppage_seconds == 0 {
        return None;
    }
    // `clock_seconds` es de la mitad actual: el descuento se compara contra su
    // duración reglamentaria efectiva (la que fijó el motor, no 45' fijos).
    let regulation = hud.half_clock.regulation(hud.half) as u32;
    let near_end = hud.clock_seconds + 60 >= regulation;
    near_end.then(|| format!("+{}", hud.stoppage_seconds.div_ceil(60)))
}

/// Reloj: minuto, etiqueta de mitad, descuento y barra de progreso.
pub struct ClockWidget<'a> {
    pub hud: &'a HudState,
}

impl HudWidget for ClockWidget<'_> {
    fn draw(&self, fb: &mut Framebuffer, layout: &HudLayout) {
        let hud = self.hud;
        let unit = layout.unit;
        let (clock_x, clock_y, clock_w, clock_h) = layout.clock();
        fb.fill_rounded_rect(
            clock_x + 1,
            clock_y + 2,
            clock_w,
            clock_h,
            unit,
            PANEL_SHADOW,
        );
        fb.fill_rounded_rect(clock_x, clock_y, clock_w, clock_h, unit, PANEL_BG);
        // Filo superior del reloj, para despegarlo del césped.
        fb.blend_rect(
            clock_x + unit,
            clock_y + 1,
            clock_w - unit * 2,
            1,
            Color::WHITE,
            0.10,
        );
        // Reloj de transmisión: minutos y segundos, no sólo el minuto.
        let minute = format_match_clock(hud.clock_seconds, hud.half, hud.half_clock);
        let minute_scale = layout.minute_scale;
        let minute_w = text::text_width(&minute, minute_scale);
        // Etiqueta de la mitad a la izquierda del reloj (1T, 2T, ET1, ET2).
        let half_name = half_label(hud.half);
        text::draw_text_blended(
            fb,
            clock_x + unit,
            clock_y + unit * 2,
            half_name,
            Color::rgb(150, 168, 190),
            0.9,
            layout.text_scale,
        );
        text::draw_text_shadowed(
            fb,
            clock_x + (clock_w - minute_w) / 2,
            clock_y + unit * 2,
            &minute,
            Color::WHITE,
            minute_scale,
        );

        // Descuento anunciado: se muestra desde el último minuto de la mitad.
        // Va fuera del panel del reloj (a su derecha) para no pisar el minuto,
        // que en el alargue puede ser largo: `120+2'`.
        if let Some(badge) = added_time_badge(hud) {
            text::draw_text_shadowed(
                fb,
                clock_x + clock_w + unit,
                clock_y + (clock_h - text::text_height(layout.text_scale)) / 2,
                &badge,
                ADDED_TIME_COLOR,
                layout.text_scale,
            );
        }

        // Barra de progreso de la mitad.
        let bar_h = (unit / 2).max(1);
        let bar_y = clock_y + clock_h - bar_h - unit;
        let bar_w = (clock_w - unit * 4).max(1);
        fb.fill_rect(
            clock_x + unit * 2,
            bar_y,
            bar_w,
            bar_h,
            Color::rgb(40, 52, 66),
        );
        let progress = half_progress(hud.clock_seconds, hud.half, hud.half_clock);
        fb.fill_rect(
            clock_x + unit * 2,
            bar_y,
            (bar_w as f32 * progress) as i32,
            bar_h,
            hud.home_color.lerp(Color::WHITE, 0.35),
        );
    }
}

/// Tarjetas acumuladas de cada equipo con la placa combinada de PES.
pub struct CardsWidget<'a> {
    pub hud: &'a HudState,
}

impl CardsWidget<'_> {
    fn draw_team(
        &self,
        fb: &mut Framebuffer,
        x: i32,
        y: i32,
        tally: CardTally,
        right_aligned: bool,
        unit: i32,
    ) {
        let state = CardState::from_tally(tally);
        let card_w = unit * 2;
        let card_h = unit * 3;
        let gap = unit / 2;
        let marks = state.yellow_marks() as i32 + i32::from(state.shows_red());
        let total_w = marks * card_w + (marks - 1).max(0) * gap;
        let mut cx = if right_aligned { x - total_w } else { x };
        for _ in 0..state.yellow_marks() {
            fb.fill_rounded_rect(cx, y, card_w, card_h, unit / 2, CARD_YELLOW);
            fb.draw_rect(cx, y, card_w, card_h, CARD_YELLOW.shade(0.7));
            cx += card_w + gap;
        }
        if state.shows_red() {
            fb.fill_rounded_rect(cx, y, card_w, card_h, unit / 2, CARD_RED);
            fb.draw_rect(cx, y, card_w, card_h, CARD_RED.shade(0.7));
        }
    }
}

impl HudWidget for CardsWidget<'_> {
    fn draw(&self, fb: &mut Framebuffer, layout: &HudLayout) {
        let unit = layout.unit;
        let (x, y, w, h) = layout.cards();
        let tally = |index: usize| self.hud.cards.get(index).copied().unwrap_or_default();
        if CardState::from_tally(tally(0)) == CardState::None
            && CardState::from_tally(tally(1)) == CardState::None
        {
            return;
        }
        fb.fill_rounded_rect(x, y, w, h, unit, PANEL_SHADOW);
        fb.fill_rounded_rect(x, y, w - 1, h - 1, unit, PANEL_BG);
        self.draw_team(fb, x + unit, y + (h - unit * 3) / 2, tally(0), false, unit);
        self.draw_team(
            fb,
            x + w - unit,
            y + (h - unit * 3) / 2,
            tally(1),
            true,
            unit,
        );
    }
}

/// Placa de nombre del jugador controlado (estilo `NamePlate` de PES).
pub struct NamePlateWidget<'a> {
    pub hud: &'a HudState,
}

impl HudWidget for NamePlateWidget<'_> {
    fn draw(&self, fb: &mut Framebuffer, layout: &HudLayout) {
        let Some(controlled) = &self.hud.controlled else {
            return;
        };
        let unit = layout.unit;
        let (x, y, w, h) = layout.name_plate();
        fb.fill_rounded_rect(x + 1, y + 2, w, h, unit, PANEL_SHADOW);
        fb.fill_rounded_rect(x, y, w, h, unit, PANEL_BG);
        // Franja del color del equipo a la izquierda.
        fb.fill_rect(x, y, unit * 2, h, controlled.color);
        // Dorsal en un recuadro y nombre al lado.
        let number = format!("{}", controlled.number);
        let number_w = text::text_width(&number, layout.text_scale);
        text::draw_text_shadowed(
            fb,
            x + unit * 3,
            y + (h - text::text_height(layout.text_scale)) / 2,
            &number,
            Color::WHITE,
            layout.text_scale,
        );
        let name_x = x + unit * 3 + number_w + unit * 2;
        let max_w = (x + w - unit) - name_x;
        let name = text::truncate(&controlled.name.to_uppercase(), max_w, layout.text_scale);
        text::draw_text_shadowed(
            fb,
            name_x,
            y + (h - text::text_height(layout.text_scale)) / 2,
            &name,
            Color::WHITE,
            layout.text_scale,
        );
    }
}

/// Barra de stamina del jugador controlado.
pub struct StaminaWidget<'a> {
    pub hud: &'a HudState,
}

impl StaminaWidget<'_> {
    /// Color de la barra según la energía: verde, amarillo y rojo.
    pub fn color(fraction: f32) -> Color {
        let fraction = fraction.clamp(0.0, 1.0);
        if fraction > 0.5 {
            Color::rgb(90, 220, 120)
        } else if fraction > 0.2 {
            Color::rgb(250, 210, 60)
        } else {
            Color::rgb(240, 80, 60)
        }
    }
}

impl HudWidget for StaminaWidget<'_> {
    fn draw(&self, fb: &mut Framebuffer, layout: &HudLayout) {
        let Some(controlled) = &self.hud.controlled else {
            return;
        };
        let (x, y, w, h) = layout.stamina();
        let fraction = if controlled.stamina.is_finite() {
            controlled.stamina.clamp(0.0, 1.0)
        } else {
            0.0
        };
        fb.fill_rounded_rect(x, y, w, h, h / 2, PANEL_SHADOW);
        fb.fill_rounded_rect(x + 1, y + 1, w - 2, h - 2, (h - 2) / 2, Color::rgb(24, 30, 38));
        let fill = ((w - 4) as f32 * fraction) as i32;
        if fill > 0 {
            fb.fill_rounded_rect(
                x + 2,
                y + 2,
                fill,
                (h - 4).max(1),
                ((h - 4).max(1)) / 2,
                Self::color(fraction),
            );
        }
        // Marcas cada 25%: se lee cuánta energía queda de un vistazo.
        for mark in 1..4 {
            let mx = x + 2 + ((w - 4) * mark) / 4;
            fb.blend_rect(mx, y + 1, 1, h - 2, Color::BLACK, 0.45);
        }
    }
}

/// Ticker de evento: el último evento del partido, con vida y desvanecido.
pub struct EventWidget<'a> {
    pub hud: &'a HudState,
}

impl HudWidget for EventWidget<'_> {
    fn draw(&self, fb: &mut Framebuffer, layout: &HudLayout) {
        let Some(event) = &self.hud.event else {
            return;
        };
        let opacity = event.opacity();
        if opacity <= 0.0 {
            return;
        }
        let unit = layout.unit;
        let (x, y, w, h) = layout.event_ticker();
        let label = text::truncate(&event.label, w - unit * 4, layout.text_scale);
        if label.is_empty() {
            return;
        }
        fb.fill_rounded_rect(x, y, w, h, unit, PANEL_SHADOW);
        fb.fill_rounded_rect(x, y, w - 1, h - 1, unit, PANEL_BG);
        // Punto de color a la izquierda, estilo indicador de evento.
        let dot_color = ADDED_TIME_COLOR.lerp(PANEL_BG, 1.0 - opacity);
        fb.fill_circle(x + unit * 2, y + h / 2, (unit / 2).max(2), dot_color);
        let label_w = text::text_width(&label, layout.text_scale);
        text::draw_text_blended(
            fb,
            x + (w - label_w) / 2 + unit,
            y + (h - text::text_height(layout.text_scale)) / 2,
            &label,
            Color::rgb(235, 244, 240),
            opacity,
            layout.text_scale,
        );
    }
}

/// Indicador de momentum: barra de dos colores con el marcador del momento.
///
/// El centro es el equilibrio; el relleno crece hacia el equipo que domina y
/// el marcador blanco muestra el punto exacto. Así se lee de un vistazo quién
/// está empujando el partido, sin números que tapen la cancha.
pub struct MomentumWidget<'a> {
    pub hud: &'a HudState,
}

impl HudWidget for MomentumWidget<'_> {
    fn draw(&self, fb: &mut Framebuffer, layout: &HudLayout) {
        let (x, y, w, h) = layout.momentum();
        let inner_x = x + 2;
        let inner_w = (w - 4).max(1);
        let mid = inner_x + inner_w / 2;
        let track_y = y + 2;
        let track_h = (h - 4).max(1);
        // Balance neto -1..=1: el momentum de un equipo es el opuesto del otro.
        let net = ((self.hud.momentum[0] - self.hud.momentum[1]) * 0.5).clamp(-1.0, 1.0);
        let net = if net.is_finite() { net } else { 0.0 };
        // Marco y fondo.
        fb.fill_rounded_rect(x, y, w, h, h / 2, PANEL_SHADOW);
        fb.fill_rounded_rect(x + 1, y + 1, w - 2, h - 2, (h - 2) / 2, PANEL_BG);
        // Riel: mitad local y mitad visitante, apagadas.
        let left_w = inner_w / 2;
        let right_w = inner_w - left_w;
        fb.fill_rect(inner_x, track_y, left_w, track_h, self.hud.home_color.shade(0.4));
        fb.fill_rect(mid, track_y, right_w, track_h, self.hud.away_color.shade(0.4));
        // Relleno desde el centro hacia el lado que domina.
        let span = ((inner_w as f32 / 2.0) * net.abs()).round() as i32;
        if span > 0 {
            if net > 0.0 {
                fb.fill_rect(mid - span, track_y, span, track_h, self.hud.home_color);
            } else {
                fb.fill_rect(mid, track_y, span, track_h, self.hud.away_color);
            }
        }
        // Muesca central y marcador.
        fb.fill_rect(mid, y + 1, 1, h - 2, Color::rgb(220, 228, 232));
        let marker_x = (mid as f32 + net * (inner_w as f32 / 2.0)).round() as i32;
        fb.fill_rect(marker_x - 1, y, 3, h, Color::WHITE);
    }
}

/// Radar (minimapa) orientado según el ataque del local.
pub struct RadarWidget<'a> {
    pub hud: &'a HudState,
    pub players: &'a [PlayerSprite],
    pub ball: Option<Vec2>,
}

impl HudWidget for RadarWidget<'_> {
    fn draw(&self, fb: &mut Framebuffer, layout: &HudLayout) {
        draw_radar(
            fb,
            layout.radar(),
            self.players,
            self.ball,
            self.hud.attack_direction,
            self.hud.pitch,
        );
    }
}

/// Radar moderno: formas por equipo y balón con estela.
///
/// Recibe las posiciones ya separadas por equipo (el HUD no sabe de equipos;
/// el llamador que armó los sprites sí) para dibujar triángulos del local y
/// círculos del visitante.
pub struct ModernRadarWidget<'a> {
    pub hud: &'a HudState,
    pub home: &'a [Vec2],
    pub away: &'a [Vec2],
    pub ball: Option<Vec2>,
    pub trail: &'a [Vec2],
}

impl HudWidget for ModernRadarWidget<'_> {
    fn draw(&self, fb: &mut Framebuffer, layout: &HudLayout) {
        let radar = RadarModern::new(self.home, self.away)
            .with_attack_direction(self.hud.attack_direction)
            .with_colors(self.hud.home_color, self.hud.away_color)
            .with_pitch(self.hud.pitch);
        let radar = match self.ball {
            Some(ball) => radar.with_ball(ball).with_trail(self.trail),
            None => radar,
        };
        draw_radar_modern(fb, layout.radar(), &radar);
    }
}

/// Composición completa del HUD de partido.
///
/// El orden importa: primero los paneles del marcador y el reloj, después los
/// carteles, y al final la placa y el radar (abajo) para que nada los tape.
pub struct MatchHud<'a> {
    pub hud: &'a HudState,
    pub players: &'a [PlayerSprite],
    pub ball: Option<Vec2>,
    /// Estela del balón que usa el radar moderno.
    pub trail: &'a [Vec2],
    /// Cuántos de `players` son del local: los primeros del arreglo.
    pub home_count: usize,
    /// Usar el radar moderno en lugar del clásico.
    pub modern_radar: bool,
}

impl<'a> MatchHud<'a> {
    pub fn new(hud: &'a HudState, players: &'a [PlayerSprite], ball: Option<Vec2>) -> Self {
        Self {
            hud,
            players,
            ball,
            trail: &[],
            home_count: players.len() / 2,
            modern_radar: false,
        }
    }

    /// Cambia el radar clásico por el moderno (triángulos, círculos y estela).
    pub fn with_modern_radar(mut self, trail: &'a [Vec2], home_count: usize) -> Self {
        self.trail = trail;
        self.home_count = home_count.min(self.players.len());
        self.modern_radar = true;
        self
    }

    pub fn draw(&self, fb: &mut Framebuffer) {
        let layout = HudLayout::for_framebuffer(fb);
        ScoreboardWidget { hud: self.hud }.draw(fb, &layout);
        ClockWidget { hud: self.hud }.draw(fb, &layout);
        CardsWidget { hud: self.hud }.draw(fb, &layout);
        EventWidget { hud: self.hud }.draw(fb, &layout);
        MomentumWidget { hud: self.hud }.draw(fb, &layout);
        NamePlateWidget { hud: self.hud }.draw(fb, &layout);
        StaminaWidget { hud: self.hud }.draw(fb, &layout);
        if self.modern_radar {
            let (home, away) = self.players.split_at(self.home_count.min(self.players.len()));
            let home: Vec<Vec2> = home.iter().map(|player| player.position).collect();
            let away: Vec<Vec2> = away.iter().map(|player| player.position).collect();
            ModernRadarWidget {
                hud: self.hud,
                home: &home,
                away: &away,
                ball: self.ball,
                trail: self.trail,
            }
            .draw(fb, &layout);
        } else {
            RadarWidget {
                hud: self.hud,
                players: self.players,
                ball: self.ball,
            }
            .draw(fb, &layout);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intersects(a: HudRect, b: HudRect) -> bool {
        let (ax, ay, aw, ah) = a;
        let (bx, by, bw, bh) = b;
        ax < bx + bw && bx < ax + aw && ay < by + bh && by < ay + ah
    }

    fn fb() -> Framebuffer {
        Framebuffer::new(1280, 720)
    }

    fn rich_hud() -> HudState {
        let mut hud = HudState::new("Boca Juniors", "River Plate");
        hud.home_score = 2;
        hud.away_score = 1;
        hud.clock_seconds = 22 * 60;
        hud.half = 2;
        hud.controlled = Some(ControlledPlayer {
            number: 10,
            name: "Riquelme".into(),
            stamina: 0.72,
            color: Color::rgb(40, 80, 180),
        });
        hud.cards[0] = CardTally {
            yellows: 2,
            red: false,
        };
        hud.cards[1] = CardTally {
            yellows: 1,
            red: true,
        };
        hud.event = Some(HudEvent::new("Gol de Boca", 1.0));
        hud.momentum = [0.45, -0.45];
        hud
    }

    fn count_color(fb: &Framebuffer, color: Color, rect: HudRect) -> usize {
        let (x, y, w, h) = rect;
        let mut count = 0;
        for py in y..y + h {
            for px in x..x + w {
                if fb.get_pixel(px, py) == Some(color) {
                    count += 1;
                }
            }
        }
        count
    }

    fn count_painted(fb: &Framebuffer, rect: HudRect) -> usize {
        let (x, y, w, h) = rect;
        let mut count = 0;
        for py in y..y + h {
            for px in x..x + w {
                if fb.get_pixel(px, py).is_some_and(|color| color != Color::BLACK) {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn layout_regions_do_not_overlap_at_common_resolutions() {
        for (w, h) in [(1280usize, 720usize), (1920, 1080), (960, 540), (800, 600)] {
            let fb = Framebuffer::new(w, h);
            let layout = HudLayout::for_framebuffer(&fb);
            let regions = layout.regions();
            for i in 0..regions.len() {
                for j in (i + 1)..regions.len() {
                    let (name_a, a) = regions[i];
                    let (name_b, b) = regions[j];
                    assert!(
                        !intersects(a, b),
                        "{w}x{h}: {name_a} {a:?} pisa a {name_b} {b:?}"
                    );
                }
            }
            // Todo entra en pantalla.
            for (name, (x, y, rw, rh)) in regions {
                assert!(
                    x >= 0 && y >= 0 && x + rw <= layout.width && y + rh <= layout.height,
                    "{w}x{h}: {name} se sale: {:?}",
                    (x, y, rw, rh)
                );
            }
        }
    }

    #[test]
    fn empty_hud_draws_only_the_base_widgets() {
        let mut fb = fb();
        let hud = HudState::new("Local", "Visitante");
        MatchHud::new(&hud, &[], None).draw(&mut fb);
        // Sin jugador controlado no hay placa ni stamina: esas regiones quedan
        // con el fondo.
        let layout = HudLayout::for_framebuffer(&fb);
        for rect in [layout.name_plate(), layout.stamina(), layout.event_ticker()] {
            assert_eq!(count_color(&fb, PANEL_BG, rect), 0, "{rect:?} dibujó de más");
        }
        // Marcador y reloj sí están.
        let (_, _, _, _) = layout.scoreboard();
        assert!(count_color(&fb, PANEL_BG, layout.scoreboard()) > 0);
        assert!(count_color(&fb, PANEL_BG, layout.clock()) > 0);
    }

    #[test]
    fn rich_hud_paints_every_widget() {
        let mut fb = fb();
        let hud = rich_hud();
        MatchHud::new(&hud, &[], Some(Vec2::new(52.5, 34.0))).draw(&mut fb);
        let layout = HudLayout::for_framebuffer(&fb);
        for (name, rect) in layout.regions() {
            assert!(
                count_painted(&fb, rect) > 0,
                "{name} no se dibujó"
            );
        }
        // Tarjetas: dos amarillas + amarilla/roja.
        assert!(count_color(&fb, CARD_YELLOW, layout.cards()) >= 3);
        assert!(count_color(&fb, CARD_RED, layout.cards()) >= 1);
        // Stamina: la barra verde cubre parte del ancho.
        let (sx, sy, sw, sh) = layout.stamina();
        let filled = (0..sw)
            .filter(|dx| {
                (sy..sy + sh).any(|y| fb.get_pixel(sx + dx, y) == Some(StaminaWidget::color(0.72)))
            })
            .count();
        assert!(
            filled > (sw / 2) as usize,
            "stamina casi vacía: {filled} de {sw}"
        );
    }

    #[test]
    fn modern_radar_draws_team_shapes_and_ball_trail() {
        let hud = rich_hud();
        let players: Vec<PlayerSprite> = (0..6)
            .map(|i| {
                PlayerSprite::new(
                    Vec2::new(10.0 + i as f32 * 14.0, 12.0 + i as f32 * 6.0),
                    i as u8 + 1,
                    if i < 3 { hud.home_color } else { hud.away_color },
                )
            })
            .collect();
        let trail = [
            Vec2::new(52.0, 34.0),
            Vec2::new(54.0, 35.0),
            Vec2::new(56.0, 36.0),
        ];
        let mut modern = fb();
        MatchHud::new(&hud, &players, Some(Vec2::new(56.0, 36.0)))
            .with_modern_radar(&trail, 3)
            .draw(&mut modern);
        let mut classic = fb();
        MatchHud::new(&hud, &players, Some(Vec2::new(56.0, 36.0))).draw(&mut classic);

        let layout = HudLayout::for_framebuffer(&modern);
        let (x, y, w, h) = layout.radar();
        let painted = |fb: &Framebuffer| {
            (y..y + h)
                .flat_map(|py| (x..x + w).map(move |px| (px, py)))
                .filter(|(px, py)| fb.get_pixel(*px, *py) != Some(Color::BLACK))
                .count()
        };
        assert!(painted(&modern) > 0, "el radar moderno no dibujó nada");
        assert_ne!(modern.pixels(), classic.pixels());
        // Un `home_count` mayor que la lista no rompe el recorte.
        let mut clamped = fb();
        MatchHud::new(&hud, &players, None)
            .with_modern_radar(&trail, usize::MAX)
            .draw(&mut clamped);
    }

    #[test]
    fn short_halves_clock_radar_use_the_effective_geometry() {
        let short = rb_core::time::HalfClock::new(5.0 * 60.0, 15.0 * 60.0);
        let mut hud = HudState::new("Local", "Visitante");
        hud.half = 2;
        hud.half_clock = short;
        hud.clock_seconds = 3 * 60;
        hud.stoppage_seconds = 60;
        // 3' del 2T con mitades de 5': el reloj mostrado es 8:00, no 48:00.
        assert_eq!(
            format_match_clock(hud.clock_seconds, hud.half, short),
            "8:00"
        );
        // Sin cartel de descuento hasta el último minuto de la mitad corta.
        assert_eq!(added_time_badge(&hud), None);
        hud.clock_seconds = 4 * 60 + 30;
        assert_eq!(added_time_badge(&hud).as_deref(), Some("+1"));
        // La barra de progreso se mide contra los 5' de la mitad, no 45'.
        assert!((half_progress(2 * 60 + 30, 2, short) - 0.5).abs() < 1e-3);

        // Radar con la cancha chica: la esquina del campo cae en la esquina del
        // panel (con la geometría reglamentaria caería al 60%).
        let small = rb_core::geometry::PitchGeometry::for_players(4);
        hud.pitch = small;
        let mut fb = fb();
        let layout = HudLayout::for_framebuffer(&fb);
        let (x, y, w, h) = layout.radar();
        let (ox, oy, pw, _ph) = crate::pitch::radar_geometry((x, y, w, h));
        let corner =
            crate::pitch::radar_point_oriented(Vec2::new(small.length, small.width), (x, y, w, h), small);
        assert!((corner.0 - (ox + pw)).abs() <= 2, "esquina x: {corner:?}");
        assert!((corner.1 - oy).abs() <= 2, "esquina y: {corner:?}");
        // Y el HUD se dibuja sin pánico en esa configuración.
        MatchHud::new(&hud, &[], Some(small.center())).draw(&mut fb);
    }

    #[test]
    fn stamina_bar_grows_with_energy_and_changes_color() {
        let draw = |stamina: f32| {
            let mut fb = fb();
            let mut hud = HudState::new("A", "B");
            hud.controlled = Some(ControlledPlayer {
                number: 7,
                name: "Siete".into(),
                stamina,
                color: Color::WHITE,
            });
            let layout = HudLayout::for_framebuffer(&fb);
            StaminaWidget { hud: &hud }.draw(&mut fb, &layout);
            let (x, y, w, h) = layout.stamina();
            // Píxeles del color exacto de la barra: mide el llenado, no el panel.
            let fill = StaminaWidget::color(stamina);
            let mut painted = 0;
            for px in x..x + w {
                for py in y..y + h {
                    if fb.get_pixel(px, py) == Some(fill) {
                        painted += 1;
                    }
                }
            }
            painted
        };
        assert_eq!(draw(0.0), 0);
        assert!(draw(0.5) > 0);
        assert!(draw(0.5) < draw(1.0));
        assert_eq!(StaminaWidget::color(0.9), Color::rgb(90, 220, 120));
        assert_eq!(StaminaWidget::color(0.3), Color::rgb(250, 210, 60));
        assert_eq!(StaminaWidget::color(0.05), Color::rgb(240, 80, 60));
    }

    #[test]
    fn momentum_indicator_follows_the_balance() {
        // Cuenta píxeles del color exacto de cada equipo: el riel va apagado,
        // así que sólo cuenta el relleno del momentum.
        let draw = |home: f32, away: f32| {
            let mut fb = fb();
            let mut hud = HudState::new("A", "B");
            hud.home_color = Color::rgb(200, 40, 40);
            hud.away_color = Color::rgb(40, 80, 200);
            hud.momentum = [home, away];
            let layout = HudLayout::for_framebuffer(&fb);
            MomentumWidget { hud: &hud }.draw(&mut fb, &layout);
            let (x, y, w, h) = layout.momentum();
            let mid = x + 2 + (w - 4) / 2;
            let mut counts = (0usize, 0usize, 0usize, 0usize);
            for px in x..x + w {
                for py in y..y + h {
                    match fb.get_pixel(px, py) {
                        Some(color) if color == hud.home_color => {
                            if px < mid {
                                counts.0 += 1;
                            } else {
                                counts.1 += 1;
                            }
                        }
                        Some(color) if color == hud.away_color => {
                            if px >= mid {
                                counts.2 += 1;
                            } else {
                                counts.3 += 1;
                            }
                        }
                        _ => {}
                    }
                }
            }
            counts
        };
        let neutral = draw(0.0, 0.0);
        assert_eq!((neutral.0, neutral.1, neutral.2, neutral.3), (0, 0, 0, 0));
        let home = draw(0.8, -0.8);
        assert!(home.0 > 0, "el momentum local no se dibujó");
        assert_eq!(home.2, 0, "el relleno local no debe invadir al visitante");
        let away = draw(-0.8, 0.8);
        assert!(away.2 > 0, "el momentum visitante no se dibujó");
        assert_eq!(away.0, 0, "el relleno visitante no debe invadir al local");
        // Más momentum, más relleno.
        assert!(home.0 > draw(0.3, -0.3).0);
        // Valores raros: no se sale de la barra ni rompe.
        let clamped = draw(9.0, -9.0);
        assert!(clamped.0 > home.0);
        let _ = draw(f32::NAN, f32::NAN);
    }

    #[test]
    fn added_time_badge_only_near_the_end_of_each_half() {
        let mut hud = HudState::new("A", "B");
        hud.half = 1;
        hud.stoppage_seconds = 120;
        // Medio partido: no hay cartel.
        hud.clock_seconds = 60 * 30;
        assert_eq!(added_time_badge(&hud), None);
        // Último minuto: sí.
        hud.clock_seconds = 45 * 60;
        assert_eq!(added_time_badge(&hud), Some("+2".into()));
        hud.clock_seconds = 45 * 60 + 95;
        assert_eq!(added_time_badge(&hud), Some("+2".into()));
        // Segundo tiempo, a mitad de la mitad: nada (el reloj es de la mitad).
        hud.half = 2;
        hud.clock_seconds = 30 * 60;
        assert_eq!(added_time_badge(&hud), None);
        // Final del segundo tiempo: cartel.
        hud.clock_seconds = 45 * 60;
        assert_eq!(added_time_badge(&hud), Some("+2".into()));
        // Alargue: cada parte dura 15 minutos y también anuncia su descuento.
        hud.half = 3;
        hud.clock_seconds = 10 * 60;
        assert_eq!(added_time_badge(&hud), None);
        hud.clock_seconds = 15 * 60;
        assert_eq!(added_time_badge(&hud), Some("+2".into()));
        hud.half = 4;
        hud.clock_seconds = 15 * 60 + 10;
        assert_eq!(added_time_badge(&hud), Some("+2".into()));
        // Sin descuento no hay cartel nunca.
        hud.stoppage_seconds = 0;
        assert_eq!(added_time_badge(&hud), None);
    }

    #[test]
    fn clock_draws_added_time_badge_only_when_visible() {
        let draw = |clock_seconds: u32| {
            let mut fb = fb();
            let mut hud = HudState::new("A", "B");
            hud.half = 1;
            hud.stoppage_seconds = 180;
            hud.clock_seconds = clock_seconds;
            let layout = HudLayout::for_framebuffer(&fb);
            ClockWidget { hud: &hud }.draw(&mut fb, &layout);
            // El indicador vive a la derecha del panel del reloj.
            let (x, y, w, h) = layout.clock();
            count_color(&fb, ADDED_TIME_COLOR, (x, y, w + layout.unit * 8, h))
        };
        assert_eq!(draw(20 * 60), 0);
        assert!(draw(45 * 60) > 0);
    }

    #[test]
    fn card_state_matches_the_pes_plate_variants() {
        // none, yellow, red, y2, y1r1, y3, y2r1.
        assert_eq!(
            CardState::from_tally(CardTally::default()),
            CardState::None
        );
        assert_eq!(
            CardState::from_tally(CardTally { yellows: 1, red: false }),
            CardState::Yellow
        );
        assert_eq!(
            CardState::from_tally(CardTally { yellows: 0, red: true }),
            CardState::Red
        );
        assert_eq!(
            CardState::from_tally(CardTally { yellows: 2, red: false }),
            CardState::Yellow2
        );
        assert_eq!(
            CardState::from_tally(CardTally { yellows: 1, red: true }),
            CardState::YellowRed
        );
        assert_eq!(
            CardState::from_tally(CardTally { yellows: 3, red: false }),
            CardState::Yellow3
        );
        assert_eq!(
            CardState::from_tally(CardTally { yellows: 2, red: true }),
            CardState::Yellow2Red
        );
        // La segunda amarilla ya muestra roja en la placa (expulsión).
        assert!(CardState::from_tally(CardTally { yellows: 2, red: false }).yellow_marks() == 2);
        assert!(CardState::YellowRed.shows_red());
    }

    #[test]
    fn event_widget_fades_with_life() {
        let draw = |life: f32| {
            let mut fb = fb();
            let mut hud = HudState::new("A", "B");
            hud.event = Some(HudEvent::new("Gol de Local", life));
            let layout = HudLayout::for_framebuffer(&fb);
            EventWidget { hud: &hud }.draw(&mut fb, &layout);
            let (x, y, w, h) = layout.event_ticker();
            // Luminancia total: un cartel envejecido se apaga, no desaparece
            // de golpe.
            let mut light = 0u64;
            for px in x..x + w {
                for py in y..y + h {
                    if let Some(color) = fb.get_pixel(px, py) {
                        light += (color.r() as u64 + color.g() as u64 + color.b() as u64) / 3;
                    }
                }
            }
            light
        };
        assert_eq!(draw(0.0), 0, "sin vida no se dibuja");
        assert!(draw(0.05) < draw(1.0), "envejecido se apaga");
    }

    #[test]
    fn long_names_and_labels_stay_inside_their_plates() {
        let mut fb = fb();
        let mut hud = HudState::new(
            "Club Atlético Independiente de Avellaneda",
            "Club Atlético Boca Juniors",
        );
        hud.controlled = Some(ControlledPlayer {
            number: 10,
            name: "UnNombreDeJugadorAbsurdamenteLargoParaLaPlaca".into(),
            stamina: 0.5,
            color: Color::WHITE,
        });
        hud.event = Some(HudEvent::new(
            "Un evento larguísimo que no debería salirse del ticker",
            1.0,
        ));
        MatchHud::new(&hud, &[], None).draw(&mut fb);
        let layout = HudLayout::for_framebuffer(&fb);
        for rect in [layout.name_plate(), layout.event_ticker()] {
            let (x, y, w, h) = rect;
            // Fuera del rect (a la derecha) no hay texto blanco.
            for px in (x + w)..layout.width.min(x + w + 60) {
                for py in y..y + h {
                    assert_ne!(
                        fb.get_pixel(px, py),
                        Some(Color::WHITE),
                        "texto fuera de {rect:?} en {px},{py}"
                    );
                }
            }
        }
    }

    #[test]
    fn tiny_framebuffers_do_not_panic() {
        for (w, h) in [(64usize, 48usize), (160, 120), (320, 240), (1920, 1080)] {
            let mut fb = Framebuffer::new(w, h);
            MatchHud::new(&rich_hud(), &[], Some(Vec2::new(10.0, 10.0))).draw(&mut fb);
        }
    }
}
