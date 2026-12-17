//! Mezclador de one-shots y ambiente de tribuna.
//!
//! Suma los efectos activos sobre el loop de ambiente, aplica el volumen
//! maestro y el mute, y entrega buffers PCM 16-bit listos para el backend.
//! No conoce el dispositivo: es puro estado + procesamiento de muestras.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use crate::crowd::{crowd_shape, tension_shape};
use crate::playlist::{Playlist, PlaylistKind, PlaylistPlayer};
use crate::stadium::{Chant, ChantBook, MatchMoment, Scoreline, StandVoice};
use crate::synth::{
    render_ambience_loop, render_chant_loop, render_crowd_loop_for, render_foley,
    render_menu_music_track, render_sound, FoleySound, PitchCondition,
};
use crate::{AmbienceKind, AudioBus, CrowdMood, MenuTrack, Sound};

/// Máximo de one-shots que pueden sonar a la vez.
pub const MAX_VOICES: usize = 16;

/// Segundos que tarda el ambiente en entrar o salir (evita clicks).
const CROWD_RAMP_SECONDS: f32 = 0.3;
/// Segundos que tarda el crossfade entre humores de tribuna.
const CROWD_MOOD_RAMP_SECONDS: f32 = 0.8;
/// Segundos que tarda la música de menú en entrar o salir.
const MUSIC_RAMP_SECONDS: f32 = 0.4;
/// Segundos que tarda el ambiente climático en entrar o salir.
const AMBIENCE_RAMP_SECONDS: f32 = 0.5;
/// Segundos que tarda el canto de tribuna en entrar o salir.
const CHANT_RAMP_SECONDS: f32 = 0.5;
/// Segundos que tarda la tensión en seguir al marcador.
const TENSION_RAMP_SECONDS: f32 = 2.0;
/// Ataque del ducking: el ambiente se agacha rápido bajo un efecto.
const DUCK_ATTACK_SECONDS: f32 = 0.012;
/// Liberación del ducking: vuelve despacio cuando el efecto termina.
const DUCK_RELEASE_SECONDS: f32 = 0.35;
/// Cuánto se agacha la tribuna (y el canto) bajo los efectos de juego.
const CROWD_DUCK_DEPTH: f32 = 0.60;
/// Cuánto se agacha el clima bajo los efectos (menos: es entorno).
const AMBIENCE_DUCK_DEPTH: f32 = 0.30;
/// Cuánto baja el canto con la tensión máxima: la tribuna tensa canta menos.
const CHANT_TENSION_DEPTH: f32 = 0.35;
/// Segundos que tarda la tensión pedida del público en asentarse.
const CROWD_TENSION_RAMP_SECONDS: f32 = 0.8;
/// Cuánto baja más el canto con la tensión pedida del público.
const CROWD_TENSION_CHANT_DEPTH: f32 = 0.45;
/// Corte del pasabajos con el que la tensión separa los agudos del murmullo.
const CROWD_TENSION_TONE_HZ: f32 = 700.0;
/// Cuánto agacha el ambiente (tribuna, canto, música, clima) mientras habla la voz.
const VOICE_AMBIENCE_DUCK_DEPTH: f32 = 0.72;
/// Ganancia de compensación de la voz del relato.
///
/// Los clips de TTS (Piper/SAPI) suelen venir con picos bajos: este empuje fijo
/// pone el relato por encima de la tribuna sin depender del motor de voz ni del
/// volumen que elija la app (que sigue mandando por el bus de voz).
const COMMENTARY_GAIN: f32 = 1.8;
/// Cuánto se agacha la voz bajo los efectos de juego para no taparlos.
const VOICE_FX_DUCK_DEPTH: f32 = 0.35;
/// Segundos que tarda la voz en entrar o salir (evita clicks).
const VOICE_RAMP_SECONDS: f32 = 0.02;
/// Segundos que tarda el ducking del ambiente por la voz.
const VOICE_DUCK_RAMP_SECONDS: f32 = 0.15;
/// Techo de la mezcla: deja margen para no tocar el fondo de escala.
const MASTER_LIMIT: f32 = 0.995;
/// Punto a partir del cual el limitador satura suavemente.
const LIMIT_KNEE: f32 = 0.7;

/// Un efecto sonando: muestras ya sintetizadas y posición actual.
struct Voice {
    samples: Vec<f32>,
    position: usize,
}

/// Voz del relato: clips PCM que suenan de a uno, con rampa y ducking.
///
/// La prioridad de los pedidos la resuelve [`VoiceEngine`](crate::VoiceEngine)
/// antes de encolarlos acá; el mezclador solo reproduce en orden.
#[derive(Default)]
struct Speech {
    /// Clip sonando ahora (vacío = sin voz).
    samples: Vec<f32>,
    position: usize,
    /// Clips esperando turno.
    pending: VecDeque<Vec<f32>>,
    /// Rampa de entrada/salida de la voz.
    gain: f32,
    /// Rampa del ducking que la voz hace sobre el ambiente.
    duck: f32,
}

impl Speech {
    /// ¿Hay un clip sonando?
    fn is_playing(&self) -> bool {
        self.position < self.samples.len()
    }

    /// ¿Hay voz sonando o esperando?
    fn has_work(&self) -> bool {
        self.is_playing() || !self.pending.is_empty()
    }

    /// Encola un clip (si no hay nada sonando, arranca ya).
    fn push(&mut self, samples: Vec<f32>) {
        if samples.is_empty() {
            return;
        }
        if self.samples.is_empty() {
            self.samples = samples;
            self.position = 0;
        } else {
            self.pending.push_back(samples);
        }
    }

    /// Si el clip actual terminó, arranca el siguiente.
    fn advance(&mut self) {
        if self.position < self.samples.len() {
            return;
        }
        match self.pending.pop_front() {
            Some(next) => {
                self.samples = next;
                self.position = 0;
            }
            None => {
                self.samples.clear();
                self.position = 0;
            }
        }
    }
}

/// Ambiente de tribuna por capas: una capa por humor, crossfadeadas.
struct Crowd {
    loops: [Vec<f32>; CrowdMood::COUNT],
    position: usize,
    /// Nivel actual de cada capa.
    levels: [f32; CrowdMood::COUNT],
    /// Nivel objetivo de cada capa (según la intensidad pedida).
    targets: [f32; CrowdMood::COUNT],
    gain: f32,
    target_gain: f32,
    /// Estado del pasabajos que separa el murmullo grave de los agudos con que
    /// la tensión agudiza la tribuna.
    tone: f32,
}

/// Música de menú en loop con su rampa de entrada/salida.
struct Music {
    track: MenuTrack,
    /// Pista pedida que entra recién en la costura del loop.
    pending_track: Option<MenuTrack>,
    samples: Vec<f32>,
    position: usize,
    gain: f32,
    target: f32,
}

/// Playlist de música con su rampa de entrada/salida.
struct PlaylistLayer {
    player: PlaylistPlayer,
    gain: f32,
    target_gain: f32,
}

/// Canto de tribuna en loop: cada vuelta re-sintetiza la frase siguiente, así
/// el patrón nunca se repite igual (no es un bucle monótono).
struct ChantLayer {
    chant: Chant,
    voice: StandVoice,
    mood: CrowdMood,
    /// Vuelta actual del loop (rota las frases).
    round: u32,
    samples: Vec<f32>,
    position: usize,
    gain: f32,
    target_gain: f32,
}

impl ChantLayer {
    fn new(chant: Chant, voice: StandVoice, mood: CrowdMood, sample_rate: u32) -> Self {
        Self {
            chant,
            voice,
            mood,
            round: 0,
            samples: render_chant_loop(chant, voice, mood, 0, sample_rate),
            position: 0,
            gain: 0.0,
            target_gain: 1.0,
        }
    }

    /// Avanza a la vuelta siguiente re-sintetizando con el momento actual.
    fn advance_round(&mut self, mood: CrowdMood, sample_rate: u32) {
        self.round = self.round.wrapping_add(1);
        self.mood = mood;
        self.samples = render_chant_loop(self.chant, self.voice, mood, self.round, sample_rate);
    }
}

/// Saturación suave del mezclador.
///
/// Es lineal hasta [`LIMIT_KNEE`] y se acerca asintóticamente a
/// [`MASTER_LIMIT`]: la mezcla nunca llega al fondo de escala (no hay clipping
/// duro) y un pico grande se dobla en vez de recortarse en seco.
fn soft_limit(x: f32) -> f32 {
    let magnitude = x.abs();
    if magnitude <= LIMIT_KNEE {
        return x;
    }
    let over = magnitude - LIMIT_KNEE;
    let headroom = MASTER_LIMIT - LIMIT_KNEE;
    let limited = LIMIT_KNEE + headroom * (1.0 - (-over / headroom).exp());
    limited.copysign(x)
}

/// Ambiente climático en loop con su rampa de entrada/salida.
///
/// Al pedir otro ambiente primero se apaga el actual; recién cuando la rampa
/// llega a cero se cambia el loop y se enciende el nuevo. Así nunca se corta
/// una forma de onda a mitad y no hay click.
struct Ambience {
    kind: AmbienceKind,
    samples: Vec<f32>,
    position: usize,
    gain: f32,
    target_gain: f32,
    /// Ambiente pedido mientras el actual se apaga.
    pending: Option<AmbienceKind>,
}

impl Ambience {
    fn new(kind: AmbienceKind, sample_rate: u32) -> Self {
        Self {
            kind,
            samples: render_ambience_loop(kind, sample_rate),
            position: 0,
            gain: 0.0,
            target_gain: 1.0,
            pending: None,
        }
    }
}

/// Acerca `value` a `target` como máximo `step`, sin pasarse.
fn ramp_toward(value: &mut f32, target: f32, step: f32) {
    if *value < target {
        *value = (*value + step).min(target);
    } else if *value > target {
        *value = (*value - step).max(target);
    }
}

/// Niveles de cada capa para una intensidad en [0, 1].
///
/// Interpola entre los humores ancla: 0 tranquilo, 0.5 ataque, 1 gol. Como los
/// niveles son continuos, el volumen de la tribuna también lo es.
fn mood_levels(intensity: f32) -> [f32; CrowdMood::COUNT] {
    let intensity = intensity.clamp(0.0, 1.0);
    let (from, to, u) = if intensity <= 0.5 {
        (
            CrowdMood::Calm.levels(),
            CrowdMood::Attack.levels(),
            intensity * 2.0,
        )
    } else {
        (
            CrowdMood::Attack.levels(),
            CrowdMood::Goal.levels(),
            (intensity - 0.5) * 2.0,
        )
    };
    let mut levels = [0.0; CrowdMood::COUNT];
    for (level, (a, b)) in levels.iter_mut().zip(from.iter().zip(to.iter())) {
        *level = a + (b - a) * u;
    }
    levels
}

/// Mezclador PCM mono en punto flotante.
pub struct Mixer {
    sample_rate: u32,
    volume: f32,
    muted: bool,
    voices: Vec<Voice>,
    crowd: Option<Crowd>,
    music: Option<Music>,
    playlist: Option<PlaylistLayer>,
    ambience: Option<Ambience>,
    chant: Option<ChantLayer>,
    /// Canto pedido aunque todavía no esté sonando.
    requested_chant: Option<Chant>,
    /// Repertorio editable de cantos por tribuna.
    chant_book: ChantBook,
    /// Rotación automática de cantos (evita el bucle monótono).
    auto_chant: bool,
    /// Voz de tribuna (equipo) que tiñe los cantos.
    stand_voice: StandVoice,
    /// Pista de música de menú pedida.
    menu_track: MenuTrack,
    /// Voz del relato.
    speech: Speech,
    /// Volumen por bus (el maestro vive en `volume`).
    bus_volumes: [f32; AudioBus::COUNT],
    /// Mute por bus (el maestro vive en `muted`).
    bus_muted: [bool; AudioBus::COUNT],
    /// Marcador que tensiona la mezcla.
    scoreline: Scoreline,
    /// Reloj del partido (segundos jugados y duración) para la tensión por
    /// tiempo. En cero, manda solo el marcador.
    match_elapsed: f32,
    match_total: f32,
    /// Tensión actual (rampa hacia la del marcador).
    tension: f32,
    /// Ducking actual en [0, 1]: cuánto se agachó el ambiente.
    duck: f32,
    /// Intensidad de tribuna pedida, en [0, 1].
    crowd_intensity: f32,
    /// Tensión pedida del público, en [0, 1] (0 = solo manda el marcador).
    crowd_tension: f32,
    /// Tensión actual del público (rampa hacia la pedida).
    crowd_tension_current: f32,
    /// Escala de hinchada pedida, en [0, 1]: cuánto llena el estadio.
    crowd_scale: f32,
    /// Factor actual del canto por la escala (rampa suave, evita clicks).
    chant_scale: f32,
    /// Ambiente climático pedido (aunque todavía esté en transición).
    requested_ambience: Option<AmbienceKind>,
    /// Condición del césped que tiñe el foley.
    pitch_condition: PitchCondition,
}

impl Mixer {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(1),
            volume: 0.7,
            muted: false,
            voices: Vec::new(),
            crowd: None,
            music: None,
            playlist: None,
            ambience: None,
            chant: None,
            requested_chant: None,
            chant_book: ChantBook::new(),
            auto_chant: false,
            stand_voice: StandVoice::Home,
            menu_track: MenuTrack::Main,
            speech: Speech::default(),
            bus_volumes: [1.0; AudioBus::COUNT],
            bus_muted: [false; AudioBus::COUNT],
            scoreline: Scoreline::DRAW,
            match_elapsed: 0.0,
            match_total: 0.0,
            tension: Scoreline::DRAW.tension(),
            duck: 0.0,
            crowd_intensity: 0.0,
            crowd_tension: 0.0,
            crowd_tension_current: 0.0,
            crowd_scale: crate::DEFAULT_CROWD_SCALE,
            chant_scale: 1.0,
            requested_ambience: None,
            pitch_condition: PitchCondition::Dry,
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// Volumen de un bus en [0, 1].
    ///
    /// [`AudioBus::Master`] es el mismo volumen maestro de
    /// [`Mixer::set_volume`]; el resto son buses independientes que arrancan al
    /// máximo para no cambiar la mezcla por defecto.
    pub fn set_bus_volume(&mut self, bus: AudioBus, volume: f32) {
        match bus {
            AudioBus::Master => self.set_volume(volume),
            _ => self.bus_volumes[bus.index()] = volume.clamp(0.0, 1.0),
        }
    }

    /// Volumen actual de un bus.
    pub fn bus_volume(&self, bus: AudioBus) -> f32 {
        match bus {
            AudioBus::Master => self.volume,
            _ => self.bus_volumes[bus.index()],
        }
    }

    /// Mute de un bus.
    pub fn set_bus_muted(&mut self, bus: AudioBus, muted: bool) {
        match bus {
            AudioBus::Master => self.set_muted(muted),
            _ => self.bus_muted[bus.index()] = muted,
        }
    }

    /// ¿El bus está muteado?
    pub fn bus_muted(&self, bus: AudioBus) -> bool {
        match bus {
            AudioBus::Master => self.muted,
            _ => self.bus_muted[bus.index()],
        }
    }

    /// Ganancia efectiva de un bus no maestro (0 si está muteado).
    fn bus_gain(&self, bus: AudioBus) -> f32 {
        if self.bus_muted[bus.index()] {
            0.0
        } else {
            self.bus_volumes[bus.index()]
        }
    }

    /// Encola un efecto. Si ya hay demasiados, descarta el más viejo.
    pub fn play(&mut self, sound: Sound) {
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push(Voice {
            samples: render_sound(sound, self.sample_rate),
            position: 0,
        });
    }

    /// Encola un clip de voz (PCM mono en `[-1, 1]` a la frecuencia del motor).
    ///
    /// Los clips se reproducen de a uno, en orden de llegada: la prioridad la
    /// resuelve la capa de voz antes de encolarlos.
    pub fn play_speech(&mut self, samples: Vec<f32>) {
        self.speech.push(samples);
    }

    /// ¿Hay voz sonando o esperando turno?
    pub fn speech_pending(&self) -> bool {
        self.speech.has_work()
    }

    /// Arranca (o retoma) el ambiente de tribuna en loop.
    pub fn start_crowd(&mut self) {
        let sample_rate = self.sample_rate;
        let targets = self.effective_crowd_levels();
        let crowd = self.crowd.get_or_insert_with(|| {
            Crowd {
                loops: [
                    render_crowd_loop_for(CrowdMood::Calm, sample_rate),
                    render_crowd_loop_for(CrowdMood::Attack, sample_rate),
                    render_crowd_loop_for(CrowdMood::Goal, sample_rate),
                ],
                position: 0,
                // Los niveles arrancan en el objetivo; la entrada la hace la
                // rampa de gain, así que no hay salto al empezar.
                levels: targets,
                targets,
                gain: 0.0,
                target_gain: 1.0,
                tone: 0.0,
            }
        });
        crowd.target_gain = 1.0;
    }

    /// Pide bajar el ambiente; se apaga con una rampa corta.
    pub fn stop_crowd(&mut self) {
        if let Some(crowd) = &mut self.crowd {
            crowd.target_gain = 0.0;
        }
    }

    /// Ajusta el humor de tribuna.
    pub fn set_crowd_mood(&mut self, mood: CrowdMood) {
        self.set_crowd_intensity(mood.intensity());
    }

    /// Ajusta la intensidad del ambiente en [0, 1]; se recorta fuera de rango.
    pub fn set_crowd_intensity(&mut self, intensity: f32) {
        self.crowd_intensity = intensity.clamp(0.0, 1.0);
        let targets = self.effective_crowd_levels();
        if let Some(crowd) = &mut self.crowd {
            crowd.targets = targets;
        }
    }

    /// Intensidad de tribuna pedida actualmente.
    pub fn crowd_intensity(&self) -> f32 {
        self.crowd_intensity
    }

    /// Ajusta la escala de hinchada en [0, 1]; se recorta fuera de rango.
    ///
    /// La escala achica o agranda el estadio: menos escala, menos presencia,
    /// menos capas de canto y un ambiente más íntimo. En
    /// [`DEFAULT_CROWD_SCALE`](crate::DEFAULT_CROWD_SCALE) (cancha llena) la
    /// mezcla no cambia.
    pub fn set_crowd_scale(&mut self, scale: f32) {
        self.crowd_scale = crate::clamp_crowd_scale(scale);
        let targets = self.effective_crowd_levels();
        if let Some(crowd) = &mut self.crowd {
            crowd.targets = targets;
        }
    }

    /// Escala de hinchada pedida actualmente.
    pub fn crowd_scale(&self) -> f32 {
        self.crowd_scale
    }

    /// Ajusta el índice de tensión del público en [0, 1]; se recorta fuera de
    /// rango y un NaN queda en 0.
    ///
    /// Modula el murmullo (más tensión = más volumen y más agudos, o sea
    /// expectativa contenida) y baja el canto: la hinchada tensa canta menos.
    /// Se suma a la tensión que ya aporta el marcador sin reemplazarla; en 0 la
    /// mezcla queda exactamente como antes.
    pub fn set_crowd_tension(&mut self, tension: f32) {
        self.crowd_tension = crate::clamp_crowd_tension(tension);
    }

    /// Tensión pedida del público, en [0, 1].
    pub fn crowd_tension(&self) -> f32 {
        self.crowd_tension
    }

    /// Índice de tensión de la tribuna: el mayor entre el del marcador y el
    /// pedido por la app.
    pub fn tension_index(&self) -> f32 {
        self.tension.max(self.crowd_tension_current)
    }

    /// Niveles objetivo de la tribuna: humor, marcador y escala de hinchada.
    ///
    /// La escala reparte cuánta presencia y cuántas capas se sostienen (ver
    /// [`crowd_shape`]): es la identidad en cancha llena.
    fn effective_crowd_levels(&self) -> [f32; CrowdMood::COUNT] {
        let intensity = (self.crowd_intensity + self.match_moment().crowd_bias()).clamp(0.0, 1.0);
        let mut levels = mood_levels(intensity);
        for (level, weight) in levels.iter_mut().zip(crowd_shape(self.crowd_scale).layers) {
            *level *= weight;
        }
        levels
    }

    /// Actualiza el marcador: la mezcla reacciona con más tensión cuanto más
    /// va perdiendo el local (ver [`Scoreline::tension`]).
    pub fn set_scoreline(&mut self, scoreline: Scoreline) {
        self.scoreline = scoreline;
    }

    /// Marcador actual.
    pub fn scoreline(&self) -> Scoreline {
        self.scoreline
    }

    /// Actualiza el momento del partido (marcador y reloj).
    pub fn set_match_moment(&mut self, moment: MatchMoment) {
        self.scoreline = moment.scoreline();
        self.match_elapsed = moment.elapsed();
        self.match_total = moment.total();
    }

    /// Momento del partido actual.
    pub fn match_moment(&self) -> MatchMoment {
        MatchMoment::new(self.scoreline, self.match_elapsed, self.match_total)
    }

    /// Tensión actual de la tribuna en [0, 1].
    ///
    /// Sigue al marcador con una rampa lenta: no salta de golpe.
    pub fn tension(&self) -> f32 {
        self.tension
    }

    /// Humor de la tribuna según la intensidad pedida y el marcador.
    fn chant_mood(&self) -> CrowdMood {
        let intensity = (self.crowd_intensity + self.match_moment().crowd_bias()).clamp(0.0, 1.0);
        CrowdMood::from_intensity(intensity)
    }

    /// Prende o apaga el canto de tribuna en loop.
    pub fn set_stand_chant(&mut self, chant: Option<Chant>) {
        // Pedir explícitamente "sin canto" apaga también la rotación automática.
        if chant.is_none() {
            self.auto_chant = false;
        }
        self.requested_chant = chant;
        let target = if chant.is_some() { 1.0 } else { 0.0 };
        if let Some(layer) = self.chant.as_mut() {
            layer.target_gain = target;
        }
        if self.chant.is_none() {
            if let Some(chant) = chant {
                let mood = self.chant_mood();
                self.chant = Some(ChantLayer::new(
                    chant,
                    self.stand_voice,
                    mood,
                    self.sample_rate,
                ));
            }
        }
    }

    /// Canto pedido actualmente.
    pub fn stand_chant(&self) -> Option<Chant> {
        self.requested_chant
    }

    /// Elige la voz de tribuna (equipo) que tiñe los cantos.
    pub fn set_stand_voice(&mut self, voice: StandVoice) {
        self.stand_voice = voice;
    }

    /// Voz de tribuna actual.
    pub fn stand_voice(&self) -> StandVoice {
        self.stand_voice
    }

    /// Prende o apaga la rotación automática de cantos.
    ///
    /// Al prenderla sin canto pedido arranca con el patrón que corresponde al
    /// momento (tranquilo: canto; ataque: aplausos; gol: silbidos) y al
    /// terminar cada vuelta pasa al siguiente. Así el fondo de tribuna varía
    /// solo, sin que la app tenga que manejar el repertorio.
    pub fn set_auto_chant(&mut self, auto: bool) {
        self.auto_chant = auto;
        if auto && self.requested_chant.is_none() {
            let mood = self.chant_mood();
            // Manda el repertorio editable del equipo; si está vacío, el
            // catálogo estándar por momento.
            let chant = self
                .chant_book
                .pick(self.stand_voice.side(), mood, 0)
                .unwrap_or_else(|| ChantBook::mood_chant(mood));
            self.set_stand_chant(Some(chant));
        }
    }

    /// ¿La rotación automática de cantos está prendida?
    pub fn is_auto_chant(&self) -> bool {
        self.auto_chant
    }

    /// Reemplaza el repertorio editable de cantos por tribuna.
    pub fn set_chant_book(&mut self, book: ChantBook) {
        self.chant_book = book;
    }

    /// Repertorio de cantos actual.
    pub fn chant_book(&self) -> &ChantBook {
        &self.chant_book
    }

    /// Arranca la música de menú en loop.
    pub fn start_menu_music(&mut self) {
        self.start_menu_music_track(self.menu_track);
    }

    /// Arranca la música de menú en loop con una pista.
    pub fn start_menu_music_track(&mut self, track: MenuTrack) {
        self.menu_track = track;
        let sample_rate = self.sample_rate;
        match self.music.as_mut() {
            Some(music) => {
                if music.track != track {
                    music.pending_track = Some(track);
                }
                music.target = 1.0;
            }
            None => {
                self.music = Some(Music {
                    track,
                    pending_track: None,
                    samples: render_menu_music_track(track, sample_rate),
                    position: 0,
                    gain: 0.0,
                    target: 1.0,
                });
            }
        }
    }

    /// Pide otra pista de menú: entra en la costura del loop, sin cortar.
    pub fn set_menu_music_track(&mut self, track: MenuTrack) {
        self.menu_track = track;
        if let Some(music) = &mut self.music {
            if music.track != track {
                music.pending_track = Some(track);
            }
        }
    }

    /// Pista de menú pedida.
    pub fn menu_music_track(&self) -> MenuTrack {
        self.menu_track
    }

    /// Detiene la música de menú con un fundido corto.
    pub fn stop_menu_music(&mut self) {
        if let Some(music) = &mut self.music {
            music.target = 0.0;
        }
    }

    /// ¿La música de menú está pedida?
    pub fn is_menu_music_playing(&self) -> bool {
        self.music.as_ref().is_some_and(|music| music.target > 0.0)
    }

    /// Arranca una playlist estándar (menú o highlight).
    pub fn start_playlist(&mut self, kind: PlaylistKind) {
        self.set_playlist(Playlist::standard(kind));
    }

    /// Arranca una playlist armada a mano (reemplaza la que sonaba).
    pub fn set_playlist(&mut self, playlist: Playlist) {
        if playlist.is_empty() {
            self.stop_playlist();
            return;
        }
        match self.playlist.as_mut() {
            Some(layer) => {
                layer.player.set_playlist(playlist);
                layer.target_gain = 1.0;
            }
            None => {
                self.playlist = Some(PlaylistLayer {
                    player: PlaylistPlayer::new(playlist, self.sample_rate),
                    gain: 0.0,
                    target_gain: 1.0,
                });
            }
        }
    }

    /// Detiene la playlist con un fundido de salida.
    pub fn stop_playlist(&mut self) {
        if let Some(layer) = &mut self.playlist {
            layer.target_gain = 0.0;
        }
    }

    /// Tipo de playlist sonando (aunque esté terminando el fundido).
    pub fn playlist_kind(&self) -> Option<PlaylistKind> {
        self.playlist.as_ref().map(|layer| layer.player.kind())
    }

    /// ¿La playlist está pedida?
    pub fn is_playlist_playing(&self) -> bool {
        self.playlist
            .as_ref()
            .is_some_and(|layer| layer.target_gain > 0.0)
    }

    /// Ajusta el ambiente climático con fundidos suaves.
    ///
    /// Al cambiar de ambiente el actual se apaga y el nuevo entra cuando llegó
    /// a cero: nunca se corta una forma de onda a mitad, así que no hay click.
    pub fn set_weather_ambience(&mut self, kind: Option<AmbienceKind>) {
        self.requested_ambience = kind;
        match kind {
            None => {
                if let Some(ambience) = &mut self.ambience {
                    ambience.pending = None;
                    ambience.target_gain = 0.0;
                }
            }
            Some(kind) => {
                if let Some(ambience) = &mut self.ambience {
                    if ambience.kind == kind {
                        ambience.pending = None;
                        ambience.target_gain = 1.0;
                    } else {
                        // Se cambia recién cuando el fundido de salida llegue a
                        // cero (ver `mix_into`).
                        ambience.pending = Some(kind);
                        ambience.target_gain = 0.0;
                    }
                } else {
                    self.ambience = Some(Ambience::new(kind, self.sample_rate));
                }
            }
        }
    }

    /// Ambiente climático pedido actualmente.
    pub fn weather_ambience(&self) -> Option<AmbienceKind> {
        self.requested_ambience
    }

    /// Elige la condición del césped que tiñe el foley (seco / húmedo).
    ///
    /// Cambia los filtros del roce de las barridas, los pases y los piques; el
    /// impacto del poste es metal y no cambia. Por defecto es
    /// [`PitchCondition::Dry`], que deja la mezcla de foley intacta.
    pub fn set_pitch_condition(&mut self, condition: PitchCondition) {
        self.pitch_condition = condition;
    }

    /// Condición del césped activa.
    pub fn pitch_condition(&self) -> PitchCondition {
        self.pitch_condition
    }

    /// Dispara un golpe de foley sintetizado con la condición activa.
    ///
    /// Comparte el pool de one-shots con [`Mixer::play`] (si se llena, se
    /// descarta el más viejo), así que respeta los buses de efectos y el
    /// ducking como cualquier efecto.
    pub fn play_foley(&mut self, foley: FoleySound) {
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push(Voice {
            samples: render_foley(foley, self.pitch_condition, self.sample_rate),
            position: 0,
        });
    }

    /// ¿Queda algo sonando o por sonar?
    pub fn is_active(&self) -> bool {
        !self.voices.is_empty()
            || self.speech.has_work()
            || self.speech.gain > 0.0
            || self
                .crowd
                .as_ref()
                .is_some_and(|crowd| crowd.gain > 0.0 || crowd.target_gain > 0.0)
            || self
                .music
                .as_ref()
                .is_some_and(|music| music.gain > 0.0 || music.target > 0.0)
            || self
                .playlist
                .as_ref()
                .is_some_and(|layer| layer.gain > 0.0 || layer.target_gain > 0.0)
            || self
                .chant
                .as_ref()
                .is_some_and(|chant| chant.gain > 0.0 || chant.target_gain > 0.0)
            || self.ambience.as_ref().is_some_and(|ambience| {
                ambience.gain > 0.0 || ambience.target_gain > 0.0 || ambience.pending.is_some()
            })
    }

    /// Cantidad de one-shots vivos (para tests y QA).
    #[allow(dead_code)]
    pub fn active_voices(&self) -> usize {
        self.voices.len()
    }

    /// Mezcla el siguiente bloque de muestras y lo deja como PCM 16-bit.
    ///
    /// La mezcla es dinámica:
    /// - los efectos de juego agachan (ducking) el ambiente para no quedar
    ///   tapados;
    /// - el marcador tensiona la tribuna: si el local pierde, el ambiente se
    ///   agita y el canto baja;
    /// - el limitador suave garantiza que la salida nunca llegue al fondo de
    ///   escala.
    pub fn mix_into(&mut self, out: &mut [i16]) {
        let sr = self.sample_rate as f32;
        let gain_ramp = 1.0 / (sr * CROWD_RAMP_SECONDS).max(1.0);
        let mood_ramp = 1.0 / (sr * CROWD_MOOD_RAMP_SECONDS).max(1.0);
        let music_ramp = 1.0 / (sr * MUSIC_RAMP_SECONDS).max(1.0);
        let ambience_ramp = 1.0 / (sr * AMBIENCE_RAMP_SECONDS).max(1.0);
        let chant_ramp = 1.0 / (sr * CHANT_RAMP_SECONDS).max(1.0);
        let tension_step = 1.0 / (sr * TENSION_RAMP_SECONDS).max(1.0);
        let tension_ramp = 1.0 / (sr * CROWD_TENSION_RAMP_SECONDS).max(1.0);
        let duck_attack = 1.0 / (sr * DUCK_ATTACK_SECONDS).max(1.0);
        let duck_release = 1.0 / (sr * DUCK_RELEASE_SECONDS).max(1.0);
        let voice_ramp = 1.0 / (sr * VOICE_RAMP_SECONDS).max(1.0);
        let voice_duck_ramp = 1.0 / (sr * VOICE_DUCK_RAMP_SECONDS).max(1.0);
        // Coeficiente del pasabajos con el que la tensión separa agudos.
        let tension_tone = 1.0 - (-TAU * CROWD_TENSION_TONE_HZ / sr).exp();

        // El momento del partido (marcador + reloj) sesga la intensidad de la
        // tribuna (más agitada si el local pierde o si el final está ajustado)
        // y el humor del canto.
        let moment = self.match_moment();
        let effective_intensity = (self.crowd_intensity + moment.crowd_bias()).clamp(0.0, 1.0);
        let crowd_targets = self.effective_crowd_levels();
        if let Some(crowd) = &mut self.crowd {
            crowd.targets = crowd_targets;
        }
        let chant_mood = CrowdMood::from_intensity(effective_intensity);
        // La escala de hinchada también achica el canto, con rampa suave.
        let chant_scale_target = crowd_shape(self.crowd_scale).chant;
        let requested_chant = self.requested_chant;
        let stand_voice = self.stand_voice;
        let auto_chant = self.auto_chant;
        let sample_rate = self.sample_rate;
        // Ganancia de cada bus, resuelta una vez por bloque.
        let fx_gain = self.bus_gain(AudioBus::Effects);
        let crowd_gain = self.bus_gain(AudioBus::Crowd);
        let chant_gain = self.bus_gain(AudioBus::Chant);
        let music_gain = self.bus_gain(AudioBus::Music);
        let ambience_gain = self.bus_gain(AudioBus::Ambience);
        let voice_gain = self.bus_gain(AudioBus::Voice);
        // Si la rotación automática cambia el canto, se refleja al terminar.
        let mut rotated_chant = None;

        for slot in out.iter_mut() {
            let mut acc = 0.0f32;

            // Tensión: sigue al momento del partido con una rampa lenta.
            ramp_toward(&mut self.tension, moment.tension(), tension_step);
            // Tensión pedida del público: rampa propia, más rápida.
            ramp_toward(
                &mut self.crowd_tension_current,
                self.crowd_tension,
                tension_ramp,
            );
            let crowd_tension = self.crowd_tension_current;
            let tension_shape = tension_shape(crowd_tension);

            // Ducking: con efectos de juego sonando, el ambiente se agacha.
            let duck_target = if self.voices.is_empty() { 0.0 } else { 1.0 };
            let duck_step = if duck_target > self.duck {
                duck_attack
            } else {
                duck_release
            };
            ramp_toward(&mut self.duck, duck_target, duck_step);
            let duck_crowd = 1.0 - CROWD_DUCK_DEPTH * self.duck;
            let duck_ambience = 1.0 - AMBIENCE_DUCK_DEPTH * self.duck;

            // Voz del relato: un clip por vez, con rampa y ducking cruzado.
            // La voz agacha el ambiente para ser inteligible, pero se agacha
            // bajo los efectos de juego para no taparlos.
            self.speech.advance();
            let speech_playing = self.speech.is_playing();
            ramp_toward(
                &mut self.speech.gain,
                if speech_playing { 1.0 } else { 0.0 },
                voice_ramp,
            );
            ramp_toward(
                &mut self.speech.duck,
                if speech_playing { 1.0 } else { 0.0 },
                voice_duck_ramp,
            );
            let voice_ambience_duck = 1.0 - VOICE_AMBIENCE_DUCK_DEPTH * self.speech.duck;
            let voice_fx_duck = 1.0 - VOICE_FX_DUCK_DEPTH * self.duck;
            if speech_playing {
                acc += self.speech.samples[self.speech.position]
                    * self.speech.gain
                    * voice_gain
                    * voice_fx_duck
                    * COMMENTARY_GAIN;
                self.speech.position += 1;
            }

            // One-shots: avanzan siempre, incluso en mute, para que terminen.
            let mut i = 0;
            while i < self.voices.len() {
                let voice = &mut self.voices[i];
                if voice.position < voice.samples.len() {
                    acc += voice.samples[voice.position] * fx_gain;
                    voice.position += 1;
                    i += 1;
                } else {
                    self.voices.swap_remove(i);
                }
            }

            // Ambiente: rampas lineales hacia el objetivo, capa por capa.
            if let Some(crowd) = &mut self.crowd {
                ramp_toward(&mut crowd.gain, crowd.target_gain, gain_ramp);
                for (level, target) in crowd.levels.iter_mut().zip(crowd.targets.iter()) {
                    ramp_toward(level, *target, mood_ramp);
                }
                if crowd.gain > 0.0 {
                    let mut layer = 0.0f32;
                    for (samples, level) in crowd.loops.iter().zip(crowd.levels.iter()) {
                        layer += samples[crowd.position] * level;
                    }
                    // La tensión realza los agudos del murmullo sobre su cuerpo
                    // grave; el estado del filtro corre siempre para que no haya
                    // salto al empezar. En tensión 0 la salida es la de siempre.
                    let low = crowd.tone + tension_tone * (layer - crowd.tone);
                    crowd.tone = low;
                    let shaped = if crowd_tension > 0.0 {
                        low + (layer - low) * (1.0 + tension_shape.sharpness)
                    } else {
                        layer
                    };
                    acc += shaped
                        * crowd.gain
                        * duck_crowd
                        * voice_ambience_duck
                        * crowd_gain
                        * tension_shape.gain;
                }
                crowd.position = (crowd.position + 1) % crowd.loops[0].len();
            }

            // Canto de tribuna: loop con frases que rotan por vuelta.
            let tension_gain = (1.0
                - CHANT_TENSION_DEPTH * self.tension
                - CROWD_TENSION_CHANT_DEPTH * crowd_tension)
                .clamp(0.0, 1.0);
            ramp_toward(&mut self.chant_scale, chant_scale_target, mood_ramp);
            if let Some(chant) = &mut self.chant {
                ramp_toward(&mut chant.gain, chant.target_gain, chant_ramp);
                if chant.gain > 0.0 {
                    acc += chant.samples[chant.position]
                        * chant.gain
                        * tension_gain
                        * self.chant_scale
                        * duck_crowd
                        * voice_ambience_duck
                        * chant_gain;
                }
                chant.position += 1;
                if chant.position >= chant.samples.len() {
                    // Vuelta nueva: cambia la frase y se adapta al momento.
                    chant.position = 0;
                    // Con rotación automática pasa al patrón siguiente; si no,
                    // manda el canto pedido por la app.
                    let next = if auto_chant {
                        let side = stand_voice.side();
                        let current = requested_chant.unwrap_or(chant.chant);
                        // Si cambió el momento, salta al canto del momento; si
                        // no, rota dentro del repertorio editable del equipo.
                        let picked = if chant.mood == chant_mood {
                            self.chant_book.next_after(side, current, chant_mood)
                        } else {
                            self.chant_book.pick(side, chant_mood, chant.round + 1)
                        };
                        Some(picked.unwrap_or_else(|| current.next()))
                    } else {
                        requested_chant
                    };
                    if let Some(requested) = next {
                        chant.chant = requested;
                    }
                    if auto_chant {
                        rotated_chant = Some(chant.chant);
                    }
                    chant.voice = stand_voice;
                    chant.advance_round(chant_mood, sample_rate);
                }
            }

            // Música de menú: loop con su propia rampa de entrada/salida.
            if let Some(music) = &mut self.music {
                ramp_toward(&mut music.gain, music.target, music_ramp);
                if music.gain > 0.0 {
                    acc += music.samples[music.position]
                        * music.gain
                        * duck_crowd
                        * voice_ambience_duck
                        * music_gain;
                }
                music.position += 1;
                if music.position >= music.samples.len() {
                    music.position = 0;
                    // La pista pedida entra en la costura: sin corte audible.
                    if let Some(track) = music.pending_track.take() {
                        music.track = track;
                        music.samples = render_menu_music_track(track, sample_rate);
                    }
                }
            }

            // Playlist de música: cues encadenados con crossfade.
            if let Some(layer) = &mut self.playlist {
                ramp_toward(&mut layer.gain, layer.target_gain, music_ramp);
                let sample = layer.player.next_sample();
                if layer.gain > 0.0 {
                    acc += sample * layer.gain * duck_crowd * voice_ambience_duck * music_gain;
                }
            }

            // Ambiente climático: loop con su propia rampa de entrada/salida.
            if let Some(ambience) = &mut self.ambience {
                ramp_toward(&mut ambience.gain, ambience.target_gain, ambience_ramp);
                if ambience.gain > 0.0 {
                    acc += ambience.samples[ambience.position]
                        * ambience.gain
                        * duck_ambience
                        * voice_ambience_duck
                        * ambience_gain;
                }
                ambience.position = (ambience.position + 1) % ambience.samples.len();
            }

            let sample = if self.muted {
                0.0
            } else {
                soft_limit(acc * self.volume)
            };
            *slot = (sample * i16::MAX as f32).round() as i16;
        }

        if let Some(chant) = rotated_chant {
            self.requested_chant = Some(chant);
        }

        // Cambio de clima pendiente: recién cuando el anterior llegó a cero.
        if let Some(ambience) = &mut self.ambience {
            if ambience.gain == 0.0 {
                if let Some(kind) = ambience.pending.take() {
                    ambience.kind = kind;
                    ambience.samples = render_ambience_loop(kind, self.sample_rate);
                    ambience.position = 0;
                    ambience.target_gain = 1.0;
                }
            }
        }

        // Si el ambiente, el canto, el clima o la música terminaron de apagarse,
        // se liberan.
        if self
            .crowd
            .as_ref()
            .is_some_and(|crowd| crowd.gain == 0.0 && crowd.target_gain == 0.0)
        {
            self.crowd = None;
        }
        if self
            .chant
            .as_ref()
            .is_some_and(|chant| chant.gain == 0.0 && chant.target_gain == 0.0)
        {
            self.chant = None;
        }
        if self
            .music
            .as_ref()
            .is_some_and(|music| music.gain == 0.0 && music.target == 0.0)
        {
            self.music = None;
        }
        if self
            .playlist
            .as_ref()
            .is_some_and(|layer| layer.gain == 0.0 && layer.target_gain == 0.0)
        {
            self.playlist = None;
        }
        if self.requested_ambience.is_none()
            && self.ambience.as_ref().is_some_and(|ambience| {
                ambience.gain == 0.0 && ambience.target_gain == 0.0 && ambience.pending.is_none()
            })
        {
            self.ambience = None;
        }
    }

    /// Niveles actuales de las capas de tribuna (para tests de transición).
    #[cfg(test)]
    fn crowd_levels(&self) -> Option<[f32; CrowdMood::COUNT]> {
        self.crowd.as_ref().map(|crowd| crowd.levels)
    }

    /// Ambiente climático que suena ahora (para tests de transición).
    #[cfg(test)]
    fn ambience_kind(&self) -> Option<AmbienceKind> {
        self.ambience.as_ref().map(|ambience| ambience.kind)
    }

    /// Ducking actual en [0, 1] (para tests de mezcla dinámica).
    #[cfg(test)]
    fn duck_factor(&self) -> f32 {
        self.duck
    }

    /// Vuelta actual del canto (para tests de variación).
    #[cfg(test)]
    fn chant_round(&self) -> Option<u32> {
        self.chant.as_ref().map(|chant| chant.round)
    }

    /// Nivel actual del canto (para tests de tensión).
    #[cfg(test)]
    fn chant_gain(&self) -> Option<f32> {
        self.chant.as_ref().map(|chant| chant.gain)
    }

    /// Objetivos actuales de las capas de tribuna (para tests de marcador).
    #[cfg(test)]
    fn crowd_targets(&self) -> Option<[f32; CrowdMood::COUNT]> {
        self.crowd.as_ref().map(|crowd| crowd.targets)
    }

    /// Pista de música que suena ahora (para tests de cambio de pista).
    #[cfg(test)]
    fn playing_menu_track(&self) -> Option<MenuTrack> {
        self.music.as_ref().map(|music| music.track)
    }

    /// Cue de la playlist que suena (para tests de rotación).
    #[cfg(test)]
    fn playlist_cue(&self) -> Option<usize> {
        self.playlist
            .as_ref()
            .and_then(|layer| layer.player.current_cue())
    }

    /// Ducking actual de la voz sobre el ambiente (para tests).
    #[cfg(test)]
    fn speech_duck(&self) -> f32 {
        self.speech.duck
    }

    /// Posición dentro del clip de voz (para tests).
    #[cfg(test)]
    fn speech_position(&self) -> usize {
        self.speech.position
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stadium::Side;

    fn mix(mixer: &mut Mixer, frames: usize) -> Vec<i16> {
        let mut out = vec![0i16; frames];
        mixer.mix_into(&mut out);
        out
    }

    #[test]
    fn muted_mixer_outputs_silence() {
        let mut mixer = Mixer::new(44_100);
        mixer.set_muted(true);
        mixer.play(Sound::Goal);
        mixer.start_crowd();
        mixer.set_weather_ambience(Some(AmbienceKind::Rain));
        assert!(mix(&mut mixer, 4096).iter().all(|s| *s == 0));
    }

    #[test]
    fn zero_volume_outputs_silence() {
        let mut mixer = Mixer::new(44_100);
        mixer.set_volume(0.0);
        mixer.play(Sound::Whistle);
        assert!(mix(&mut mixer, 4096).iter().all(|s| *s == 0));
    }

    #[test]
    fn voice_is_released_after_playback() {
        let mut mixer = Mixer::new(44_100);
        mixer.play(Sound::UiMove); // 0,05 s
        assert_eq!(mixer.active_voices(), 1);
        let out = mix(&mut mixer, 8192);
        assert!(out.iter().any(|s| *s != 0));
        assert_eq!(mixer.active_voices(), 0);
        assert!(!mixer.is_active());
    }

    #[test]
    fn voices_are_capped() {
        let mut mixer = Mixer::new(44_100);
        for _ in 0..(MAX_VOICES + 8) {
            mixer.play(Sound::Kick);
        }
        assert_eq!(mixer.active_voices(), MAX_VOICES);
    }

    #[test]
    fn crowd_fades_in_and_out() {
        let mut mixer = Mixer::new(44_100);
        mixer.start_crowd();
        // Un segundo: la rampa de entrada de 0,3 s ya terminó.
        let out = mix(&mut mixer, 44_100);
        assert!(out.iter().any(|s| *s != 0));
        mixer.stop_crowd();
        let _ = mix(&mut mixer, 44_100);
        assert!(!mixer.is_active());
        assert!(mix(&mut mixer, 1024).iter().all(|s| *s == 0));
    }

    #[test]
    fn mixing_is_deterministic() {
        let mut a = Mixer::new(44_100);
        let mut b = Mixer::new(44_100);
        for mixer in [&mut a, &mut b] {
            mixer.play(Sound::Goal);
            mixer.start_crowd();
            mixer.set_crowd_mood(CrowdMood::Goal);
            mixer.start_menu_music();
        }
        assert_eq!(mix(&mut a, 2048), mix(&mut b, 2048));
    }

    /// RMS normalizado de un bloque PCM, para comparar energía.
    fn rms(samples: &[i16]) -> f64 {
        let sum: f64 = samples
            .iter()
            .map(|s| {
                let v = *s as f64 / i16::MAX as f64;
                v * v
            })
            .sum();
        (sum / samples.len().max(1) as f64).sqrt()
    }

    #[test]
    fn crowd_mood_raises_energy() {
        let energy = |mood: CrowdMood| {
            let mut mixer = Mixer::new(44_100);
            mixer.start_crowd();
            mixer.set_crowd_mood(mood);
            // Un segundo deja asentar las rampas de entrada y de humor.
            let _ = mix(&mut mixer, 44_100);
            rms(&mix(&mut mixer, 22_050))
        };
        let calm = energy(CrowdMood::Calm);
        let attack = energy(CrowdMood::Attack);
        let goal = energy(CrowdMood::Goal);
        assert!(calm > 0.0, "la tribuna tranquila quedó muda");
        assert!(attack > calm, "ataque {attack} vs tranquilo {calm}");
        assert!(goal > attack, "gol {goal} vs ataque {attack}");
    }

    #[test]
    fn crowd_mood_change_is_gradual() {
        let mut mixer = Mixer::new(44_100);
        mixer.start_crowd();
        let _ = mix(&mut mixer, 44_100);
        let before = mixer
            .crowd_levels()
            .expect("la tribuna debería estar activa");
        mixer.set_crowd_mood(CrowdMood::Goal);
        let _ = mix(&mut mixer, 441); // 10 ms
        let after = mixer
            .crowd_levels()
            .expect("la tribuna debería estar activa");
        let target = mood_levels(CrowdMood::Goal.intensity());
        assert!(after[2] > before[2], "la capa de gol no subió");
        assert!(
            after[2] < target[2],
            "el humor cambió de golpe en vez de con rampa"
        );
    }

    #[test]
    fn crowd_intensity_is_clamped() {
        let mut mixer = Mixer::new(44_100);
        mixer.set_crowd_intensity(-2.0);
        assert_eq!(mixer.crowd_intensity(), 0.0);
        mixer.set_crowd_intensity(5.0);
        assert_eq!(mixer.crowd_intensity(), 1.0);
        mixer.set_crowd_mood(CrowdMood::Attack);
        assert_eq!(mixer.crowd_intensity(), 0.5);
    }

    #[test]
    fn menu_music_starts_and_stops() {
        let mut mixer = Mixer::new(44_100);
        assert!(!mixer.is_menu_music_playing());
        mixer.start_menu_music();
        assert!(mixer.is_menu_music_playing());
        let out = mix(&mut mixer, 44_100);
        assert!(out.iter().any(|s| *s != 0), "la música quedó muda");
        mixer.stop_menu_music();
        assert!(!mixer.is_menu_music_playing());
        let _ = mix(&mut mixer, 44_100); // fundido de salida
        assert!(!mixer.is_active());
        assert!(mix(&mut mixer, 1024).iter().all(|s| *s == 0));
    }

    #[test]
    fn menu_music_loops_without_gaps() {
        let sample_rate = 8_000u32;
        let mut mixer = Mixer::new(sample_rate);
        mixer.start_menu_music();
        let loop_len = (crate::MENU_MUSIC_LOOP_SECONDS * sample_rate as f32) as usize;
        // Pasa la costura del loop y comprueba que sigue sonando.
        let _ = mix(&mut mixer, loop_len + 800);
        let out = mix(&mut mixer, 1_600);
        assert!(
            out.iter().any(|s| *s != 0),
            "el loop se cortó en la costura"
        );
    }

    #[test]
    fn weather_ambience_fades_in_and_out() {
        let mut mixer = Mixer::new(44_100);
        assert_eq!(mixer.weather_ambience(), None);
        mixer.set_weather_ambience(Some(AmbienceKind::Rain));
        assert_eq!(mixer.weather_ambience(), Some(AmbienceKind::Rain));
        let out = mix(&mut mixer, 44_100);
        assert!(out.iter().any(|s| *s != 0), "el ambiente quedó mudo");
        mixer.set_weather_ambience(None);
        let _ = mix(&mut mixer, 44_100);
        assert!(!mixer.is_active());
        assert!(mix(&mut mixer, 1024).iter().all(|s| *s == 0));
    }

    #[test]
    fn weather_ambience_switch_is_gradual() {
        let sample_rate = 8_000;
        let mut mixer = Mixer::new(sample_rate);
        mixer.set_weather_ambience(Some(AmbienceKind::Rain));
        // Un segundo: la rampa de entrada (0,5 s) ya terminó.
        let _ = mix(&mut mixer, sample_rate as usize);
        assert_eq!(mixer.ambience_kind(), Some(AmbienceKind::Rain));
        mixer.set_weather_ambience(Some(AmbienceKind::Wind));
        assert_eq!(mixer.weather_ambience(), Some(AmbienceKind::Wind));
        // Diez milisegundos: todavía suena la lluvia, apagándose.
        let _ = mix(&mut mixer, 80);
        assert_eq!(mixer.ambience_kind(), Some(AmbienceKind::Rain));
        // Otro segundo: fundido de salida y de entrada; ya suena el viento.
        let _ = mix(&mut mixer, sample_rate as usize);
        assert_eq!(mixer.ambience_kind(), Some(AmbienceKind::Wind));
    }

    #[test]
    fn weather_ambiences_sound_different() {
        let render = |kind: AmbienceKind| {
            let mut mixer = Mixer::new(8_000);
            mixer.set_weather_ambience(Some(kind));
            mix(&mut mixer, 8_000)
        };
        assert_ne!(render(AmbienceKind::Rain), render(AmbienceKind::Wind));
    }

    #[test]
    fn weather_ambience_mixing_is_deterministic() {
        let mut a = Mixer::new(22_050);
        let mut b = Mixer::new(22_050);
        for mixer in [&mut a, &mut b] {
            mixer.set_weather_ambience(Some(AmbienceKind::Rain));
            mixer.start_crowd();
            mixer.play(Sound::Kick);
        }
        assert_eq!(mix(&mut a, 4096), mix(&mut b, 4096));
    }

    #[test]
    fn ducking_lowers_ambience_under_effects() {
        let mut mixer = Mixer::new(8_000);
        mixer.start_crowd();
        let _ = mix(&mut mixer, 8_000);
        assert_eq!(mixer.duck_factor(), 0.0, "sin efectos no debería agachar");
        // Un efecto largo mantiene el ducking arriba mientras suena.
        mixer.play(Sound::Goal);
        let _ = mix(&mut mixer, 400);
        let ducked = mixer.duck_factor();
        assert!(ducked > 0.5, "el efecto no agachó el ambiente: {ducked}");
        // Al terminar el efecto, el ambiente se recupera.
        let _ = mix(&mut mixer, 24_000);
        assert_eq!(mixer.duck_factor(), 0.0, "el ducking no se liberó");
    }

    #[test]
    fn ducking_is_transparent_without_effects() {
        // Sin efectos, la mezcla de tribuna es la misma que antes del ducking:
        // el factor se queda en cero y no altera el nivel.
        let mut mixer = Mixer::new(8_000);
        mixer.start_crowd();
        let _ = mix(&mut mixer, 8_000);
        assert_eq!(mixer.duck_factor(), 0.0);
    }

    #[test]
    fn chant_starts_stops_and_rotates() {
        let sr = 8_000;
        let mut mixer = Mixer::new(sr);
        mixer.start_crowd();
        assert_eq!(mixer.stand_chant(), None);
        mixer.set_stand_chant(Some(Chant::Song));
        assert_eq!(mixer.stand_chant(), Some(Chant::Song));
        let out = mix(&mut mixer, sr as usize);
        assert!(out.iter().any(|s| *s != 0), "el canto quedó mudo");
        assert!(
            mixer.chant_gain().is_some_and(|gain| gain > 0.5),
            "el canto no subió de nivel"
        );
        assert_eq!(mixer.chant_round(), Some(0));
        // Una vuelta completa del loop: la frase rota (no es bucle monótono).
        let loop_len = (crate::CHANT_LOOP_SECONDS * sr as f32) as usize;
        let _ = mix(&mut mixer, loop_len);
        assert_eq!(mixer.chant_round(), Some(1), "el canto no rotó de frase");
        mixer.set_stand_chant(None);
        let _ = mix(&mut mixer, sr as usize);
        assert_eq!(mixer.chant_round(), None, "el canto no se liberó");
        mixer.stop_crowd();
        let _ = mix(&mut mixer, sr as usize);
        assert!(!mixer.is_active());
    }

    #[test]
    fn scoreline_biases_crowd_toward_tension() {
        let targets = |scoreline: Scoreline| {
            let mut mixer = Mixer::new(8_000);
            mixer.start_crowd();
            mixer.set_crowd_intensity(0.3);
            mixer.set_scoreline(scoreline);
            let _ = mix(&mut mixer, 8_000);
            mixer
                .crowd_targets()
                .expect("la tribuna debería estar activa")
        };
        let losing = targets(Scoreline::new(0, 2));
        let draw = targets(Scoreline::DRAW);
        let winning = targets(Scoreline::new(2, 0));
        let energy = |levels: [f32; CrowdMood::COUNT]| levels.iter().sum::<f32>();
        // Perdiendo, la tribuna se agita más; ganando, menos.
        assert!(
            energy(losing) > energy(draw),
            "perdiendo {losing:?} vs empate {draw:?}"
        );
        assert!(
            energy(draw) > energy(winning),
            "empate {draw:?} vs ganando {winning:?}"
        );
    }

    #[test]
    fn tension_follows_scoreline_gradually() {
        let mut mixer = Mixer::new(8_000);
        assert!((mixer.tension() - Scoreline::DRAW.tension()).abs() < 1e-6);
        let losing = Scoreline::new(0, 2);
        mixer.set_scoreline(losing);
        let _ = mix(&mut mixer, 80); // 10 ms
        let partial = mixer.tension();
        assert!(partial > Scoreline::DRAW.tension());
        assert!(
            partial < losing.tension(),
            "la tensión saltó de golpe en vez de rampar"
        );
        let _ = mix(&mut mixer, 24_000); // 3 s: la rampa ya terminó
        assert!((mixer.tension() - losing.tension()).abs() < 0.01);
    }

    #[test]
    fn mixing_with_stadium_features_is_deterministic() {
        let setup = |mixer: &mut Mixer| {
            mixer.start_crowd();
            mixer.set_crowd_mood(CrowdMood::Attack);
            mixer.set_scoreline(Scoreline::new(1, 2));
            mixer.set_stand_chant(Some(Chant::Clap));
            mixer.set_stand_voice(StandVoice::Away);
            mixer.set_weather_ambience(Some(AmbienceKind::Storm));
            mixer.play(Sound::Foul);
            mixer.play(Sound::Corner);
        };
        let mut a = Mixer::new(22_050);
        let mut b = Mixer::new(22_050);
        setup(&mut a);
        setup(&mut b);
        assert_eq!(mix(&mut a, 4096), mix(&mut b, 4096));
    }

    #[test]
    fn soft_limit_is_bounded_and_transparent_at_low_levels() {
        assert_eq!(soft_limit(0.0), 0.0);
        assert!((soft_limit(0.3) - 0.3).abs() < 1e-6);
        // Un pico enorme queda por debajo del fondo de escala, sin recorte duro.
        assert!((soft_limit(50.0) - 0.995).abs() < 1e-5);
        assert!((soft_limit(-50.0) + 0.995).abs() < 1e-5);
        assert!(soft_limit(50.0) < 1.0);
        assert!(soft_limit(-50.0) > -1.0);
        // Sigue siendo monótono: más entrada, más salida.
        assert!(soft_limit(50.0) > soft_limit(2.0));
        assert!(soft_limit(-50.0) < soft_limit(-2.0));
    }

    #[test]
    fn dense_mix_never_clips() {
        let mut mixer = Mixer::new(44_100);
        mixer.set_volume(1.0);
        mixer.start_crowd();
        mixer.set_crowd_mood(CrowdMood::Goal);
        mixer.start_menu_music();
        mixer.set_weather_ambience(Some(AmbienceKind::Storm));
        mixer.set_stand_chant(Some(Chant::Whistle));
        for _ in 0..MAX_VOICES {
            mixer.play(Sound::Goal);
        }
        let mut peak = 0u16;
        for _ in 0..40 {
            for sample in mix(&mut mixer, 4096) {
                let magnitude = sample.unsigned_abs();
                assert!(magnitude < i16::MAX as u16, "clipping: {sample}");
                peak = peak.max(magnitude);
            }
        }
        assert!(
            peak > 20_000,
            "la mezcla densa no llegó a saturar el limitador: {peak}"
        );
    }

    #[test]
    fn bus_volumes_and_mutes_are_independent() {
        let mut mixer = Mixer::new(8_000);
        assert_eq!(mixer.bus_volume(AudioBus::Master), mixer.volume());
        for bus in AudioBus::ALL {
            assert!(!mixer.bus_muted(bus), "{bus:?} arrancó muteado");
        }
        mixer.set_bus_volume(AudioBus::Music, 2.0);
        assert_eq!(mixer.bus_volume(AudioBus::Music), 1.0);
        mixer.set_bus_volume(AudioBus::Music, -1.0);
        assert_eq!(mixer.bus_volume(AudioBus::Music), 0.0);
        mixer.set_bus_volume(AudioBus::Music, 0.4);
        assert_eq!(mixer.bus_volume(AudioBus::Music), 0.4);
        // Los buses no se pisan entre sí.
        assert_eq!(mixer.bus_volume(AudioBus::Crowd), 1.0);
        // El bus maestro es el volumen/mute de siempre.
        mixer.set_bus_volume(AudioBus::Master, 0.5);
        assert_eq!(mixer.volume(), 0.5);
        mixer.set_bus_muted(AudioBus::Master, true);
        assert!(mixer.is_muted());
    }

    #[test]
    fn music_bus_can_be_muted_and_scaled() {
        let mut mixer = Mixer::new(8_000);
        mixer.start_menu_music();
        let _ = mix(&mut mixer, 4_000); // rampa de entrada
        mixer.set_bus_muted(AudioBus::Music, true);
        assert!(mix(&mut mixer, 4_000).iter().all(|s| *s == 0));
        mixer.set_bus_muted(AudioBus::Music, false);
        assert!(mix(&mut mixer, 4_000).iter().any(|s| *s != 0));

        let energy = |volume: f32| {
            let mut mixer = Mixer::new(8_000);
            mixer.start_menu_music();
            mixer.set_bus_volume(AudioBus::Music, volume);
            let _ = mix(&mut mixer, 4_000);
            rms(&mix(&mut mixer, 8_000))
        };
        let full = energy(1.0);
        let half = energy(0.5);
        assert!(full > 0.0, "la música quedó muda al máximo");
        assert!(half < full, "bajar el bus no bajó la energía");
        assert!(half > 0.0, "el bus a mitad quedó mudo");
    }

    #[test]
    fn effects_bus_mute_silences_one_shots() {
        let mut mixer = Mixer::new(8_000);
        mixer.set_bus_muted(AudioBus::Effects, true);
        mixer.play(Sound::Whistle);
        assert!(mix(&mut mixer, 4_096).iter().all(|s| *s == 0));
    }

    #[test]
    fn crowd_bus_volume_scales_the_ambience() {
        let energy = |volume: f32| {
            let mut mixer = Mixer::new(8_000);
            mixer.start_crowd();
            mixer.set_bus_volume(AudioBus::Crowd, volume);
            let _ = mix(&mut mixer, 8_000); // rampa de entrada
            rms(&mix(&mut mixer, 8_000))
        };
        let full = energy(1.0);
        let half = energy(0.5);
        assert!(full > 0.0, "la tribuna quedó muda al máximo");
        assert!(half < full, "bajar el bus no bajó la energía");
        assert!(half > 0.0, "el bus a mitad quedó mudo");
    }

    #[test]
    fn auto_chant_rotates_the_repertoire() {
        let sr = 8_000;
        let mut mixer = Mixer::new(sr);
        mixer.start_crowd();
        assert!(!mixer.is_auto_chant());
        mixer.set_auto_chant(true);
        assert!(mixer.is_auto_chant());
        // Tribuna tranquila: arranca con el canto.
        assert_eq!(mixer.stand_chant(), Some(Chant::Song));
        let loop_len = (crate::CHANT_LOOP_SECONDS * sr as f32) as usize;
        let _ = mix(&mut mixer, loop_len);
        assert_eq!(mixer.stand_chant(), Some(Chant::Clap));
        assert_eq!(mixer.chant_round(), Some(1));
        let _ = mix(&mut mixer, loop_len);
        assert_eq!(mixer.stand_chant(), Some(Chant::Whistle));
        let _ = mix(&mut mixer, loop_len);
        assert_eq!(mixer.stand_chant(), Some(Chant::Anthem));
        // El repertorio da la vuelta: no se agota.
        let _ = mix(&mut mixer, loop_len);
        assert_eq!(mixer.stand_chant(), Some(Chant::Song));
        // Pedir "sin canto" apaga la rotación automática.
        mixer.set_stand_chant(None);
        assert!(!mixer.is_auto_chant());
        let _ = mix(&mut mixer, sr as usize);
        mixer.stop_crowd();
        let _ = mix(&mut mixer, sr as usize);
    }

    #[test]
    fn menu_music_track_switches_at_loop_seam() {
        let sr = 8_000;
        let mut mixer = Mixer::new(sr);
        mixer.start_menu_music();
        assert_eq!(mixer.menu_music_track(), MenuTrack::Main);
        assert_eq!(mixer.playing_menu_track(), Some(MenuTrack::Main));
        mixer.set_menu_music_track(MenuTrack::Tension);
        assert_eq!(mixer.menu_music_track(), MenuTrack::Tension);
        // Todavía suena la anterior: el cambio entra en la costura.
        let _ = mix(&mut mixer, 1_000);
        assert_eq!(mixer.playing_menu_track(), Some(MenuTrack::Main));
        let loop_len = (crate::MENU_MUSIC_LOOP_SECONDS * sr as f32) as usize;
        let _ = mix(&mut mixer, loop_len);
        assert_eq!(mixer.playing_menu_track(), Some(MenuTrack::Tension));
    }

    #[test]
    fn mixing_with_buses_and_auto_chant_is_deterministic() {
        let setup = |mixer: &mut Mixer| {
            mixer.start_crowd();
            mixer.set_auto_chant(true);
            mixer.start_menu_music_track(MenuTrack::Calm);
            mixer.set_bus_volume(AudioBus::Crowd, 0.6);
            mixer.set_bus_volume(AudioBus::Music, 0.4);
            mixer.play(Sound::Goal);
        };
        let mut a = Mixer::new(22_050);
        let mut b = Mixer::new(22_050);
        setup(&mut a);
        setup(&mut b);
        assert_eq!(mix(&mut a, 4_096), mix(&mut b, 4_096));
    }

    #[test]
    fn speech_clips_play_in_order_and_release() {
        let mut mixer = Mixer::new(8_000);
        mixer.play_speech(vec![0.5; 512]);
        mixer.play_speech(vec![-0.25; 512]);
        assert!(mixer.speech_pending());
        let first = mix(&mut mixer, 512);
        assert!(first.iter().any(|sample| *sample > 0));
        // El segundo clip entra justo al terminar el primero.
        let second = mix(&mut mixer, 512);
        assert!(second.iter().any(|sample| *sample < 0));
        let _ = mix(&mut mixer, 1_024);
        assert!(!mixer.speech_pending());
        assert_eq!(mixer.speech_position(), 0);
        // Un clip vacío no encola nada.
        mixer.play_speech(Vec::new());
        assert!(!mixer.speech_pending());
    }

    #[test]
    fn voice_bus_volume_and_mute_scale_speech() {
        let energy = |volume: f32, muted: bool| {
            let mut mixer = Mixer::new(8_000);
            mixer.set_bus_volume(AudioBus::Voice, volume);
            mixer.set_bus_muted(AudioBus::Voice, muted);
            mixer.play_speech(vec![0.5; 2_000]);
            let out = mix(&mut mixer, 2_000);
            out.iter().map(|sample| (*sample as i64).abs()).sum::<i64>()
        };
        let full = energy(1.0, false);
        let half = energy(0.5, false);
        let muted = energy(1.0, true);
        assert!(full > 0, "la voz quedó muda al máximo");
        assert!(half > 0 && half < full, "bajar el bus no bajó la energía");
        assert_eq!(muted, 0, "el bus muteado no silenció la voz");
    }

    #[test]
    fn speech_ducks_the_ambience() {
        let sr = 8_000;
        let crowd = |with_speech: bool| {
            let mut mixer = Mixer::new(sr);
            mixer.start_crowd();
            mixer.set_crowd_intensity(1.0);
            let _ = mix(&mut mixer, 4_000); // deja entrar la tribuna
            if with_speech {
                // Bus de voz muteado: solo importa el ducking, no su audio.
                mixer.set_bus_muted(AudioBus::Voice, true);
                mixer.play_speech(vec![0.5; sr as usize]);
            }
            let level = rms(&mix(&mut mixer, 4_000));
            (level, mixer.speech_duck())
        };
        let (without, duck_without) = crowd(false);
        let (with, duck_with) = crowd(true);
        assert!(without > 0.0, "la tribuna quedó muda");
        assert_eq!(duck_without, 0.0);
        assert!(duck_with > 0.9, "el ducking no llegó a su objetivo");
        assert!(
            with < without * 0.8,
            "la voz no agachó la tribuna: {with} vs {without}"
        );
    }

    #[test]
    fn game_effects_duck_the_voice() {
        let sr = 8_000;
        let voice = |with_effect: bool| {
            let mut mixer = Mixer::new(sr);
            // El efecto se mutea: solo importa su ducking sobre la voz.
            mixer.set_bus_muted(AudioBus::Effects, true);
            mixer.play_speech(vec![0.5; sr as usize]);
            if with_effect {
                mixer.play(Sound::Whistle);
            }
            rms(&mix(&mut mixer, 2_000))
        };
        let without = voice(false);
        let with = voice(true);
        assert!(without > 0.0);
        assert!(
            with < without * 0.9,
            "el efecto no agachó la voz: {with} vs {without}"
        );
    }

    #[test]
    fn mixing_with_voice_is_deterministic() {
        let setup = |mixer: &mut Mixer| {
            mixer.start_crowd();
            mixer.play_speech(vec![0.4; 1_000]);
            mixer.play_speech(vec![-0.2; 700]);
            mixer.play(Sound::Goal);
        };
        let mut a = Mixer::new(8_000);
        let mut b = Mixer::new(8_000);
        setup(&mut a);
        setup(&mut b);
        for _ in 0..4 {
            assert_eq!(mix(&mut a, 512), mix(&mut b, 512));
        }
    }

    #[test]
    fn playlist_starts_rotates_and_stops() {
        let sr = 8_000;
        let mut mixer = Mixer::new(sr);
        assert_eq!(mixer.playlist_kind(), None);
        assert!(!mixer.is_playlist_playing());
        mixer.start_playlist(PlaylistKind::Menu);
        assert_eq!(mixer.playlist_kind(), Some(PlaylistKind::Menu));
        assert!(mixer.is_playlist_playing());
        // Entrada y primer cue.
        let _ = mix(&mut mixer, sr as usize);
        assert_eq!(mixer.playlist_cue(), Some(0));
        // Una estadía completa del primer cue: rota al segundo.
        let slot = Playlist::standard(PlaylistKind::Menu)
            .cue(0)
            .expect("cue 0")
            .slot_seconds();
        let remaining = (slot * sr as f32) as usize - sr as usize;
        let _ = mix(&mut mixer, remaining);
        assert_eq!(mixer.playlist_cue(), Some(1), "la playlist no rotó");
        // Cambiar de playlist reinicia en el primer cue.
        mixer.start_playlist(PlaylistKind::Highlight);
        assert_eq!(mixer.playlist_kind(), Some(PlaylistKind::Highlight));
        assert_eq!(mixer.playlist_cue(), Some(0));
        // Detener: fundido de salida y liberación.
        mixer.stop_playlist();
        assert!(!mixer.is_playlist_playing());
        let _ = mix(&mut mixer, sr as usize);
        assert!(!mixer.is_active(), "la playlist no se liberó");
    }

    #[test]
    fn playlist_mixes_without_clipping() {
        let mut mixer = Mixer::new(44_100);
        mixer.set_volume(1.0);
        mixer.start_playlist(PlaylistKind::Highlight);
        mixer.start_crowd();
        mixer.set_crowd_mood(CrowdMood::Goal);
        mixer.set_stand_chant(Some(Chant::Whistle));
        mixer.set_weather_ambience(Some(AmbienceKind::Storm));
        for _ in 0..MAX_VOICES {
            mixer.play(Sound::Goal);
        }
        for _ in 0..20 {
            for sample in mix(&mut mixer, 4096) {
                assert!(
                    sample.unsigned_abs() < i16::MAX as u16,
                    "clipping con playlist: {sample}"
                );
            }
        }
    }

    #[test]
    fn mixing_with_playlist_is_deterministic() {
        let setup = |mixer: &mut Mixer| {
            mixer.start_playlist(PlaylistKind::Menu);
            mixer.start_crowd();
            mixer.set_bus_volume(AudioBus::Music, 0.6);
            mixer.play(Sound::Corner);
        };
        let mut a = Mixer::new(8_000);
        let mut b = Mixer::new(8_000);
        setup(&mut a);
        setup(&mut b);
        assert_eq!(mix(&mut a, 4_096), mix(&mut b, 4_096));
    }

    #[test]
    fn chant_book_edits_drive_the_rotation() {
        let sr = 8_000;
        let loop_len = (crate::CHANT_LOOP_SECONDS * sr as f32) as usize;
        let mut mixer = Mixer::new(sr);
        mixer.start_crowd();
        mixer.set_stand_voice(StandVoice::Away);
        let mut book = ChantBook::new();
        book.set_chants(Side::Away, [Chant::Whistle, Chant::Clap]);
        mixer.set_chant_book(book);
        mixer.set_auto_chant(true);
        // La tribuna visitante arranca con su repertorio, no con el catálogo.
        assert_eq!(mixer.stand_chant(), Some(Chant::Whistle));
        let _ = mix(&mut mixer, loop_len);
        assert_eq!(
            mixer.stand_chant(),
            Some(Chant::Clap),
            "no rotó el repertorio"
        );
        // Editar el repertorio cambia la próxima vuelta.
        let mut book = ChantBook::new();
        book.set_chants(Side::Away, [Chant::Clap]);
        mixer.set_chant_book(book);
        let _ = mix(&mut mixer, loop_len);
        assert_eq!(mixer.stand_chant(), Some(Chant::Clap));
        // Un repertorio vacío cae al catálogo estándar en vez de quedarse mudo.
        let mut book = ChantBook::empty();
        book.clear(Side::Home);
        mixer.set_chant_book(book);
        let _ = mix(&mut mixer, loop_len);
        assert!(
            mixer.stand_chant().is_some(),
            "la tribuna se quedó sin canto"
        );
    }

    /// Señal de prueba con forma de clip de voz: seno con envolvente suave.
    fn voice_clip(sample_rate: u32, seconds: f32, amp: f32) -> Vec<f32> {
        let sr = sample_rate as f32;
        let len = (sr * seconds) as usize;
        (0..len)
            .map(|i| {
                let t = i as f32 / sr;
                let envelope = (t / 0.02).min(1.0) * ((seconds - t) / 0.05).clamp(0.0, 1.0);
                (std::f32::consts::TAU * 220.0 * t).sin() * amp * envelope
            })
            .collect()
    }

    /// RMS de un bloque con un setup dado, después de asentar las rampas.
    fn settled_rms(setup: &dyn Fn(&mut Mixer), seconds: f32) -> f64 {
        let sr = 44_100u32;
        let mut mixer = Mixer::new(sr);
        mixer.set_volume(1.0);
        setup(&mut mixer);
        let _ = mix(&mut mixer, sr as usize);
        rms(&mix(&mut mixer, (sr as f32 * seconds) as usize))
    }

    #[test]
    fn commentary_sits_above_the_crowd() {
        let crowd = settled_rms(
            &|mixer| {
                mixer.start_crowd();
                mixer.set_crowd_intensity(0.5);
            },
            0.5,
        );
        // Clip típico de TTS: pico bajo (0,25) y el volumen por defecto del
        // relato en la app (70 %).
        let speech = settled_rms(
            &|mixer| {
                mixer.set_bus_volume(AudioBus::Voice, 0.7);
                mixer.play_speech(voice_clip(44_100, 3.0, 0.25));
            },
            0.5,
        );
        assert!(crowd > 0.0, "la tribuna quedó muda");
        assert!(
            speech > crowd * 1.2,
            "el relato no se destaca sobre la tribuna: {speech} vs {crowd}"
        );
    }

    #[test]
    fn commentary_volume_is_configurable() {
        let energy = |volume: f32| {
            settled_rms(
                &move |mixer| {
                    mixer.set_bus_volume(AudioBus::Voice, volume);
                    mixer.play_speech(voice_clip(44_100, 3.0, 0.5));
                },
                0.5,
            )
        };
        let full = energy(1.0);
        let half = energy(0.5);
        let muted = energy(0.0);
        assert!(full > 0.0, "la voz quedó muda al máximo");
        assert!(half > 0.0 && half < full, "bajar el volumen no bajó la voz");
        assert_eq!(muted, 0.0, "el volumen en cero no silenció el relato");
    }

    #[test]
    fn commentary_ducks_the_crowd() {
        // La voz se mutea: se mide sólo el ducking que hace sobre la tribuna.
        let level = |with_speech: bool| {
            let sr = 8_000u32;
            let mut mixer = Mixer::new(sr);
            mixer.start_crowd();
            mixer.set_crowd_intensity(0.5);
            let _ = mix(&mut mixer, sr as usize);
            if with_speech {
                mixer.set_bus_muted(AudioBus::Voice, true);
                mixer.play_speech(voice_clip(sr, 4.0, 0.5));
            }
            let samples = mix(&mut mixer, sr as usize / 2);
            (rms(&samples), mixer.speech_duck())
        };
        let (without, duck_without) = level(false);
        let (with, duck_with) = level(true);
        assert!(without > 0.0, "la tribuna quedó muda");
        assert_eq!(duck_without, 0.0);
        assert!(duck_with > 0.9, "el ducking no llegó a su objetivo");
        assert!(
            with < without * 0.5,
            "hablar no bajó la tribuna lo suficiente: {with} vs {without}"
        );
    }

    #[test]
    fn scoreline_tension_turns_the_chant_down() {
        // Perdiendo, la tribuna está más tensa y canta menos; el marcador
        // modula la mezcla además de la intensidad del ambiente.
        let level = |scoreline: Scoreline| {
            let sr = 8_000u32;
            let mut mixer = Mixer::new(sr);
            mixer.set_stand_chant(Some(Chant::Song));
            mixer.set_scoreline(scoreline);
            // Tres segundos: la tensión ya terminó su rampa lenta.
            let _ = mix(&mut mixer, sr as usize * 3);
            rms(&mix(&mut mixer, sr as usize))
        };
        let draw = level(Scoreline::DRAW);
        let losing = level(Scoreline::new(0, 2));
        let winning = level(Scoreline::new(2, 0));
        assert!(draw > 0.0, "el canto quedó mudo");
        assert!(
            losing < draw * 0.95,
            "perdiendo no bajó el canto: {losing} vs {draw}"
        );
        assert!(
            winning > losing,
            "ganando debería cantar más que perdiendo: {winning} vs {losing}"
        );
    }

    #[test]
    fn dense_mix_with_commentary_never_clips() {
        let mut mixer = Mixer::new(44_100);
        mixer.set_volume(1.0);
        mixer.start_crowd();
        mixer.set_crowd_mood(CrowdMood::Goal);
        mixer.set_stand_chant(Some(Chant::Song));
        mixer.start_menu_music();
        mixer.set_weather_ambience(Some(AmbienceKind::Storm));
        mixer.play_speech(voice_clip(44_100, 3.0, 0.9));
        for _ in 0..MAX_VOICES {
            mixer.play(Sound::Goal);
        }
        for _ in 0..40 {
            for sample in mix(&mut mixer, 4096) {
                assert!(
                    sample.unsigned_abs() < i16::MAX as u16,
                    "clipping con relato: {sample}"
                );
            }
        }
    }

    #[test]
    fn crowd_scale_is_clamped() {
        let mut mixer = Mixer::new(8_000);
        assert_eq!(mixer.crowd_scale(), crate::DEFAULT_CROWD_SCALE);
        mixer.set_crowd_scale(-2.0);
        assert_eq!(mixer.crowd_scale(), 0.0);
        mixer.set_crowd_scale(5.0);
        assert_eq!(mixer.crowd_scale(), 1.0);
        mixer.set_crowd_scale(0.25);
        assert_eq!(mixer.crowd_scale(), 0.25);
        mixer.set_crowd_scale(f32::NAN);
        assert_eq!(mixer.crowd_scale(), crate::DEFAULT_CROWD_SCALE);
    }

    #[test]
    fn crowd_scale_raises_the_ambience() {
        // Más estadio = más presencia: la energía crece con la escala.
        let energy = |scale: f32| {
            let mut mixer = Mixer::new(8_000);
            mixer.start_crowd();
            mixer.set_crowd_mood(CrowdMood::Goal);
            mixer.set_crowd_scale(scale);
            let _ = mix(&mut mixer, 8_000); // asienta entrada, humor y escala
            rms(&mix(&mut mixer, 8_000))
        };
        let full = energy(1.0);
        let mid = energy(0.5);
        let small = energy(0.0);
        assert!(full > mid, "0.5 no fue menor que 1.0: {mid} vs {full}");
        assert!(mid > small, "0.0 no fue menor que 0.5: {small} vs {mid}");
        assert!(small > 0.0, "el estadio chico quedó mudo");
    }

    #[test]
    fn crowd_scale_sustains_more_layers() {
        let targets = |scale: f32| {
            let mut mixer = Mixer::new(8_000);
            mixer.start_crowd();
            mixer.set_crowd_mood(CrowdMood::Goal);
            mixer.set_crowd_scale(scale);
            let _ = mix(&mut mixer, 1_000);
            mixer
                .crowd_targets()
                .expect("la tribuna debería estar activa")
        };
        let full = targets(1.0);
        let small = targets(0.2);
        for (big, little) in full.iter().zip(small.iter()) {
            assert!(big >= little, "una capa creció al achicar el estadio");
        }
        assert!(full[2] > small[2], "la capa de gol no bajó");
        assert!(
            small[2] / small[0] < full[2] / full[0],
            "el estadio chico no tiene menos capas"
        );
    }

    #[test]
    fn crowd_scale_holds_back_the_chant() {
        let energy = |scale: f32| {
            let mut mixer = Mixer::new(8_000);
            mixer.set_crowd_scale(scale);
            mixer.set_stand_chant(Some(Chant::Song));
            let _ = mix(&mut mixer, 8_000); // asienta el canto y la escala
            rms(&mix(&mut mixer, 8_000))
        };
        let full = energy(1.0);
        let small = energy(0.0);
        assert!(full > small, "la escala no bajó el canto: {full} vs {small}");
        assert!(small > 0.0, "el canto quedó mudo en el estadio chico");
    }

    #[test]
    fn default_crowd_scale_does_not_change_the_mix() {
        // Los objetivos por capa son los de siempre: la escala neutra no toca
        // ni la densidad ni la presencia.
        let mut levels = Mixer::new(8_000);
        levels.start_crowd();
        levels.set_crowd_mood(CrowdMood::Goal);
        assert_eq!(
            levels.crowd_targets().expect("tribuna activa"),
            mood_levels(CrowdMood::Goal.intensity()),
            "el default de la escala cambió los niveles"
        );

        let render = |scale: Option<f32>| {
            let mut mixer = Mixer::new(8_000);
            if let Some(scale) = scale {
                mixer.set_crowd_scale(scale);
            }
            mixer.start_crowd();
            mixer.set_crowd_mood(CrowdMood::Attack);
            mixer.set_stand_chant(Some(Chant::Song));
            mixer.play(Sound::Goal);
            mix(&mut mixer, 4_096)
        };
        assert_eq!(
            render(None),
            render(Some(crate::DEFAULT_CROWD_SCALE)),
            "el default de la escala cambió la mezcla"
        );
    }

    #[test]
    fn max_crowd_scale_does_not_clip() {
        let mut mixer = Mixer::new(44_100);
        mixer.set_volume(1.0);
        mixer.set_crowd_scale(1.0);
        mixer.start_crowd();
        mixer.set_crowd_mood(CrowdMood::Goal);
        mixer.set_stand_chant(Some(Chant::Whistle));
        mixer.start_menu_music();
        mixer.set_weather_ambience(Some(AmbienceKind::Storm));
        mixer.play_speech(voice_clip(44_100, 3.0, 0.9));
        for _ in 0..MAX_VOICES {
            mixer.play(Sound::Goal);
        }
        for _ in 0..40 {
            for sample in mix(&mut mixer, 4096) {
                assert!(
                    sample.unsigned_abs() < i16::MAX as u16,
                    "clipping con escala máxima: {sample}"
                );
            }
        }
    }

    #[test]
    fn commentary_stays_audible_over_a_full_stadium() {
        #[derive(Clone, Copy)]
        enum Track {
            Crowd,
            DuckedCrowd,
            Voice,
        }
        let render = |track: Track| {
            let sr = 8_000u32;
            let mut mixer = Mixer::new(sr);
            mixer.set_volume(1.0);
            mixer.start_crowd();
            mixer.set_crowd_mood(CrowdMood::Goal);
            mixer.set_crowd_scale(1.0);
            let _ = mix(&mut mixer, sr as usize); // asienta la tribuna
            match track {
                Track::Crowd => {}
                Track::DuckedCrowd => {
                    // La voz se mutea: se mide sólo el ducking que hace.
                    mixer.set_bus_muted(AudioBus::Voice, true);
                    mixer.play_speech(voice_clip(sr, 6.0, 0.5));
                }
                Track::Voice => mixer.play_speech(voice_clip(sr, 6.0, 0.5)),
            }
            let level = rms(&mix(&mut mixer, sr as usize));
            (level, mixer.speech_duck())
        };
        let (crowd, _) = render(Track::Crowd);
        let (ducked, duck) = render(Track::DuckedCrowd);
        let (voice, _) = render(Track::Voice);
        assert!(crowd > 0.0, "la tribuna quedó muda");
        assert!(duck > 0.9, "el ducking no llegó a su objetivo");
        assert!(
            ducked < crowd * 0.5,
            "hablar no bajó la tribuna llena: {ducked} vs {crowd}"
        );
        assert!(
            voice > ducked,
            "la voz no se oyó sobre la tribuna agachada: {voice} vs {ducked}"
        );
    }

    #[test]
    fn crowd_tension_is_clamped_and_defaults_to_zero() {
        let mut mixer = Mixer::new(8_000);
        assert_eq!(mixer.crowd_tension(), 0.0);
        assert_eq!(mixer.tension_index(), mixer.tension());
        mixer.set_crowd_tension(-2.0);
        assert_eq!(mixer.crowd_tension(), 0.0);
        mixer.set_crowd_tension(5.0);
        assert_eq!(mixer.crowd_tension(), 1.0);
        mixer.set_crowd_tension(0.4);
        assert_eq!(mixer.crowd_tension(), 0.4);
        mixer.set_crowd_tension(f32::NAN);
        assert_eq!(mixer.crowd_tension(), 0.0);
    }

    #[test]
    fn crowd_tension_raises_the_murmur_monotonically() {
        let energy = |tension: f32| {
            let mut mixer = Mixer::new(8_000);
            mixer.start_crowd();
            mixer.set_crowd_mood(CrowdMood::Attack);
            mixer.set_crowd_tension(tension);
            let _ = mix(&mut mixer, 8_000); // asienta entrada, humor y tensión
            rms(&mix(&mut mixer, 8_000))
        };
        let low = energy(0.0);
        let mid = energy(0.5);
        let high = energy(1.0);
        assert!(low > 0.0, "la tribuna quedó muda");
        assert!(mid > low, "0.5 no subió el murmullo: {mid} vs {low}");
        assert!(high > mid, "1.0 no subió el murmullo: {high} vs {mid}");
    }

    #[test]
    fn crowd_tension_index_is_bounded_and_monotone() {
        let index = |tension: f32| {
            let mut mixer = Mixer::new(8_000);
            mixer.set_crowd_tension(tension);
            let _ = mix(&mut mixer, 8_000); // asienta la rampa
            let index = mixer.tension_index();
            assert!((0.0..=1.0).contains(&index), "índice fuera de rango: {index}");
            index
        };
        let values: Vec<f32> = [0.0, 0.25, 0.5, 0.75, 1.0]
            .iter()
            .map(|tension| index(*tension))
            .collect();
        for pair in values.windows(2) {
            assert!(pair[1] >= pair[0], "el índice bajó: {pair:?}");
        }
        // Por encima de la tensión del marcador (empate: 0.45) manda la pedida.
        assert!(values[2] > values[1], "la tensión pedida no subió el índice");
        assert_eq!(values[4], 1.0, "la tensión máxima no llegó a 1");
    }

    #[test]
    fn crowd_tension_turns_the_chant_down() {
        let energy = |tension: f32| {
            let mut mixer = Mixer::new(8_000);
            mixer.set_stand_chant(Some(Chant::Song));
            mixer.set_crowd_tension(tension);
            let _ = mix(&mut mixer, 8_000); // asienta el canto y la tensión
            rms(&mix(&mut mixer, 8_000))
        };
        let calm = energy(0.0);
        let tense = energy(1.0);
        assert!(calm > 0.0, "el canto quedó mudo");
        assert!(
            tense < calm * 0.8,
            "la tensión no bajó el canto: {tense} vs {calm}"
        );
    }

    #[test]
    fn max_crowd_tension_does_not_clip_and_still_ducks() {
        let mut mixer = Mixer::new(44_100);
        mixer.set_volume(1.0);
        mixer.set_crowd_tension(1.0);
        mixer.start_crowd();
        mixer.set_crowd_mood(CrowdMood::Goal);
        mixer.set_stand_chant(Some(Chant::Whistle));
        mixer.start_menu_music();
        mixer.set_weather_ambience(Some(AmbienceKind::Storm));
        mixer.play_speech(voice_clip(44_100, 3.0, 0.9));
        for _ in 0..MAX_VOICES {
            mixer.play(Sound::Goal);
        }
        for _ in 0..30 {
            for sample in mix(&mut mixer, 4096) {
                assert!(
                    sample.unsigned_abs() < i16::MAX as u16,
                    "clipping con tensión máxima: {sample}"
                );
            }
        }

        // El ducking sigue actuando con la tensión al máximo: se mutean los
        // efectos y se mide sólo la tribuna agachada.
        let level = |with_effect: bool| {
            let mut mixer = Mixer::new(8_000);
            mixer.set_crowd_tension(1.0);
            mixer.start_crowd();
            mixer.set_crowd_mood(CrowdMood::Goal);
            mixer.set_bus_muted(AudioBus::Effects, true);
            let _ = mix(&mut mixer, 8_000);
            if with_effect {
                mixer.play(Sound::Goal);
            }
            rms(&mix(&mut mixer, 4_000))
        };
        let without = level(false);
        let with = level(true);
        assert!(without > 0.0, "la tribuna quedó muda");
        assert!(with < without * 0.9, "el ducking no actuó: {with} vs {without}");
    }

    #[test]
    fn default_crowd_tension_does_not_change_the_mix() {
        let render = |tension: Option<f32>| {
            let mut mixer = Mixer::new(8_000);
            if let Some(tension) = tension {
                mixer.set_crowd_tension(tension);
            }
            mixer.start_crowd();
            mixer.set_crowd_mood(CrowdMood::Attack);
            mixer.set_stand_chant(Some(Chant::Song));
            mixer.play(Sound::Goal);
            mix(&mut mixer, 4_096)
        };
        assert_eq!(
            render(None),
            render(Some(0.0)),
            "el default de la tensión cambió la mezcla"
        );
    }

    #[test]
    fn foley_uses_the_active_pitch_condition() {
        let render = |pitch: PitchCondition| {
            let mut mixer = Mixer::new(8_000);
            mixer.set_pitch_condition(pitch);
            mixer.play_foley(FoleySound::SlideTackle);
            assert_eq!(mixer.active_voices(), 1);
            mix(&mut mixer, 2_800)
        };
        // Por defecto el césped es seco: la mezcla no cambia si se pide el default.
        let mut default = Mixer::new(8_000);
        assert_eq!(default.pitch_condition(), PitchCondition::Dry);
        default.play_foley(FoleySound::GroundPass);
        let mut explicit = Mixer::new(8_000);
        explicit.set_pitch_condition(PitchCondition::Dry);
        explicit.play_foley(FoleySound::GroundPass);
        assert_eq!(mix(&mut default, 1_440), mix(&mut explicit, 1_440));
        // Húmedo suena distinto de seco.
        let dry = render(PitchCondition::Dry);
        let wet = render(PitchCondition::Wet);
        assert!(dry.iter().any(|sample| *sample != 0));
        assert_ne!(dry, wet, "el clima no cambió el foley de la barrida");
        // El foley se mezcla con la tribuna y no clipea.
        let mut full = Mixer::new(44_100);
        full.set_volume(1.0);
        full.set_pitch_condition(PitchCondition::Wet);
        full.start_crowd();
        full.set_crowd_mood(CrowdMood::Goal);
        full.set_crowd_tension(1.0);
        for foley in FoleySound::ALL {
            full.play_foley(foley);
        }
        for _ in 0..8 {
            for sample in mix(&mut full, 4_096) {
                assert!(
                    sample.unsigned_abs() < i16::MAX as u16,
                    "clipping con foley: {sample}"
                );
            }
        }
    }

    #[test]
    fn match_moment_round_trips_through_the_mixer() {
        let mut mixer = Mixer::new(8_000);
        assert_eq!(
            mixer.match_moment(),
            MatchMoment::from_scoreline(Scoreline::DRAW)
        );
        mixer.set_match_moment(MatchMoment::new(Scoreline::new(2, 1), 75.0, 90.0));
        let moment = mixer.match_moment();
        assert_eq!(moment.scoreline(), Scoreline::new(2, 1));
        assert_eq!(moment.elapsed(), 75.0);
        assert_eq!(moment.total(), 90.0);
        // Cambiar el marcador no borra el reloj.
        mixer.set_scoreline(Scoreline::new(2, 2));
        assert_eq!(mixer.match_moment().elapsed(), 75.0);
        assert_eq!(mixer.scoreline(), Scoreline::new(2, 2));
    }

    #[test]
    fn match_moment_clock_raises_tension() {
        let tension_at = |elapsed: f32, scoreline: Scoreline| {
            let mut mixer = Mixer::new(8_000);
            mixer.set_match_moment(MatchMoment::new(scoreline, elapsed, 90.0));
            // Tres segundos: la rampa lenta de tensión ya terminó.
            let _ = mix(&mut mixer, 8_000 * 3);
            mixer.tension()
        };
        let early = tension_at(10.0, Scoreline::new(1, 1));
        let late = tension_at(85.0, Scoreline::new(1, 1));
        assert!(
            late > early + 0.05,
            "el reloj no sumó tensión: {late} vs {early}"
        );
        // Con el mismo reloj, el resultado ajustado tensa más que la goleada.
        let blowout = tension_at(85.0, Scoreline::new(3, 0));
        assert!(
            late > blowout,
            "la goleada tensó más que el empate: {late} vs {blowout}"
        );
        // Y la tensión queda acotada.
        assert!((0.0..=1.0).contains(&late));
    }

    #[test]
    fn referee_calls_and_commentary_mix_without_clipping() {
        let mut mixer = Mixer::new(44_100);
        mixer.set_volume(1.0);
        mixer.start_crowd();
        mixer.set_crowd_mood(CrowdMood::Goal);
        mixer.set_match_moment(MatchMoment::new(Scoreline::new(1, 1), 89.0, 90.0));
        mixer.start_menu_music();
        mixer.play_speech(voice_clip(44_100, 2.0, 0.9));
        for sound in [
            Sound::FinalWhistle,
            Sound::FinalWhistleShort,
            Sound::Foul,
            Sound::Offside,
            Sound::PenaltyWhistle,
            Sound::Card,
            Sound::RedCard,
        ] {
            mixer.play(sound);
        }
        for _ in 0..20 {
            for sample in mix(&mut mixer, 4_096) {
                assert!(
                    sample.unsigned_abs() < i16::MAX as u16,
                    "clipping con árbitro y relato: {sample}"
                );
            }
        }
    }
}
