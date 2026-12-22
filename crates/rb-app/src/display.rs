//! Configuración de pantalla de la ventana: modo, resolución y menú en juego.
//!
//! El modelo del juego (`rb_data::GameSettings`) ya tiene los campos de
//! pantalla, pero la elección de modo necesita datos que solo la ventana
//! conoce (resoluciones del monitor). Para no mezclar eso con el guardado del
//! mundo, la elección se persiste aparte en `saves/display.json`:
//!
//! `DisplayConfig` es el dueño efectivo de la pantalla y `AudioConfig` el del
//! audio: [`sync_world_settings`] vuelca ambos sobre `GameSettings`, que
//! conserva sus campos sólo por compatibilidad de guardados.
//!
//! - `F11` o `Alt+Enter` alternan pantalla completa al instante (lo maneja la
//!   ventana, así funciona en cualquier pantalla del juego).
//! - `F10` abre el menú de pantalla con las resoluciones del monitor, las
//!   típicas (720p, 900p, 1080p...) y la nativa.
//!
//! La resolución elegida es la resolución lógica de render: el framebuffer se
//! dibuja a ese tamaño y la ventana lo escala con aspecto preservado.

use std::path::{Path, PathBuf};

use rb_audio::{AudioBus, AudioConfig};
use rb_core::json::{self, Json};
use rb_data::GameSettings;
use rb_render::{
    is_valid_resolution, resolution_label, resolution_options, Window,
};
use rb_sim::AssistAction;
use rb_ui::CoachSettings;

use crate::assist::AssistSettings;
use crate::match_wire::{CommentarySettings, VoiceStatus};
use crate::kit_setup::KitPreferences;

/// Nombre del archivo de configuración de pantalla dentro de `saves/`.
pub const DISPLAY_FILE: &str = "display.json";

/// Escalado interno de render: el cuadro se dibuja a esta resolución y la
/// ventana lo escala al presentar.
///
/// El costo de un cuadro por software es casi todo por píxel (cancha,
/// tribuna, post-proceso y anti-aliasing), así que en un monitor grande
/// dibujar a 720p y escalar cuesta una fracción de dibujar a 1080p o 4K.
/// `Native` es 1:1 y es el valor por defecto: el escalado es una opción de
/// calidad, no un cambio de comportamiento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderScale {
    #[default]
    Native,
    P720,
    P900,
    P1080,
    P1440,
}

impl RenderScale {
    /// Todas las opciones, en el orden del ciclo: primero la más barata
    /// (720p), que es la que se busca cuando el juego va lento, y al final
    /// `Native`.
    pub const ALL: [RenderScale; 5] = [
        RenderScale::Native,
        RenderScale::P720,
        RenderScale::P900,
        RenderScale::P1080,
        RenderScale::P1440,
    ];

    /// Etiqueta corta para el menú.
    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "nativo (1:1)",
            Self::P720 => "720p",
            Self::P900 => "900p",
            Self::P1080 => "1080p",
            Self::P1440 => "1440p",
        }
    }

    /// Clave estable para el archivo de configuración.
    pub fn key(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::P720 => "720p",
            Self::P900 => "900p",
            Self::P1080 => "1080p",
            Self::P1440 => "1440p",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_lowercase().as_str() {
            "native" | "nativo" | "off" | "0" => Some(Self::Native),
            "720p" | "720" => Some(Self::P720),
            "900p" | "900" => Some(Self::P900),
            "1080p" | "1080" => Some(Self::P1080),
            "1440p" | "1440" => Some(Self::P1440),
            _ => None,
        }
    }

    /// Resolución interna máxima; `None` en `Native`.
    pub fn cap(self) -> Option<(u32, u32)> {
        match self {
            Self::Native => None,
            Self::P720 => Some((1280, 720)),
            Self::P900 => Some((1600, 900)),
            Self::P1080 => Some((1920, 1080)),
            Self::P1440 => Some((2560, 1440)),
        }
    }

    /// Siguiente opción del ciclo del menú.
    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|option| *option == self)
            .unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    /// Resolución lógica del framebuffer para una pantalla dada.
    ///
    /// Mantiene el aspecto de la pantalla y achica lo justo para entrar en el
    /// tope; una pantalla que ya entra queda intacta (nunca se agranda). Nunca
    /// baja del mínimo que soporta el HUD.
    pub fn resolution(self, display: (u32, u32)) -> (u32, u32) {
        let display = (display.0.max(1), display.1.max(1));
        let Some(cap) = self.cap() else {
            return display;
        };
        if display.0 <= cap.0 && display.1 <= cap.1 {
            return display;
        }
        let scale = (cap.0 as f64 / display.0 as f64).min(cap.1 as f64 / display.1 as f64);
        let width = ((display.0 as f64 * scale).round() as u32).max(MIN_RENDER_SCALE.0);
        let height = ((display.1 as f64 * scale).round() as u32).max(MIN_RENDER_SCALE.1);
        (width.min(display.0), height.min(display.1))
    }
}

/// Piso del escalado interno: por debajo el HUD no entra.
pub const MIN_RENDER_SCALE: (u32, u32) = (640, 360);

/// Vuelca los dueños efectivos (pantalla y audio) sobre el espejo que guarda el
/// mundo.
///
/// `DisplayConfig` (`display.json`) manda sobre pantalla completa y resolución,
/// y `AudioConfig` (`audio.cfg`) sobre sonido y música. `GameSettings` conserva
/// esos campos sólo para que un `world.json` viejo siga cargando: esto los deja
/// iguales a los dueños para que nunca queden en desacuerdo.
pub fn sync_world_settings(
    settings: &mut GameSettings,
    display: &DisplayConfig,
    audio: &AudioConfig,
) {
    settings.fullscreen = display.fullscreen;
    settings.resolution_width = display.width;
    settings.resolution_height = display.height;
    settings.sound_enabled = !audio.muted(AudioBus::Master);
    settings.music_enabled = !audio.muted(AudioBus::Music);
}

/// Dirección inversa: lo que el usuario edita en la pantalla de Ajustes del
/// mundo se aplica a los dueños efectivos.
///
/// Devuelve qué cambió en cada uno para que el bucle aplique y guarde sólo lo
/// necesario. La resolución se acota a lo que la ventana soporta (640x360 a
/// 3840x2160), igual que `DisplayConfig::from_settings`.
pub fn apply_world_settings(
    settings: &GameSettings,
    display: &mut DisplayConfig,
    audio: &mut AudioConfig,
) -> (bool, bool) {
    let display_before = *display;
    display.fullscreen = settings.fullscreen;
    display.width = settings.resolution_width.clamp(640, 3840);
    display.height = settings.resolution_height.clamp(360, 2160);
    let display_changed = *display != display_before;
    let audio_before = audio.clone();
    audio.set_muted(AudioBus::Master, !settings.sound_enabled);
    audio.set_muted(AudioBus::Music, !settings.music_enabled);
    (display_changed, *audio != audio_before)
}

/// Modo, resolución y preferencias de la app que no viven en el mundo.
///
/// El modelo del juego (`rb_data::GameSettings`) guarda lo que afecta a la
/// partida; las preferencias de la aplicación (pantalla y entrenador dinámico
/// del rival) se persisten acá, en `saves/display.json`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayConfig {
    pub fullscreen: bool,
    pub width: u32,
    pub height: u32,
    /// Escalado interno: el framebuffer se dibuja a [`RenderScale::resolution`]
    /// y la ventana lo escala a `width` x `height`.
    pub render_scale: RenderScale,
    /// Fondo animado de fútbol en los menús.
    pub menu_animation: bool,
    /// Entrenador dinámico del rival por modo de juego.
    pub coach: CoachSettings,
    /// Relato en pantalla: interruptor, subtítulos y volumen.
    pub commentary: CommentarySettings,
    /// Equipaciones y árbitro: camisetas fijadas a mano y modo del árbitro.
    pub kits: KitPreferences,
    /// Asistencia por tipo de acción y calibración de los sticks.
    pub assist: AssistSettings,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        // El juego está pensado para jugarse a pantalla completa: en la
        // primera ejecución arranca así, con 720p como resolución de render
        // segura. F11 lo devuelve a ventana.
        Self {
            fullscreen: true,
            width: 1280,
            height: 720,
            render_scale: RenderScale::default(),
            menu_animation: true,
            coach: CoachSettings::default(),
            commentary: CommentarySettings::default(),
            kits: KitPreferences::default(),
            assist: AssistSettings::default(),
        }
    }
}

impl DisplayConfig {
    /// Ruta del archivo de configuración dentro del directorio de guardado.
    pub fn path(dir: &Path) -> PathBuf {
        dir.join(DISPLAY_FILE)
    }

    /// Lee la configuración guardada; `None` si no existe o está rota.
    pub fn load(dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(Self::path(dir)).ok()?;
        let json = json::parse(&text).ok()?;
        Self::from_json(&json)
    }

    /// Persiste la configuración (crea el directorio si hace falta).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(Self::path(dir), self.to_json().to_string_pretty())
    }

    pub fn to_json(self) -> Json {
        Json::Obj(vec![
            ("fullscreen".into(), Json::Bool(self.fullscreen)),
            ("width".into(), Json::Num(self.width as f64)),
            ("height".into(), Json::Num(self.height as f64)),
            ("render_scale".into(), Json::Str(self.render_scale.key().into())),
            ("menu_animation".into(), Json::Bool(self.menu_animation)),
            ("coach".into(), self.coach.to_json()),
            ("commentary".into(), self.commentary.to_json()),
            ("kits".into(), self.kits.to_json()),
            ("assist".into(), self.assist.to_json()),
        ])
    }

    pub fn from_json(json: &Json) -> Option<Self> {
        let fullscreen = json.get("fullscreen")?.as_bool()?;
        let width = json.get("width")?.as_f64()? as u32;
        let height = json.get("height")?.as_f64()? as u32;
        // Config vieja sin la opción: se dibuja a la resolución de la pantalla.
        let render_scale = json
            .get("render_scale")
            .and_then(Json::as_str)
            .and_then(RenderScale::from_key)
            .unwrap_or_default();
        let coach = json
            .get("coach")
            .map(CoachSettings::from_json)
            .unwrap_or_default();
        // Config vieja sin la opción: el fondo animado queda prendido.
        let menu_animation = json
            .get("menu_animation")
            .and_then(Json::as_bool)
            .unwrap_or(true);
        let commentary = json
            .get("commentary")
            .map(CommentarySettings::from_json)
            .unwrap_or_default();
        let kits = json
            .get("kits")
            .map(KitPreferences::from_json)
            .unwrap_or_default();
        // Config vieja sin asistencia: se usan los valores por defecto.
        let assist = json
            .get("assist")
            .and_then(AssistSettings::from_json)
            .unwrap_or_default();
        if !is_valid_resolution(width, height) {
            return None;
        }
        Some(Self {
            fullscreen,
            width,
            height,
            render_scale,
            menu_animation,
            coach,
            commentary,
            kits,
            assist,
        })
    }

    /// Configuración inicial a partir de los ajustes del mundo, respetando el
    /// tamaño de ventana que ya usaba el juego.
    ///
    /// En el juego manda [`apply_world_settings`] (los dueños son
    /// `DisplayConfig`/`AudioConfig`); esto queda como conversión directa para
    /// los tests.
    #[cfg(test)]
    pub fn from_settings(settings: &GameSettings) -> Self {
        Self {
            fullscreen: settings.fullscreen,
            width: settings.resolution_width.clamp(640, 3840),
            height: settings.resolution_height.clamp(360, 2160),
            render_scale: RenderScale::default(),
            menu_animation: true,
            coach: CoachSettings::default(),
            commentary: CommentarySettings::default(),
            kits: KitPreferences::default(),
            assist: AssistSettings::default(),
        }
    }

    /// Aplica el modo y la resolución a la ventana abierta.
    pub fn apply(&self, window: &mut Window) {
        if self.fullscreen {
            window.set_fullscreen(true);
        } else {
            window.set_fullscreen(false);
            window.set_client_size(self.width, self.height);
        }
    }

    /// Resolución lógica del framebuffer: la pantalla escalada según
    /// [`RenderScale`].
    pub fn render_size(&self) -> (u32, u32) {
        self.render_scale.resolution((self.width, self.height))
    }

    /// Etiqueta para el HUD: `1280x720 · ventana` o `... · pantalla completa`.
    pub fn label(&self, native: (u32, u32)) -> String {
        format!(
            "{} · {}",
            resolution_label((self.width, self.height), native),
            if self.fullscreen {
                "pantalla completa"
            } else {
                "ventana"
            }
        )
    }
}

/// Entrada del menú de pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayOption {
    /// Alterna ventana / pantalla completa.
    Fullscreen,
    /// Prende/apaga el fondo animado de fútbol del menú.
    MenuAnimation,
    /// Resolución lógica de render.
    Resolution(u32, u32),
    /// Escalado interno de render (el cuadro se dibuja más chico y se estira).
    RenderScale,
    /// Prende/apaga el relato del partido.
    CommentaryEnabled,
    /// Prende/apaga la voz del relato (muestra el motor efectivo).
    CommentaryVoice,
    /// Prende/apaga los subtítulos del relato.
    CommentarySubtitles,
    /// Volumen del relato (cicla 0 → 100%).
    CommentaryVolume,
    /// Volumen de un bus de audio (cicla 0 → 100% de a 10%).
    BusVolume(AudioBus),
    /// Mute de un bus de audio.
    BusMute(AudioBus),
    /// Nivel de asistencia de una acción humana.
    AssistLevel(AssistAction),
    /// Zona muerta radial de los sticks.
    StickDeadzone,
    /// Sensibilidad (ganancia) de los sticks.
    StickSensitivity,
}

/// Menú de pantalla: lista de opciones y cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayMenu {
    pub options: Vec<DisplayOption>,
    pub cursor: usize,
    pub native: (u32, u32),
}

impl DisplayMenu {
    /// Arma el menú con las resoluciones del monitor y la configuración actual.
    pub fn new(config: &DisplayConfig, monitor: &[(u32, u32)], native: (u32, u32)) -> Self {
        let mut options = vec![
            DisplayOption::Fullscreen,
            DisplayOption::MenuAnimation,
            DisplayOption::CommentaryEnabled,
            DisplayOption::CommentaryVoice,
            DisplayOption::CommentarySubtitles,
            DisplayOption::CommentaryVolume,
        ];
        // Volumen y mute de cada bus. El bus de voz no va acá: lo manejan las
        // opciones del relato de arriba (volumen y prendido/apagado de voz).
        options.extend(
            AudioBus::ALL
                .iter()
                .copied()
                .filter(|bus| *bus != AudioBus::Voice)
                .flat_map(|bus| [DisplayOption::BusVolume(bus), DisplayOption::BusMute(bus)]),
        );
        // Asistencia del jugador: nivel por acción y calibración de los sticks.
        options.extend(
            AssistAction::ALL
                .iter()
                .copied()
                .map(DisplayOption::AssistLevel),
        );
        options.push(DisplayOption::StickDeadzone);
        options.push(DisplayOption::StickSensitivity);
        options.extend(
            resolution_options(monitor, native)
                .into_iter()
                .map(|(width, height)| DisplayOption::Resolution(width, height)),
        );
        options.push(DisplayOption::RenderScale);
        let cursor = options
            .iter()
            .position(|option| *option == DisplayOption::Resolution(config.width, config.height))
            .unwrap_or(0);
        Self {
            options,
            cursor,
            native,
        }
    }

    pub fn current(&self) -> Option<DisplayOption> {
        self.options.get(self.cursor).copied()
    }

    /// Texto de una opción; la resolución activa se marca con `*`.
    pub fn label(&self, index: usize, config: &DisplayConfig, audio: &AudioConfig) -> String {
        self.label_with_voice(index, config, audio, None)
    }

    /// Como [`DisplayMenu::label`], pero la opción de voz muestra además el
    /// motor TTS efectivo (Piper/SAPI/sin voz) cuando se conoce.
    pub fn label_with_voice(
        &self,
        index: usize,
        config: &DisplayConfig,
        audio: &AudioConfig,
        voice: Option<&VoiceStatus>,
    ) -> String {
        match self.options.get(index) {
            Some(DisplayOption::Fullscreen) => format!(
                "Pantalla completa: {}",
                if config.fullscreen { "sí" } else { "no" }
            ),
            Some(DisplayOption::MenuAnimation) => format!(
                "Fondo animado del menú: {}",
                if config.menu_animation { "sí" } else { "no" }
            ),
            Some(DisplayOption::Resolution(width, height)) => {
                let active = *width == config.width && *height == config.height;
                format!(
                    "{}{}",
                    if active { "* " } else { "  " },
                    resolution_label((*width, *height), self.native)
                )
            }
            Some(DisplayOption::RenderScale) => {
                let (width, height) = config.render_size();
                format!(
                    "Escalado de render: {} · {width}x{height}",
                    config.render_scale.label()
                )
            }
            Some(DisplayOption::CommentaryEnabled) => format!(
                "Relato: {}",
                if config.commentary.enabled {
                    "sí"
                } else {
                    "no"
                }
            ),
            Some(DisplayOption::CommentaryVoice) => {
                let state = if config.commentary.voice { "sí" } else { "no" };
                match voice {
                    Some(status) if config.commentary.voice => {
                        format!("Voz del relato: {state} · {}", status.label())
                    }
                    _ => format!("Voz del relato: {state}"),
                }
            }
            Some(DisplayOption::CommentarySubtitles) => format!(
                "Subtítulos del relato: {}",
                if config.commentary.subtitles {
                    "sí"
                } else {
                    "no"
                }
            ),
            Some(DisplayOption::CommentaryVolume) => {
                format!(
                    "Volumen del relato: {}%",
                    config.commentary.volume_percent()
                )
            }
            Some(DisplayOption::BusVolume(bus)) => format!(
                "Volumen {}: {}%",
                bus.label(),
                (audio.volume(*bus) * 100.0).round() as i32
            ),
            Some(DisplayOption::BusMute(bus)) => format!(
                "Silenciar {}: {}",
                bus.label(),
                if audio.muted(*bus) { "sí" } else { "no" }
            ),
            Some(DisplayOption::AssistLevel(action)) => format!(
                "{}: {}",
                action.label(),
                config.assist.level(*action).label()
            ),
            Some(DisplayOption::StickDeadzone) => format!(
                "Zona muerta del stick: {}%",
                (config.assist.stick_deadzone * 100.0).round() as i32
            ),
            Some(DisplayOption::StickSensitivity) => format!(
                "Sensibilidad del stick: {}%",
                (config.assist.stick_sensitivity * 100.0).round() as i32
            ),
            None => String::new(),
        }
    }

    /// Mueve el cursor con vuelta.
    pub fn step(&mut self, direction: isize) {
        if self.options.is_empty() {
            return;
        }
        let len = self.options.len() as isize;
        self.cursor = (self.cursor as isize + direction).rem_euclid(len) as usize;
    }

    /// Aplica la opción del cursor sobre `config` y devuelve si cambió algo.
    ///
    /// Elegir una resolución también deja la pantalla completa activa: es el
    /// uso normal del juego (PES se juega a pantalla completa).
    pub fn activate(&mut self, config: &mut DisplayConfig, audio: &mut AudioConfig) -> bool {
        let before = *config;
        let audio_before = audio.clone();
        match self.current() {
            Some(DisplayOption::Fullscreen) => config.fullscreen = !config.fullscreen,
            Some(DisplayOption::MenuAnimation) => {
                config.menu_animation = !config.menu_animation
            }
            Some(DisplayOption::Resolution(width, height)) => {
                config.width = width;
                config.height = height;
                config.fullscreen = true;
            }
            Some(DisplayOption::RenderScale) => {
                config.render_scale = config.render_scale.next();
            }
            Some(DisplayOption::CommentaryEnabled) => {
                config.commentary = config.commentary.toggled_enabled()
            }
            Some(DisplayOption::CommentaryVoice) => {
                config.commentary = config.commentary.toggled_voice()
            }
            Some(DisplayOption::CommentarySubtitles) => {
                config.commentary = config.commentary.toggled_subtitles()
            }
            Some(DisplayOption::CommentaryVolume) => {
                config.commentary = config.commentary.cycled_volume()
            }
            Some(DisplayOption::BusVolume(bus)) => {
                // Ciclo de 10%: 0.7 → 0.8 → ... → 1.0 → 0.0.
                let step = (audio.volume(bus) * 10.0).round() as i32;
                audio.set_volume(bus, ((step + 1) % 11) as f32 / 10.0);
            }
            Some(DisplayOption::BusMute(bus)) => audio.set_muted(bus, !audio.muted(bus)),
            Some(DisplayOption::AssistLevel(action)) => {
                config.assist.cycle_level(action)
            }
            Some(DisplayOption::StickDeadzone) => {
                // Ciclo 0% → 5% → ... → 50% → 0%.
                let step = (config.assist.stick_deadzone * 20.0).round() as i32;
                config.assist.stick_deadzone = ((step + 1) % 11) as f32 / 20.0;
            }
            Some(DisplayOption::StickSensitivity) => {
                // Ciclo 50% → 60% → ... → 200% → 50%.
                let step =
                    ((config.assist.stick_sensitivity * 10.0).round() as i32 - 5).rem_euclid(16);
                config.assist.stick_sensitivity = (5 + (step + 1) % 16) as f32 / 10.0;
            }
            None => {}
        }
        *config != before || *audio != audio_before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball_display_test_{name}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn default_is_fullscreen_720p() {
        let config = DisplayConfig::default();
        assert!(config.fullscreen);
        assert_eq!((config.width, config.height), (1280, 720));
    }

    #[test]
    fn json_roundtrip_and_persistence() {
        let config = DisplayConfig {
            fullscreen: false,
            width: 1920,
            height: 1080,
            render_scale: RenderScale::P720,
            menu_animation: false,
            coach: CoachSettings {
                friendly: true,
                competition: false,
                career: true,
            },
            commentary: CommentarySettings {
                enabled: false,
                subtitles: true,
                voice: false,
                volume: 0.4,
            },
            kits: KitPreferences {
                home_field: Some(rb_ui::Rgb::new(1, 2, 3)),
                referee_mode: crate::kit_setup::RefereeMode::Manual,
                ..KitPreferences::default()
            },
            assist: AssistSettings {
                pass: rb_sim::AssistLevel::Manual,
                through_pass: rb_sim::AssistLevel::Automatico,
                stick_deadzone: 0.15,
                stick_sensitivity: 1.3,
                ..AssistSettings::default()
            },
        };
        assert_eq!(DisplayConfig::from_json(&config.to_json()), Some(config));

        let dir = temp_dir("roundtrip");
        assert_eq!(DisplayConfig::load(&dir), None);
        config.save(&dir).unwrap();
        assert_eq!(DisplayConfig::load(&dir), Some(config));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn coach_settings_persist_with_the_app_config() {
        let dir = temp_dir("coach");
        let mut config = DisplayConfig::default();
        assert!(!config.coach.friendly, "el amistoso arranca opcional");
        assert!(config.coach.competition && config.coach.career);
        config.coach.toggle(rb_ui::CoachMode::Friendly);
        config.save(&dir).unwrap();
        let loaded = DisplayConfig::load(&dir).unwrap();
        assert_eq!(loaded.coach, config.coach);
        assert!(loaded.coach.friendly);
        let _ = std::fs::remove_dir_all(&dir);

        // Una config vieja sin la sección del entrenador usa los valores por
        // defecto en vez de descartarse.
        let legacy = Json::Obj(vec![
            ("fullscreen".into(), Json::Bool(false)),
            ("width".into(), Json::Num(1280.0)),
            ("height".into(), Json::Num(720.0)),
        ]);
        let parsed = DisplayConfig::from_json(&legacy).unwrap();
        assert_eq!(parsed.coach, CoachSettings::default());
        assert_eq!(parsed.commentary, CommentarySettings::default());
        assert_eq!(parsed.assist, AssistSettings::default());
        assert!(parsed.menu_animation, "una config vieja deja el fondo animado");
    }

    #[test]
    fn assist_options_cycle_and_persist() {
        let mut config = DisplayConfig::default();
        let mut audio = AudioConfig::default();
        let mut menu = DisplayMenu::new(&config, &[(1920, 1080)], (1920, 1080));
        let index = |menu: &DisplayMenu, option: DisplayOption| {
            menu.options.iter().position(|item| *item == option).unwrap()
        };

        // Nivel por acción: Semi → Automático → Manual → Semi.
        menu.cursor = index(&menu, DisplayOption::AssistLevel(AssistAction::Pass));
        assert!(menu.activate(&mut config, &mut audio));
        assert_eq!(config.assist.pass, rb_sim::AssistLevel::Automatico);
        assert!(menu
            .label(menu.cursor, &config, &audio)
            .contains("Automático"));
        assert!(menu.activate(&mut config, &mut audio));
        assert_eq!(config.assist.pass, rb_sim::AssistLevel::Manual);
        assert!(menu.activate(&mut config, &mut audio));
        assert_eq!(config.assist.pass, rb_sim::AssistLevel::Semi);

        // Zona muerta: 0% → 5% → ... → 50% → 0%.
        menu.cursor = index(&menu, DisplayOption::StickDeadzone);
        assert!(menu.activate(&mut config, &mut audio));
        assert!((config.assist.stick_deadzone - 0.05).abs() < 1e-6);
        config.assist.stick_deadzone = 0.5;
        assert!(menu.activate(&mut config, &mut audio));
        assert_eq!(config.assist.stick_deadzone, 0.0);

        // Sensibilidad: 100% → 110% → ... → 200% → 50%.
        menu.cursor = index(&menu, DisplayOption::StickSensitivity);
        assert!(menu.activate(&mut config, &mut audio));
        assert!((config.assist.stick_sensitivity - 1.1).abs() < 1e-6);
        config.assist.stick_sensitivity = 2.0;
        assert!(menu.activate(&mut config, &mut audio));
        assert!((config.assist.stick_sensitivity - 0.5).abs() < 1e-6);

        // Persiste junto al resto de la configuración de pantalla.
        let dir = temp_dir("assist");
        config.save(&dir).unwrap();
        assert_eq!(DisplayConfig::load(&dir), Some(config));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn menu_animation_option_persists_and_toggles() {
        let mut config = DisplayConfig::default();
        assert!(config.menu_animation, "el fondo animado viene prendido");
        let mut audio = AudioConfig::default();
        let mut menu = DisplayMenu::new(&config, &[(1920, 1080)], (1920, 1080));
        menu.cursor = menu
            .options
            .iter()
            .position(|option| *option == DisplayOption::MenuAnimation)
            .expect("la opción está en Ajustes");
        assert!(menu.label(menu.cursor, &config, &audio).contains("sí"));
        assert!(menu.activate(&mut config, &mut audio));
        assert!(!config.menu_animation);
        assert!(menu.label(menu.cursor, &config, &audio).contains("no"));

        let dir = temp_dir("menu_animation");
        config.save(&dir).unwrap();
        assert_eq!(DisplayConfig::load(&dir), Some(config));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_saved_resolutions() {
        let json = Json::Obj(vec![
            ("fullscreen".into(), Json::Bool(true)),
            ("width".into(), Json::Num(10.0)),
            ("height".into(), Json::Num(10.0)),
        ]);
        assert_eq!(DisplayConfig::from_json(&json), None);
        // Faltan campos: también se descarta.
        assert_eq!(DisplayConfig::from_json(&Json::obj()), None);
    }

    #[test]
    fn from_settings_uses_world_values() {
        let settings = GameSettings {
            fullscreen: true,
            resolution_width: 1600,
            resolution_height: 900,
            ..GameSettings::default()
        };
        let config = DisplayConfig::from_settings(&settings);
        assert_eq!(
            config,
            DisplayConfig {
                fullscreen: true,
                width: 1600,
                height: 900,
                render_scale: RenderScale::default(),
                menu_animation: true,
                coach: CoachSettings::default(),
                commentary: CommentarySettings::default(),
                kits: KitPreferences::default(),
                assist: AssistSettings::default(),
            }
        );
    }

    #[test]
    fn world_settings_mirror_the_owners_in_both_directions() {
        use rb_data::jsonable::Jsonable;

        let mut display = DisplayConfig::default();
        let mut audio = AudioConfig::default();
        let mut settings = GameSettings::default();
        // Los dueños mandan: el espejo del mundo se actualiza.
        display.fullscreen = true;
        display.width = 1920;
        display.height = 1080;
        audio.set_muted(AudioBus::Master, true);
        audio.set_muted(AudioBus::Music, true);
        sync_world_settings(&mut settings, &display, &audio);
        assert!(settings.fullscreen);
        assert_eq!(
            (settings.resolution_width, settings.resolution_height),
            (1920, 1080)
        );
        assert!(!settings.sound_enabled);
        assert!(!settings.music_enabled);
        // Y al revés: editar el mundo cambia a los dueños.
        settings.fullscreen = false;
        settings.resolution_width = 1600;
        settings.resolution_height = 900;
        settings.sound_enabled = true;
        settings.music_enabled = false;
        let (display_changed, audio_changed) =
            apply_world_settings(&settings, &mut display, &mut audio);
        assert!(display_changed && audio_changed);
        assert!(!display.fullscreen);
        assert_eq!((display.width, display.height), (1600, 900));
        assert!(!audio.muted(AudioBus::Master));
        assert!(audio.muted(AudioBus::Music));
        // Tras guardar y recargar el mundo, el espejo sigue de acuerdo.
        let saved = rb_core::json::parse(&settings.to_json().to_string_compact()).unwrap();
        let mut reloaded = GameSettings::from_json(&saved).unwrap();
        sync_world_settings(&mut reloaded, &display, &audio);
        assert_eq!(reloaded, settings);
    }

    #[test]
    fn commentary_options_are_edited_from_the_overlay_menu() {
        let mut config = DisplayConfig::default();
        let mut audio = AudioConfig::default();
        let mut menu = DisplayMenu::new(&config, &[(1920, 1080)], (1920, 1080));
        let index = |menu: &DisplayMenu, option: DisplayOption| {
            menu.options.iter().position(|item| *item == option).unwrap()
        };

        menu.cursor = index(&menu, DisplayOption::CommentaryEnabled);
        assert!(menu.activate(&mut config, &mut audio));
        assert!(!config.commentary.enabled);
        assert!(menu.label(menu.cursor, &config, &audio).contains("no"));

        menu.cursor = index(&menu, DisplayOption::CommentaryVoice);
        assert!(menu.activate(&mut config, &mut audio));
        assert!(!config.commentary.voice);
        assert!(menu.label(menu.cursor, &config, &audio).contains("no"));

        menu.cursor = index(&menu, DisplayOption::CommentarySubtitles);
        assert!(menu.activate(&mut config, &mut audio));
        assert!(!config.commentary.subtitles);

        menu.cursor = index(&menu, DisplayOption::CommentaryVolume);
        let before = config.commentary.volume;
        assert!(menu.activate(&mut config, &mut audio));
        assert!(config.commentary.volume > before);
        // Después del máximo vuelve al mínimo.
        config.commentary.volume = 1.0;
        assert!(menu.activate(&mut config, &mut audio));
        assert_eq!(config.commentary.volume, 0.0);
    }

    #[test]
    fn voice_option_shows_the_effective_tts_engine() {
        use rb_audio::VoiceBackend;

        let config = DisplayConfig::default();
        let audio = AudioConfig::default();
        let menu = DisplayMenu::new(&config, &[(1920, 1080)], (1920, 1080));
        let index = menu
            .options
            .iter()
            .position(|option| *option == DisplayOption::CommentaryVoice)
            .unwrap();

        // Sin estado de voz se muestra sólo el interruptor.
        assert_eq!(menu.label(index, &config, &audio), "Voz del relato: sí");

        // Con el estado del motor se ve cuál voz va a sonar.
        let piper = VoiceStatus {
            backend: VoiceBackend::Piper,
            enabled: true,
        };
        assert_eq!(
            menu.label_with_voice(index, &config, &audio, Some(&piper)),
            "Voz del relato: sí · Piper (neuronal)"
        );
        let text = VoiceStatus {
            backend: VoiceBackend::TextOnly,
            enabled: true,
        };
        assert!(menu
            .label_with_voice(index, &config, &audio, Some(&text))
            .contains("sin voz"));

        // Apagada no promete motor.
        let off = DisplayConfig {
            commentary: CommentarySettings {
                voice: false,
                ..config.commentary
            },
            ..config
        };
        assert_eq!(
            menu.label_with_voice(index, &off, &audio, Some(&piper)),
            "Voz del relato: no"
        );
    }

    #[test]
    fn menu_lists_fullscreen_then_resolutions_with_current_marked() {
        let config = DisplayConfig {
            fullscreen: true,
            width: 1280,
            height: 720,
            ..DisplayConfig::default()
        };
        let menu = DisplayMenu::new(&config, &[(1920, 1080), (1280, 720)], (1920, 1080));
        let audio = AudioConfig::default();
        assert_eq!(menu.options[0], DisplayOption::Fullscreen);
        assert_eq!(menu.current(), Some(DisplayOption::Resolution(1280, 720)));
        assert_eq!(
            menu.label(menu.cursor, &config, &audio),
            "* 1280x720 (HD)"
        );
        let native_index = menu
            .options
            .iter()
            .position(|option| *option == DisplayOption::Resolution(1920, 1080))
            .unwrap();
        assert_eq!(
            menu.label(native_index, &config, &audio),
            "  1920x1080 (nativa)"
        );
    }

    #[test]
    fn menu_activate_toggles_fullscreen_and_picks_resolution() {
        let mut config = DisplayConfig {
            fullscreen: true,
            width: 1280,
            height: 720,
            ..DisplayConfig::default()
        };
        let mut audio = AudioConfig::default();
        let mut menu = DisplayMenu::new(&config, &[(1920, 1080)], (1920, 1080));
        menu.cursor = 0;
        assert!(menu.activate(&mut config, &mut audio));
        assert!(!config.fullscreen);

        let index = menu
            .options
            .iter()
            .position(|option| *option == DisplayOption::Resolution(1920, 1080))
            .unwrap();
        menu.cursor = index;
        assert!(menu.activate(&mut config, &mut audio));
        assert_eq!((config.width, config.height), (1920, 1080));
        assert!(config.fullscreen, "elegir resolución vuelve a pantalla completa");
        assert!(
            !menu.activate(&mut config, &mut audio),
            "repetir la misma opción no cambia nada"
        );
    }

    #[test]
    fn audio_bus_options_edit_each_bus() {
        let mut config = DisplayConfig::default();
        let mut audio = AudioConfig::default();
        let mut menu = DisplayMenu::new(&config, &[(1920, 1080)], (1920, 1080));
        let index = |menu: &DisplayMenu, option: DisplayOption| {
            menu.options.iter().position(|item| *item == option).unwrap()
        };

        // Todos los buses menos la voz (la maneja el relato) están en el menú.
        for bus in AudioBus::ALL
            .iter()
            .copied()
            .filter(|bus| *bus != AudioBus::Voice)
        {
            assert!(menu.options.contains(&DisplayOption::BusVolume(bus)));
            assert!(menu.options.contains(&DisplayOption::BusMute(bus)));
        }
        assert!(!menu
            .options
            .iter()
            .any(|option| matches!(option, DisplayOption::BusVolume(AudioBus::Voice) | DisplayOption::BusMute(AudioBus::Voice))));

        // El volumen de la música arranca al máximo y cicla de a 10% con vuelta.
        menu.cursor = index(&menu, DisplayOption::BusVolume(AudioBus::Music));
        let label = menu.label(menu.cursor, &config, &audio);
        assert!(label.contains("Música") && label.contains("100%"), "{label}");
        assert!(menu.activate(&mut config, &mut audio));
        assert_eq!(audio.volume(AudioBus::Music), 0.0);
        assert!(menu
            .label(menu.cursor, &config, &audio)
            .contains("0%"));

        // El mute es independiente por bus.
        menu.cursor = index(&menu, DisplayOption::BusMute(AudioBus::Crowd));
        assert!(menu.activate(&mut config, &mut audio));
        assert!(audio.muted(AudioBus::Crowd));
        assert!(!audio.muted(AudioBus::Music));
        assert!(menu.activate(&mut config, &mut audio));
        assert!(!audio.muted(AudioBus::Crowd));
    }

    #[test]
    fn menu_step_wraps() {
        let config = DisplayConfig::default();
        let mut menu = DisplayMenu::new(&config, &[(1920, 1080)], (1920, 1080));
        menu.cursor = 0;
        menu.step(-1);
        assert_eq!(menu.cursor, menu.options.len() - 1);
        menu.step(1);
        assert_eq!(menu.cursor, 0);
    }

    /// El escalado interno es lo que hace que 1080p cueste como 720p: el
    /// framebuffer se achica, la ventana sigue a la resolución de pantalla y
    /// el presentador lo estira.
    #[test]
    fn render_scale_caps_the_internal_resolution() {
        // Nativo es 1:1.
        assert_eq!(RenderScale::Native.resolution((1920, 1080)), (1920, 1080));
        // 720p sobre 1080p: 1280x720 exactos.
        assert_eq!(RenderScale::P720.resolution((1920, 1080)), (1280, 720));
        // 900p sobre 1080p: entra por el alto.
        assert_eq!(RenderScale::P900.resolution((1920, 1080)), (1600, 900));
        // Se conserva el aspecto de la pantalla, no el del tope.
        let (width, height) = RenderScale::P720.resolution((1366, 768));
        let aspect = width as f64 / height as f64;
        assert!(
            (aspect - 1366.0 / 768.0).abs() < 0.02,
            "aspecto deformado: {width}x{height}"
        );
        // Nunca agranda una pantalla que ya entra.
        assert_eq!(RenderScale::P1080.resolution((1280, 720)), (1280, 720));
        // Un tope chico no baja del mínimo del HUD.
        let (width, height) = RenderScale::P720.resolution((8000, 4320));
        assert!(width >= 640 && height >= 360, "{width}x{height}");
        // El ciclo recorre todas las opciones y vuelve.
        let mut seen = Vec::new();
        let mut option = RenderScale::Native;
        for _ in 0..RenderScale::ALL.len() {
            assert!(!seen.contains(&option), "opción repetida: {option:?}");
            seen.push(option);
            option = option.next();
        }
        assert_eq!(option, RenderScale::Native);
        // La configuración expone la resolución interna efectiva.
        let config = DisplayConfig {
            width: 1920,
            height: 1080,
            render_scale: RenderScale::P720,
            ..DisplayConfig::default()
        };
        assert_eq!(config.render_size(), (1280, 720));
        // El menú cicla la opción y la etiqueta muestra el tamaño efectivo.
        let mut config = DisplayConfig {
            width: 1920,
            height: 1080,
            ..DisplayConfig::default()
        };
        let mut audio = AudioConfig::default();
        let mut menu = DisplayMenu::new(&config, &[(1920, 1080)], (1920, 1080));
        let index = menu
            .options
            .iter()
            .position(|option| *option == DisplayOption::RenderScale)
            .expect("la opción está en el menú");
        menu.cursor = index;
        assert!(menu.activate(&mut config, &mut audio));
        assert_eq!(config.render_scale, RenderScale::P720);
        let label = menu.label(menu.cursor, &config, &audio);
        assert!(label.contains("720p") && label.contains("1280x720"), "{label}");
        // Una config vieja sin la clave queda en nativo.
        let legacy = Json::Obj(vec![
            ("fullscreen".into(), Json::Bool(false)),
            ("width".into(), Json::Num(1920.0)),
            ("height".into(), Json::Num(1080.0)),
        ]);
        assert_eq!(
            DisplayConfig::from_json(&legacy).unwrap().render_scale,
            RenderScale::Native
        );
    }
}
