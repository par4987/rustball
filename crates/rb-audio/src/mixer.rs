//! Mezclador de one-shots y ambiente de tribuna.
//!
//! Suma los efectos activos sobre el loop de ambiente, aplica el volumen
//! maestro y el mute, y entrega buffers PCM 16-bit listos para el backend.
//! No conoce el dispositivo: es puro estado + procesamiento de muestras.

use crate::synth::{render_ambience_loop, render_crowd_loop_for, render_menu_music, render_sound};
use crate::{AmbienceKind, CrowdMood, Sound};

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

/// Un efecto sonando: muestras ya sintetizadas y posición actual.
struct Voice {
    samples: Vec<f32>,
    position: usize,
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
}

/// Música de menú en loop con su rampa de entrada/salida.
struct Music {
    samples: Vec<f32>,
    position: usize,
    gain: f32,
    target: f32,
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
    ambience: Option<Ambience>,
    /// Intensidad de tribuna pedida, en [0, 1].
    crowd_intensity: f32,
    /// Ambiente climático pedido (aunque todavía esté en transición).
    requested_ambience: Option<AmbienceKind>,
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
            ambience: None,
            crowd_intensity: 0.0,
            requested_ambience: None,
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

    /// Arranca (o retoma) el ambiente de tribuna en loop.
    pub fn start_crowd(&mut self) {
        let sample_rate = self.sample_rate;
        let intensity = self.crowd_intensity;
        let crowd = self.crowd.get_or_insert_with(|| {
            let targets = mood_levels(intensity);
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
        if let Some(crowd) = &mut self.crowd {
            crowd.targets = mood_levels(self.crowd_intensity);
        }
    }

    /// Intensidad de tribuna pedida actualmente.
    pub fn crowd_intensity(&self) -> f32 {
        self.crowd_intensity
    }

    /// Arranca la música de menú en loop.
    pub fn start_menu_music(&mut self) {
        let sample_rate = self.sample_rate;
        let music = self.music.get_or_insert_with(|| Music {
            samples: render_menu_music(sample_rate),
            position: 0,
            gain: 0.0,
            target: 0.0,
        });
        music.target = 1.0;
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

    /// ¿Queda algo sonando o por sonar?
    pub fn is_active(&self) -> bool {
        !self.voices.is_empty()
            || self
                .crowd
                .as_ref()
                .is_some_and(|crowd| crowd.gain > 0.0 || crowd.target_gain > 0.0)
            || self
                .music
                .as_ref()
                .is_some_and(|music| music.gain > 0.0 || music.target > 0.0)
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
    pub fn mix_into(&mut self, out: &mut [i16]) {
        let sr = self.sample_rate as f32;
        let gain_ramp = 1.0 / (sr * CROWD_RAMP_SECONDS).max(1.0);
        let mood_ramp = 1.0 / (sr * CROWD_MOOD_RAMP_SECONDS).max(1.0);
        let music_ramp = 1.0 / (sr * MUSIC_RAMP_SECONDS).max(1.0);
        let ambience_ramp = 1.0 / (sr * AMBIENCE_RAMP_SECONDS).max(1.0);
        for slot in out.iter_mut() {
            let mut acc = 0.0f32;

            // One-shots: avanzan siempre, incluso en mute, para que terminen.
            let mut i = 0;
            while i < self.voices.len() {
                let voice = &mut self.voices[i];
                if voice.position < voice.samples.len() {
                    acc += voice.samples[voice.position];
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
                    acc += layer * crowd.gain;
                }
                crowd.position = (crowd.position + 1) % crowd.loops[0].len();
            }

            // Música de menú: loop con su propia rampa de entrada/salida.
            if let Some(music) = &mut self.music {
                ramp_toward(&mut music.gain, music.target, music_ramp);
                if music.gain > 0.0 {
                    acc += music.samples[music.position] * music.gain;
                }
                music.position = (music.position + 1) % music.samples.len();
            }

            // Ambiente climático: loop con su propia rampa de entrada/salida.
            if let Some(ambience) = &mut self.ambience {
                ramp_toward(&mut ambience.gain, ambience.target_gain, ambience_ramp);
                if ambience.gain > 0.0 {
                    acc += ambience.samples[ambience.position] * ambience.gain;
                }
                ambience.position = (ambience.position + 1) % ambience.samples.len();
            }

            let sample = if self.muted { 0.0 } else { acc * self.volume };
            *slot = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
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

        // Si el ambiente, el clima o la música terminaron de apagarse, se liberan.
        if self
            .crowd
            .as_ref()
            .is_some_and(|crowd| crowd.gain == 0.0 && crowd.target_gain == 0.0)
        {
            self.crowd = None;
        }
        if self
            .music
            .as_ref()
            .is_some_and(|music| music.gain == 0.0 && music.target == 0.0)
        {
            self.music = None;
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
