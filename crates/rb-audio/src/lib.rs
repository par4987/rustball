//! Audio sintetizado del juego, sin crates externos.
//!
//! Contrato público:
//! - [`AudioEngine`]: abre el dispositivo, reproduce efectos, ambiente
//!   reactivo, ambiente climático y música de menú.
//! - [`Sound`]: catálogo de efectos.
//! - [`CrowdMood`]: intensidad de la tribuna (tranquilo / ataque / gol).
//! - [`CrowdReaction`]: abucheo, ovación o murmullo sobre el humor existente.
//! - [`AmbienceKind`]: lluvia, viento suave o tormenta para el clima.
//! - [`StadiumEvent`]: capa semántica de eventos del partido (gol, remate,
//!   atajada, falta, offside, córner, penal, tarjeta, añadido, final) que
//!   dispara los sonidos y la reacción correctos, con silbato final corto o
//!   largo según el resultado.
//! - [`Commentary`] y [`CommentaryLine`]: relato del partido como cola de
//!   líneas de texto con timestamp (la app las muestra en el HUD).
//! - [`LinePack`], [`LinePool`], [`ContextKey`] y [`ExtendedEvent`]: contenido
//!   de relato incrustado desde `contenido/relatos/`, tipado y validado; el
//!   relato extendido de jugadas que [`StadiumEvent`] no representa.
//! - [`VoiceEngine`], [`VoiceBackend`], [`VoiceCache`] y [`VoiceQueue`]: voz
//!   sintetizada del relato (Piper TTS neuronal local, SAPI de Windows o
//!   texto) con caché por frase, cola por prioridad, prefijo dinámico y
//!   síntesis asíncrona en un hilo aparte para no congelar el juego.
//! - [`VoicePrewarm`] y [`PrewarmStats`]: pre-calentamiento de la caché de voz
//!   durante la previa (apellidos de los titulares, clubes y conectores de alta
//!   frecuencia) con contadores medibles de aciertos y fallos.
//! - [`NarrativeContext`] y [`NarrativeEngine`]: relato inteligente que comenta
//!   el contexto del partido (posesión, pases, dureza, ritmo, momentum, torneo)
//!   además de los hechos puntuales.
//! - [`Scoreline`]: marcador; tensiona la mezcla cuando el local va perdiendo.
//! - [`MatchMoment`] y [`MatchResult`]: marcador más reloj; la presión del
//!   final de un partido ajustado suma tensión y expectativa a la tribuna.
//! - [`Chant`] y [`StandVoice`]: cantos de tribuna con variación por equipo y
//!   momento (incluye el himno armónico).
//! - [`ChantBook`]: repertorio editable de cantos por tribuna.
//! - [`AudioBus`]: volumen y mute independientes por bus (efectos, tribuna,
//!   canto, clima, música, voz).
//! - [`AudioEngine::set_crowd_scale`] y [`crowd_scale_for_capacity`]: escala de
//!   hinchada (0..1) que modula presencia, capas y dinámica de tribuna y cantos
//!   según cuánto llene el estadio.
//! - [`AudioEngine::set_crowd_tension`]: índice de tensión del público (0..1)
//!   que realza el murmullo y baja el canto, integrado al ducking y al
//!   limitador (sin clipping).
//! - [`FoleySound`], [`PitchCondition`] y [`render_foley`]: foley reactivo al
//!   clima (barridas, pases rasos y piques sobre césped seco o húmedo) y el
//!   impacto metálico resonante del balón en el poste o travesaño.
//! - [`MenuTrack`]: pistas de música de menú (principal, tranquila, tensa y
//!   triunfal) que rotan sin cortar el loop.
//! - [`Playlist`] y [`PlaylistKind`]: playlists de menú e highlight con cues y
//!   fundidos entre pistas (crossfade sin cortes).
//! - [`AudioConfig`]: volúmenes y mutes por bus, persistidos a archivo.
//! - [`render_sound`], [`render_crowd_loop_for`], [`render_ambience_loop`],
//!   [`render_chant_loop`], [`render_menu_music`] y
//!   [`render_menu_music_track`]: síntesis pura y determinista, testeable sin
//!   dispositivo.
//!
//! La mezcla es dinámica: el ambiente se agacha (ducking) mientras suenan los
//! efectos de juego y reacciona al marcador, así nunca tapa lo importante. La
//! voz del relato tiene su propio bus: agacha el ambiente para ser inteligible
//! y a su vez se agacha bajo los efectos para no taparlos.
//!
//! En Windows el backend usa Win32 `waveOut` (winmm) por FFI directa con triple
//! buffering; en otras plataformas el motor sigue funcionando pero sin salida.

mod backend;
mod commentary;
mod crowd;
mod lines;
mod mixer;
mod narrative;
mod numbers;
mod playlist;
mod settings;
mod stadium;
mod synth;
mod voice;
mod wav;

pub use commentary::{
    Commentary, CommentaryLine, COMMENTARY_HISTORY, COMMENTARY_QUEUE_CAPACITY,
    COMMENTARY_READING_CHARS_PER_SECOND, COMMENTARY_VARIANTS, COMMENTARY_VISIBLE_GAP,
    COMMENTARY_VISIBLE_MAX, COMMENTARY_VISIBLE_MIN,
};
pub use crowd::{
    clamp_crowd_scale, clamp_crowd_tension, crowd_scale_for_capacity, DEFAULT_CROWD_SCALE,
    REFERENCE_STADIUM_CAPACITY,
};
pub use lines::{
    context_variants, event_variants, event_variants_for, extended_phrase, extended_variants, pack,
    placeholders, render, validate, ContextKey, ExtendedEvent, LineCast, LinePack, LinePool,
    CONTEXT_VARIANTS_MIN, EVENT_VARIANTS_MAX, EVENT_VARIANTS_MIN, EXTENDED_VARIANTS_MIN,
    KNOWN_PLACEHOLDERS,
};
pub use narrative::{
    MatchOutcome, NarrativeCategory, NarrativeContext, NarrativeEngine, TeamNarrative, TeamStyle,
    TournamentNarrative, BOREDOM_MAX_SHOTS, BOREDOM_MIN_MINUTE, LOW_TEMPO, NARRATIVE_HISTORY,
    NARRATIVE_MAX_LINES, NARRATIVE_SEED, PASS_ACCURACY_HIGH, PASS_ACCURACY_LOW, PASS_MIN_ATTEMPTS,
    PASS_MIN_ATTEMPTS_PER_SIDE, POSSESSION_DOMINANCE, POSSESSION_MIN_MINUTE, POSSESSION_SWING,
    ROUGH_CARDS, ROUGH_FOULS, ROUGH_FOULS_PER_MINUTE, STYLE_MIN_MINUTE,
};
pub use numbers::{
    counted, number_to_words, ordinal_to_words, percent_from_fraction, percent_number_to_words,
    percent_to_words, scoreline_to_words, SPOKEN_PERCENT_MAX,
};
pub use playlist::{
    fade_in, fade_out, Cue, Playlist, PlaylistKind, PlaylistPlayer, MAX_OVERLAPPING_CUES,
};
pub use settings::{
    AudioConfig, AUDIO_SETTINGS_HEADER, DEFAULT_COMMENTARY_SPEED, DEFAULT_MASTER_VOLUME,
    MAX_COMMENTARY_SPEED, MIN_COMMENTARY_SPEED,
};
pub use stadium::{
    Chant, ChantBook, MatchMoment, MatchResult, Scoreline, Side, StadiumEvent, StandVoice,
};
pub use synth::{
    render_ambience_loop, render_chant_loop, render_crowd_loop, render_crowd_loop_for,
    render_foley, render_menu_music, render_menu_music_track, FoleySound, MenuTrack,
    PitchCondition, AMBIENCE_LOOP_SECONDS, CHANT_LOOP_SECONDS, CROWD_LOOP_SECONDS,
    MENU_MUSIC_LOOP_SECONDS,
};
#[cfg(windows)]
pub use voice::SapiTts;
pub use voice::{
    choose_backend, line_priority, model_sample_rate, normalize_text, parse_model_sample_rate,
    pick_model, speed_pcm, surname, PiperTts, PrerecordedVoice, PrewarmStats, Prosody, SilentTts,
    TtsPreference, TtsProvider, VoiceBackend, VoiceCache, VoiceClip, VoiceEngine, VoicePrewarm,
    VoiceQueue, VoiceRequest, FREQUENT_CALLS, PIPER_DEFAULT_SAMPLE_RATE, VOICE_CACHE_CAPACITY,
    VOICE_EXPIRY_GRACE, VOICE_MAX_FAILURES, VOICE_PREWARM_CAPACITY, VOICE_PRIORITY_NORMAL,
    VOICE_PRIORITY_PREWARM, VOICE_QUEUE_CAPACITY, VOICE_READY_CAPACITY, VOICE_SEGMENT_GAP_SECONDS,
};
pub use wav::{decode_wav, encode_wav, pcm16le_to_f32, resample_linear, DecodedWav};

use std::path::Path;

use backend::Backend;
use mixer::Mixer;

/// Frecuencia de muestreo del motor (mono, PCM 16-bit).
pub const SAMPLE_RATE: u32 = 44_100;

/// Humor de la tribuna: define la intensidad del ambiente.
///
/// El mezclador tiene una capa de ambiente por humor y crossfadea entre ellas
/// con rampas cortas, así que cambiar de humor nunca hace click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrowdMood {
    /// Estadio tranquilo, casi sin cánticos.
    Calm,
    /// Ataque: la hinchada se despierta.
    Attack,
    /// Gol: el pico de emoción.
    Goal,
}

impl CrowdMood {
    /// Cantidad de humores (y de capas de ambiente en el mezclador).
    pub const COUNT: usize = 3;

    /// Todos los humores, de menor a mayor intensidad.
    pub const ALL: [CrowdMood; CrowdMood::COUNT] =
        [CrowdMood::Calm, CrowdMood::Attack, CrowdMood::Goal];

    /// Intensidad normalizada del humor, en [0, 1].
    pub fn intensity(self) -> f32 {
        match self {
            CrowdMood::Calm => 0.0,
            CrowdMood::Attack => 0.5,
            CrowdMood::Goal => 1.0,
        }
    }

    /// Nivel de cada capa de tribuna para este humor.
    ///
    /// La energía crece con la emoción (tranquilo < ataque < gol) sin que la
    /// suma de capas sature.
    pub fn levels(self) -> [f32; CrowdMood::COUNT] {
        match self {
            CrowdMood::Calm => [0.85, 0.0, 0.0],
            CrowdMood::Attack => [0.15, 0.9, 0.0],
            CrowdMood::Goal => [0.05, 0.3, 1.0],
        }
    }

    /// Humor más cercano a una intensidad en [0, 1].
    pub fn from_intensity(intensity: f32) -> Self {
        let intensity = intensity.clamp(0.0, 1.0);
        if intensity < 0.25 {
            CrowdMood::Calm
        } else if intensity < 0.75 {
            CrowdMood::Attack
        } else {
            CrowdMood::Goal
        }
    }
}

/// Ambiente climático sintetizado.
///
/// Se elige desde [`AudioEngine::set_weather_ambience`]. Como rb-audio no
/// depende de rb-core, el mapeo desde `Weather` lo hace quien llama:
/// `Clear` -> `None`, `Rain` -> [`AmbienceKind::Rain`] y `Snow` ->
/// [`AmbienceKind::Wind`] (viento suave). [`AmbienceKind::Storm`] está
/// disponible para quien quiera una tormenta con truenos (por ejemplo un
/// clima extremo propio).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AmbienceKind {
    /// Lluvia: ruido filtrado con gotas y ráfagas.
    Rain,
    /// Viento suave, compañía de la nieve.
    Wind,
    /// Tormenta: lluvia intensa, ráfagas y truenos.
    Storm,
}

impl AmbienceKind {
    /// Cantidad de ambientes disponibles.
    pub const COUNT: usize = 3;

    /// Todos los ambientes.
    pub const ALL: [AmbienceKind; AmbienceKind::COUNT] =
        [AmbienceKind::Rain, AmbienceKind::Wind, AmbienceKind::Storm];

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            AmbienceKind::Rain => "Lluvia",
            AmbienceKind::Wind => "Viento",
            AmbienceKind::Storm => "Tormenta",
        }
    }
}

/// Bus de mezcla con volumen y mute independientes.
///
/// El bus maestro es equivalente a [`AudioEngine::set_volume`] /
/// [`AudioEngine::set_muted`]; el resto permite bajar o silenciar una capa
/// (música, tribuna, canto, clima o efectos) sin tocar las demás. Sirve para
/// opciones de sonido del menú y para pruebas de mezcla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioBus {
    /// Volumen maestro de la mezcla.
    Master,
    /// Efectos de juego y de UI (one-shots).
    Effects,
    /// Ambiente de tribuna.
    Crowd,
    /// Cantos de tribuna.
    Chant,
    /// Ambiente climático.
    Ambience,
    /// Música de menú.
    Music,
    /// Voz sintetizada del relato.
    Voice,
}

impl AudioBus {
    /// Cantidad de buses.
    pub const COUNT: usize = 7;

    /// Todos los buses.
    pub const ALL: [AudioBus; AudioBus::COUNT] = [
        AudioBus::Master,
        AudioBus::Effects,
        AudioBus::Crowd,
        AudioBus::Chant,
        AudioBus::Ambience,
        AudioBus::Music,
        AudioBus::Voice,
    ];

    /// Índice estable del bus.
    pub fn index(self) -> usize {
        match self {
            AudioBus::Master => 0,
            AudioBus::Effects => 1,
            AudioBus::Crowd => 2,
            AudioBus::Chant => 3,
            AudioBus::Ambience => 4,
            AudioBus::Music => 5,
            AudioBus::Voice => 6,
        }
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            AudioBus::Master => "Maestro",
            AudioBus::Effects => "Efectos",
            AudioBus::Crowd => "Tribuna",
            AudioBus::Chant => "Cantos",
            AudioBus::Ambience => "Clima",
            AudioBus::Music => "Música",
            AudioBus::Voice => "Voz",
        }
    }

    /// Clave estable para archivos de configuración (no cambia con el idioma).
    pub fn key(self) -> &'static str {
        match self {
            AudioBus::Master => "master",
            AudioBus::Effects => "effects",
            AudioBus::Crowd => "crowd",
            AudioBus::Chant => "chant",
            AudioBus::Ambience => "ambience",
            AudioBus::Music => "music",
            AudioBus::Voice => "voice",
        }
    }
}

/// Efectos de sonido del juego.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sound {
    UiMove,
    UiSelect,
    /// Confirmación de menú (campanita ascendente).
    MenuConfirm,
    Whistle,
    FinalWhistle,
    /// Silbato final corto: cierre con resultado adverso o incierto.
    FinalWhistleShort,
    Kick,
    Goal,
    /// Bocina de gol (corneta de estadio).
    GoalHorn,
    Save,
    /// Palo o travesaño.
    Woodwork,
    Card,
    /// Tarjeta roja.
    RedCard,
    /// Silbato de penal: dos ráfagas, la segunda sostenida.
    PenaltyWhistle,
    Offside,
    Substitution,
    /// Abucheo de tribuna (gol en contra o jugada peligrosa del rival).
    CrowdBoo,
    /// Ovación de tribuna (gol propio).
    CrowdCheer,
    /// Murmullo expectante (antes de un penal).
    CrowdMurmur,
    /// Remate: expectación de la tribuna y golpe de la pelota.
    Shot,
    /// "Oh" colectivo de la tribuna (atajada o remate que se va afuera).
    CrowdOh,
    /// Falta: silbato del árbitro y protesta (silbidos y abucheo).
    Foul,
    /// Tiro libre: silbato corto y murmullo expectante de la tribuna.
    FreeKick,
    /// Córner: alboroto de tribuna con palmas.
    Corner,
    /// Tensión de penal: latido doble y drone que sube.
    PenaltyTension,
    /// Tiempo añadido: anuncio del tablero entre murmullos.
    AddedTime,
    /// Aplausos de final del partido.
    Applause,
}

impl Sound {
    pub const ALL: [Sound; 27] = [
        Sound::UiMove,
        Sound::UiSelect,
        Sound::MenuConfirm,
        Sound::Whistle,
        Sound::FinalWhistle,
        Sound::FinalWhistleShort,
        Sound::Kick,
        Sound::Goal,
        Sound::GoalHorn,
        Sound::Save,
        Sound::Woodwork,
        Sound::Card,
        Sound::RedCard,
        Sound::PenaltyWhistle,
        Sound::Offside,
        Sound::Substitution,
        Sound::CrowdBoo,
        Sound::CrowdCheer,
        Sound::CrowdMurmur,
        Sound::Shot,
        Sound::CrowdOh,
        Sound::Foul,
        Sound::FreeKick,
        Sound::Corner,
        Sound::PenaltyTension,
        Sound::AddedTime,
        Sound::Applause,
    ];

    pub fn duration_seconds(self) -> f32 {
        match self {
            Sound::UiMove => 0.05,
            Sound::UiSelect => 0.12,
            Sound::MenuConfirm => 0.18,
            Sound::Whistle => 0.5,
            Sound::FinalWhistle => 1.4,
            Sound::FinalWhistleShort => 0.7,
            Sound::Kick => 0.12,
            Sound::Goal => 2.0,
            Sound::GoalHorn => 0.9,
            Sound::Save => 0.25,
            Sound::Woodwork => 0.45,
            Sound::Card => 0.3,
            Sound::RedCard => 0.5,
            Sound::PenaltyWhistle => 0.9,
            Sound::Offside => 0.7,
            Sound::Substitution => 0.55,
            Sound::CrowdBoo => 1.2,
            Sound::CrowdCheer => 1.6,
            Sound::CrowdMurmur => 1.0,
            Sound::Shot => 0.9,
            Sound::CrowdOh => 0.8,
            Sound::Foul => 1.0,
            Sound::FreeKick => 1.1,
            Sound::Corner => 1.2,
            Sound::PenaltyTension => 2.0,
            Sound::AddedTime => 1.0,
            Sound::Applause => 2.0,
        }
    }
}

/// Reacción de la tribuna a una jugada del partido.
///
/// Es una capa semántica sobre el modelo de humor existente: cada reacción
/// fija una intensidad de [`CrowdMood`] y dispara un acento sonoro. La API
/// completa es [`AudioEngine::react_crowd`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrowdReaction {
    /// Abucheo: gol en contra o jugada peligrosa del rival.
    Boo,
    /// Ovación: gol propio.
    Ovation,
    /// Murmullo expectante: antes de un penal.
    Murmur,
}

impl CrowdReaction {
    /// Cantidad de reacciones.
    pub const COUNT: usize = 3;

    /// Todas las reacciones.
    pub const ALL: [CrowdReaction; CrowdReaction::COUNT] = [
        CrowdReaction::Boo,
        CrowdReaction::Ovation,
        CrowdReaction::Murmur,
    ];

    /// Intensidad de tribuna asociada, en [0, 1].
    pub fn intensity(self) -> f32 {
        match self {
            // Indignación alta, pero por debajo del pico de un gol.
            CrowdReaction::Boo => 0.6,
            // El pico de emoción.
            CrowdReaction::Ovation => 1.0,
            // Silencio expectante: la hinchada contiene el aliento.
            CrowdReaction::Murmur => 0.2,
        }
    }

    /// Humor de tribuna equivalente (el modelo de humor ya existente).
    pub fn mood(self) -> CrowdMood {
        CrowdMood::from_intensity(self.intensity())
    }

    /// Acento sonoro que acompaña a la reacción.
    pub fn accent(self) -> Sound {
        match self {
            CrowdReaction::Boo => Sound::CrowdBoo,
            CrowdReaction::Ovation => Sound::CrowdCheer,
            CrowdReaction::Murmur => Sound::CrowdMurmur,
        }
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            CrowdReaction::Boo => "Abucheo",
            CrowdReaction::Ovation => "Ovación",
            CrowdReaction::Murmur => "Murmullo",
        }
    }
}

/// Reproductor de audio. Es tolerante a que no haya dispositivo: el juego
/// puede seguir sin audio.
pub struct AudioEngine {
    mixer: Mixer,
    backend: Option<Backend>,
    commentary: Commentary,
    narrative: NarrativeEngine,
    voice: VoiceEngine,
}

impl AudioEngine {
    /// Abre el dispositivo. Si falla, el juego debe poder seguir sin audio
    /// (por ejemplo con [`AudioEngine::silent`] o `Default`).
    pub fn new() -> Result<Self, String> {
        let backend = Backend::open(SAMPLE_RATE)?;
        Ok(Self {
            mixer: Mixer::new(SAMPLE_RATE),
            backend: Some(backend),
            commentary: Commentary::new(),
            narrative: NarrativeEngine::new(),
            voice: VoiceEngine::from_environment(SAMPLE_RATE),
        })
    }

    /// Motor sin dispositivo: mezcla internamente pero no suena.
    ///
    /// Sirve para tests, QA y para correr el juego en entornos sin audio.
    pub fn silent() -> Self {
        Self {
            mixer: Mixer::new(SAMPLE_RATE),
            backend: None,
            commentary: Commentary::new(),
            narrative: NarrativeEngine::new(),
            voice: VoiceEngine::silent(SAMPLE_RATE),
        }
    }

    /// ¿Hay dispositivo de salida abierto?
    pub fn is_available(&self) -> bool {
        self.backend.is_some()
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.mixer.set_volume(volume);
    }

    pub fn volume(&self) -> f32 {
        self.mixer.volume()
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.mixer.set_muted(muted);
    }

    pub fn is_muted(&self) -> bool {
        self.mixer.is_muted()
    }

    /// Ajusta el volumen de un bus en [0, 1].
    ///
    /// [`AudioBus::Master`] es el volumen maestro; los demás buses arrancan al
    /// máximo y se pueden bajar o mutear por separado.
    pub fn set_bus_volume(&mut self, bus: AudioBus, volume: f32) {
        self.mixer.set_bus_volume(bus, volume);
    }

    /// Volumen actual de un bus.
    pub fn bus_volume(&self, bus: AudioBus) -> f32 {
        self.mixer.bus_volume(bus)
    }

    /// Mutea o desmutea un bus.
    pub fn set_bus_muted(&mut self, bus: AudioBus, muted: bool) {
        self.mixer.set_bus_muted(bus, muted);
    }

    /// ¿El bus está muteado?
    pub fn bus_muted(&self, bus: AudioBus) -> bool {
        self.mixer.bus_muted(bus)
    }

    /// Volumen del relato en [0, 1].
    ///
    /// Es un atajo al bus de voz ([`AudioBus::Voice`]) para que la app lo
    /// exponga directo en las opciones de sonido: el relato sintetizado suena
    /// por ese bus y su volumen se guarda con el resto de la configuración.
    pub fn set_commentary_volume(&mut self, volume: f32) {
        self.set_bus_volume(AudioBus::Voice, volume);
    }

    /// Volumen actual del relato en [0, 1].
    pub fn commentary_volume(&self) -> f32 {
        self.bus_volume(AudioBus::Voice)
    }

    /// Velocidad del relato (1.0 = normal, 1.5 = 50% más rápido).
    pub fn commentary_speed(&self) -> f32 {
        self.voice.speed()
    }

    /// Ajusta la velocidad del relato (se recorta a la escala válida).
    ///
    /// Es el mismo valor que persiste [`AudioConfig::commentary_speed`]: la voz
    /// se acelera remuestreando el PCM, así que vale para cualquier motor TTS.
    pub fn set_commentary_speed(&mut self, speed: f32) {
        self.voice.set_speed(speed);
    }

    /// Configuración persistible de todos los buses (volumen y mute).
    ///
    /// Es el estado que conviene guardar en las opciones de sonido; ver
    /// [`AudioConfig`].
    pub fn config(&self) -> AudioConfig {
        let mut config = AudioConfig::new();
        for bus in AudioBus::ALL {
            config.set_volume(bus, self.mixer.bus_volume(bus));
            config.set_muted(bus, self.mixer.bus_muted(bus));
        }
        config.set_commentary_speed(self.voice.speed());
        config
    }

    /// Aplica una configuración a todos los buses.
    pub fn apply_config(&mut self, config: &AudioConfig) {
        for bus in AudioBus::ALL {
            self.mixer.set_bus_volume(bus, config.volume(bus));
            self.mixer.set_bus_muted(bus, config.muted(bus));
        }
        self.voice.set_speed(config.commentary_speed());
    }

    /// Guarda la configuración actual de buses en `path`.
    pub fn save_config(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        self.config().save(path)
    }

    /// Carga una configuración de `path` y la aplica.
    pub fn load_config(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let config = AudioConfig::load(path)?;
        self.apply_config(&config);
        Ok(())
    }

    /// Dispara un efecto (no bloqueante).
    pub fn play(&mut self, sound: Sound) {
        self.mixer.play(sound);
    }

    /// Arranca el ambiente de tribuna en loop.
    pub fn start_crowd(&mut self) {
        self.mixer.start_crowd();
    }

    /// Detiene el ambiente de tribuna (con una rampa corta).
    pub fn stop_crowd(&mut self) {
        self.mixer.stop_crowd();
    }

    /// Ajusta el humor de la tribuna; el cambio se mezcla con una rampa suave.
    pub fn set_crowd_mood(&mut self, mood: CrowdMood) {
        self.mixer.set_crowd_mood(mood);
    }

    /// Ajusta la intensidad del ambiente en [0, 1] (se recorta fuera de rango).
    ///
    /// Es la versión continua de [`AudioEngine::set_crowd_mood`]: 0 es
    /// tranquilo, 0.5 ataque y 1 gol, con interpolación entre medio.
    pub fn set_crowd_intensity(&mut self, intensity: f32) {
        self.mixer.set_crowd_intensity(intensity);
    }

    /// Intensidad de tribuna pedida actualmente, en [0, 1].
    pub fn crowd_intensity(&self) -> f32 {
        self.mixer.crowd_intensity()
    }

    /// Ajusta la escala de hinchada en [0, 1] (se recorta fuera de rango).
    ///
    /// Modula el ambiente de tribuna y los cantos: a mayor escala, más
    /// presencia, más capas y más dinámica; a menor escala, un estadio más
    /// íntimo. El default es [`DEFAULT_CROWD_SCALE`] (cancha llena), que deja la
    /// mezcla exactamente igual que antes. Para derivarla de la capacidad del
    /// estadio: [`crowd_scale_for_capacity`].
    pub fn set_crowd_scale(&mut self, scale: f32) {
        self.mixer.set_crowd_scale(scale);
    }

    /// Escala de hinchada pedida actualmente, en [0, 1].
    pub fn crowd_scale(&self) -> f32 {
        self.mixer.crowd_scale()
    }

    /// Ajusta el índice de tensión del público en [0, 1] (se recorta fuera de
    /// rango).
    ///
    /// Modula el murmullo de la tribuna (más tensión = más volumen y más
    /// agudeza, o sea expectativa contenida) y baja el canto: la hinchada tensa
    /// canta menos. Se suma a la tensión que ya aporta el marcador; en 0 la
    /// mezcla queda exactamente como antes. La integración con ducking y
    /// limitador es la misma que la del resto del ambiente, así que no clipea.
    pub fn set_crowd_tension(&mut self, tension: f32) {
        self.mixer.set_crowd_tension(tension);
    }

    /// Tensión pedida del público, en [0, 1].
    pub fn crowd_tension(&self) -> f32 {
        self.mixer.crowd_tension()
    }

    /// Índice de tensión de la tribuna (el mayor entre marcador y pedida).
    pub fn tension_index(&self) -> f32 {
        self.mixer.tension_index()
    }

    /// Dispara una reacción de tribuna (abucheo, ovación o murmullo).
    ///
    /// Reutiliza el modelo de humor existente: fija la intensidad de
    /// [`CrowdMood`] que corresponde a la reacción y suma su acento sonoro.
    /// Para que el ambiente se escuche, la tribuna debe estar arrancada con
    /// [`AudioEngine::start_crowd`].
    pub fn react_crowd(&mut self, reaction: CrowdReaction) {
        self.mixer.set_crowd_intensity(reaction.intensity());
        self.mixer.play(reaction.accent());
    }

    /// Dispara un evento del partido: suenan sus efectos y la tribuna queda en
    /// la intensidad que corresponde a la jugada.
    ///
    /// Es la forma completa de [`AudioEngine::react_crowd`]: el mapeo desde los
    /// eventos del motor de partido a [`StadiumEvent`] lo hace quien llama.
    pub fn play_event(&mut self, event: StadiumEvent) {
        // El marcador decide el silbato final (largo si gana el local).
        let scoreline = self.mixer.scoreline();
        for sound in event.sounds_for(scoreline) {
            self.mixer.play(*sound);
        }
        self.mixer
            .set_crowd_intensity(event.intensity_for(scoreline));
    }

    /// Dispara un evento del partido y encola su relato.
    ///
    /// Es [`AudioEngine::play_event`] más una línea de [`Commentary`]: suena la
    /// jugada y el texto queda agendado para que la app lo muestre cuando
    /// [`AudioEngine::next_commentary`] lo entregue. `clock_seconds` es el reloj
    /// del partido; el marcador que aparece en la frase es el actual
    /// ([`AudioEngine::set_scoreline`]).
    pub fn call_event(
        &mut self,
        event: StadiumEvent,
        clock_seconds: f32,
    ) -> Option<CommentaryLine> {
        self.play_event(event);
        self.commentary
            .on_event(event, clock_seconds, self.mixer.scoreline())
    }

    /// Cambia los nombres de los equipos que usa el relato.
    pub fn set_commentary_teams(&mut self, home: impl Into<String>, away: impl Into<String>) {
        self.commentary.set_teams(home, away);
    }

    /// Prende o apaga el relato.
    pub fn set_commentary_enabled(&mut self, enabled: bool) {
        self.commentary.set_enabled(enabled);
    }

    /// ¿El relato está prendido?
    pub fn is_commentary_enabled(&self) -> bool {
        self.commentary.is_enabled()
    }

    /// Próxima línea de relato cuyo timestamp ya pasó, si hay alguna.
    ///
    /// Si la voz está prendida, la línea también se encola para decirla (ver
    /// [`AudioEngine::speak_line`]).
    pub fn next_commentary(&mut self, now: f32) -> Option<CommentaryLine> {
        // La voz comparte el reloj del texto: lo que llegó tarde se descarta.
        self.voice.set_clock(now);
        let line = self.commentary.next_due(now)?;
        self.voice.enqueue_line(&line);
        Some(line)
    }

    /// Encola una línea del relato para que se diga con voz sintetizada.
    ///
    /// El motor se elige según el entorno (Piper, SAPI o texto; ver
    /// [`VoiceEngine`]). Devuelve `false` si la voz está apagada o la línea no
    /// tiene texto.
    pub fn speak_line(&mut self, line: &CommentaryLine) -> bool {
        self.voice.enqueue_line(line)
    }

    /// Encola un texto suelto para la voz, con prioridad normal.
    pub fn speak_text(&mut self, text: impl Into<String>) -> bool {
        self.voice.enqueue_text(text, VOICE_PRIORITY_NORMAL)
    }

    /// Encola la previa de la voz: apellidos, clubes y conectores de alta
    /// frecuencia quedan sintetizados en caché antes de que empiece el partido.
    ///
    /// Devuelve cuántas frases nuevas se encolaron. El avance se consulta con
    /// [`AudioEngine::voice_prewarm_stats`] (aciertos y fallos de caché).
    pub fn prewarm_voice(&mut self, plan: &VoicePrewarm) -> usize {
        self.voice.prewarm(plan)
    }

    /// Contadores del pre-calentamiento de la voz.
    pub fn voice_prewarm_stats(&self) -> PrewarmStats {
        self.voice.prewarm_stats()
    }

    /// Motor de voz del relato.
    pub fn voice(&self) -> &VoiceEngine {
        &self.voice
    }

    /// Motor de voz del relato, mutable (para configurarlo).
    pub fn voice_mut(&mut self) -> &mut VoiceEngine {
        &mut self.voice
    }

    /// Prende o apaga la voz (apagada, el relato sigue como texto).
    pub fn set_voice_enabled(&mut self, enabled: bool) {
        self.voice.set_enabled(enabled);
    }

    /// ¿La voz está prendida?
    pub fn is_voice_enabled(&self) -> bool {
        self.voice.is_enabled()
    }

    /// Motor de voz elegido (Piper, SAPI o texto).
    pub fn voice_backend(&self) -> VoiceBackend {
        self.voice.backend()
    }

    /// Prefijo dinámico (equipo/jugador) para las líneas que se encolan solas.
    pub fn set_voice_prefix(&mut self, prefix: impl Into<String>) {
        self.voice.set_prefix(prefix);
    }

    /// Quita el prefijo dinámico de la voz.
    pub fn clear_voice_prefix(&mut self) {
        self.voice.clear_prefix();
    }

    /// Relato (cola de líneas con timestamp).
    pub fn commentary(&self) -> &Commentary {
        &self.commentary
    }

    /// Relato mutable, para drenar varias líneas o encolar eventos a mano.
    pub fn commentary_mut(&mut self) -> &mut Commentary {
        &mut self.commentary
    }

    /// Observa el contexto del partido y encola el relato generado.
    ///
    /// Es el punto de entrada del motor de relato con contexto:
    /// [`NarrativeEngine::observe`] decide qué contar (posesión, estilo, pases,
    /// dureza, aburrimiento, momentum, torneo...) además de los eventos del
    /// contexto, y las líneas quedan en la cola de [`Commentary`] para que la
    /// app las muestre con [`AudioEngine::next_commentary`]. También actualiza
    /// los nombres de los equipos del relato con los del contexto.
    ///
    /// No dispara sonidos: la app decide si además llama a
    /// [`AudioEngine::call_event`] con los eventos del partido.
    pub fn observe_narrative(&mut self, context: &NarrativeContext) -> Vec<CommentaryLine> {
        if !context.home.name.is_empty() && !context.away.name.is_empty() {
            self.commentary
                .set_teams(context.home.name.clone(), context.away.name.clone());
        }
        let lines = self.narrative.observe(context);
        for line in &lines {
            self.commentary.push_line(line.clone());
        }
        lines
    }

    /// Motor de relato con contexto.
    pub fn narrative(&self) -> &NarrativeEngine {
        &self.narrative
    }

    /// Motor de relato con contexto, mutable (para configurarlo).
    pub fn narrative_mut(&mut self) -> &mut NarrativeEngine {
        &mut self.narrative
    }

    /// Actualiza el marcador: la mezcla reacciona con más tensión cuanto más
    /// va perdiendo el local (ver [`Scoreline::tension`]).
    pub fn set_scoreline(&mut self, scoreline: Scoreline) {
        self.mixer.set_scoreline(scoreline);
    }

    /// Marcador actual.
    pub fn scoreline(&self) -> Scoreline {
        self.mixer.scoreline()
    }

    /// Actualiza el momento del partido (marcador y reloj).
    ///
    /// Con el reloj en cero la mezcla depende solo del marcador, como siempre;
    /// con el reloj andando, el final de un partido ajustado suma tensión y
    /// expectativa a la tribuna (ver [`MatchMoment`]).
    pub fn set_match_moment(&mut self, moment: MatchMoment) {
        self.mixer.set_match_moment(moment);
    }

    /// Momento del partido actual.
    pub fn match_moment(&self) -> MatchMoment {
        self.mixer.match_moment()
    }

    /// Atajo a [`AudioEngine::set_match_moment`] con reloj en segundos.
    pub fn set_match_clock(&mut self, elapsed: f32, total: f32) {
        self.mixer
            .set_match_moment(MatchMoment::new(self.mixer.scoreline(), elapsed, total));
    }

    /// Tensión actual de la tribuna en [0, 1].
    ///
    /// Rampa suave hacia [`Scoreline::tension`]: no salta de golpe al cambiar
    /// el marcador.
    pub fn tension(&self) -> f32 {
        self.mixer.tension()
    }

    /// Prende o apaga un canto de tribuna en loop.
    ///
    /// El patrón rota sus frases ronda a ronda y se re-sintetiza con el humor,
    /// el equipo y la tensión del momento, así que no se vuelve monótono. Es
    /// una capa aparte del ambiente de [`AudioEngine::start_crowd`]: se puede
    /// usar sola o mezclada con él.
    pub fn set_stand_chant(&mut self, chant: Option<Chant>) {
        self.mixer.set_stand_chant(chant);
    }

    /// Canto pedido actualmente.
    pub fn stand_chant(&self) -> Option<Chant> {
        self.mixer.stand_chant()
    }

    /// Elige la voz de tribuna (equipo) que tiñe los cantos.
    pub fn set_stand_voice(&mut self, voice: StandVoice) {
        self.mixer.set_stand_voice(voice);
    }

    /// Voz de tribuna actual.
    pub fn stand_voice(&self) -> StandVoice {
        self.mixer.stand_voice()
    }

    /// Prende o apaga la rotación automática de cantos.
    ///
    /// Con la rotación prendida el canto de fondo cambia de patrón en cada
    /// vuelta del loop (y arranca con el que corresponde al momento), así que
    /// la tribuna no se vuelve monótona. Pedir
    /// [`AudioEngine::set_stand_chant`] con `None` la apaga.
    pub fn set_auto_chant(&mut self, auto: bool) {
        self.mixer.set_auto_chant(auto);
    }

    /// ¿La rotación automática de cantos está prendida?
    pub fn is_auto_chant(&self) -> bool {
        self.mixer.is_auto_chant()
    }

    /// Reemplaza el repertorio editable de cantos por tribuna.
    pub fn set_chant_book(&mut self, book: ChantBook) {
        self.mixer.set_chant_book(book);
    }

    /// Repertorio de cantos actual.
    pub fn chant_book(&self) -> &ChantBook {
        self.mixer.chant_book()
    }

    /// Ajusta el ambiente climático con fundidos suaves.
    ///
    /// - `None`: apaga el ambiente.
    /// - `Some(AmbienceKind::Rain)`: lluvia (para `Weather::Rain`).
    /// - `Some(AmbienceKind::Wind)`: viento suave (para `Weather::Snow`).
    ///
    /// Cambiar de un ambiente a otro hace un fundido de salida y otro de
    /// entrada en vez de cortar en seco, así que nunca hace click. Como
    /// rb-audio no depende de rb-core, el mapeo desde `Weather` lo hace quien
    /// llama: `Clear` -> `None`, `Rain` -> `Rain`, `Snow` -> `Wind`.
    pub fn set_weather_ambience(&mut self, kind: Option<AmbienceKind>) {
        self.mixer.set_weather_ambience(kind);
        // El clima activo también tiñe el foley: lluvia y tormenta mojan el
        // césped; despejado y viento lo dejan seco.
        self.mixer
            .set_pitch_condition(PitchCondition::from_ambience(kind));
    }

    /// Ambiente climático pedido actualmente.
    pub fn weather_ambience(&self) -> Option<AmbienceKind> {
        self.mixer.weather_ambience()
    }

    /// Elige la condición del césped que tiñe el foley (seco / húmedo).
    ///
    /// Normalmente la fija el clima activo al llamar a
    /// [`AudioEngine::set_weather_ambience`]; este setter permite forzarla (por
    /// ejemplo, cancha mojada sin lluvia sonando).
    pub fn set_pitch_condition(&mut self, condition: PitchCondition) {
        self.mixer.set_pitch_condition(condition);
    }

    /// Condición del césped activa.
    pub fn pitch_condition(&self) -> PitchCondition {
        self.mixer.pitch_condition()
    }

    /// Dispara un golpe de foley (barrida, pase raso, pique o impacto en el
    /// poste) sintetizado con la condición del césped activa.
    pub fn play_foley(&mut self, foley: FoleySound) {
        self.mixer.play_foley(foley);
    }

    /// Arranca la música de menú en loop (con fundido de entrada).
    pub fn start_menu_music(&mut self) {
        self.mixer.start_menu_music();
    }

    /// Detiene la música de menú (con fundido de salida).
    pub fn stop_menu_music(&mut self) {
        self.mixer.stop_menu_music();
    }

    /// ¿La música de menú está pedida (aunque esté terminando el fundido)?
    pub fn is_menu_music_playing(&self) -> bool {
        self.mixer.is_menu_music_playing()
    }

    /// Arranca la música de menú con una pista.
    pub fn start_menu_music_track(&mut self, track: MenuTrack) {
        self.mixer.start_menu_music_track(track);
    }

    /// Pide otra pista de menú: entra en la costura del loop, sin cortar.
    pub fn set_menu_music_track(&mut self, track: MenuTrack) {
        self.mixer.set_menu_music_track(track);
    }

    /// Pista de menú pedida.
    pub fn menu_music_track(&self) -> MenuTrack {
        self.mixer.menu_music_track()
    }

    /// Arranca una playlist (menú o highlight) con fundido de entrada.
    pub fn start_playlist(&mut self, kind: PlaylistKind) {
        self.mixer.start_playlist(kind);
    }

    /// Arranca una playlist armada a mano (reemplaza la que sonaba).
    pub fn set_playlist(&mut self, playlist: Playlist) {
        self.mixer.set_playlist(playlist);
    }

    /// Detiene la playlist con fundido de salida.
    pub fn stop_playlist(&mut self) {
        self.mixer.stop_playlist();
    }

    /// Tipo de playlist sonando (aunque esté terminando el fundido).
    pub fn playlist_kind(&self) -> Option<PlaylistKind> {
        self.mixer.playlist_kind()
    }

    /// ¿La playlist está pedida?
    pub fn is_playlist_playing(&self) -> bool {
        self.mixer.is_playlist_playing()
    }

    /// ¿Queda algo sonando o por sonar?
    pub fn is_active(&self) -> bool {
        self.mixer.is_active()
    }

    /// Bombea buffers pendientes; llamar una vez por frame.
    pub fn update(&mut self) {
        self.pump_voice();
        match &mut self.backend {
            Some(backend) => backend.pump(&mut self.mixer),
            None => {
                // Sin dispositivo igualmente se avanza el mezclador: los
                // one-shots terminan y el ambiente no se acumula.
                let mut scratch = [0i16; backend::BLOCK_FRAMES];
                self.mixer.mix_into(&mut scratch);
            }
        }
    }

    /// Pasa el próximo clip de voz al mezclador si terminó el anterior.
    fn pump_voice(&mut self) {
        if !self.voice.is_enabled() {
            return;
        }
        // En asíncrono esto recoge lo sintetizado y encola el próximo pedido
        // sin bloquear; en sincrónico no hace nada.
        self.voice.poll();
        if self.mixer.speech_pending() {
            return;
        }
        if let Some(clip) = self.voice.next_clip() {
            self.mixer.play_speech(clip.samples);
        }
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new().unwrap_or_else(|_| {
            let mut engine = Self::silent();
            engine.set_muted(true);
            engine
        })
    }
}

impl std::fmt::Debug for AudioEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioEngine")
            .field("volume", &self.volume())
            .field("muted", &self.is_muted())
            .field("device", &self.is_available())
            .finish()
    }
}

/// Genera muestras mono en [-1, 1] para un efecto, de forma determinista.
pub fn render_sound(sound: Sound, sample_rate: u32) -> Vec<f32> {
    synth::render_sound(sound, sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zero_crossings(samples: &[f32]) -> usize {
        samples
            .windows(2)
            .filter(|pair| (pair[0] >= 0.0) != (pair[1] >= 0.0))
            .count()
    }

    #[test]
    fn every_sound_renders_non_empty() {
        for sound in Sound::ALL {
            let samples = render_sound(sound, SAMPLE_RATE);
            assert!(!samples.is_empty(), "{sound:?} no generó muestras");
        }
    }

    #[test]
    fn samples_stay_in_range() {
        for sound in Sound::ALL {
            for sample in render_sound(sound, SAMPLE_RATE) {
                assert!(
                    (-1.0..=1.0).contains(&sample),
                    "{sound:?} fuera de rango: {sample}"
                );
            }
        }
    }

    #[test]
    fn rendering_is_deterministic() {
        for sound in Sound::ALL {
            assert_eq!(
                render_sound(sound, SAMPLE_RATE),
                render_sound(sound, SAMPLE_RATE),
                "{sound:?} no es determinista"
            );
        }
    }

    #[test]
    fn duration_matches_contract() {
        for sound in Sound::ALL {
            let expected = sound.duration_seconds() * SAMPLE_RATE as f32;
            let len = render_sound(sound, SAMPLE_RATE).len() as f32;
            assert!(
                (len - expected).abs() <= 1.0,
                "{sound:?}: {len} != {expected}"
            );
        }
    }

    #[test]
    fn renders_at_other_sample_rates_too() {
        for sound in Sound::ALL {
            let samples = render_sound(sound, 8_000);
            let expected = sound.duration_seconds() * 8_000.0;
            assert!(!samples.is_empty(), "{sound:?} no generó muestras a 8 kHz");
            assert!(
                (samples.len() as f32 - expected).abs() <= 1.0,
                "{sound:?} a 8 kHz: {} != {expected}",
                samples.len()
            );
        }
    }

    #[test]
    fn whistle_has_more_zero_crossings_than_kick() {
        let whistle = zero_crossings(&render_sound(Sound::Whistle, SAMPLE_RATE));
        let kick = zero_crossings(&render_sound(Sound::Kick, SAMPLE_RATE));
        assert!(
            whistle > kick * 4,
            "cruces por cero: silbato {whistle} vs golpe {kick}"
        );
    }

    #[test]
    fn final_whistle_is_longer_than_whistle() {
        let final_whistle = render_sound(Sound::FinalWhistle, SAMPLE_RATE).len();
        let whistle = render_sound(Sound::Whistle, SAMPLE_RATE).len();
        assert!(final_whistle > whistle);
        // El cierre con resultado adverso es más corto que el festejo.
        let short = render_sound(Sound::FinalWhistleShort, SAMPLE_RATE).len();
        assert!(short > whistle);
        assert!(short < final_whistle);
    }

    #[test]
    fn crowd_loop_has_expected_length() {
        let crowd = render_crowd_loop(SAMPLE_RATE);
        assert_eq!(
            crowd.len(),
            (CROWD_LOOP_SECONDS * SAMPLE_RATE as f32) as usize
        );
        assert!(crowd.iter().all(|sample| sample.abs() <= 1.0));
    }

    #[test]
    fn engine_can_be_created_or_falls_back() {
        let engine = AudioEngine::default();
        assert!((0.0..=1.0).contains(&engine.volume()));
    }

    #[test]
    fn muted_engine_accepts_commands() {
        let mut engine = AudioEngine::silent();
        engine.set_muted(true);
        assert!(engine.is_muted());
        engine.play(Sound::Whistle);
        engine.start_crowd();
        engine.update();
        engine.stop_crowd();
    }

    #[test]
    fn volume_is_clamped() {
        let mut engine = AudioEngine::silent();
        engine.set_volume(2.0);
        assert_eq!(engine.volume(), 1.0);
        engine.set_volume(-1.0);
        assert_eq!(engine.volume(), 0.0);
    }

    #[test]
    fn silent_engine_keeps_mixer_advancing() {
        let mut engine = AudioEngine::silent();
        assert!(!engine.is_available());
        engine.play(Sound::UiMove);
        assert!(engine.is_active());
        for _ in 0..16 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn crowd_mood_loops_are_periodic_and_distinct() {
        let mut loops = Vec::new();
        for mood in CrowdMood::ALL {
            let crowd = render_crowd_loop_for(mood, SAMPLE_RATE);
            assert_eq!(
                crowd.len(),
                (CROWD_LOOP_SECONDS * SAMPLE_RATE as f32) as usize,
                "{mood:?}: largo inesperado"
            );
            assert!(crowd.iter().all(|sample| sample.abs() <= 1.0));
            // La costura empalma: el último sample continúa en el primero.
            let seam = (crowd[0] - crowd[crowd.len() - 1]).abs();
            assert!(seam < 0.2, "{mood:?}: costura del loop {seam}");
            let peak = crowd.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.4, "{mood:?}: loop casi mudo (pico {peak})");
            assert_eq!(
                crowd,
                render_crowd_loop_for(mood, SAMPLE_RATE),
                "{mood:?} no es determinista"
            );
            loops.push(crowd);
        }
        for i in 0..loops.len() {
            for j in (i + 1)..loops.len() {
                assert_ne!(loops[i], loops[j], "dos humores de tribuna suenan igual");
            }
        }
    }

    #[test]
    fn crowd_mood_levels_raise_energy() {
        let energy = |mood: CrowdMood| mood.levels().iter().sum::<f32>();
        assert!(
            energy(CrowdMood::Calm) < energy(CrowdMood::Attack),
            "ataque debería sonar más que tranquilo"
        );
        assert!(
            energy(CrowdMood::Attack) < energy(CrowdMood::Goal),
            "gol debería sonar más que ataque"
        );
        assert_eq!(CrowdMood::from_intensity(0.1), CrowdMood::Calm);
        assert_eq!(CrowdMood::from_intensity(0.5), CrowdMood::Attack);
        assert_eq!(CrowdMood::from_intensity(0.9), CrowdMood::Goal);
        assert_eq!(CrowdMood::from_intensity(-1.0), CrowdMood::Calm);
        assert_eq!(CrowdMood::from_intensity(2.0), CrowdMood::Goal);
    }

    #[test]
    fn every_sound_is_distinct() {
        let rendered: Vec<Vec<f32>> = Sound::ALL
            .iter()
            .map(|sound| render_sound(*sound, SAMPLE_RATE))
            .collect();
        for i in 0..rendered.len() {
            for j in (i + 1)..rendered.len() {
                assert_ne!(
                    rendered[i],
                    rendered[j],
                    "{:?} y {:?} suenan igual",
                    Sound::ALL[i],
                    Sound::ALL[j]
                );
            }
        }
    }

    #[test]
    fn menu_music_loop_is_seamless() {
        let music = render_menu_music(SAMPLE_RATE);
        assert_eq!(
            music.len(),
            (MENU_MUSIC_LOOP_SECONDS * SAMPLE_RATE as f32) as usize
        );
        assert!(music.iter().all(|sample| sample.abs() <= 1.0));
        // Sin click en la costura: el final empalma con el comienzo.
        let seam = (music[0] - music[music.len() - 1]).abs();
        assert!(seam < 0.02, "costura de la música: {seam}");
        let peak = music.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.3, "música de menú casi muda (pico {peak})");
        assert_eq!(
            music,
            render_menu_music(SAMPLE_RATE),
            "la música no es determinista"
        );
    }

    #[test]
    fn engine_crowd_intensity_is_clamped() {
        let mut engine = AudioEngine::silent();
        engine.set_crowd_intensity(-3.0);
        assert_eq!(engine.crowd_intensity(), 0.0);
        engine.set_crowd_intensity(7.0);
        assert_eq!(engine.crowd_intensity(), 1.0);
        engine.set_crowd_mood(CrowdMood::Attack);
        assert_eq!(engine.crowd_intensity(), 0.5);
    }

    #[test]
    fn engine_crowd_scale_is_clamped_and_defaults_to_full_house() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.crowd_scale(), DEFAULT_CROWD_SCALE);
        engine.set_crowd_scale(-3.0);
        assert_eq!(engine.crowd_scale(), 0.0);
        engine.set_crowd_scale(7.0);
        assert_eq!(engine.crowd_scale(), 1.0);
        engine.set_crowd_scale(0.25);
        assert_eq!(engine.crowd_scale(), 0.25);
        // Derivada de la capacidad del estadio, recortada.
        engine.set_crowd_scale(crowd_scale_for_capacity(REFERENCE_STADIUM_CAPACITY));
        assert_eq!(engine.crowd_scale(), 1.0);
    }

    #[test]
    fn engine_accepts_crowd_moods() {
        let mut engine = AudioEngine::silent();
        engine.start_crowd();
        for mood in CrowdMood::ALL {
            engine.set_crowd_mood(mood);
            engine.update();
        }
        engine.stop_crowd();
        for _ in 0..32 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn engine_menu_music_starts_and_stops() {
        let mut engine = AudioEngine::silent();
        assert!(!engine.is_menu_music_playing());
        engine.start_menu_music();
        assert!(engine.is_menu_music_playing());
        assert!(engine.is_active());
        for _ in 0..8 {
            engine.update();
        }
        engine.stop_menu_music();
        assert!(!engine.is_menu_music_playing());
        for _ in 0..32 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn engine_weather_ambience_works_without_device() {
        let mut engine = AudioEngine::silent();
        assert!(!engine.is_available());
        assert_eq!(engine.weather_ambience(), None);
        engine.set_weather_ambience(Some(AmbienceKind::Rain));
        assert_eq!(engine.weather_ambience(), Some(AmbienceKind::Rain));
        assert!(engine.is_active());
        for _ in 0..64 {
            engine.update();
        }
        engine.set_weather_ambience(Some(AmbienceKind::Wind));
        assert_eq!(engine.weather_ambience(), Some(AmbienceKind::Wind));
        for _ in 0..128 {
            engine.update();
        }
        engine.set_weather_ambience(None);
        for _ in 0..128 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn engine_crowd_reactions_work_without_device() {
        let mut engine = AudioEngine::silent();
        engine.start_crowd();
        for reaction in CrowdReaction::ALL {
            engine.react_crowd(reaction);
            engine.update();
        }
        assert_eq!(engine.crowd_intensity(), CrowdReaction::Murmur.intensity());
        engine.stop_crowd();
        for _ in 0..128 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn crowd_reactions_are_ordered_and_distinct() {
        assert!(CrowdReaction::Ovation.intensity() > CrowdReaction::Boo.intensity());
        assert!(CrowdReaction::Boo.intensity() > CrowdReaction::Murmur.intensity());
        let moods: Vec<CrowdMood> = CrowdReaction::ALL.iter().map(|r| r.mood()).collect();
        for i in 0..moods.len() {
            for j in (i + 1)..moods.len() {
                assert_ne!(moods[i], moods[j], "dos reacciones comparten humor");
            }
        }
        let accents: Vec<Sound> = CrowdReaction::ALL.iter().map(|r| r.accent()).collect();
        for i in 0..accents.len() {
            for j in (i + 1)..accents.len() {
                assert_ne!(accents[i], accents[j], "dos reacciones comparten acento");
            }
        }
    }

    #[test]
    fn engine_plays_stadium_events() {
        let mut engine = AudioEngine::silent();
        engine.start_crowd();
        for event in StadiumEvent::ALL {
            engine.play_event(event);
            assert!(
                (engine.crowd_intensity() - event.intensity_for(engine.scoreline())).abs() < 1e-6,
                "{event:?}: la tribuna no quedó en su intensidad"
            );
            assert!(engine.is_active(), "{event:?} no encoló sonido");
            engine.update();
        }
        engine.stop_crowd();
        for _ in 0..256 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn engine_exposes_scoreline_and_chant_controls() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.scoreline(), Scoreline::DRAW);
        assert_eq!(engine.stand_voice(), StandVoice::Home);
        assert_eq!(engine.stand_chant(), None);
        engine.start_crowd();
        engine.set_stand_voice(StandVoice::Away);
        assert_eq!(engine.stand_voice(), StandVoice::Away);
        engine.set_stand_chant(Some(Chant::Whistle));
        assert_eq!(engine.stand_chant(), Some(Chant::Whistle));
        engine.set_scoreline(Scoreline::new(0, 2));
        assert_eq!(engine.scoreline(), Scoreline::new(0, 2));
        for _ in 0..256 {
            engine.update();
        }
        assert!(
            engine.tension() > Scoreline::DRAW.tension(),
            "la tensión no reaccionó al marcador"
        );
        engine.set_stand_chant(None);
        engine.stop_crowd();
        for _ in 0..256 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn ambience_kind_catalog_is_complete() {
        assert_eq!(AmbienceKind::ALL.len(), AmbienceKind::COUNT);
        let mut labels: Vec<&str> = AmbienceKind::ALL.iter().map(|k| k.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), AmbienceKind::COUNT);
        // La tormenta existe y suena distinta de la lluvia (trae truenos).
        assert_ne!(
            render_ambience_loop(AmbienceKind::Storm, SAMPLE_RATE),
            render_ambience_loop(AmbienceKind::Rain, SAMPLE_RATE)
        );
    }

    #[test]
    fn audio_bus_catalog_is_complete() {
        assert_eq!(AudioBus::ALL.len(), AudioBus::COUNT);
        let mut indices: Vec<usize> = AudioBus::ALL.iter().map(|bus| bus.index()).collect();
        indices.sort_unstable();
        indices.dedup();
        assert_eq!(indices.len(), AudioBus::COUNT);
        let mut labels: Vec<&str> = AudioBus::ALL.iter().map(|bus| bus.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), AudioBus::COUNT);
    }

    #[test]
    fn engine_delivers_commentary_cues() {
        let mut engine = AudioEngine::silent();
        engine.set_commentary_teams("Río Plate", "Boca del Sur");
        engine.set_scoreline(Scoreline::new(1, 0));
        assert!(engine.is_commentary_enabled());
        let line = engine
            .call_event(StadiumEvent::Goal { home: true }, 600.0)
            .expect("el relato está prendido");
        assert!(line.text.contains("Río Plate"), "{}", line.text);
        assert_eq!(line.scoreline, Scoreline::new(1, 0));
        assert!(engine.next_commentary(line.at - 0.01).is_none());
        assert_eq!(engine.next_commentary(line.at), Some(line));
        // El evento también disparó sus efectos.
        assert!(engine.is_active());
        for _ in 0..256 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn engine_commentary_can_be_disabled_and_drained() {
        let mut engine = AudioEngine::silent();
        engine.set_commentary_enabled(false);
        assert!(engine.call_event(StadiumEvent::Corner, 10.0).is_none());
        assert!(engine.commentary().is_empty());
        engine.set_commentary_enabled(true);
        engine
            .call_event(StadiumEvent::Foul, 12.0)
            .expect("el relato está prendido");
        engine
            .call_event(StadiumEvent::FullTime, 90.0)
            .expect("el relato está prendido");
        let mut lines = Vec::new();
        assert_eq!(engine.commentary_mut().drain_due(13.0, &mut lines), 1);
        assert_eq!(lines.len(), 1);
        assert_eq!(engine.commentary().len(), 1);
    }

    #[test]
    fn engine_observes_narrative_context() {
        let mut engine = AudioEngine::silent();
        let context = NarrativeContext::new("Río Plate", "Boca del Sur")
            .with_clock(1500.0)
            .with_fouls(8, 8)
            .with_shots(5, 5);
        let lines = engine.observe_narrative(&context);
        assert!(!lines.is_empty());
        assert!(lines
            .iter()
            .any(|line| line.category == NarrativeCategory::Roughness));
        // Las líneas quedan encoladas para el HUD, de a una por vez.
        let mut due = Vec::new();
        engine.commentary_mut().drain_due(1501.0, &mut due);
        assert_eq!(due.len(), 1, "una sola línea visible por vez");
        assert_eq!(due[0], lines[0]);
        // La segunda espera a que la primera termine en pantalla.
        assert!(engine.next_commentary(due[0].at + 0.5).is_none());
        // El relato toma los nombres del contexto.
        assert_eq!(engine.commentary().home(), "Río Plate");
        assert_eq!(engine.commentary().away(), "Boca del Sur");
        assert_eq!(engine.narrative().observations(), 1);
    }

    #[test]
    fn narrative_queue_stays_bounded() {
        let mut engine = AudioEngine::silent();
        for i in 0..(COMMENTARY_QUEUE_CAPACITY as u32 + 8) {
            let context = NarrativeContext::new("Río Plate", "Boca del Sur")
                .with_clock(600.0 + i as f32 * 10.0)
                .with_shots(5, 5)
                .with_events([StadiumEvent::Corner, StadiumEvent::Foul]);
            engine.observe_narrative(&context);
        }
        assert_eq!(engine.commentary().len(), COMMENTARY_QUEUE_CAPACITY);
    }

    #[test]
    fn engine_exposes_bus_controls() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.bus_volume(AudioBus::Music), 1.0);
        engine.set_bus_volume(AudioBus::Music, 0.25);
        assert_eq!(engine.bus_volume(AudioBus::Music), 0.25);
        assert!(!engine.bus_muted(AudioBus::Music));
        engine.set_bus_muted(AudioBus::Music, true);
        assert!(engine.bus_muted(AudioBus::Music));
        engine.set_bus_volume(AudioBus::Master, 0.3);
        assert_eq!(engine.volume(), 0.3);
        engine.set_bus_muted(AudioBus::Master, true);
        assert!(engine.is_muted());
    }

    #[test]
    fn engine_auto_chant_rotates_and_stops() {
        let mut engine = AudioEngine::silent();
        engine.start_crowd();
        engine.set_auto_chant(true);
        assert!(engine.is_auto_chant());
        assert_eq!(engine.stand_chant(), Some(Chant::Song));
        let loop_len = (CHANT_LOOP_SECONDS * SAMPLE_RATE as f32) as usize;
        let mut mixed = 0;
        while mixed < loop_len {
            engine.update();
            mixed += crate::backend::BLOCK_FRAMES;
        }
        assert_eq!(engine.stand_chant(), Some(Chant::Clap));
        engine.set_stand_chant(None);
        assert!(!engine.is_auto_chant());
        engine.stop_crowd();
        for _ in 0..512 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn engine_menu_music_tracks() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.menu_music_track(), MenuTrack::Main);
        engine.start_menu_music_track(MenuTrack::Tension);
        assert_eq!(engine.menu_music_track(), MenuTrack::Tension);
        assert!(engine.is_menu_music_playing());
        engine.set_menu_music_track(MenuTrack::Calm);
        assert_eq!(engine.menu_music_track(), MenuTrack::Calm);
        engine.stop_menu_music();
        assert!(!engine.is_menu_music_playing());
        for _ in 0..256 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    /// Proveedor TTS de prueba: registra el texto y devuelve un clip corto.
    struct TestTts {
        log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl TtsProvider for TestTts {
        fn name(&self) -> &'static str {
            "test"
        }

        fn synthesize(&mut self, text: &str, _sample_rate: u32) -> Option<Vec<f32>> {
            self.log.lock().expect("log").push(text.to_string());
            Some(vec![0.5; 64])
        }
    }

    fn engine_with_test_tts() -> (AudioEngine, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut engine = AudioEngine::silent();
        engine
            .voice_mut()
            .set_provider(VoiceBackend::Piper, Box::new(TestTts { log: log.clone() }));
        (engine, log)
    }

    #[test]
    fn engine_auto_speaks_drained_commentary() {
        let (mut engine, log) = engine_with_test_tts();
        assert_eq!(engine.voice_backend(), VoiceBackend::Piper);
        assert!(engine.is_voice_enabled());
        let line = engine
            .call_event(StadiumEvent::Goal { home: true }, 600.0)
            .expect("el relato está prendido");
        assert!(engine.next_commentary(line.at - 0.01).is_none());
        assert_eq!(engine.next_commentary(line.at), Some(line.clone()));
        assert_eq!(engine.voice().pending(), 1);
        engine.update();
        assert_eq!(engine.voice().played(), 1);
        assert_eq!(
            log.lock().expect("log").as_slice(),
            std::slice::from_ref(&line.text)
        );
        for _ in 0..256 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    /// Proveedor TTS de prueba con un clip largo: dura varios bloques.
    struct LongTts;

    impl TtsProvider for LongTts {
        fn name(&self) -> &'static str {
            "long"
        }

        fn synthesize(&mut self, _text: &str, _sample_rate: u32) -> Option<Vec<f32>> {
            Some(vec![0.5; 8_192])
        }
    }

    #[test]
    fn engine_pumps_voice_into_the_mixer_output() {
        let mut engine = AudioEngine::silent();
        engine
            .voice_mut()
            .set_provider(VoiceBackend::Piper, Box::new(LongTts));
        assert!(engine.speak_text("¡Gol!"));
        engine.update();
        assert_eq!(engine.voice().played(), 1);
        assert!(
            engine.mixer.speech_pending(),
            "la voz no llegó al mezclador"
        );

        let energy = |block: &[i16]| {
            block
                .iter()
                .map(|sample| (*sample as i64).abs())
                .sum::<i64>()
        };
        let mut audible = vec![0i16; backend::BLOCK_FRAMES];
        engine.mixer.mix_into(&mut audible);
        assert!(energy(&audible) > 0, "la voz no se mezcló en la salida");

        // Mute del bus de voz: sin otros sonidos, la salida queda muda.
        engine.set_bus_muted(AudioBus::Voice, true);
        let mut muted = vec![0i16; backend::BLOCK_FRAMES];
        engine.mixer.mix_into(&mut muted);
        assert_eq!(
            energy(&muted),
            0,
            "el mute del bus de voz no silenció el relato"
        );
    }

    #[test]
    fn engine_voice_can_be_disabled() {
        let (mut engine, _log) = engine_with_test_tts();
        engine.set_voice_enabled(false);
        assert!(!engine.is_voice_enabled());
        let line = engine
            .call_event(StadiumEvent::Corner, 10.0)
            .expect("el relato está prendido");
        assert_eq!(engine.next_commentary(line.at), Some(line));
        assert_eq!(engine.voice().pending(), 0);
        assert!(!engine.speak_text("hola"));
        engine.set_voice_enabled(true);
        assert!(engine.speak_text("hola"));
        assert_eq!(engine.voice().pending(), 1);
    }

    #[test]
    fn engine_without_tts_degrades_to_text() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.voice_backend(), VoiceBackend::TextOnly);
        assert!(!engine.voice().is_available());
        assert!(!engine.speak_text("hola"));
        let line = engine
            .call_event(StadiumEvent::Foul, 3.0)
            .expect("el relato está prendido");
        assert_eq!(engine.next_commentary(line.at), Some(line));
        engine.update();
        assert_eq!(engine.voice().pending(), 0);
        assert_eq!(engine.voice().failed(), 0);
    }

    #[test]
    fn engine_voice_prefix_is_dynamic_and_cached() {
        let (mut engine, log) = engine_with_test_tts();
        engine.set_voice_prefix("Río Plate");
        assert!(engine.speak_text("buen pase"));
        engine.clear_voice_prefix();
        assert!(engine.speak_text("buen pase"));
        for _ in 0..8 {
            engine.update();
        }
        assert_eq!(engine.voice().played(), 2);
        // La frase se sintetizó una sola vez; el prefijo, una.
        let log = log.lock().expect("log");
        assert_eq!(log.iter().filter(|text| *text == "buen pase").count(), 1);
        assert_eq!(log.iter().filter(|text| *text == "Río Plate").count(), 1);
        assert_eq!(log.len(), 2);
    }

    #[test]
    fn engine_voice_bus_volume_and_mute() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.bus_volume(AudioBus::Voice), 1.0);
        engine.set_bus_volume(AudioBus::Voice, 0.4);
        assert_eq!(engine.bus_volume(AudioBus::Voice), 0.4);
        engine.set_bus_muted(AudioBus::Voice, true);
        assert!(engine.bus_muted(AudioBus::Voice));
    }

    #[test]
    fn engine_exposes_the_commentary_volume() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.commentary_volume(), 1.0);
        engine.set_commentary_volume(0.35);
        assert_eq!(engine.commentary_volume(), 0.35);
        assert_eq!(engine.bus_volume(AudioBus::Voice), 0.35);
        // Queda en la configuración que se guarda en disco.
        assert_eq!(engine.config().commentary_volume(), 0.35);
        // Se recorta fuera de rango.
        engine.set_commentary_volume(3.0);
        assert_eq!(engine.commentary_volume(), 1.0);
    }

    #[test]
    fn engine_async_voice_reaches_the_mixer_without_blocking() {
        let mut engine = AudioEngine::silent();
        engine
            .voice_mut()
            .set_provider(VoiceBackend::Piper, Box::new(LongTts));
        assert!(engine.voice_mut().start_async());
        assert!(engine.speak_text("¡Gol!"));

        // `update` bombea el worker sin bloquear; el clip llega al mezclador.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !engine.mixer.speech_pending() {
            assert!(
                std::time::Instant::now() < deadline,
                "la voz del worker no llegó al mezclador"
            );
            engine.update();
            std::thread::yield_now();
        }
        assert_eq!(engine.voice().played(), 1);
        engine.voice_mut().shutdown();
    }

    #[test]
    fn engine_playlist_controls() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.playlist_kind(), None);
        assert!(!engine.is_playlist_playing());
        engine.start_playlist(PlaylistKind::Menu);
        assert_eq!(engine.playlist_kind(), Some(PlaylistKind::Menu));
        assert!(engine.is_playlist_playing());
        for _ in 0..16 {
            engine.update();
        }
        engine.start_playlist(PlaylistKind::Highlight);
        assert_eq!(engine.playlist_kind(), Some(PlaylistKind::Highlight));
        engine.stop_playlist();
        assert!(!engine.is_playlist_playing());
        for _ in 0..64 {
            engine.update();
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn engine_chant_book_is_editable() {
        let mut engine = AudioEngine::silent();
        assert_eq!(
            engine.chant_book().chants(Side::Home),
            Chant::ALL.as_slice()
        );
        let mut book = ChantBook::new();
        book.set_chants(Side::Home, [Chant::Whistle]);
        engine.set_chant_book(book);
        assert_eq!(engine.chant_book().chants(Side::Home), &[Chant::Whistle]);
        assert_eq!(
            engine.chant_book().chants(Side::Away),
            Chant::ALL.as_slice()
        );
    }

    #[test]
    fn engine_config_round_trips() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.config(), AudioConfig::default());
        let mut config = AudioConfig::new();
        config.set_volume(AudioBus::Crowd, 0.35);
        config.set_muted(AudioBus::Music, true);
        config.set_commentary_speed(2.0);
        engine.apply_config(&config);
        assert_eq!(engine.bus_volume(AudioBus::Crowd), 0.35);
        assert!(engine.bus_muted(AudioBus::Music));
        assert_eq!(engine.commentary_speed(), 2.0);
        assert_eq!(engine.voice().speed(), 2.0);
        assert_eq!(engine.config(), config);
        // El atajo del motor y el de la voz son el mismo valor.
        engine.set_commentary_speed(1.25);
        assert_eq!(engine.voice().speed(), 1.25);
        assert_eq!(engine.config().commentary_speed(), 1.25);
    }

    #[test]
    fn engine_discards_stale_commentary_lines() {
        let mut engine = AudioEngine::silent();
        let line = engine
            .call_event(StadiumEvent::Corner, 10.0)
            .expect("el relato está prendido");
        // Mucho después de la jugada: no se relata tarde.
        assert!(engine.next_commentary(line.expires_at() + 0.1).is_none());
        assert!(engine.commentary().is_empty());
        assert_eq!(engine.commentary().expired(), 1);
        // Y una jugada clave aguanta más que un remate.
        let goal = engine
            .call_event(StadiumEvent::Goal { home: true }, 20.0)
            .expect("el relato está prendido");
        assert_eq!(engine.next_commentary(goal.expires_at() - 0.1), Some(goal));
    }

    #[test]
    fn engine_passes_the_match_clock_to_the_voice() {
        let (mut engine, _log) = engine_with_test_tts();
        let line = engine
            .call_event(StadiumEvent::Goal { home: true }, 600.0)
            .expect("el relato está prendido");
        assert_eq!(engine.voice().clock(), 0.0);
        assert_eq!(engine.next_commentary(line.at), Some(line.clone()));
        assert_eq!(engine.voice().clock(), line.at);
    }

    #[test]
    fn engine_saves_and_loads_config_file() {
        let mut path = rb_core::testing::tmp_root();
        path.push(format!(
            "rb-audio-engine-{}-{}.cfg",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        let mut engine = AudioEngine::silent();
        engine.set_bus_volume(AudioBus::Voice, 0.2);
        engine.set_bus_muted(AudioBus::Chant, true);
        engine.save_config(&path).expect("guardar la configuración");
        let saved = engine.config();
        let mut loaded = AudioEngine::silent();
        loaded.load_config(&path).expect("cargar la configuración");
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded.config(), saved);
        assert_eq!(loaded.bus_volume(AudioBus::Voice), 0.2);
        assert!(loaded.bus_muted(AudioBus::Chant));
    }

    #[test]
    fn engine_exposes_crowd_tension() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.crowd_tension(), 0.0);
        assert_eq!(engine.tension_index(), engine.tension());
        engine.set_crowd_tension(2.0);
        assert_eq!(engine.crowd_tension(), 1.0);
        engine.set_crowd_tension(-1.0);
        assert_eq!(engine.crowd_tension(), 0.0);
        engine.set_crowd_tension(0.7);
        assert_eq!(engine.crowd_tension(), 0.7);
        // La mezcla avanza con la tensión pedida sin romper el limitador.
        engine.start_crowd();
        for _ in 0..64 {
            engine.update();
        }
        assert!(engine.tension_index() <= 1.0);
    }

    #[test]
    fn engine_weather_tints_the_foley() {
        let mut engine = AudioEngine::silent();
        assert_eq!(engine.pitch_condition(), PitchCondition::Dry);
        engine.play_foley(FoleySound::SlideTackle);
        assert!(engine.is_active());
        for _ in 0..64 {
            engine.update();
        }
        // El clima activo decide el césped...
        engine.set_weather_ambience(Some(AmbienceKind::Rain));
        assert_eq!(engine.pitch_condition(), PitchCondition::Wet);
        engine.set_weather_ambience(Some(AmbienceKind::Wind));
        assert_eq!(engine.pitch_condition(), PitchCondition::Dry);
        // ...y se puede forzar a mano.
        engine.set_pitch_condition(PitchCondition::Wet);
        assert_eq!(engine.pitch_condition(), PitchCondition::Wet);
        engine.play_foley(FoleySound::WoodworkImpact);
        assert!(engine.is_active());
        for _ in 0..256 {
            engine.update();
        }
    }

    #[test]
    fn engine_prewarms_the_voice_cache() {
        let (mut engine, log) = engine_with_test_tts();
        assert_eq!(engine.voice_prewarm_stats(), PrewarmStats::default());
        let plan = VoicePrewarm::for_match(
            "Río Plate",
            &["Juan Pérez", "Luis Gómez"],
            "Boca del Sur",
            &["Iván Ocho"],
        );
        assert_eq!(engine.prewarm_voice(&plan), plan.len());
        let stats = engine.voice_prewarm_stats();
        assert_eq!(stats.requested(), plan.len() as u64);
        assert_eq!(stats.synthesized(), plan.len() as u64);
        assert!(stats.is_idle());

        // La frase precalentada no se vuelve a sintetizar al usarla.
        let synthesized = log.lock().expect("log").len();
        assert!(engine.speak_text("Pérez"));
        engine.update();
        assert_eq!(engine.voice().played(), 1);
        assert_eq!(log.lock().expect("log").len(), synthesized);
    }

    #[test]
    fn engine_plays_the_result_dependent_final_whistle() {
        let mut win = AudioEngine::silent();
        win.set_scoreline(Scoreline::new(2, 0));
        win.play_event(StadiumEvent::FullTime);
        let win_sounds = StadiumEvent::FullTime.sounds_for(Scoreline::new(2, 0));
        assert_eq!(win.mixer.active_voices(), win_sounds.len());

        let mut loss = AudioEngine::silent();
        loss.set_scoreline(Scoreline::new(0, 2));
        loss.play_event(StadiumEvent::FullTime);
        let loss_sounds = StadiumEvent::FullTime.sounds_for(Scoreline::new(0, 2));
        assert_eq!(loss.mixer.active_voices(), loss_sounds.len());

        assert_ne!(win_sounds, loss_sounds);
        assert!(win_sounds.contains(&Sound::FinalWhistle));
        assert!(loss_sounds.contains(&Sound::FinalWhistleShort));
    }

    #[test]
    fn engine_exposes_the_match_moment() {
        let mut engine = AudioEngine::silent();
        assert!(!engine.match_moment().is_known());
        engine.set_scoreline(Scoreline::new(1, 0));
        engine.set_match_clock(80.0, 90.0);
        let moment = engine.match_moment();
        assert_eq!(moment.scoreline(), Scoreline::new(1, 0));
        assert_eq!(moment.elapsed(), 80.0);
        assert_eq!(moment.total(), 90.0);
        assert!(moment.tension() > Scoreline::new(1, 0).tension());
        // El marcador sigue mandando cuando el reloj no está.
        engine.set_match_moment(MatchMoment::from_scoreline(Scoreline::new(0, 2)));
        assert!(!engine.match_moment().is_known());
        assert_eq!(engine.scoreline(), Scoreline::new(0, 2));
    }
}
