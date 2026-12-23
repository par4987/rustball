//! Conexión entre el partido y las capas de presentación.
//!
//! Aquí vive todo lo que la app necesita para que el partido use lo que ya
//! resuelven los otros crates:
//!
//! - **Kits sin choque**: [`MatchKitColors`] lleva los cuatro colores que elige
//!   [`rb_ui::select_match_kits`] (campo y arquero de cada equipo) a los
//!   colores del render, en vez de usar los colores crudos del equipo.
//! - **Carteles de reglamento**: [`restart_notice`] lee la pausa de escena del
//!   motor ([`rb_sim::MatchEngine::restart_scene`]) y el hecho que la causó
//!   para decidir qué cartel mostrar (falta, mano, tarjeta, offside, lateral,
//!   córner, saque de arco, penal, saque inicial).
//! - **Relato en pantalla**: [`narrative_context`] arma el
//!   [`NarrativeContext`] desde [`rb_sim::MatchStats`] y el estado del motor,
//!   [`MatchNarrative`] aporta los datos del torneo, y [`NarrativeSession`]
//!   administra la observación periódica, la cola de relato de
//!   [`AudioEngine`] y los subtítulos que se muestran y expiran.
//! - **Ajustes del relato**: [`CommentarySettings`] con el interruptor, la voz,
//!   los subtítulos y el volumen, que la app persiste junto a sus preferencias.
//! - **Voz del relato**: [`VoiceStatus`] muestra el motor TTS efectivo
//!   (Piper/SAPI/texto) y [`apply_commentary_audio`] conecta los ajustes con el
//!   bus [`AudioBus::Voice`] del mezclador.
//!
//! Es lógica pura de presentación: no abre ventanas ni dispositivo de audio, así
//! que todo se puede probar sin ventana.

// La API de presentación es más amplia que lo que usa hoy la ventana: los
// helpers que sólo ejercitan los tests no deben llenar la compilación de avisos.
#![cfg_attr(not(test), allow(dead_code))]

use std::collections::VecDeque;

use rb_audio::{
    AudioBus, AudioEngine, CommentaryLine, MatchOutcome, NarrativeCategory, NarrativeContext,
    Scoreline, StadiumEvent, TeamNarrative, TeamStyle, TournamentNarrative, VoiceBackend,
};
use rb_comp::{MatchPhase as SchedulePhase, MatchResult, Season};
use rb_core::json::Json;
use rb_data::{CompetitionId, PlayerId, TeamColors, TeamId, World};
use rb_render::{text, Color, Framebuffer};
use rb_sim::{
    MatchEngine, MatchEvent, MatchEventKind, MatchPhase, PlayingStyle, PressingLevel, RestartKind,
};
use rb_ui::{Rgb, TeamSide};

use crate::player_model::{Expression, KitPattern, PlayerKit};

// ---------------------------------------------------------------------------
// Kits sin choque
// ---------------------------------------------------------------------------

/// Las cuatro camisetas de un partido ya resueltas a colores del render.
///
/// Sale de [`rb_ui::select_match_kits`]: si los equipos chocan, uno de los dos
/// (o los arqueros) cambia a una alternativa, así en cancha siempre se
/// distingue quién es de cada equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchKitColors {
    /// Camiseta de campo del local.
    pub home: Color,
    /// Camiseta de campo del visitante.
    pub away: Color,
    /// Camiseta de arquero del local.
    pub home_goalkeeper: Color,
    /// Camiseta de arquero del visitante.
    pub away_goalkeeper: Color,
    /// Indumentaria completa del local (camiseta, short, medias, patrón y
    /// vivos) tal como la deriva rb-data de [`rb_data::TeamKits`].
    pub home_wear: PlayerKit,
    /// Indumentaria completa del visitante.
    pub away_wear: PlayerKit,
    /// Indumentaria del arquero local.
    pub home_goalkeeper_wear: PlayerKit,
    /// Indumentaria del arquero visitante.
    pub away_goalkeeper_wear: PlayerKit,
}

impl MatchKitColors {
    /// Convierte los kits ya resueltos a colores del render.
    pub fn from_kits(kits: &rb_ui::MatchKits) -> Self {
        let convert = |rgb: Rgb| Color::rgb(rgb.r, rgb.g, rgb.b);
        Self::from_colors(
            convert(kits.outfield(TeamSide::Home)),
            convert(kits.outfield(TeamSide::Away)),
            convert(kits.goalkeeper(TeamSide::Home)),
            convert(kits.goalkeeper(TeamSide::Away)),
        )
    }

    /// Arma los cuatro kits con la indumentaria derivada sólo del color de la
    /// camiseta: el punto de partida cuando no hay mundo a mano.
    pub fn from_colors(
        home: Color,
        away: Color,
        home_goalkeeper: Color,
        away_goalkeeper: Color,
    ) -> Self {
        Self {
            home,
            away,
            home_goalkeeper,
            away_goalkeeper,
            home_wear: PlayerKit::for_team(home),
            away_wear: PlayerKit::for_team(away),
            home_goalkeeper_wear: PlayerKit::for_team(home_goalkeeper),
            away_goalkeeper_wear: PlayerKit::for_team(away_goalkeeper),
        }
    }

    /// Indumentaria del lado indicado (`0` local, `1` visitante).
    pub fn wear(&self, side: usize, goalkeeper: bool) -> PlayerKit {
        match (side == 0, goalkeeper) {
            (true, true) => self.home_goalkeeper_wear,
            (true, false) => self.home_wear,
            (false, true) => self.away_goalkeeper_wear,
            (false, false) => self.away_wear,
        }
    }

    /// Resuelve los kits de un partido entre dos equipos del mundo.
    pub fn for_match(world: &World, home: TeamId, away: TeamId) -> Self {
        Self::with_preferences(
            world,
            home,
            away,
            &crate::kit_setup::active_preferences(),
        )
    }

    /// Igual que [`MatchKitColors::for_match`] con preferencias explícitas: lo
    /// que el jugador fijó a mano en la pantalla de equipaciones manda sobre la
    /// elección automática.
    pub fn with_preferences(
        world: &World,
        home: TeamId,
        away: TeamId,
        preferences: &crate::kit_setup::KitPreferences,
    ) -> Self {
        crate::kit_setup::resolve_kits(world, home, away, preferences)
    }

    /// Camiseta de campo del lado indicado.
    pub fn outfield(&self, side: TeamSide) -> Color {
        match side {
            TeamSide::Home => self.home,
            TeamSide::Away => self.away,
        }
    }

    /// Camiseta de arquero del lado indicado.
    pub fn goalkeeper(&self, side: TeamSide) -> Color {
        match side {
            TeamSide::Home => self.home_goalkeeper,
            TeamSide::Away => self.away_goalkeeper,
        }
    }
}

/// Indumentaria del render a partir de un [`rb_data::KitSpec`]: primario,
/// secundario, short, medias, patrón y color de texto del club.
///
/// El primario se pasa aparte porque el color de camiseta ya resuelto del
/// partido manda: puede ser la alternativa por choque de colores o una
/// preferencia fijada a mano en la pantalla de equipaciones, mientras que el
/// resto de la indumentaria (vivos, short, medias, patrón) sigue siendo del
/// club.
pub fn player_kit(primary: Color, spec: &rb_data::KitSpec) -> PlayerKit {
    let parse = |hex: &str, fallback: Color| Color::from_hex(hex).unwrap_or(fallback);
    let secondary = parse(&spec.secondary, rb_render::contrast_color(primary));
    let pattern = match spec.pattern {
        rb_data::KitPattern::Solid => KitPattern::Plain,
        rb_data::KitPattern::VerticalStripes => KitPattern::Stripes,
        rb_data::KitPattern::Hoops => KitPattern::Hoops,
        rb_data::KitPattern::DiagonalSash => KitPattern::Sash,
        rb_data::KitPattern::Halves => KitPattern::Halves,
        rb_data::KitPattern::Yoke => KitPattern::Shoulders,
    };
    PlayerKit {
        shirt: primary,
        shorts: parse(&spec.shorts, primary.shade(0.60)),
        socks: parse(&spec.socks, primary.shade(1.02)),
        collar: secondary.lerp(primary, 0.30),
        sock_band: secondary.lerp(Color::WHITE, 0.20),
        number: true,
        pattern,
        trim: secondary,
    }
}

/// Capitán de cada equipo en cancha: el líder nato (habilidad Líder), si no el
/// que más habilidades tiene y, a igualdad, el dorsal más bajo.
///
/// Es determinista y no necesita estado: la lista de jugadores en cancha ya
/// ordena el desempate por dorsal.
pub fn team_captains(engine: &MatchEngine) -> [Option<rb_data::PlayerId>; 2] {
    std::array::from_fn(|t| {
        engine.teams[t]
            .players
            .iter()
            .filter(|player| player.on_pitch && !player.sent_off)
            .min_by(|a, b| {
                let rank = |player: &rb_sim::MatchPlayer| {
                    (
                        !player.skills().has(rb_sim::PlayerSkill::Leader),
                        std::cmp::Reverse(player.skills().len()),
                        player.number,
                    )
                };
                rank(a).cmp(&rank(b))
            })
            .map(|player| player.player_id)
    })
}

/// Suciedad y sudor deterministas de un jugador en este instante.
///
/// El barro sale de las barridas, las entradas y los minutos jugados (con la
/// cancha mojada pega más); el sudor del cansancio, la lluvia y el esfuerzo
/// reciente. Ambos en 0..1 y sin RNG: el mismo jugador en el mismo cuadro da
/// siempre el mismo valor.
pub fn wear_marks(player: &rb_sim::MatchPlayer, wetness: f32) -> (f32, f32) {
    let wetness = if wetness.is_finite() {
        wetness.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let stamina = if player.stamina.is_finite() {
        player.stamina.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let minutes = if player.minutes_played.is_finite() {
        player.minutes_played.clamp(0.0, 120.0)
    } else {
        0.0
    };
    let slide = if player.slide_timer > 0.0 { 0.30 } else { 0.0 };
    let dirt = (player.tackles as f32 * 0.05 + minutes / 90.0 * 0.30 + slide + wetness * 0.12)
        .clamp(0.0, 1.0);
    let sweat = ((1.0 - stamina) * 0.75
        + wetness * 0.25
        + if player.sprint { 0.15 } else { 0.0 })
        .clamp(0.0, 1.0);
    (dirt, sweat)
}

/// Accesorios deterministas por dorsal: `(venda, tobillera)`.
///
/// La mitad de los jugadores no lleva nada, y un lesionado siempre lleva venda:
/// se decide por hash del dorsal y del equipo, sin RNG con estado.
pub fn wear_accessories(number: u8, side: usize, injured: bool) -> (bool, bool) {
    let hash = (number as u32)
        .wrapping_mul(2_654_435_761)
        .wrapping_add(side as u32 * 7919);
    let bandage = injured || hash.is_multiple_of(5);
    let ankle_tape = hash.is_multiple_of(3);
    (bandage, ankle_tape)
}

/// Intensidad 0..1 de los flashes de cámara de la tribuna en este instante.
///
/// Al gritar un gol (o un penal convertido) la tribuna se llena de fotógrafos y
/// la ráfaga se apaga en dos segundos y medio. Sin gol reciente devuelve 0.
pub fn goal_flash_intensity(events: &[MatchEvent], elapsed: f32) -> f32 {
    let elapsed = if elapsed.is_finite() {
        elapsed.max(0.0)
    } else {
        0.0
    };
    for event in events.iter().rev() {
        let at = event.minute * 60.0;
        if !at.is_finite() || elapsed < at - 1.0 {
            continue;
        }
        if matches!(
            event.kind,
            MatchEventKind::Goal { .. } | MatchEventKind::PenaltyGoal { .. }
        ) {
            return (1.0 - (elapsed - at).max(0.0) / 2.5).clamp(0.0, 1.0);
        }
    }
    0.0
}

/// Expresión facial de reacción a lo último que pasó en el partido.
///
/// `None` cuando no hay nada reciente: la cara vuelve al estado normal
/// (cansancio o neutro). Es la forma en que [`Expression::Error`] se usa de
/// verdad en el flujo del partido: remate desviado, palo, penal errado, falta
/// propia, tarjeta, gol anulado o gol en contra. `window` son los segundos que
/// dura la reacción.
pub fn reaction_expression(
    events: &[MatchEvent],
    elapsed: f32,
    team: rb_data::TeamId,
    player: rb_data::PlayerId,
    window: f32,
) -> Option<Expression> {
    let elapsed = if elapsed.is_finite() {
        elapsed.max(0.0)
    } else {
        0.0
    };
    let window = if window.is_finite() {
        window.max(0.0)
    } else {
        0.0
    };
    for event in events.iter().rev() {
        let at = event.minute * 60.0;
        if !at.is_finite() || elapsed - at > window {
            break;
        }
        // Sólo el evento relevante más reciente decide la cara: lo que pasó
        // antes ya no se ve.
        match &event.kind {
            MatchEventKind::Goal {
                team: credited,
                scorer,
                own_goal,
            } => {
                return Some(if *credited == team {
                    if *own_goal && *scorer == Some(player) {
                        Expression::Error
                    } else {
                        Expression::Goal
                    }
                } else {
                    // Gol en contra: el rival que lo recibió aprieta la boca.
                    Expression::Error
                });
            }
            MatchEventKind::Shot {
                player: shooter,
                on_target,
                ..
            } if *shooter == player => {
                return if *on_target {
                    None
                } else {
                    Some(Expression::Error)
                };
            }
            MatchEventKind::Save { goalkeeper, .. } if *goalkeeper == player => {
                return Some(Expression::Goal);
            }
            MatchEventKind::Woodwork { team: hit } if *hit == team => {
                return Some(Expression::Error);
            }
            MatchEventKind::PenaltyMiss { team: missed } if *missed == team => {
                return Some(Expression::Error);
            }
            MatchEventKind::Foul {
                player: offender, ..
            } if *offender == player => return Some(Expression::Error),
            MatchEventKind::YellowCard { player: booked, .. }
            | MatchEventKind::RedCard { player: booked, .. }
                if *booked == player =>
            {
                return Some(Expression::Error);
            }
            MatchEventKind::GoalDisallowed { team: disallowed, .. }
                if *disallowed == team =>
            {
                return Some(Expression::Error);
            }
            _ => {}
        }
    }
    None
}

/// Los kits resueltos del partido, con el origen de cada color.
pub fn match_kits(world: &World, home: TeamId, away: TeamId) -> rb_ui::MatchKits {
    rb_ui::select_match_kits(&team_colors(world, home), &team_colors(world, away))
}

fn team_colors(world: &World, team: TeamId) -> TeamColors {
    world
        .team(team)
        .map(|team| team.colors.clone())
        .unwrap_or_default()
}

fn rgb(color: Color) -> Rgb {
    Rgb::new(color.r(), color.g(), color.b())
}

/// Distancia perceptual (ΔE00) entre dos colores del HUD.
pub fn color_distance(a: Color, b: Color) -> f32 {
    rb_ui::delta_e2000(rgb(a), rgb(b))
}

/// ¿Las cuatro camisetas se distinguen entre sí con el umbral de choque?
pub fn kits_are_distinct(colors: &MatchKitColors) -> bool {
    let threshold = rb_ui::CLASH_THRESHOLD;
    color_distance(colors.home, colors.away) >= threshold
        && color_distance(colors.home, colors.home_goalkeeper) >= threshold
        && color_distance(colors.away, colors.away_goalkeeper) >= threshold
        && color_distance(colors.home_goalkeeper, colors.away_goalkeeper) >= threshold
}

/// Color del render a partir de un RGB de 8 bits del motor.
pub fn render_color(rgb: rb_sim::kits::Rgb) -> Color {
    Color::rgb(rgb.r, rgb.g, rgb.b)
}

/// RGB de 8 bits del motor a partir de un color del render.
pub fn engine_rgb(color: Color) -> rb_sim::kits::Rgb {
    rb_sim::kits::Rgb::new(color.r(), color.g(), color.b())
}

/// Los cuatro kits que se dibujan, en el orden que espera el motor:
/// `[local, visitante, arquero local, arquero visitante]`.
pub fn on_pitch_rgb(colors: &MatchKitColors) -> [rb_sim::kits::Rgb; 4] {
    [
        engine_rgb(colors.home),
        engine_rgb(colors.away),
        engine_rgb(colors.home_goalkeeper),
        engine_rgb(colors.away_goalkeeper),
    ]
}

/// Sincroniza el motor con los kits que realmente se dibujan: así el color del
/// árbitro se resuelve contra lo que se ve en cancha y no contra los colores
/// declarados del equipo.
pub fn sync_referee_kits(engine: &mut MatchEngine, colors: &MatchKitColors) {
    engine.set_on_pitch_kit_colors(&on_pitch_rgb(colors));
}

// ---------------------------------------------------------------------------
// Ajustes del relato
// ---------------------------------------------------------------------------

/// Paso del volumen del relato por toque.
pub const COMMENTARY_VOLUME_STEP: f32 = 0.1;

/// Preferencias del relato en pantalla y en voz.
///
/// Se guardan con las preferencias de la app (ver `display.json`) y se pueden
/// cambiar en el menú de pantalla (F10) o en pleno partido.
///
/// El relato tiene texto y voz sintetizada: `volume` es la ganancia del bus
/// [`AudioBus::Voice`] (además de regular cuántas líneas se muestran y cuánto se
/// agacha la tribuna mientras hay un subtítulo visible), así el volumen afecta
/// el audio real de la voz, no sólo la cantidad de texto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CommentarySettings {
    /// Relato prendido o apagado (también apaga los subtítulos).
    pub enabled: bool,
    /// Mostrar los subtítulos del relator.
    pub subtitles: bool,
    /// Voz sintetizada del relato (Piper/SAPI); apagada queda sólo el texto.
    pub voice: bool,
    /// Volumen del relato en `[0, 1]`.
    pub volume: f32,
}

impl Default for CommentarySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            subtitles: true,
            voice: true,
            volume: 0.7,
        }
    }
}

impl CommentarySettings {
    /// Volumen mínimo.
    pub const MIN_VOLUME: f32 = 0.0;
    /// Volumen máximo.
    pub const MAX_VOLUME: f32 = 1.0;

    /// Ajustes con el volumen recortado a `[0, 1]`.
    pub fn clamped(self) -> Self {
        Self {
            volume: self.volume.clamp(Self::MIN_VOLUME, Self::MAX_VOLUME),
            ..self
        }
    }

    /// Prende/apaga el relato.
    pub fn toggled_enabled(self) -> Self {
        Self {
            enabled: !self.enabled,
            ..self
        }
        .clamped()
    }

    /// Prende/apaga los subtítulos.
    pub fn toggled_subtitles(self) -> Self {
        Self {
            subtitles: !self.subtitles,
            ..self
        }
        .clamped()
    }

    /// Prende/apaga la voz del relato (el texto sigue igual).
    pub fn toggled_voice(self) -> Self {
        Self {
            voice: !self.voice,
            ..self
        }
        .clamped()
    }

    /// Sube o baja el volumen un paso, con recorte.
    pub fn stepped_volume(self, direction: i32) -> Self {
        Self {
            volume: self.volume + direction.signum() as f32 * COMMENTARY_VOLUME_STEP,
            ..self
        }
        .clamped()
    }

    /// Cicla el volumen para arriba: después del máximo vuelve al mínimo.
    pub fn cycled_volume(self) -> Self {
        let volume = if self.volume >= Self::MAX_VOLUME {
            Self::MIN_VOLUME
        } else {
            self.volume + COMMENTARY_VOLUME_STEP
        };
        Self { volume, ..self }.clamped()
    }

    /// Volumen como porcentaje entero (para la UI).
    pub fn volume_percent(self) -> u32 {
        (self.volume.clamp(0.0, 1.0) * 100.0).round() as u32
    }

    /// Líneas máximas que puede soltar una observación del relato.
    pub fn max_lines(self) -> usize {
        match self.volume_percent() {
            0..=33 => 1,
            34..=66 => 2,
            _ => 3,
        }
    }

    /// Ganancia del bus de tribuna mientras hay (o no) un subtítulo visible.
    ///
    /// Cuanto más alto el volumen del relato, más se agacha la tribuna para que
    /// el relato se destaque. Sin subtítulo visible la tribuna queda igual que
    /// siempre (ganancia 1).
    pub fn crowd_duck_gain(self, subtitle_active: bool) -> f32 {
        if !subtitle_active || !self.enabled {
            return 1.0;
        }
        (1.0 - 0.45 * self.volume.clamp(0.0, 1.0)).clamp(0.55, 1.0)
    }

    /// Texto corto del estado, para banners y menús.
    pub fn summary(self) -> String {
        format!(
            "Relato {} · voz {} · subtítulos {} · volumen {}%",
            if self.enabled { "sí" } else { "no" },
            if self.voice { "sí" } else { "no" },
            if self.subtitles { "sí" } else { "no" },
            self.volume_percent()
        )
    }

    /// Serializa los ajustes para `display.json`.
    pub fn to_json(self) -> Json {
        Json::Obj(vec![
            ("enabled".into(), Json::Bool(self.enabled)),
            ("subtitles".into(), Json::Bool(self.subtitles)),
            ("voice".into(), Json::Bool(self.voice)),
            ("volume".into(), Json::Num(self.volume as f64)),
        ])
    }

    /// Lee los ajustes guardados; los campos faltantes toman el valor por
    /// defecto (los `display.json` viejos no tienen esta sección).
    pub fn from_json(value: &Json) -> Self {
        let defaults = Self::default();
        Self {
            enabled: value
                .get("enabled")
                .and_then(Json::as_bool)
                .unwrap_or(defaults.enabled),
            subtitles: value
                .get("subtitles")
                .and_then(Json::as_bool)
                .unwrap_or(defaults.subtitles),
            voice: value
                .get("voice")
                .and_then(Json::as_bool)
                .unwrap_or(defaults.voice),
            volume: value
                .get("volume")
                .and_then(Json::as_f64)
                .map(|volume| volume as f32)
                .unwrap_or(defaults.volume),
        }
        .clamped()
    }
}

/// Aplica los ajustes del relato al motor de audio.
///
/// Además de prender/apagar el texto, conecta el interruptor y el volumen con
/// el bus [`AudioBus::Voice`] del mezclador: es el que escala la voz sintetizada
/// que realmente suena (y el que la mutea cuando el relato o la voz se apagan).
pub fn apply_commentary_audio(settings: CommentarySettings, audio: &mut AudioEngine) {
    let settings = settings.clamped();
    audio.set_commentary_enabled(settings.enabled);
    audio.narrative_mut().set_enabled(settings.enabled);
    audio.narrative_mut().set_max_lines(settings.max_lines());
    // El volumen del relato es la ganancia del bus de voz: sin esto F6/F7 sólo
    // cambiarían cuántas líneas se muestran y la voz sonaría siempre igual.
    audio.set_bus_volume(AudioBus::Voice, settings.volume);
    let voice_on = settings.enabled && settings.voice;
    audio.set_bus_muted(AudioBus::Voice, !voice_on);
    audio.set_voice_enabled(voice_on);
}

/// Estado de la voz del relato, para mostrarlo en el HUD y en los ajustes.
///
/// Lo arma [`VoiceStatus::from_audio`] desde el motor real: el motor TTS
/// elegido (Piper/SAPI/texto) y si la voz está prendida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceStatus {
    /// Motor TTS efectivo.
    pub backend: VoiceBackend,
    /// ¿La voz está prendida?
    pub enabled: bool,
}

impl VoiceStatus {
    /// Foto del estado de voz del motor de audio.
    pub fn from_audio(audio: &AudioEngine) -> Self {
        let voice = audio.voice();
        Self {
            backend: voice.backend(),
            enabled: voice.is_enabled(),
        }
    }

    /// ¿Hay voz sintetizada habilitada?
    pub fn is_speaking(&self) -> bool {
        self.enabled && self.backend.is_synthesized()
    }

    /// Etiqueta corta del motor para el HUD.
    pub fn short_label(&self) -> &'static str {
        if !self.enabled {
            return "OFF";
        }
        match self.backend {
            VoiceBackend::Piper => "PIPER",
            VoiceBackend::Sapi => "SAPI",
            VoiceBackend::TextOnly => "SIN VOZ",
        }
    }

    /// Etiqueta larga del estado para ajustes y banners.
    pub fn label(&self) -> &'static str {
        if !self.enabled {
            return "apagada";
        }
        match self.backend {
            VoiceBackend::Piper => "Piper (neuronal)",
            VoiceBackend::Sapi => "SAPI (Windows)",
            VoiceBackend::TextOnly => "sin voz (texto)",
        }
    }

    /// Línea compacta del indicador del HUD.
    pub fn hud_label(&self) -> String {
        if !self.enabled {
            "VOZ: OFF · F8".to_string()
        } else if self.backend.is_synthesized() {
            format!("VOZ: {} · F8", self.short_label())
        } else {
            format!("VOZ: {}", self.short_label())
        }
    }

    /// Color del indicador: verde Piper, celeste SAPI, ámbar sin voz, gris off.
    pub fn color(&self) -> Color {
        if !self.enabled {
            return Color::rgb(150, 160, 170);
        }
        match self.backend {
            VoiceBackend::Piper => Color::rgb(120, 220, 140),
            VoiceBackend::Sapi => Color::rgb(90, 200, 255),
            VoiceBackend::TextOnly => Color::rgb(255, 205, 72),
        }
    }
}

// ---------------------------------------------------------------------------
// Carteles de reglamento
// ---------------------------------------------------------------------------

/// Y del cartel de reinicio: debajo del marcador (que termina cerca de 76) y
/// lejos del feed y los subtítulos del pie.
pub const RESTART_CARD_Y: i32 = 132;

/// Segundos de juego hacia atrás en los que se busca el hecho que explica un
/// reinicio. El reloj no corre durante la pausa de escena, así que el hecho
/// queda pegado al reinicio.
pub const RESTART_CAUSE_WINDOW: f32 = 12.0;

/// Tipo de cartel que muestra la pausa de escena de un reinicio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RestartCardKind {
    Kickoff,
    ThrowIn,
    GoalKick,
    Corner,
    FreeKick,
    Foul,
    Handball,
    Offside,
    YellowCard,
    RedCard,
    Penalty,
}

impl RestartCardKind {
    /// Cantidad de carteles.
    pub const COUNT: usize = 11;

    /// Todos los carteles.
    pub const ALL: [RestartCardKind; RestartCardKind::COUNT] = [
        RestartCardKind::Kickoff,
        RestartCardKind::ThrowIn,
        RestartCardKind::GoalKick,
        RestartCardKind::Corner,
        RestartCardKind::FreeKick,
        RestartCardKind::Foul,
        RestartCardKind::Handball,
        RestartCardKind::Offside,
        RestartCardKind::YellowCard,
        RestartCardKind::RedCard,
        RestartCardKind::Penalty,
    ];

    /// Título del cartel.
    pub fn label(self) -> &'static str {
        match self {
            RestartCardKind::Kickoff => "SAQUE INICIAL",
            RestartCardKind::ThrowIn => "SAQUE DE BANDA",
            RestartCardKind::GoalKick => "SAQUE DE ARCO",
            RestartCardKind::Corner => "CÓRNER",
            RestartCardKind::FreeKick => "TIRO LIBRE",
            RestartCardKind::Foul => "FALTA",
            RestartCardKind::Handball => "MANO",
            RestartCardKind::Offside => "OFFSIDE",
            RestartCardKind::YellowCard => "TARJETA AMARILLA",
            RestartCardKind::RedCard => "TARJETA ROJA",
            RestartCardKind::Penalty => "PENAL",
        }
    }

    /// Color de acento del cartel.
    pub fn accent(self) -> Color {
        match self {
            RestartCardKind::Kickoff => Color::rgb(235, 244, 240),
            RestartCardKind::ThrowIn => Color::rgb(90, 200, 255),
            RestartCardKind::GoalKick => Color::rgb(120, 170, 255),
            RestartCardKind::Corner => Color::rgb(255, 205, 72),
            RestartCardKind::FreeKick => Color::rgb(235, 244, 240),
            RestartCardKind::Foul => Color::rgb(255, 150, 60),
            RestartCardKind::Handball => Color::rgb(255, 150, 60),
            RestartCardKind::Offside => Color::rgb(90, 200, 255),
            RestartCardKind::YellowCard => Color::rgb(250, 210, 40),
            RestartCardKind::RedCard => Color::rgb(230, 60, 50),
            RestartCardKind::Penalty => Color::rgb(255, 120, 60),
        }
    }

    /// ¿Es una tarjeta (se dibuja como tal)?
    pub fn is_card(self) -> bool {
        matches!(self, RestartCardKind::YellowCard | RestartCardKind::RedCard)
    }
}

/// Lectura de una pausa de escena: qué cartel toca y qué hecho la causó.
#[derive(Debug, Clone, PartialEq)]
pub struct RestartClassification {
    pub kind: RestartCardKind,
    /// Último hecho relevante dentro de la ventana (si hubo).
    pub event: Option<MatchEvent>,
}

/// Cartel listo para dibujar.
#[derive(Debug, Clone, PartialEq)]
pub struct RestartNotice {
    pub kind: RestartCardKind,
    pub title: &'static str,
    /// Equipo/jugador del hecho, si se conoce.
    pub detail: String,
    /// Segundos reales que le quedan a la pausa.
    pub remaining: f32,
    /// Duración total estimada (para la barra de progreso).
    pub duration: f32,
}

impl RestartNotice {
    /// Progreso de la pausa en `[0, 1]`.
    pub fn progress(&self) -> f32 {
        if self.duration <= 0.0 {
            return 0.0;
        }
        (1.0 - self.remaining / self.duration).clamp(0.0, 1.0)
    }
}

/// Decide el cartel de una pausa de escena a partir del reinicio y los eventos.
///
/// Es determinista y no necesita motor: `events` es la lista completa de
/// eventos del partido y `elapsed` el reloj de juego en segundos (los eventos
/// guardan su minuto).
pub fn classify_restart(
    restart: RestartKind,
    events: &[MatchEvent],
    elapsed: f32,
) -> RestartClassification {
    let cause = latest_cause(events, elapsed).filter(|event| cause_matches(restart, &event.kind));
    let kind = match cause.map(|event| &event.kind) {
        Some(MatchEventKind::YellowCard { .. }) => RestartCardKind::YellowCard,
        Some(MatchEventKind::RedCard { .. }) => RestartCardKind::RedCard,
        Some(MatchEventKind::Handball { .. }) => RestartCardKind::Handball,
        Some(MatchEventKind::Offside { .. }) => RestartCardKind::Offside,
        Some(MatchEventKind::Foul { .. }) => RestartCardKind::Foul,
        Some(MatchEventKind::Corner { .. }) => RestartCardKind::Corner,
        Some(MatchEventKind::ThrowIn { .. }) => RestartCardKind::ThrowIn,
        Some(MatchEventKind::GoalKick { .. }) => RestartCardKind::GoalKick,
        Some(MatchEventKind::Kickoff { .. }) => RestartCardKind::Kickoff,
        Some(MatchEventKind::PenaltyAwarded { .. }) => RestartCardKind::Penalty,
        _ => match restart {
            RestartKind::Kickoff => RestartCardKind::Kickoff,
            RestartKind::ThrowIn => RestartCardKind::ThrowIn,
            RestartKind::GoalKick => RestartCardKind::GoalKick,
            RestartKind::Corner => RestartCardKind::Corner,
            RestartKind::FreeKick => RestartCardKind::FreeKick,
            RestartKind::Penalty => RestartCardKind::Penalty,
        },
    };
    RestartClassification {
        kind,
        event: cause.cloned(),
    }
}

/// Último hecho que puede explicar un reinicio, dentro de la ventana.
fn latest_cause(events: &[MatchEvent], elapsed: f32) -> Option<&MatchEvent> {
    events.iter().rev().find(|event| {
        is_cause_event(&event.kind) && (elapsed - event.minute * 60.0).abs() <= RESTART_CAUSE_WINDOW
    })
}

fn is_cause_event(kind: &MatchEventKind) -> bool {
    matches!(
        kind,
        MatchEventKind::Kickoff { .. }
            | MatchEventKind::Foul { .. }
            | MatchEventKind::Handball { .. }
            | MatchEventKind::Offside { .. }
            | MatchEventKind::YellowCard { .. }
            | MatchEventKind::RedCard { .. }
            | MatchEventKind::Corner { .. }
            | MatchEventKind::ThrowIn { .. }
            | MatchEventKind::GoalKick { .. }
            | MatchEventKind::PenaltyAwarded { .. }
    )
}

/// ¿El hecho puede corresponder a este tipo de reinicio?
fn cause_matches(restart: RestartKind, kind: &MatchEventKind) -> bool {
    match restart {
        RestartKind::Kickoff => matches!(kind, MatchEventKind::Kickoff { .. }),
        RestartKind::ThrowIn => matches!(kind, MatchEventKind::ThrowIn { .. }),
        RestartKind::GoalKick => matches!(kind, MatchEventKind::GoalKick { .. }),
        RestartKind::Corner => matches!(kind, MatchEventKind::Corner { .. }),
        RestartKind::FreeKick => matches!(
            kind,
            MatchEventKind::Foul { .. }
                | MatchEventKind::Handball { .. }
                | MatchEventKind::Offside { .. }
                | MatchEventKind::YellowCard { .. }
                | MatchEventKind::RedCard { .. }
        ),
        RestartKind::Penalty => matches!(
            kind,
            MatchEventKind::PenaltyAwarded { .. }
                | MatchEventKind::Foul { .. }
                | MatchEventKind::Handball { .. }
                | MatchEventKind::YellowCard { .. }
                | MatchEventKind::RedCard { .. }
        ),
    }
}

/// Cartel de la pausa de escena en curso, si hay una.
pub fn restart_notice(engine: &MatchEngine) -> Option<RestartNotice> {
    let (restart, remaining) = engine.restart_scene()?;
    let classification = classify_restart(restart, engine.events(), engine.clock.elapsed);
    let team = restart_team(engine).map(|index| engine.teams[index].short_name.clone());
    let detail = match classification.event.as_ref().map(|event| &event.kind) {
        Some(MatchEventKind::YellowCard { team, player })
        | Some(MatchEventKind::RedCard { team, player }) => format!(
            "{} · {}",
            team_short_name(engine, *team),
            player_name(engine, *player)
        ),
        Some(MatchEventKind::Handball { team, .. }) => {
            format!("Mano de {}", team_short_name(engine, *team))
        }
        Some(MatchEventKind::Offside { team, .. }) => {
            format!("Offside de {}", team_short_name(engine, *team))
        }
        Some(MatchEventKind::Foul { team, player }) => format!(
            "Falta de {} · {}",
            team_short_name(engine, *team),
            player_name(engine, *player)
        ),
        Some(MatchEventKind::PenaltyAwarded { team }) => {
            format!("Para {}", team_short_name(engine, *team))
        }
        Some(MatchEventKind::Kickoff { team }) => {
            format!("Saca {}", team_short_name(engine, *team))
        }
        _ => team.unwrap_or_default(),
    };
    Some(RestartNotice {
        kind: classification.kind,
        title: classification.kind.label(),
        detail,
        remaining,
        duration: remaining,
    })
}

fn restart_team(engine: &MatchEngine) -> Option<usize> {
    match engine.phase {
        MatchPhase::Kickoff { team }
        | MatchPhase::Restart { team, .. }
        | MatchPhase::Penalty { team }
        | MatchPhase::SetPiece { team, .. } => Some(team),
        _ => None,
    }
}

fn team_short_name(engine: &MatchEngine, team: TeamId) -> String {
    engine
        .team_index(team)
        .map(|index| engine.teams[index].short_name.clone())
        .unwrap_or_else(|| format!("Equipo {}", team.0))
}

fn player_name(engine: &MatchEngine, player: PlayerId) -> String {
    engine
        .teams
        .iter()
        .flat_map(|team| team.players.iter())
        .find(|candidate| candidate.player_id == player)
        .map(|candidate| candidate.short_name.clone())
        .unwrap_or_else(|| "?".into())
}

/// Sigue la pausa de escena para que la barra del cartel no salte: la duración
/// es lo máximo que se vio desde que empezó el cartel actual.
#[derive(Debug, Clone, Default)]
pub struct RestartCards {
    current: Option<RestartNotice>,
}

impl RestartCards {
    /// Avanza con el estado del motor y devuelve el cartel a dibujar.
    pub fn update(&mut self, engine: &MatchEngine) -> Option<&RestartNotice> {
        match restart_notice(engine) {
            Some(mut notice) => {
                if let Some(previous) = &self.current {
                    if previous.kind == notice.kind && previous.detail == notice.detail {
                        notice.duration = previous.duration.max(notice.remaining);
                    }
                }
                self.current = Some(notice);
                self.current.as_ref()
            }
            None => {
                self.current = None;
                None
            }
        }
    }

    /// Cartel actual, sin avanzar.
    pub fn current(&self) -> Option<&RestartNotice> {
        self.current.as_ref()
    }
}

// ---------------------------------------------------------------------------
// Contexto de torneo para el relato
// ---------------------------------------------------------------------------

/// Cantidad de resultados recientes que se cuentan en el relato.
pub const FORM_LENGTH: usize = 5;

/// Situación de un equipo en el torneo, condensada para el relato.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeamForm {
    /// Puesto en la tabla (1-based).
    pub position: Option<u8>,
    /// Puntos en el torneo.
    pub points: Option<u16>,
    /// Últimos resultados, del más viejo al más reciente.
    pub recent_results: Vec<MatchOutcome>,
    /// Racha: `> 0` victorias seguidas, `< 0` derrotas seguidas, `0` sin racha.
    pub streak: i8,
}

impl TeamForm {
    /// Arma la forma a partir de una lista de resultados en orden cronológico.
    pub fn from_played(
        position: Option<u8>,
        points: Option<u16>,
        results: impl IntoIterator<Item = MatchOutcome>,
    ) -> Self {
        let all: Vec<MatchOutcome> = results.into_iter().collect();
        let recent_results: Vec<MatchOutcome> =
            all.iter().rev().take(FORM_LENGTH).rev().copied().collect();
        let streak = streak_of(all.iter().rev().copied());
        Self {
            position,
            points,
            recent_results,
            streak,
        }
    }

    /// Toma puesto, puntos, últimos resultados y racha de una temporada.
    pub fn from_season(season: &Season, competition: CompetitionId, team: TeamId) -> Self {
        let table = season
            .competition(competition)
            .and_then(|competition| competition.tables.first());
        let position = table
            .and_then(|table| table.position_of(team))
            .map(|position| position as u8);
        let points = table
            .and_then(|table| table.entries().iter().find(|entry| entry.team == team))
            .map(|entry| entry.points as u16);
        let results: Vec<MatchOutcome> = season
            .competition(competition)
            .map(|competition| {
                competition
                    .matches
                    .iter()
                    .filter(|scheduled| scheduled.involves(team))
                    .filter_map(|scheduled| {
                        scheduled
                            .result
                            .map(|result| outcome_for(&result, scheduled.home, team))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self::from_played(position, points, results)
    }

    /// Pasa los datos al formato que entiende el motor de relato.
    pub fn to_narrative(&self, name: &str, style: TeamStyle) -> TeamNarrative {
        let mut team = TeamNarrative::new(name).with_style(style);
        if let Some(position) = self.position {
            team = team.with_position(position);
        }
        if let Some(points) = self.points {
            team = team.with_points(points);
        }
        if !self.recent_results.is_empty() {
            team = team.with_recent_results(self.recent_results.iter().copied());
        }
        if self.streak != 0 {
            team = team.with_streak(self.streak);
        }
        team
    }

    /// ¿Hay algún dato de torneo?
    pub fn has_data(&self) -> bool {
        self.position.is_some()
            || self.points.is_some()
            || !self.recent_results.is_empty()
            || self.streak != 0
    }
}

/// Resultado de un partido desde el punto de vista de `team`.
pub fn outcome_for(result: &MatchResult, home: TeamId, team: TeamId) -> MatchOutcome {
    let (goals_for, goals_against) = if team == home {
        (result.home_goals, result.away_goals)
    } else {
        (result.away_goals, result.home_goals)
    };
    MatchOutcome::from_goals(goals_for, goals_against)
}

/// Racha actual a partir de resultados del más reciente al más viejo.
pub fn streak_of(results: impl IntoIterator<Item = MatchOutcome>) -> i8 {
    let mut results = results.into_iter();
    match results.next() {
        None | Some(MatchOutcome::Draw) => 0,
        Some(MatchOutcome::Win) => {
            1 + results
                .take_while(|result| *result == MatchOutcome::Win)
                .count() as i8
        }
        Some(MatchOutcome::Loss) => {
            -(1 + results
                .take_while(|result| *result == MatchOutcome::Loss)
                .count() as i8)
        }
    }
}

/// Datos de torneo que acompañan a un partido.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MatchNarrative {
    /// Torneo y ronda del partido, si es de competencia.
    pub tournament: Option<TournamentNarrative>,
    /// Situación del local.
    pub home_form: TeamForm,
    /// Situación del visitante.
    pub away_form: TeamForm,
}

impl MatchNarrative {
    /// Amistoso: sin torneo ni historial.
    pub fn friendly() -> Self {
        Self::default()
    }

    /// Datos de un partido de temporada: ronda, nombre del torneo y forma de
    /// los dos equipos tomada de la tabla y los resultados ya jugados.
    pub fn from_season(
        season: &Season,
        competition: CompetitionId,
        home: TeamId,
        away: TeamId,
        round: impl Into<String>,
        name: impl Into<String>,
    ) -> Self {
        Self {
            tournament: Some(TournamentNarrative::new(round).with_name(name)),
            home_form: TeamForm::from_season(season, competition, home),
            away_form: TeamForm::from_season(season, competition, away),
        }
    }

    /// Carga la forma de los dos equipos a mano (para modos sin temporada).
    pub fn with_forms(mut self, home: TeamForm, away: TeamForm) -> Self {
        self.home_form = home;
        self.away_form = away;
        self
    }

    /// ¿Hay algo del torneo para contar?
    pub fn has_data(&self) -> bool {
        self.tournament.is_some() || self.home_form.has_data() || self.away_form.has_data()
    }
}

/// Rótulo de la ronda de un partido programado ("Fecha 7", "Ronda 2"...).
pub fn round_label(scheduled: &rb_comp::SeasonMatch) -> String {
    match scheduled.phase {
        SchedulePhase::League => format!("Fecha {}", scheduled.round + 1),
        SchedulePhase::Knockout => match scheduled.bracket_round {
            Some(round) => format!("Ronda {}", round + 1),
            None => format!("Ronda {}", scheduled.round + 1),
        },
        SchedulePhase::ThirdPlace => "Tercer puesto".into(),
    }
}

// ---------------------------------------------------------------------------
// Contexto de relato desde el motor
// ---------------------------------------------------------------------------

/// Estilo de juego que declaró el equipo, en la escala del relato.
pub fn team_style(engine: &MatchEngine, team: usize) -> TeamStyle {
    let instructions = engine.instructions(team);
    if instructions.pressing == PressingLevel::High {
        return TeamStyle::Presion;
    }
    match instructions.style {
        PlayingStyle::Possession => TeamStyle::Posesion,
        PlayingStyle::Counter => TeamStyle::Contraataque,
        PlayingStyle::Balanced => {
            if instructions.tempo >= 65 {
                TeamStyle::Pelotazo
            } else {
                TeamStyle::Posesion
            }
        }
    }
}

/// Arma la foto del partido para el motor de relato.
///
/// `events` son los hechos nuevos desde la observación anterior (la app los
/// acumula y los limpia después de observar).
pub fn narrative_context(
    engine: &MatchEngine,
    narrative: &MatchNarrative,
    events: Vec<StadiumEvent>,
) -> NarrativeContext {
    let stats = engine.stats();
    let minutes = (engine.clock.elapsed / 60.0).max(1.0);
    // Ritmo: recuperaciones por minuto (cada recuperación inicia un ataque).
    let tempo = (stats.recoveries[0] + stats.recoveries[1]) as f32 / minutes;
    // El relato usa exactamente la misma métrica que la pausa y el resumen del
    // partido: pases completados por el motor (llegaron a un compañero).
    // "Recepción" no es "pase completado" (incluye despejes e intercepciones),
    // así que no se deriva de `receptions`.
    let passes_completed = stats.passes_completed;
    let mut context = NarrativeContext::new(&engine.teams[0].name, &engine.teams[1].name);
    context.clock = engine.clock.elapsed;
    context.scoreline = Scoreline::new(engine.teams[0].score, engine.teams[1].score);
    context.possession = stats.possession;
    context.shots = stats.shots;
    context.shots_on_target = stats.shots_on_target;
    context.passes_attempted = stats.passes;
    context.passes_completed = passes_completed;
    context.fouls = stats.fouls;
    context.yellow_cards = stats.yellow_cards;
    context.red_cards = stats.red_cards;
    context.attacks_per_minute = tempo;
    context.events = events;
    context.tournament = narrative.tournament.clone();
    context.home = narrative
        .home_form
        .to_narrative(&engine.teams[0].name, team_style(engine, 0));
    context.away = narrative
        .away_form
        .to_narrative(&engine.teams[1].name, team_style(engine, 1));
    context
}

/// Evento del motor que merece una línea del relato.
///
/// Los remates y jugadas menores ya se ven en el feed corto del HUD; acá se
/// mapean los hechos que el relator cuenta con voz propia.
pub fn narrative_event(engine: &MatchEngine, kind: &MatchEventKind) -> Option<StadiumEvent> {
    match kind {
        MatchEventKind::Goal { team, .. } | MatchEventKind::PenaltyGoal { team } => {
            Some(StadiumEvent::Goal {
                home: engine.team_index(*team) == Some(0),
            })
        }
        MatchEventKind::Save { .. } => Some(StadiumEvent::Save),
        MatchEventKind::Corner { .. } => Some(StadiumEvent::Corner),
        MatchEventKind::Foul { .. } => Some(StadiumEvent::Foul),
        MatchEventKind::YellowCard { .. } => Some(StadiumEvent::Card { red: false }),
        MatchEventKind::RedCard { .. } => Some(StadiumEvent::Card { red: true }),
        MatchEventKind::PenaltyAwarded { .. } => Some(StadiumEvent::Penalty),
        MatchEventKind::AddedTime { .. } => Some(StadiumEvent::AddedTime),
        MatchEventKind::FullTime => Some(StadiumEvent::FullTime),
        _ => None,
    }
}

/// Evento de estadio de un reinicio del motor, si tiene reacción propia.
///
/// Los tiros libres no son un [`MatchEventKind`]: el motor los modela como un
/// [`RestartKind`] en la pausa de escena. Este mapeo permite que la tribuna (y
/// el relato) reaccionen al tiro libre igual que a los demás hechos del
/// partido. Los otros reinicios ya tienen su evento propio (el córner y el
/// penal llegan como `MatchEventKind`), así que no se duplican acá.
pub fn restart_stadium_event(kind: RestartKind) -> Option<StadiumEvent> {
    match kind {
        RestartKind::FreeKick => Some(StadiumEvent::FreeKick),
        RestartKind::Kickoff
        | RestartKind::ThrowIn
        | RestartKind::GoalKick
        | RestartKind::Corner
        | RestartKind::Penalty => None,
    }
}

/// Tipo de reinicio en curso según la fase del motor.
///
/// La tribuna y el relato reaccionan igual que cuando el cartel de espera
/// existía para todos, aunque la IA ahora decida durante un tiempo aleatorio sin
/// cartel: se mira la fase (`Restart`, `SetPiece`, `Kickoff`, `Penalty`).
pub fn restart_kind_in_phase(engine: &MatchEngine) -> Option<RestartKind> {
    match engine.phase {
        MatchPhase::Restart { kind, .. } | MatchPhase::SetPiece { kind, .. } => Some(kind),
        MatchPhase::Kickoff { .. } => Some(RestartKind::Kickoff),
        MatchPhase::Penalty { .. } => Some(RestartKind::Penalty),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Subtítulos
// ---------------------------------------------------------------------------

/// Segundos mínimos que un subtítulo queda en pantalla.
pub const SUBTITLE_LIFETIME_MIN: f32 = 3.2;
/// Segundos máximos que un subtítulo queda en pantalla.
pub const SUBTITLE_LIFETIME_MAX: f32 = 8.0;
/// Caracteres por segundo que se suman a la vida del subtítulo.
pub const SUBTITLE_CHARS_PER_SECOND: f32 = 14.0;
/// Subtítulos que se muestran a la vez.
pub const SUBTITLE_MAX_VISIBLE: usize = 2;
/// Alto de cada línea de subtítulo en píxeles.
pub const SUBTITLE_LINE_HEIGHT: i32 = 22;
/// Distancia desde el pie de la pantalla a la primera línea.
pub const SUBTITLE_BOTTOM_MARGIN: i32 = 108;
/// Separación entre la última línea de subtítulo y el borde superior del panel
/// de pelota parada.
pub const SUBTITLE_PANEL_GAP: i32 = 12;
/// Escala del texto de los subtítulos.
pub const SUBTITLE_SCALE: i32 = 2;

/// Línea de relato en pantalla, con su edad y vida útil.
#[derive(Debug, Clone, PartialEq)]
pub struct Subtitle {
    pub text: String,
    pub category: NarrativeCategory,
    pub age: f32,
    pub lifetime: f32,
}

impl Subtitle {
    /// Subtítulo nuevo: la vida crece con el largo del texto.
    pub fn new(text: impl Into<String>, category: NarrativeCategory) -> Self {
        let text = text.into();
        let lifetime = (1.6 + text.chars().count() as f32 / SUBTITLE_CHARS_PER_SECOND)
            .clamp(SUBTITLE_LIFETIME_MIN, SUBTITLE_LIFETIME_MAX);
        Self {
            text,
            category,
            age: 0.0,
            lifetime,
        }
    }

    /// Subtítulo a partir de una línea de la cola de relato.
    pub fn from_line(line: &CommentaryLine) -> Self {
        Self::new(line.text.clone(), line.category)
    }

    /// Opacidad según la edad: entra rápido y se desvanece al final.
    pub fn opacity(&self) -> f32 {
        let fade_in = (self.age / 0.25).clamp(0.0, 1.0);
        let remaining = (self.lifetime - self.age).max(0.0);
        let fade_out = (remaining / 0.8).clamp(0.0, 1.0);
        fade_in.min(fade_out)
    }

    /// ¿Ya cumplió su vida?
    pub fn expired(&self) -> bool {
        self.age >= self.lifetime
    }
}

/// Cola acotada de subtítulos visibles.
#[derive(Debug, Clone, Default)]
pub struct SubtitleFeed {
    lines: VecDeque<Subtitle>,
}

impl SubtitleFeed {
    /// Encola un subtítulo; si ya hay demasiados, sale el más viejo.
    pub fn push(&mut self, subtitle: Subtitle) {
        while self.lines.len() >= SUBTITLE_MAX_VISIBLE {
            self.lines.pop_front();
        }
        self.lines.push_back(subtitle);
    }

    /// Encola la línea de relato.
    pub fn push_line(&mut self, line: &CommentaryLine) {
        self.push(Subtitle::from_line(line));
    }

    /// Envejece los subtítulos y descarta los vencidos.
    pub fn tick(&mut self, dt: f32) {
        for line in &mut self.lines {
            line.age += dt.max(0.0);
        }
        self.lines.retain(|line| !line.expired());
    }

    /// Subtítulos visibles, del más viejo al más nuevo.
    pub fn visible(&self) -> impl Iterator<Item = &Subtitle> {
        self.lines.iter()
    }

    /// Textos visibles (para tests y logs).
    pub fn texts(&self) -> Vec<&str> {
        self.lines.iter().map(|line| line.text.as_str()).collect()
    }

    /// Cantidad de subtítulos visibles.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// ¿No hay subtítulos?
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Vacía la cola (al apagar el relato o cambiar de partido).
    pub fn clear(&mut self) {
        self.lines.clear();
    }
}

/// Y de la primera línea de subtítulos: abajo, pero por encima del pie del HUD
/// y, si el panel de pelota parada ocupa el centro del pie, por encima de su
/// borde superior (`panel_top`), sin taparlo nunca.
pub fn subtitle_origin(fb_height: i32, panel_top: Option<i32>) -> i32 {
    let base = fb_height - SUBTITLE_BOTTOM_MARGIN;
    match panel_top {
        Some(top) => {
            let block = SUBTITLE_LINE_HEIGHT * SUBTITLE_MAX_VISIBLE as i32;
            (top - SUBTITLE_PANEL_GAP - block).min(base).max(8)
        }
        None => base,
    }
}

// ---------------------------------------------------------------------------
// Sesión de relato
// ---------------------------------------------------------------------------

/// Cada cuántos segundos de juego se observa el partido para el relato.
pub const NARRATIVE_INTERVAL: f32 = 8.0;

/// Estado del relato de un partido: ajustes, observación periódica, cola de
/// audio y subtítulos.
///
/// La app lo alimenta con los eventos del motor y lo avanza una vez por frame;
/// todo lo demás (armar el contexto, observar, drenar líneas, expirar
/// subtítulos) pasa acá y se puede probar sin ventana.
#[derive(Debug, Clone)]
pub struct NarrativeSession {
    settings: CommentarySettings,
    feed: SubtitleFeed,
    pending_events: Vec<StadiumEvent>,
    last_observed: f32,
    observations: u64,
    lines: u64,
}

impl NarrativeSession {
    /// Sesión con los ajustes dados (sin tocar ningún motor de audio).
    pub fn new(settings: CommentarySettings) -> Self {
        Self {
            settings: settings.clamped(),
            feed: SubtitleFeed::default(),
            pending_events: Vec::new(),
            last_observed: 0.0,
            observations: 0,
            lines: 0,
        }
    }

    /// Ajustes actuales.
    pub fn settings(&self) -> CommentarySettings {
        self.settings
    }

    /// Subtítulos en pantalla.
    pub fn feed(&self) -> &SubtitleFeed {
        &self.feed
    }

    /// Observaciones hechas al motor de relato.
    pub fn observations(&self) -> u64 {
        self.observations
    }

    /// Líneas de relato mostradas.
    pub fn lines(&self) -> u64 {
        self.lines
    }

    /// ¿Hay un subtítulo visible (para el ducking de tribuna)?
    pub fn subtitle_active(&self) -> bool {
        !self.feed.is_empty()
    }

    /// Aplica los ajustes al motor de audio: relato prendido/apagado, voz y
    /// bus de voz con el volumen elegido (ver [`apply_commentary_audio`]).
    pub fn apply_audio(&self, audio: &mut AudioEngine) {
        apply_commentary_audio(self.settings, audio);
    }

    /// Cambia los ajustes: si se apaga, vacía la cola y los subtítulos.
    ///
    /// Con la voz (o el relato) apagada también descarta la voz pendiente: no
    /// tiene sentido sintetizar frases que el bus ya no va a dejar sonar.
    pub fn set_settings(&mut self, settings: CommentarySettings, audio: &mut AudioEngine) {
        self.settings = settings.clamped();
        if !self.settings.enabled {
            self.feed.clear();
            self.pending_events.clear();
            audio.commentary_mut().clear();
        }
        if !self.settings.enabled || !self.settings.voice {
            audio.voice_mut().cancel_pending();
        }
        self.apply_audio(audio);
    }

    /// Suma un evento del motor al próximo contexto.
    pub fn push_event(&mut self, engine: &MatchEngine, kind: &MatchEventKind) {
        if let Some(event) = narrative_event(engine, kind) {
            self.pending_events.push(event);
        }
    }

    /// Suma un evento de estadio ya mapeado.
    pub fn push_stadium_event(&mut self, event: StadiumEvent) {
        self.pending_events.push(event);
    }

    /// Avanza la sesión un frame: expira subtítulos, drena el relato vencido y,
    /// cada [`NARRATIVE_INTERVAL`] segundos de juego, observa el partido.
    pub fn tick(
        &mut self,
        audio: &mut AudioEngine,
        engine: &MatchEngine,
        narrative: &MatchNarrative,
        dt: f32,
    ) {
        self.feed.tick(dt);
        while let Some(line) = audio.next_commentary(engine.clock.elapsed) {
            self.lines += 1;
            self.feed.push_line(&line);
        }
        if !self.settings.enabled {
            self.pending_events.clear();
            return;
        }
        let clock = engine.clock.elapsed;
        if clock < self.last_observed {
            // Otro partido en la misma sesión: se vuelve a cero.
            self.last_observed = 0.0;
            self.pending_events.clear();
        }
        if clock - self.last_observed >= NARRATIVE_INTERVAL {
            self.last_observed = clock;
            let events = std::mem::take(&mut self.pending_events);
            let context = narrative_context(engine, narrative, events);
            audio.observe_narrative(&context);
            self.observations += 1;
        }
    }
}

// ---------------------------------------------------------------------------
// Dibujo
// ---------------------------------------------------------------------------

/// Dibuja los subtítulos del relator en la franja inferior.
pub fn draw_subtitles(
    fb: &mut Framebuffer,
    feed: &SubtitleFeed,
    settings: CommentarySettings,
    panel_top: Option<i32>,
) {
    if !settings.enabled || !settings.subtitles {
        return;
    }
    let origin = subtitle_origin(fb.height() as i32, panel_top);
    for (index, subtitle) in feed.visible().enumerate() {
        let y = origin + index as i32 * SUBTITLE_LINE_HEIGHT;
        let opacity = subtitle.opacity();
        if opacity <= 0.0 {
            continue;
        }
        let width = text::text_width(&subtitle.text, SUBTITLE_SCALE);
        let x = (fb.width() as i32 - width) / 2;
        let height = text::text_height(SUBTITLE_SCALE);
        fb.blend_rect(
            x - 10,
            y - 4,
            width + 20,
            height + 8,
            Color::rgb(6, 12, 16),
            0.74 * opacity,
        );
        fb.blend_rect(
            x - 10,
            y - 4,
            3,
            height + 8,
            category_color(subtitle.category),
            opacity,
        );
        text::draw_text_blended(
            fb,
            x,
            y,
            &subtitle.text,
            Color::rgb(236, 244, 240),
            opacity,
            SUBTITLE_SCALE,
        );
    }
}

/// Zona que ocupan los subtítulos visibles, si hay alguno.
///
/// Es la unión de las cajas que pinta [`draw_subtitles`]: el recorte de mallas
/// 3D la usa para que un jugador no tape el relato en el camino GPU.
pub fn subtitles_rect(
    fb: &Framebuffer,
    feed: &SubtitleFeed,
    settings: CommentarySettings,
    panel_top: Option<i32>,
) -> Option<(i32, i32, i32, i32)> {
    if !settings.enabled || !settings.subtitles {
        return None;
    }
    let origin = subtitle_origin(fb.height() as i32, panel_top);
    let height = text::text_height(SUBTITLE_SCALE);
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for (index, subtitle) in feed.visible().enumerate() {
        if subtitle.opacity() <= 0.0 {
            continue;
        }
        let y = origin + index as i32 * SUBTITLE_LINE_HEIGHT;
        let width = text::text_width(&subtitle.text, SUBTITLE_SCALE);
        let x = (fb.width() as i32 - width) / 2;
        min_x = min_x.min(x - 10);
        max_x = max_x.max(x + width + 10);
        min_y = min_y.min(y - 4);
        max_y = max_y.max(y + height + 4);
    }
    (min_x <= max_x).then(|| (min_x, min_y, max_x - min_x, max_y - min_y))
}

/// Color de la etiqueta lateral según la categoría del relato.
pub fn category_color(category: NarrativeCategory) -> Color {
    match category {
        NarrativeCategory::Event => Color::rgb(255, 205, 72),
        NarrativeCategory::Tournament => Color::rgb(255, 150, 60),
        NarrativeCategory::Momentum => Color::rgb(90, 200, 255),
        NarrativeCategory::Roughness => Color::rgb(230, 90, 70),
        NarrativeCategory::Possession => Color::rgb(120, 220, 140),
        NarrativeCategory::Passing => Color::rgb(160, 200, 255),
        NarrativeCategory::Style => Color::rgb(210, 160, 255),
        NarrativeCategory::Boredom => Color::rgb(170, 180, 190),
    }
}

/// Y del indicador de voz del HUD: arriba a la derecha, sobre la barra de
/// momentos y lejos del marcador y del radar.
pub const VOICE_BADGE_Y: i32 = 12;

/// Dibuja el estado de la voz del relato en el HUD (arriba a la derecha).
///
/// Es el mismo texto que se prueba sin ventana en [`VoiceStatus::hud_label`]:
/// motor efectivo (Piper/SAPI/sin voz) y, si hay voz, la tecla que la apaga.
pub fn draw_voice_badge(fb: &mut Framebuffer, status: &VoiceStatus) {
    let label = status.hud_label();
    let scale = 1;
    let width = text::text_width(&label, scale);
    let height = text::text_height(scale);
    let x = (fb.width() as i32 - width - 16).max(0);
    let y = VOICE_BADGE_Y;
    fb.blend_rect(
        x - 6,
        y - 3,
        width + 12,
        height + 6,
        Color::rgb(6, 12, 16),
        0.62,
    );
    text::draw_text(fb, x, y, &label, status.color(), scale);
}

/// Dibuja el cartel de la pausa de escena (no tapa el marcador).
pub fn draw_restart_card(fb: &mut Framebuffer, notice: &RestartNotice) {
    let accent = notice.kind.accent();
    let title_scale = 3;
    let detail_scale = 2;
    let (x, y, box_w, box_h) = restart_card_box(fb, notice);
    fb.fill_rounded_rect(x + 2, y + 3, box_w, box_h, 10, Color::rgb(2, 5, 8));
    fb.fill_rounded_rect(x, y, box_w, box_h, 10, Color::rgb(8, 14, 18));
    fb.draw_rect(x, y, box_w, box_h, accent);
    draw_restart_icon(fb, x + 22, y + 24, notice.kind, accent);
    let text_x = x + 68;
    text::draw_text(fb, text_x, y + 14, notice.title, accent, title_scale);
    if !notice.detail.is_empty() {
        text::draw_text(
            fb,
            text_x,
            y + 18 + text::text_height(title_scale),
            &notice.detail,
            Color::rgb(230, 240, 236),
            detail_scale,
        );
    }
    let bar_w = box_w - 32;
    fb.fill_rect(x + 16, y + box_h - 12, bar_w, 4, Color::rgb(26, 36, 42));
    fb.fill_rect(
        x + 16,
        y + box_h - 12,
        (bar_w as f32 * notice.progress()) as i32,
        4,
        accent,
    );
}

/// Caja del cartel de reinicio `(x, y, ancho, alto)`.
///
/// La comparten el dibujo y el recorte de mallas 3D: el agujero del overlay
/// queda siempre en la misma zona que el cartel pintado.
fn restart_card_box(fb: &Framebuffer, notice: &RestartNotice) -> (i32, i32, i32, i32) {
    let title_w = text::text_width(notice.title, 3);
    let detail_w = if notice.detail.is_empty() {
        0
    } else {
        text::text_width(&notice.detail, 2)
    };
    let content_w = title_w.max(detail_w);
    let box_w = (content_w + 112).min(fb.width() as i32 - 32).max(280);
    ((fb.width() as i32 - box_w) / 2, RESTART_CARD_Y, box_w, 92)
}

/// Zona opaca del cartel de reinicio, para que las figuras 3D no lo tapen.
pub fn restart_card_rect(fb: &Framebuffer, notice: &RestartNotice) -> (i32, i32, i32, i32) {
    restart_card_box(fb, notice)
}

fn draw_restart_icon(fb: &mut Framebuffer, x: i32, y: i32, kind: RestartCardKind, accent: Color) {
    if kind.is_card() {
        fb.fill_rounded_rect(x + 2, y, 22, 30, 3, Color::rgb(4, 8, 10));
        fb.fill_rounded_rect(x, y - 2, 22, 30, 3, accent);
        return;
    }
    fb.fill_circle(x + 12, y + 13, 14, accent);
    fb.fill_circle(x + 12, y + 13, 8, Color::rgb(8, 14, 18));
    fb.fill_rect(x + 10, y + 7, 4, 8, accent);
    fb.fill_rect(x + 10, y + 17, 4, 3, accent);
}

/// Dibuja una comparación de kits del partido: camisetas de campo y arquero de
/// cada equipo con su origen y la distancia perceptual entre ellas.
pub fn draw_kit_swatches(fb: &mut Framebuffer, world: &World, home: TeamId, away: TeamId) {
    fb.clear(Color::rgb(10, 22, 18));
    let kits = match_kits(world, home, away);
    text::draw_text(
        fb,
        40,
        30,
        "KITS DEL PARTIDO · sin choque de colores",
        Color::WHITE,
        3,
    );
    let name = |team: TeamId| {
        world
            .team(team)
            .map(|team| team.name.to_uppercase())
            .unwrap_or_else(|| format!("EQUIPO {}", team.0))
    };
    for (index, side) in [TeamSide::Home, TeamSide::Away].into_iter().enumerate() {
        let team_kit = kits.team(side);
        let y = 96 + index as i32 * 230;
        text::draw_text(
            fb,
            40,
            y,
            &format!(
                "{} · {}",
                side.label().to_uppercase(),
                name(if index == 0 { home } else { away })
            ),
            Color::rgb(235, 244, 240),
            2,
        );
        draw_kit_row(fb, 40, y + 30, "CAMPO", team_kit.outfield);
        draw_kit_row(fb, 40, y + 120, "ARQUERO", team_kit.goalkeeper);
    }
    let colors = MatchKitColors::from_kits(&kits);
    let lines = [
        format!(
            "ΔE campo local/visitante: {:.1}",
            color_distance(colors.home, colors.away)
        ),
        format!(
            "ΔE arquero local/visitante: {:.1}",
            color_distance(colors.home_goalkeeper, colors.away_goalkeeper)
        ),
        format!(
            "Umbral de choque: ΔE {:.0} · {}",
            rb_ui::CLASH_THRESHOLD,
            if kits_are_distinct(&colors) {
                "SE DISTINGUEN"
            } else {
                "CHOCAN"
            }
        ),
    ];
    for (index, line) in lines.iter().enumerate() {
        text::draw_text(
            fb,
            40,
            560 + index as i32 * 20,
            line,
            Color::rgb(200, 214, 208),
            1,
        );
    }
}

fn draw_kit_row(fb: &mut Framebuffer, x: i32, y: i32, label: &str, choice: rb_ui::KitChoice) {
    let color = Color::rgb(choice.color.r, choice.color.g, choice.color.b);
    fb.fill_rounded_rect(x, y, 300, 74, 8, color);
    fb.draw_rect(x, y, 300, 74, Color::rgb(6, 12, 10));
    text::draw_text(fb, x + 330, y + 8, label, Color::rgb(235, 244, 240), 2);
    text::draw_text(
        fb,
        x + 330,
        y + 34,
        &format!("{} · {}", choice.hex(), choice.source.label()),
        Color::rgb(180, 196, 190),
        1,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_audio::{SilentTts, TtsProvider};
    use rb_data::CompetitionRules;
    use rb_sim::MatchConfig;

    fn sample_world() -> World {
        World::sample()
    }

    fn sample_ids(world: &World) -> Vec<TeamId> {
        world.teams.keys().copied().collect()
    }

    fn sample_engine(seed: u64) -> MatchEngine {
        let world = sample_world();
        let ids = sample_ids(&world);
        MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed,
            },
        )
    }

    fn event(minute: f32, kind: MatchEventKind) -> MatchEvent {
        MatchEvent { minute, kind }
    }

    fn play(engine: &mut MatchEngine, seconds: f32) {
        let frames = (seconds * 60.0) as usize;
        for _ in 0..frames {
            engine.step(1.0 / 60.0);
        }
    }

    #[test]
    fn match_kits_are_distinct_and_deterministic() {
        let world = sample_world();
        let ids = sample_ids(&world);
        let colors = MatchKitColors::for_match(&world, ids[0], ids[1]);
        assert!(
            kits_are_distinct(&colors),
            "los cuatro kits deben distinguirse: {colors:?}"
        );
        assert_eq!(
            colors,
            MatchKitColors::for_match(&world, ids[0], ids[1]),
            "mismos equipos, mismos kits"
        );
        // El local conserva su camiseta titular por defecto.
        let kits = match_kits(&world, ids[0], ids[1]);
        assert_eq!(kits.home.outfield.source, rb_ui::KitSource::Primary);
        // Los accesores por lado devuelven el color que corresponde: campo y
        // arquero de cada equipo salen de la misma resolución de kits.
        assert_eq!(colors.outfield(TeamSide::Home), colors.home);
        assert_eq!(colors.outfield(TeamSide::Away), colors.away);
        assert_eq!(colors.goalkeeper(TeamSide::Home), colors.home_goalkeeper);
        assert_eq!(colors.goalkeeper(TeamSide::Away), colors.away_goalkeeper);
        assert_ne!(
            colors.outfield(TeamSide::Home),
            colors.goalkeeper(TeamSide::Home),
            "el arquero no puede vestir igual que su equipo de campo"
        );
    }

    #[test]
    fn every_pair_of_sample_teams_gets_distinct_kits() {
        let world = sample_world();
        let ids = sample_ids(&world);
        for (index, home) in ids.iter().enumerate() {
            for away in ids.iter().skip(index + 1) {
                let colors = MatchKitColors::for_match(&world, *home, *away);
                assert!(
                    kits_are_distinct(&colors),
                    "{home} vs {away} choca: {colors:?}"
                );
            }
        }
    }

    /// El capitán de cada equipo es único, está en cancha y es determinista.
    #[test]
    fn team_captains_are_unique_on_pitch_and_deterministic() {
        let engine = sample_engine(7);
        let captains = team_captains(&engine);
        assert_eq!(captains, team_captains(&engine));
        for (team, captain) in captains.iter().enumerate() {
            let captain = captain.expect("equipo sin capitán");
            let player = engine.teams[team]
                .players
                .iter()
                .find(|player| player.player_id == captain)
                .expect("capitán fuera del plantel");
            assert!(player.on_pitch && !player.sent_off);
            // Si hay un líder en cancha, el brazalete es para él.
            if engine.teams[team]
                .players
                .iter()
                .any(|other| other.on_pitch && other.skills().has(rb_sim::PlayerSkill::Leader))
            {
                assert!(player.skills().has(rb_sim::PlayerSkill::Leader));
            }
        }
    }

    /// Suciedad y sudor son deterministas, quedan en 0..1 y reaccionan a las
    /// acciones, al cansancio y a la lluvia.
    #[test]
    fn wear_marks_are_deterministic_and_bounded() {
        let mut engine = sample_engine(3);
        play(&mut engine, 25.0);
        let player = engine.teams[0].players[0].clone();
        let (dirt, sweat) = wear_marks(&player, 0.0);
        assert_eq!((dirt, sweat), wear_marks(&player, 0.0));
        assert!((0.0..=1.0).contains(&dirt) && (0.0..=1.0).contains(&sweat));
        // La cancha mojada ensucia y moja más.
        let (wet_dirt, wet_sweat) = wear_marks(&player, 1.0);
        assert!(wet_dirt > dirt && wet_sweat > sweat);
        // Entradas y minutos suben el barro; el cansancio sube el sudor.
        let mut busy = player.clone();
        busy.tackles = 8;
        busy.minutes_played = 90.0;
        busy.stamina = 0.2;
        let (busy_dirt, busy_sweat) = wear_marks(&busy, 0.0);
        assert!(busy_dirt > dirt && busy_sweat > sweat);
        // Valores rotos se sanean.
        let mut odd = player;
        odd.stamina = f32::NAN;
        odd.minutes_played = f32::INFINITY;
        let (odd_dirt, odd_sweat) = wear_marks(&odd, f32::NAN);
        assert!(odd_dirt.is_finite() && odd_sweat.is_finite());
        assert!((0.0..=1.0).contains(&odd_dirt) && (0.0..=1.0).contains(&odd_sweat));
    }

    /// Venda y tobillera son deterministas por dorsal; un lesionado siempre
    /// lleva venda y el hash reparte el resto.
    #[test]
    fn wear_accessories_are_deterministic_by_number() {
        for number in 1..=30u8 {
            assert_eq!(
                wear_accessories(number, 0, false),
                wear_accessories(number, 0, false)
            );
            assert!(wear_accessories(number, 0, true).0, "el lesionado no lleva venda");
        }
        let bandaged = (1..=30u8)
            .filter(|number| wear_accessories(*number, 0, false).0)
            .count();
        let taped = (1..=30u8)
            .filter(|number| wear_accessories(*number, 0, false).1)
            .count();
        assert!(bandaged > 0 && bandaged < 30, "vendas: {bandaged}");
        assert!(taped > 0 && taped < 30, "tobilleras: {taped}");
    }

    /// El flash de cámaras aparece con el gol y se apaga en pocos segundos.
    #[test]
    fn goal_flash_fades_after_a_goal() {
        let goal = event(
            45.0,
            MatchEventKind::Goal {
                team: rb_data::TeamId(0),
                scorer: None,
                own_goal: false,
            },
        );
        let events = vec![goal];
        assert_eq!(goal_flash_intensity(&events, 45.0 * 60.0), 1.0);
        let half = goal_flash_intensity(&events, 45.0 * 60.0 + 1.25);
        assert!((half - 0.5).abs() < 1e-4, "{half}");
        assert_eq!(goal_flash_intensity(&events, 45.0 * 60.0 + 5.0), 0.0);
        // Antes del gol (o sin eventos) no hay flash.
        assert_eq!(goal_flash_intensity(&events, 40.0 * 60.0), 0.0);
        assert_eq!(goal_flash_intensity(&[], 10.0), 0.0);
        // Un penal convertido también enciende la tribuna.
        let penalty = event(70.0, MatchEventKind::PenaltyGoal { team: rb_data::TeamId(1) });
        assert_eq!(goal_flash_intensity(&[penalty], 70.0 * 60.0), 1.0);
        // Entradas rotas no rompen la cuenta.
        assert_eq!(goal_flash_intensity(&events, f32::NAN), 0.0);
    }

    #[test]
    fn restart_card_titles_are_all_distinct() {
        let labels: Vec<&str> = RestartCardKind::ALL
            .iter()
            .map(|kind| kind.label())
            .collect();
        let mut unique = labels.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), RestartCardKind::COUNT);
        assert_eq!(RestartCardKind::ALL.len(), RestartCardKind::COUNT);
    }

    #[test]
    fn classify_restart_reads_the_recent_cause() {
        let team = TeamId(1);
        let player = PlayerId(1);
        let cases = [
            (
                RestartKind::FreeKick,
                MatchEventKind::Foul { team, player },
                RestartCardKind::Foul,
            ),
            (
                RestartKind::FreeKick,
                MatchEventKind::Handball { team, player },
                RestartCardKind::Handball,
            ),
            (
                RestartKind::FreeKick,
                MatchEventKind::Offside { team, player },
                RestartCardKind::Offside,
            ),
            (
                RestartKind::FreeKick,
                MatchEventKind::YellowCard { team, player },
                RestartCardKind::YellowCard,
            ),
            (
                RestartKind::Penalty,
                MatchEventKind::PenaltyAwarded { team },
                RestartCardKind::Penalty,
            ),
            (
                RestartKind::Corner,
                MatchEventKind::Corner { team },
                RestartCardKind::Corner,
            ),
        ];
        for (restart, kind, expected) in cases {
            let events = [event(0.5, kind)];
            let classification = classify_restart(restart, &events, 30.0);
            assert_eq!(classification.kind, expected);
            assert!(classification.event.is_some());
        }
    }

    #[test]
    fn classify_restart_prefers_the_latest_event() {
        let team = TeamId(1);
        let player = PlayerId(1);
        let events = [
            event(0.2, MatchEventKind::Foul { team, player }),
            event(0.3, MatchEventKind::YellowCard { team, player }),
        ];
        let classification = classify_restart(RestartKind::FreeKick, &events, 20.0);
        assert_eq!(classification.kind, RestartCardKind::YellowCard);
    }

    #[test]
    fn classify_restart_ignores_stale_or_mismatched_events() {
        let team = TeamId(1);
        // Un córner de hace mucho no rotula el tiro libre actual.
        let stale = [event(1.0, MatchEventKind::Corner { team })];
        let classification = classify_restart(RestartKind::FreeKick, &stale, 600.0);
        assert_eq!(classification.kind, RestartCardKind::FreeKick);
        assert!(classification.event.is_none());
        // Un córner reciente tampoco: el reinicio es un lateral.
        let mismatched = [event(9.5, MatchEventKind::Corner { team })];
        let classification = classify_restart(RestartKind::ThrowIn, &mismatched, 570.0);
        assert_eq!(classification.kind, RestartCardKind::ThrowIn);
        assert!(classification.event.is_none());
    }

    #[test]
    fn free_kick_restart_maps_to_its_stadium_event() {
        // El tiro libre del motor es un `RestartKind`, no un `MatchEventKind`:
        // el mapeo a `StadiumEvent` lo agrega a la tribuna y al relato.
        assert_eq!(
            restart_stadium_event(RestartKind::FreeKick),
            Some(StadiumEvent::FreeKick)
        );
        // Los demás reinicios no duplican eventos que ya llegan como hecho del
        // partido (córner, penal) o que no tienen reacción propia.
        for kind in [
            RestartKind::Kickoff,
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::Penalty,
        ] {
            assert_eq!(restart_stadium_event(kind), None, "{kind:?}");
        }
        // El saque inicial es una pausa de escena del motor pero no un tiro libre.
        let engine = sample_engine(7);
        assert!(engine.restart_scene().is_some());
        assert_eq!(
            engine
                .restart_scene()
                .and_then(|(kind, _)| restart_stadium_event(kind)),
            None
        );
    }

    #[test]
    fn fresh_engine_shows_the_kickoff_card() {
        let engine = sample_engine(7);
        let notice = restart_notice(&engine).expect("el saque inicial es una pausa de escena");
        assert_eq!(notice.kind, RestartCardKind::Kickoff);
        assert_eq!(notice.title, "SAQUE INICIAL");
        assert!(notice.remaining > 0.0);
        assert!(notice.detail.starts_with("Saca "), "{}", notice.detail);
        assert_eq!(notice.progress(), 0.0);
    }

    #[test]
    fn restart_cards_track_progress_and_clear() {
        let engine = sample_engine(7);
        let mut cards = RestartCards::default();
        assert!(cards.current().is_none(), "sin pausa no hay cartel");
        let first = cards.update(&engine).expect("cartel inicial").clone();
        assert_eq!(first.duration, first.remaining);
        assert_eq!(cards.current(), Some(&first));
        let second = cards.update(&engine).expect("sigue la pausa").clone();
        assert!(second.duration >= second.remaining);
        assert_eq!(
            cards.current().map(|notice| notice.remaining),
            Some(second.remaining)
        );
        // Jugado el saque inicial, la pausa termina y el cartel se limpia.
        let mut played = sample_engine(7);
        play(&mut played, 3.0);
        assert!(cards.update(&played).is_none());
        assert!(cards.current().is_none());
    }

    #[test]
    fn restart_notice_without_scene_is_none_during_play() {
        let mut engine = sample_engine(7);
        play(&mut engine, 3.0);
        // Ya se ejecutó el saque inicial: no hay pausa de escena.
        assert!(engine.restart_scene().is_none());
        assert!(restart_notice(&engine).is_none());
    }

    #[test]
    fn narrative_context_mirrors_engine_stats() {
        let mut engine = sample_engine(11);
        play(&mut engine, 20.0);
        let context = narrative_context(&engine, &MatchNarrative::friendly(), Vec::new());
        let stats = engine.stats();
        assert_eq!(context.clock, engine.clock.elapsed);
        assert_eq!(context.shots, stats.shots);
        assert_eq!(context.shots_on_target, stats.shots_on_target);
        assert_eq!(context.passes_attempted, stats.passes);
        assert_eq!(context.fouls, stats.fouls);
        assert_eq!(context.yellow_cards, stats.yellow_cards);
        assert_eq!(context.red_cards, stats.red_cards);
        assert_eq!(context.home.name, engine.teams[0].name);
        assert_eq!(context.away.name, engine.teams[1].name);
        let share = context.possession_share(rb_audio::Side::Home);
        assert!((0.0..=1.0).contains(&share));
        for side in 0..2 {
            // El relato recibe los pases completados del motor, no una
            // aproximación por recepciones: es el dato del resumen.
            assert_eq!(context.passes_completed[side], stats.passes_completed[side]);
            assert_eq!(context.passes_attempted[side], stats.passes[side]);
        }
        assert_eq!(context.scoreline.home(), engine.teams[0].score);
        assert_eq!(context.scoreline.away(), engine.teams[1].score);
        assert!(context.tournament.is_none());
    }

    #[test]
    fn narrative_pass_accuracy_never_contradicts_the_summary() {
        // Varios partidos simulados: si el relato afirma un porcentaje, es
        // exactamente el que muestra el resumen (mismo dato y mismo redondeo)
        // y nunca el cien por ciento.
        for seed in [11u64, 23, 41] {
            let mut engine = sample_engine(seed);
            engine.set_time_scale(rb_sim::DEFAULT_TIME_SCALE);
            engine.simulate_to_end();
            let stats = engine.stats();
            let context = narrative_context(&engine, &MatchNarrative::friendly(), Vec::new());
            let summary = stats.pass_accuracy();
            let mut checked = 0;
            for (index, side) in [rb_audio::Side::Home, rb_audio::Side::Away]
                .into_iter()
                .enumerate()
            {
                let shown: u32 = format!("{:.0}", summary[index]).parse().unwrap();
                if let Some(pct) = context.pass_accuracy_percent(side) {
                    assert_eq!(pct, shown, "semilla {seed}, lado {index}");
                    assert!(pct < 100, "el relato nunca afirma el cien por ciento");
                    checked += 1;
                }
            }
            assert!(checked >= 1, "el partido {seed} no dio muestra de pases");
        }
    }

    #[test]
    fn narrative_context_carries_tournament_and_form() {
        let mut engine = sample_engine(3);
        play(&mut engine, 2.0);
        let home_form = TeamForm::from_played(
            Some(3),
            Some(14),
            [MatchOutcome::Win, MatchOutcome::Win, MatchOutcome::Loss],
        );
        let away_form = TeamForm::from_played(Some(8), Some(9), [MatchOutcome::Draw]);
        // La forma se puede cargar a mano en modos sin temporada.
        assert!(!MatchNarrative::friendly().has_data());
        let narrative = MatchNarrative {
            tournament: Some(TournamentNarrative::new("Fecha 7").with_name("Liga de Prueba")),
            ..MatchNarrative::friendly().with_forms(home_form, away_form)
        };
        assert!(narrative.has_data());
        let context = narrative_context(&engine, &narrative, Vec::new());
        let tournament = context.tournament.as_ref().unwrap();
        assert_eq!(tournament.round, "Fecha 7");
        assert_eq!(tournament.name, "Liga de Prueba");
        assert_eq!(context.home.position, Some(3));
        assert_eq!(context.home.points, Some(14));
        assert_eq!(
            context.home.streak, -1,
            "la derrota más reciente marca la racha"
        );
        assert_eq!(
            context.home.recent_results,
            vec![MatchOutcome::Win, MatchOutcome::Win, MatchOutcome::Loss]
        );
        assert_eq!(context.away.position, Some(8));
    }

    #[test]
    fn team_form_from_season_uses_table_and_results() {
        let world = sample_world();
        let league = world
            .competitions
            .values()
            .find(|competition| competition.is_league())
            .expect("hay liga")
            .clone();
        let team = league.teams[0];
        let mut season = Season::new(2026, rb_comp::SeasonConfig::default());
        season.add_competition(&world, league.id).unwrap();
        // Juega los primeros partidos del equipo con resultados distintos.
        let fixtures: Vec<usize> = season
            .competition(league.id)
            .unwrap()
            .matches
            .iter()
            .enumerate()
            .filter(|(_, scheduled)| {
                scheduled.involves(team) && scheduled.phase == SchedulePhase::League
            })
            .map(|(index, _)| index)
            .take(3)
            .collect();
        for (index, fixture) in fixtures.iter().enumerate() {
            let scheduled = season.competition(league.id).unwrap().matches[*fixture].clone();
            let team_is_home = scheduled.home == team;
            let (team_goals, rival_goals) = match index {
                0 => (2, 0),
                1 => (1, 1),
                _ => (0, 3),
            };
            let result = if team_is_home {
                MatchResult::new(team_goals, rival_goals)
            } else {
                MatchResult::new(rival_goals, team_goals)
            };
            season.record_result(league.id, *fixture, result).unwrap();
        }
        let form = TeamForm::from_season(&season, league.id, team);
        assert_eq!(
            form.recent_results,
            vec![MatchOutcome::Win, MatchOutcome::Draw, MatchOutcome::Loss]
        );
        assert_eq!(form.streak, -1, "la derrota más reciente marca la racha");
        assert_eq!(form.position, Some(1), "es el único equipo con resultados");
        assert!(form.points.unwrap() >= 4);
        assert!(form.has_data());
        // Los datos se pasan al relato.
        let team_narrative = form.to_narrative("Río Plate", TeamStyle::Posesion);
        assert_eq!(team_narrative.position, Some(1));
        assert_eq!(team_narrative.streak, -1);
        assert_eq!(team_narrative.form_label(), "G E P");
    }

    #[test]
    fn streak_counts_consecutive_results() {
        use MatchOutcome::{Draw, Loss, Win};
        assert_eq!(streak_of([Win, Win, Loss]), 2);
        assert_eq!(streak_of([Loss, Loss, Loss, Win]), -3);
        assert_eq!(streak_of([Draw, Win]), 0);
        assert_eq!(streak_of([]), 0);
    }

    #[test]
    fn round_labels_cover_every_schedule_phase() {
        let world = sample_world();
        let league = world
            .competitions
            .values()
            .find(|competition| competition.is_league())
            .unwrap();
        let mut season = Season::new(2026, rb_comp::SeasonConfig::default());
        season.add_competition(&world, league.id).unwrap();
        let scheduled = season.competition(league.id).unwrap().matches[0].clone();
        assert_eq!(round_label(&scheduled), "Fecha 1");
        let mut knockout = scheduled.clone();
        knockout.phase = SchedulePhase::Knockout;
        knockout.bracket_round = Some(2);
        assert_eq!(round_label(&knockout), "Ronda 3");
        let mut third = scheduled;
        third.phase = SchedulePhase::ThirdPlace;
        assert_eq!(round_label(&third), "Tercer puesto");
    }

    #[test]
    fn subtitles_appear_and_expire() {
        let mut feed = SubtitleFeed::default();
        assert!(feed.is_empty());
        feed.push(Subtitle::new(
            "Se juega el partido.",
            NarrativeCategory::Event,
        ));
        assert_eq!(feed.len(), 1);
        assert_eq!(feed.texts(), vec!["Se juega el partido."]);
        let lifetime = feed.visible().next().unwrap().lifetime;
        assert!((SUBTITLE_LIFETIME_MIN..=SUBTITLE_LIFETIME_MAX).contains(&lifetime));
        feed.tick(lifetime * 0.5);
        assert_eq!(feed.len(), 1);
        feed.tick(lifetime);
        assert!(feed.is_empty(), "el subtítulo expira");
    }

    #[test]
    fn subtitle_feed_keeps_only_the_visible_lines() {
        let mut feed = SubtitleFeed::default();
        for index in 0..5 {
            feed.push(Subtitle::new(
                format!("Línea {index}"),
                NarrativeCategory::Possession,
            ));
        }
        assert_eq!(feed.len(), SUBTITLE_MAX_VISIBLE);
        assert_eq!(
            feed.texts(),
            vec!["Línea 3".to_string(), "Línea 4".to_string()]
        );
    }

    #[test]
    fn subtitle_opacity_fades_in_and_out() {
        let mut subtitle = Subtitle::new("Texto", NarrativeCategory::Style);
        assert_eq!(subtitle.opacity(), 0.0);
        subtitle.age = 0.25;
        assert_eq!(subtitle.opacity(), 1.0);
        subtitle.age = subtitle.lifetime - 0.1;
        assert!(subtitle.opacity() < 0.2);
        assert!(!subtitle.expired());
        subtitle.age = subtitle.lifetime;
        assert!(subtitle.expired());
    }

    #[test]
    fn subtitle_origin_stays_clear_of_the_hud_and_the_set_piece_panel() {
        let normal = subtitle_origin(720, None);
        assert!(normal < 720 - 40, "no invade la ayuda del pie");
        // El panel de pelota parada nuevo mide ~112 px y deja 26 abajo.
        let panel_top = 582;
        let lifted = subtitle_origin(720, Some(panel_top));
        assert!(lifted < normal);
        // El bloque entero de subtítulos queda arriba del panel.
        assert!(
            lifted + SUBTITLE_LINE_HEIGHT * SUBTITLE_MAX_VISIBLE as i32
                <= panel_top - SUBTITLE_PANEL_GAP,
            "los subtítulos pisan el panel"
        );
        assert!(lifted > RESTART_CARD_Y + 100, "lejos del cartel de arriba");
        // En cualquier resolución, nunca por debajo del borde del panel.
        for (height, panel_top) in [(360, 278), (720, 582), (1080, 886)] {
            let origin = subtitle_origin(height, Some(panel_top));
            assert!(
                origin + SUBTITLE_LINE_HEIGHT * SUBTITLE_MAX_VISIBLE as i32 <= panel_top,
                "{height}: {origin} pisa {panel_top}"
            );
        }
    }

    #[test]
    fn restart_card_rect_matches_the_drawn_card() {
        let fb = Framebuffer::new(1280, 720);
        let notice = RestartNotice {
            kind: RestartCardKind::Offside,
            title: "OFFSIDE",
            detail: "NORTE · GUTIÉRREZ".into(),
            remaining: 1.2,
            duration: 2.0,
        };
        let (x, y, w, h) = restart_card_rect(&fb, &notice);
        assert_eq!(y, RESTART_CARD_Y);
        assert_eq!(h, 92);
        assert!(w >= 280);
        assert!(x > 0 && x + w <= 1280, "el cartel entra en la pantalla");
        // Un detalle largo agranda la caja sin sacarla de pantalla.
        let long = RestartNotice {
            detail: "x".repeat(400),
            ..notice
        };
        let (x2, _, w2, _) = restart_card_rect(&fb, &long);
        assert!(w2 > w);
        assert!(x2 >= 0 && x2 + w2 <= 1280);
    }

    #[test]
    fn subtitles_rect_covers_the_visible_lines() {
        let fb = Framebuffer::new(1280, 720);
        let settings = CommentarySettings::default();
        let mut feed = SubtitleFeed::default();
        // Sin subtítulos visibles no hay zona que recortar.
        assert_eq!(subtitles_rect(&fb, &feed, settings, None), None);
        let mut subtitle = Subtitle::new("Un pase largo al hueco", NarrativeCategory::Passing);
        subtitle.age = 0.5;
        feed.push(subtitle);
        let (x, y, w, h) = subtitles_rect(&fb, &feed, settings, None).expect("hay subtítulo");
        assert!(x >= 0 && x + w <= 1280);
        // La primera línea arranca en el origen de subtítulos (4 px de margen
        // arriba) y la caja la cubre entera.
        assert_eq!(y, subtitle_origin(720, None) - 4);
        assert!(y + h > subtitle_origin(720, None) + text::text_height(SUBTITLE_SCALE));
        assert!(h >= text::text_height(SUBTITLE_SCALE));
        // Con pelota parada los subtítulos se suben por encima del panel y la
        // zona también.
        let panel_top = 582;
        let lifted =
            subtitles_rect(&fb, &feed, settings, Some(panel_top)).expect("sigue visible");
        assert!(lifted.1 < y);
        assert!(lifted.1 + lifted.3 <= panel_top);
        // Relato apagado: no se dibuja nada, no hay zona.
        let off = CommentarySettings {
            enabled: false,
            ..settings
        };
        assert_eq!(subtitles_rect(&fb, &feed, off, None), None);
        let no_subtitles = CommentarySettings {
            subtitles: false,
            ..settings
        };
        assert_eq!(subtitles_rect(&fb, &feed, no_subtitles, None), None);
    }

    #[test]
    fn settings_toggle_and_volume_scale_the_relato() {
        let settings = CommentarySettings::default();
        assert!(settings.enabled);
        assert!(settings.voice);
        assert!(!settings.toggled_enabled().enabled);
        assert!(!settings.toggled_subtitles().subtitles);
        assert!(!settings.toggled_voice().voice);
        assert!((settings.stepped_volume(1).volume - 0.8).abs() < 1e-5);
        assert!((settings.stepped_volume(-1).volume - 0.6).abs() < 1e-5);
        let mut loud = settings;
        for _ in 0..10 {
            loud = loud.stepped_volume(1);
        }
        assert_eq!(loud.volume, 1.0, "el volumen se recorta arriba");
        assert_eq!(
            CommentarySettings {
                volume: 0.1,
                ..settings
            }
            .max_lines(),
            1
        );
        assert_eq!(settings.max_lines(), 3, "0.7 entra en la franja alta");
        assert_eq!(settings.volume_percent(), 70);
        // El resumen corto que ven los menús dice el estado completo.
        let summary = settings.summary();
        for expected in ["Relato sí", "voz sí", "subtítulos sí", "volumen 70%"] {
            assert!(summary.contains(expected), "{summary}");
        }
        // Ducking: con subtítulo activo la tribuna baja más cuanto más volumen.
        assert_eq!(settings.crowd_duck_gain(false), 1.0);
        assert!(settings.crowd_duck_gain(true) < 1.0);
        assert!(settings.stepped_volume(3).crowd_duck_gain(true) < settings.crowd_duck_gain(true));
        assert_eq!(
            CommentarySettings {
                enabled: false,
                ..settings
            }
            .crowd_duck_gain(true),
            1.0
        );
    }

    #[test]
    fn settings_json_roundtrip_and_tolerant_defaults() {
        let settings = CommentarySettings {
            enabled: false,
            subtitles: true,
            voice: false,
            volume: 0.4,
        };
        assert_eq!(CommentarySettings::from_json(&settings.to_json()), settings);
        let legacy = Json::Obj(vec![]);
        assert_eq!(
            CommentarySettings::from_json(&legacy),
            CommentarySettings::default()
        );
        // Un display.json viejo sin `voice` recupera la voz prendida.
        let without_voice = Json::Obj(vec![("volume".into(), Json::Num(0.3))]);
        assert!(CommentarySettings::from_json(&without_voice).voice);
        let out_of_range = Json::Obj(vec![("volume".into(), Json::Num(9.0))]);
        assert_eq!(CommentarySettings::from_json(&out_of_range).volume, 1.0);
    }

    #[test]
    fn commentary_settings_drive_the_voice_bus() {
        let mut audio = AudioEngine::silent();
        let settings = CommentarySettings {
            enabled: true,
            subtitles: true,
            voice: true,
            volume: 0.4,
        };
        apply_commentary_audio(settings, &mut audio);
        assert_eq!(audio.bus_volume(AudioBus::Voice), 0.4);
        assert!(!audio.bus_muted(AudioBus::Voice));
        assert!(audio.is_commentary_enabled());
        assert!(audio.is_voice_enabled());

        // F6/F7: el volumen llega al bus, no sólo a las líneas mostradas.
        apply_commentary_audio(settings.stepped_volume(1), &mut audio);
        assert!((audio.bus_volume(AudioBus::Voice) - 0.5).abs() < 1e-5);
        assert_eq!(settings.stepped_volume(1).max_lines(), settings.max_lines());

        // F8: voz apagada (el texto sigue) => bus muteado y voz deshabilitada.
        let text_only = CommentarySettings {
            voice: false,
            ..settings
        };
        apply_commentary_audio(text_only, &mut audio);
        assert!(audio.is_commentary_enabled());
        assert!(!audio.is_voice_enabled());
        assert!(audio.bus_muted(AudioBus::Voice));
        assert_eq!(audio.bus_volume(AudioBus::Voice), 0.4);

        // N: relato apagado => también apaga voz y comentario.
        apply_commentary_audio(settings.toggled_enabled(), &mut audio);
        assert!(!audio.is_commentary_enabled());
        assert!(!audio.is_voice_enabled());
        assert!(audio.bus_muted(AudioBus::Voice));
    }

    #[test]
    fn voice_status_reports_the_effective_backend() {
        let mut audio = AudioEngine::silent();
        let status = VoiceStatus::from_audio(&audio);
        assert_eq!(status.backend, VoiceBackend::TextOnly);
        assert!(status.enabled);
        assert!(!status.is_speaking());
        assert_eq!(status.label(), "sin voz (texto)");
        assert_eq!(status.hud_label(), "VOZ: SIN VOZ");

        // Un motor con voz disponible se muestra como tal.
        audio
            .voice_mut()
            .set_provider(VoiceBackend::Piper, Box::new(SilentTts));
        let status = VoiceStatus::from_audio(&audio);
        assert_eq!(status.backend, VoiceBackend::Piper);
        assert!(status.is_speaking());
        assert_eq!(status.label(), "Piper (neuronal)");
        assert!(status.hud_label().contains("PIPER"));
        assert!(status.hud_label().contains("F8"));

        audio
            .voice_mut()
            .set_provider(VoiceBackend::Sapi, Box::new(SilentTts));
        assert_eq!(VoiceStatus::from_audio(&audio).label(), "SAPI (Windows)");

        // Apagada se ve OFF y no promete la tecla de encendido.
        audio.set_voice_enabled(false);
        let status = VoiceStatus::from_audio(&audio);
        assert!(!status.enabled);
        assert_eq!(status.label(), "apagada");
        assert_eq!(status.hud_label(), "VOZ: OFF · F8");
    }

    #[test]
    fn voice_lines_are_synthesized_into_the_mixer_when_the_voice_is_on() {
        /// Proveedor falso: sintetiza siempre un tono corto, sin dispositivo.
        struct ToneTts;

        impl TtsProvider for ToneTts {
            fn name(&self) -> &'static str {
                "tono"
            }

            fn synthesize(&mut self, text: &str, sample_rate: u32) -> Option<Vec<f32>> {
                if text.trim().is_empty() || sample_rate == 0 {
                    return None;
                }
                Some(vec![0.25; 128])
            }
        }

        let mut audio = AudioEngine::silent();
        audio
            .voice_mut()
            .set_provider(VoiceBackend::Piper, Box::new(ToneTts));
        apply_commentary_audio(CommentarySettings::default(), &mut audio);
        assert!(audio.speak_text("Gol de Río Plate"));
        audio.update();
        assert_eq!(audio.voice().played(), 1, "la voz se sintetizó y sonó");
        assert_eq!(audio.voice().failed(), 0);

        // Con la voz apagada no se encola nada nuevo.
        apply_commentary_audio(
            CommentarySettings {
                voice: false,
                ..CommentarySettings::default()
            },
            &mut audio,
        );
        assert!(!audio.speak_text("Otra línea"));
        audio.update();
        assert_eq!(audio.voice().played(), 1);
    }

    #[test]
    fn voice_badge_draws_without_window() {
        let status = VoiceStatus {
            backend: VoiceBackend::Piper,
            enabled: true,
        };
        let mut fb = Framebuffer::new(640, 360);
        fb.clear(Color::BLACK);
        draw_voice_badge(&mut fb, &status);
        assert!(fb.pixels().iter().any(|pixel| *pixel != 0));
        // Determinista.
        let mut again = Framebuffer::new(640, 360);
        again.clear(Color::BLACK);
        draw_voice_badge(&mut again, &status);
        assert_eq!(fb.pixels(), again.pixels());
        // Vive arriba a la derecha: la mitad izquierda queda limpia.
        for y in 0..fb.height() {
            for x in 0..(fb.width() / 2) as i32 {
                assert_eq!(fb.get_pixel(x, y as i32), Some(Color::BLACK));
            }
        }
    }

    #[test]
    fn session_observes_tournament_context_without_window() {
        let mut engine = sample_engine(5);
        play(&mut engine, 30.0);
        let narrative = MatchNarrative {
            tournament: Some(TournamentNarrative::new("Fecha 7").with_name("Liga de Prueba")),
            home_form: TeamForm::from_played(Some(3), Some(14), [MatchOutcome::Win]),
            away_form: TeamForm::from_played(Some(8), Some(9), [MatchOutcome::Loss]),
        };
        let mut audio = AudioEngine::silent();
        let mut session = NarrativeSession::new(CommentarySettings::default());
        session.apply_audio(&mut audio);
        // Dos ticks: el primero observa, el segundo drena las líneas vencidas.
        session.tick(&mut audio, &engine, &narrative, 0.016);
        engine.clock.elapsed += 2.0;
        session.tick(&mut audio, &engine, &narrative, 0.016);
        assert!(session.observations() >= 1);
        assert!(
            !session.feed().is_empty(),
            "el contexto de torneo debe producir un subtítulo"
        );
        assert!(session.subtitle_active());
    }

    #[test]
    fn session_toggle_clears_feed_and_stops_relato() {
        let mut engine = sample_engine(5);
        play(&mut engine, 30.0);
        let narrative = MatchNarrative {
            tournament: Some(TournamentNarrative::new("Fecha 1")),
            home_form: TeamForm::from_played(Some(1), Some(3), [MatchOutcome::Win]),
            away_form: TeamForm::default(),
        };
        let mut audio = AudioEngine::silent();
        let mut session = NarrativeSession::new(CommentarySettings::default());
        session.apply_audio(&mut audio);
        session.tick(&mut audio, &engine, &narrative, 0.016);
        engine.clock.elapsed += 2.0;
        session.tick(&mut audio, &engine, &narrative, 0.016);
        assert!(session.subtitle_active());
        let disabled = session.settings().toggled_enabled();
        session.set_settings(disabled, &mut audio);
        assert!(!session.settings().enabled);
        assert!(!session.subtitle_active());
        assert!(!audio.is_commentary_enabled());
        // Apagado no genera nada nuevo.
        let before = session.lines();
        session.tick(&mut audio, &engine, &narrative, 0.016);
        session.tick(&mut audio, &engine, &narrative, 0.016);
        assert_eq!(session.lines(), before);
        assert!(!session.subtitle_active());
    }

    #[test]
    fn draw_subtitles_respects_the_toggle() {
        let mut feed = SubtitleFeed::default();
        feed.push(Subtitle::new(
            "El local maneja la pelota.",
            NarrativeCategory::Possession,
        ));
        // Un cuarto de segundo después ya está opaco (entra con fade-in).
        feed.tick(0.25);
        let settings = CommentarySettings::default();
        let mut on = Framebuffer::new(640, 360);
        on.clear(Color::BLACK);
        draw_subtitles(&mut on, &feed, settings, None);
        assert!(on.pixels().iter().any(|pixel| *pixel != 0));
        // Determinista.
        let mut again = Framebuffer::new(640, 360);
        again.clear(Color::BLACK);
        draw_subtitles(&mut again, &feed, settings, None);
        assert_eq!(on.pixels(), again.pixels());
        // Apagado o sin subtítulos no dibuja nada.
        for off in [
            CommentarySettings {
                enabled: false,
                ..settings
            },
            CommentarySettings {
                subtitles: false,
                ..settings
            },
        ] {
            let mut fb = Framebuffer::new(640, 360);
            fb.clear(Color::BLACK);
            draw_subtitles(&mut fb, &feed, off, None);
            assert!(fb.pixels().iter().all(|pixel| *pixel == 0));
        }
    }

    #[test]
    fn draw_restart_card_draws_without_window() {
        let engine = sample_engine(7);
        let notice = restart_notice(&engine).unwrap();
        let mut fb = Framebuffer::new(1280, 720);
        fb.clear(Color::BLACK);
        draw_restart_card(&mut fb, &notice);
        assert!(fb.pixels().iter().any(|pixel| *pixel != 0));
        // No tapa el marcador: arriba del cartel sólo queda negro.
        for y in 0..RESTART_CARD_Y {
            for x in 0..fb.width() {
                assert_eq!(fb.get_pixel(x as i32, y), Some(Color::BLACK));
            }
        }
    }

    #[test]
    fn draw_kit_swatches_draws_without_window() {
        let world = sample_world();
        let ids = sample_ids(&world);
        let mut fb = Framebuffer::new(1280, 720);
        draw_kit_swatches(&mut fb, &world, ids[0], ids[1]);
        assert!(fb.pixels().iter().any(|pixel| *pixel != 0));
        // Las camisetas de campo de los dos equipos no son del mismo color.
        assert_ne!(
            kit_color_at(&fb, 40 + 10, 96 + 230 + 30 + 10),
            kit_color_at(&fb, 40 + 10, 96 + 30 + 10)
        );
    }

    fn kit_color_at(fb: &Framebuffer, x: i32, y: i32) -> Color {
        fb.get_pixel(x, y).unwrap_or(Color::BLACK)
    }

    /// La indumentaria completa sale de rb-data: secundario, patrón, short y
    /// medias del club, con el color de camiseta ya resuelto.
    #[test]
    fn player_kit_takes_secondary_pattern_and_garments_from_team_kits() {
        let spec = rb_data::KitSpec {
            primary: "#AA0000".into(),
            secondary: "#FFFFFF".into(),
            text: "#FFFFFF".into(),
            shorts: "#101010".into(),
            socks: "#CC2020".into(),
            pattern: rb_data::KitPattern::VerticalStripes,
        };
        let wear = player_kit(Color::rgb(170, 0, 0), &spec);
        assert_eq!(wear.shirt, Color::rgb(170, 0, 0));
        assert_eq!(wear.trim, Color::WHITE);
        assert_eq!(wear.pattern, KitPattern::Stripes);
        assert_eq!(wear.shorts, Color::rgb(16, 16, 16));
        assert_eq!(wear.socks, Color::rgb(204, 32, 32));
        // Colores rotos: cae a los derivados del primario, nunca a negro.
        let broken = rb_data::KitSpec {
            secondary: "no-es-color".into(),
            shorts: "".into(),
            socks: "".into(),
            ..spec
        };
        let wear = player_kit(Color::rgb(20, 80, 190), &broken);
        assert_eq!(wear.shirt, Color::rgb(20, 80, 190));
        assert_ne!(wear.shorts, Color::BLACK);
        assert_ne!(wear.socks, Color::BLACK);
    }

    /// Los kits resueltos del partido eligen la indumentaria del lado y del
    /// arquero correctos.
    #[test]
    fn match_kits_pick_wear_by_side_and_goalkeeper() {
        let kits = MatchKitColors::from_colors(
            Color::rgb(200, 48, 48),
            Color::rgb(48, 96, 200),
            Color::rgb(0, 170, 0),
            Color::rgb(255, 136, 0),
        );
        assert_eq!(kits.wear(0, false).shirt, kits.home);
        assert_eq!(kits.wear(1, false).shirt, kits.away);
        assert_eq!(kits.wear(0, true).shirt, kits.home_goalkeeper);
        assert_eq!(kits.wear(1, true).shirt, kits.away_goalkeeper);
    }

    /// El adapter de punta a punta: los kits resueltos del partido llevan la
    /// indumentaria real de rb-data (short, medias y patrón del club), no sólo
    /// colores derivados de la camiseta.
    #[test]
    fn resolved_match_kits_carry_team_wear_from_rb_data() {
        let world = sample_world();
        let ids = sample_ids(&world);
        let kits = MatchKitColors::for_match(&world, ids[0], ids[1]);
        let home = world.team(ids[0]).unwrap().kits();
        let away = world.team(ids[1]).unwrap().kits();
        assert_eq!(kits.home_wear.shirt, kits.home);
        assert_eq!(kits.away_wear.shirt, kits.away);
        assert_eq!(kits.home_goalkeeper_wear.shirt, kits.home_goalkeeper);
        assert_eq!(kits.away_goalkeeper_wear.shirt, kits.away_goalkeeper);
        // Los colores del club llegan al short y a las medias.
        assert_eq!(
            kits.home_wear.shorts,
            Color::from_hex(&home.home.shorts).unwrap()
        );
        assert_eq!(
            kits.away_wear.socks,
            Color::from_hex(&away.away.socks).unwrap()
        );
        assert_eq!(
            kits.home_wear.trim,
            Color::from_hex(&home.home.secondary).unwrap()
        );
        // Y el arquero usa la indumentaria de arquero del club.
        assert_eq!(
            kits.home_goalkeeper_wear.shorts,
            Color::from_hex(&home.goalkeeper.shorts).unwrap()
        );
    }

    /// La reacción a un evento reciente usa de verdad `Error`: remate
    /// desviado, gol en contra, palo, tarjeta. Sin eventos recientes no hay
    /// reacción y la cara queda en el estado normal.
    #[test]
    fn reaction_expression_uses_error_for_recent_mistakes() {
        let team = TeamId(1);
        let player = PlayerId(7);
        let at = |minute: f32, kind: MatchEventKind| MatchEvent { minute, kind };
        // Remate desviado del jugador: error durante la ventana.
        let miss = [at(
            10.0,
            MatchEventKind::Shot {
                team,
                player,
                on_target: false,
            },
        )];
        assert_eq!(
            reaction_expression(&miss, 10.0 * 60.0 + 2.0, team, player, 6.0),
            Some(Expression::Error)
        );
        // Pasada la ventana ya no hay reacción.
        assert_eq!(
            reaction_expression(&miss, 10.0 * 60.0 + 9.0, team, player, 6.0),
            None
        );
        // Gol en contra: el rival que lo recibió también aprieta la boca.
        let goal = [at(
            20.0,
            MatchEventKind::Goal {
                team: TeamId(2),
                scorer: Some(PlayerId(3)),
                own_goal: false,
            },
        )];
        assert_eq!(
            reaction_expression(&goal, 20.0 * 60.0 + 1.0, team, player, 6.0),
            Some(Expression::Error)
        );
        // El equipo que convirtió sonríe.
        assert_eq!(
            reaction_expression(&goal, 20.0 * 60.0 + 1.0, TeamId(2), player, 6.0),
            Some(Expression::Goal)
        );
        // Remate al arco: sin gesto de error.
        let on_target = [at(
            40.0,
            MatchEventKind::Shot {
                team,
                player,
                on_target: true,
            },
        )];
        assert_eq!(
            reaction_expression(&on_target, 40.0 * 60.0 + 1.0, team, player, 6.0),
            None
        );
        // Palo y tarjeta del equipo también son error.
        let woodwork = [at(50.0, MatchEventKind::Woodwork { team })];
        assert_eq!(
            reaction_expression(&woodwork, 50.0 * 60.0, team, player, 6.0),
            Some(Expression::Error)
        );
        let card = [at(
            60.0,
            MatchEventKind::YellowCard { team, player },
        )];
        assert_eq!(
            reaction_expression(&card, 60.0 * 60.0, team, player, 6.0),
            Some(Expression::Error)
        );
        // Entradas rotas: no entra en pánico.
        assert_eq!(reaction_expression(&[], f32::NAN, team, player, 6.0), None);
        assert_eq!(
            reaction_expression(
                &[at(f32::NAN, MatchEventKind::Woodwork { team })],
                0.0,
                team,
                player,
                6.0
            ),
            None
        );
    }
}
