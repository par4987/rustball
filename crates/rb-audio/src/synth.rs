//! Síntesis determinista y pura de los efectos y del ambiente de tribuna.
//!
//! No depende del reloj, del azar del sistema ni de estado global: el "ruido"
//! sale de un xorshift con semilla fija, así que dos llamadas con los mismos
//! argumentos devuelven exactamente las mismas muestras. Eso permite testear
//! todo sin abrir un dispositivo de audio.

use std::f32::consts::TAU;

use crate::stadium::{Chant, StandVoice};
use crate::{AmbienceKind, CrowdMood, Sound};

/// Duración del loop de ambiente de tribuna, en segundos.
pub const CROWD_LOOP_SECONDS: f32 = 4.0;

/// Duración del loop de ambiente climático, en segundos.
pub const AMBIENCE_LOOP_SECONDS: f32 = 4.0;

/// Duración del loop de un canto de tribuna, en segundos.
pub const CHANT_LOOP_SECONDS: f32 = 8.0;

/// Duración del loop de música de menú, en segundos (4 compases a 120 BPM).
pub const MENU_MUSIC_LOOP_SECONDS: f32 = 8.0;

/// Pista de música de menú.
///
/// Todas las pistas comparten el mismo largo de loop, así el mezclador puede
/// cambiar de una a otra en la costura sin cortar el sonido.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum MenuTrack {
    /// Tema principal: pad, bajo y arpegio animado.
    #[default]
    Main,
    /// Versión tranquila: acordes largos y melodía dispersa, sin percusión.
    Calm,
    /// Versión tensa: menor, pulso grave y arpegio staccato.
    Tension,
    /// Versión triunfal: fanfarria mayor, bajo caminante y redoble.
    Victory,
}

impl MenuTrack {
    /// Cantidad de pistas.
    pub const COUNT: usize = 4;

    /// Todas las pistas.
    pub const ALL: [MenuTrack; MenuTrack::COUNT] = [
        MenuTrack::Main,
        MenuTrack::Calm,
        MenuTrack::Tension,
        MenuTrack::Victory,
    ];

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            MenuTrack::Main => "Tema principal",
            MenuTrack::Calm => "Tranquila",
            MenuTrack::Tension => "Tensa",
            MenuTrack::Victory => "Triunfal",
        }
    }

    /// Pista siguiente (rota el repertorio).
    pub fn next(self) -> MenuTrack {
        MenuTrack::ALL[(self.index() + 1) % MenuTrack::COUNT]
    }

    /// Índice estable de la pista (para buffers y tablas).
    pub fn index(self) -> usize {
        match self {
            MenuTrack::Main => 0,
            MenuTrack::Calm => 1,
            MenuTrack::Tension => 2,
            MenuTrack::Victory => 3,
        }
    }
}

/// Pico al que se normaliza cada efecto: deja margen para mezclar varios.
const SOUND_PEAK: f32 = 0.85;
/// Pico del loop de tribuna (el ambiente va por debajo de los efectos).
const CROWD_PEAK: f32 = 0.5;
/// Pico del loop de ambiente climático (aún más bajo que la tribuna).
const AMBIENCE_PEAK: f32 = 0.45;
/// Pico del loop de canto de tribuna.
const CHANT_PEAK: f32 = 0.5;
/// Pico de la música de menú (también por debajo de los efectos).
const MUSIC_PEAK: f32 = 0.5;

/// Ruido blanco determinista (xorshift32).
struct Noise {
    state: u32,
}

impl Noise {
    fn new(seed: u32) -> Self {
        // xorshift nunca puede arrancar en cero.
        Self { state: seed | 1 }
    }

    fn next(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        // 24 bits altos llevados a [-1, 1).
        let unit = (x >> 8) as f32 / 16_777_216.0;
        unit * 2.0 - 1.0
    }
}

/// Filtro pasa-bajos de un polo.
struct LowPass {
    alpha: f32,
    y: f32,
}

impl LowPass {
    fn new(cutoff_hz: f32, sample_rate: u32) -> Self {
        let sr = sample_rate.max(1) as f32;
        let alpha = 1.0 - (-TAU * cutoff_hz / sr).exp();
        Self {
            alpha: alpha.clamp(0.0, 1.0),
            y: 0.0,
        }
    }

    fn process(&mut self, x: f32) -> f32 {
        self.y += self.alpha * (x - self.y);
        self.y
    }
}

/// Interpolación suave entre 0 y 1 en el tramo `[from, to]`.
fn smooth_step(t: f32, from: f32, to: f32) -> f32 {
    if to <= from {
        return if t >= to { 1.0 } else { 0.0 };
    }
    let u = ((t - from) / (to - from)).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Envolvente con ataque lineal y caída exponencial.
fn attack_decay(t: f32, attack: f32, decay: f32) -> f32 {
    if t < attack {
        t / attack.max(1e-6)
    } else {
        (-(t - attack) * decay).exp()
    }
}

/// Normaliza el buffer para que su pico sea `peak` (si hay señal).
fn normalize(samples: &mut [f32], peak: f32) {
    let max = samples.iter().fold(0.0f32, |acc, s| acc.max(s.abs()));
    if max > 1e-6 {
        let scale = peak / max;
        for sample in samples {
            *sample *= scale;
        }
    }
}

fn frames_for(seconds: f32, sample_rate: u32) -> usize {
    ((seconds * sample_rate as f32).round() as usize).max(1)
}

/// Genera las muestras de un efecto, de forma determinista y en [-1, 1].
pub fn render_sound(sound: Sound, sample_rate: u32) -> Vec<f32> {
    let sample_rate = sample_rate.max(1);
    let frames = frames_for(sound.duration_seconds(), sample_rate);
    let mut samples = match sound {
        Sound::UiMove => ui_move(frames, sample_rate),
        Sound::UiSelect => ui_select(frames, sample_rate),
        Sound::MenuConfirm => menu_confirm(frames, sample_rate),
        Sound::Whistle => whistle(frames, sample_rate),
        Sound::FinalWhistle => final_whistle(frames, sample_rate),
        Sound::FinalWhistleShort => final_whistle_short(frames, sample_rate),
        Sound::Kick => kick(frames, sample_rate),
        Sound::Goal => goal(frames, sample_rate),
        Sound::GoalHorn => goal_horn(frames, sample_rate),
        Sound::Save => save(frames, sample_rate),
        Sound::Woodwork => woodwork(frames, sample_rate),
        Sound::Card => card(frames, sample_rate),
        Sound::RedCard => red_card(frames, sample_rate),
        Sound::PenaltyWhistle => penalty_whistle(frames, sample_rate),
        Sound::Offside => offside(frames, sample_rate),
        Sound::Substitution => substitution(frames, sample_rate),
        Sound::CrowdBoo => crowd_boo(frames, sample_rate),
        Sound::CrowdCheer => crowd_cheer(frames, sample_rate),
        Sound::CrowdMurmur => crowd_murmur(frames, sample_rate),
        Sound::Shot => shot(frames, sample_rate),
        Sound::CrowdOh => crowd_oh(frames, sample_rate),
        Sound::Foul => foul(frames, sample_rate),
        Sound::FreeKick => free_kick(frames, sample_rate),
        Sound::Corner => corner(frames, sample_rate),
        Sound::PenaltyTension => penalty_tension(frames, sample_rate),
        Sound::AddedTime => added_time(frames, sample_rate),
        Sound::Applause => applause(frames, sample_rate),
    };
    samples.resize(frames, 0.0);
    normalize(&mut samples, SOUND_PEAK);
    samples
}

/// Beep corto de navegación de menú.
fn ui_move(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut out = Vec::with_capacity(frames);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let env = attack_decay(t, 0.002, 90.0);
        phase += TAU * 880.0 / sr;
        out.push(env * (phase.sin() + 0.3 * (2.0 * phase).sin()));
    }
    out
}

/// Confirmación de menú: beep ascendente de dos tonos.
fn ui_select(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let u = (t / dur).clamp(0.0, 1.0);
        let env = attack_decay(t, 0.003, 35.0);
        let freq = 660.0 + 660.0 * u;
        phase += TAU * freq / sr;
        out.push(env * (phase.sin() + 0.25 * (2.0 * phase).sin()));
    }
    out
}

/// Confirmación de menú: campanita ascendente de dos notas, más dulce que el
/// beep de navegación.
fn menu_confirm(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut out = Vec::with_capacity(frames);
    let mut phase = 0.0f32;
    let mut phase_high = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let env = attack_decay(t, 0.004, 16.0);
        // La segunda nota entra a mitad del efecto, con la fase continua.
        let (freq, freq_high) = if t < 0.06 {
            (880.0, 1108.7)
        } else {
            (1174.7, 1760.0)
        };
        phase += TAU * freq / sr;
        phase_high += TAU * freq_high / sr;
        out.push(env * (phase.sin() * 0.8 + phase_high.sin() * 0.4));
    }
    out
}

/// Tono de silbato de árbitro con trino del "pea" y algo de aire.
///
/// `gate` decide la envolvente de cada instante: así el mismo tono sirve para
/// un silbato corto y para las tres ráfagas del silbato final.
fn whistle_tone(out: &mut [f32], sample_rate: u32, base_freq: f32, gate: impl Fn(f32) -> f32) {
    let sr = sample_rate as f32;
    let mut phase = 0.0f32;
    let mut noise = Noise::new(0x51CE_0001);
    let mut breath = LowPass::new(3000.0, sample_rate);
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        // Vibrato y trino: el silbato de árbitro no es un tono puro.
        let vibrato = 1.0 + 0.02 * (TAU * 6.0 * t).sin();
        phase += TAU * base_freq * vibrato / sr;
        let pea = 0.75 + 0.25 * (TAU * 31.0 * t).sin();
        let tone = phase.sin() + 0.35 * (2.0 * phase).sin();
        let air = breath.process(noise.next()) * 0.12;
        *slot += gate(t) * pea * (tone + air);
    }
}

/// Ráfaga con ataque rápido y caída corta.
fn burst_gate(t: f32, start: f32, end: f32) -> f32 {
    let attack = ((t - start) / 0.012).clamp(0.0, 1.0);
    let release = ((end - t) / 0.03).clamp(0.0, 1.0);
    attack.min(release)
}

fn whistle(frames: usize, sample_rate: u32) -> Vec<f32> {
    let dur = frames as f32 / sample_rate as f32;
    let mut out = vec![0.0; frames];
    whistle_tone(&mut out, sample_rate, 2350.0, |t| {
        attack_decay(t, 0.02, 2.5) * (1.0 - smooth_step(t, dur - 0.08, dur))
    });
    out
}

/// Silbato final: tres ráfagas largas y graves, con la tribuna estallando
/// atrás. Es claramente distinto del silbato corto de juego.
fn final_whistle(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let bursts = [(0.02f32, 0.34f32), (0.44, 0.76), (0.86, 1.34)];
    let mut out = vec![0.0; frames];
    whistle_tone(&mut out, sample_rate, 2150.0, |t| {
        let mut gate = 0.0f32;
        for &(start, end) in &bursts {
            gate = gate.max(burst_gate(t, start, end));
        }
        gate
    });
    // Reacción de la tribuna: sube con el silbato y se apaga al final.
    let mut noise = Noise::new(0xF1A1_0001);
    let mut lp = LowPass::new(900.0, sample_rate);
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let env = smooth_step(t, 0.15, 0.6) * (1.0 - smooth_step(t, dur - 0.35, dur));
        *slot += lp.process(noise.next()) * env * 0.9;
    }
    out
}

/// Silbato final corto: una sola ráfaga seca y la tribuna que se desinfla.
///
/// Es el cierre cuando el resultado no es una victoria local: el árbitro pita
/// una vez y la hinchada baja el volumen. El silbato final largo
/// ([`final_whistle`]) queda para el festejo.
fn final_whistle_short(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = vec![0.0; frames];
    whistle_tone(&mut out, sample_rate, 2210.0, |t| {
        burst_gate(t, 0.02, (dur * 0.55).min(0.52)) * 0.9
    });
    let mut noise = Noise::new(0xF1A1_0002);
    let mut lp = LowPass::new(620.0, sample_rate);
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let env = smooth_step(t, 0.06, 0.30) * (1.0 - smooth_step(t, dur * 0.45, dur));
        *slot += lp.process(noise.next()) * env * 0.7;
    }
    out
}

/// Silbato de penal: dos ráfagas, la segunda más larga y sostenida.
///
/// Es más insistente que el silbato de juego, para que el jugador distinga
/// "falta" de "penal" sin mirar la pantalla.
fn penalty_whistle(frames: usize, sample_rate: u32) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    whistle_tone(&mut out, sample_rate, 2280.0, |t| {
        burst_gate(t, 0.02, 0.20).max(burst_gate(t, 0.30, 0.86) * 0.95)
    });
    out
}

/// Golpe de pie contra la pelota: barrido grave más un transitorio seco.
fn kick(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut out = Vec::with_capacity(frames);
    let mut phase = 0.0f32;
    let mut noise = Noise::new(0x0BAD_C0DE);
    let mut click_lp = LowPass::new(1200.0, sample_rate);
    for i in 0..frames {
        let t = i as f32 / sr;
        let u = i as f32 / frames.max(1) as f32;
        let freq = 55.0 + 190.0 * (1.0 - u) * (1.0 - u);
        phase += TAU * freq / sr;
        let body = phase.sin() * (-t * 26.0).exp();
        let click = click_lp.process(noise.next()) * (-t * 320.0).exp() * 0.6;
        out.push(body + click);
    }
    out
}

/// Gol: subida de tribuna, "himno" ascendente y golpe inicial en la red.
fn goal(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x60A1_1E55);
    let mut rumble = LowPass::new(450.0, sample_rate);
    let mut cheer = LowPass::new(1800.0, sample_rate);
    let mut horn_phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let n = noise.next();
        let low = rumble.process(n);
        let mid = cheer.process(n) - low;
        // La tribuna sube de golpe y se sostiene hasta el final.
        let crowd_env = smooth_step(t, 0.0, 0.5) * (1.0 - smooth_step(t, dur * 0.75, dur));
        let tremolo = 0.78 + 0.22 * (TAU * 5.0 * t).sin();
        let crowd = (low * 0.9 + mid * 2.2 * tremolo) * crowd_env;
        // Himno de la hinchada, ascendente.
        let horn_env = attack_decay(t, 0.05, 2.0);
        let horn_freq = 392.0 + 131.0 * smooth_step(t, 0.05, 0.55);
        horn_phase += TAU * horn_freq / sr;
        let horn = (horn_phase.sin() + 0.4 * (2.0 * horn_phase).sin()) * horn_env * 0.3;
        // Golpe de la pelota en la red.
        let thump = (TAU * 90.0 * t).sin() * (-t * 30.0).exp() * 0.6;
        out.push(crowd + horn + thump);
    }
    out
}

/// Bocina de gol: dos sierras desafinadas con aire, como la corneta de estadio.
fn goal_horn(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut out = Vec::with_capacity(frames);
    let mut phase_a = 0.0f32;
    let mut phase_b = 0.0f32;
    let mut noise = Noise::new(0x6041_0001);
    let mut breath = LowPass::new(1400.0, sample_rate);
    for i in 0..frames {
        let t = i as f32 / sr;
        let u = i as f32 / frames.max(1) as f32;
        // Entra rápido, sostiene y suelta al final.
        let env = attack_decay(t, 0.03, 1.4) * (1.0 - smooth_step(u, 0.82, 1.0));
        // Leve caída de afinación: la bocina se "queda sin aire".
        let freq = 233.0 * (1.0 - 0.04 * u);
        phase_a = (phase_a + freq / sr).fract();
        phase_b = (phase_b + freq * 1.006 / sr).fract();
        // Mezcla de sierra y seno: filosa pero no chillona.
        let voice = |phase: f32| (2.0 * phase - 1.0) * 0.5 + (TAU * phase).sin() * 0.5;
        let air = breath.process(noise.next()) * 0.08;
        out.push(env * (voice(phase_a) + voice(phase_b) * 0.7 + air));
    }
    out
}

/// Atajada: manotazo de guante (ruido en banda) más un golpe medio.
fn save(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x5A7E_0001);
    let mut band = LowPass::new(2200.0, sample_rate);
    let mut low = LowPass::new(280.0, sample_rate);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let env = attack_decay(t, 0.004, 22.0);
        let n = noise.next();
        let slap = (band.process(n) - low.process(n)) * env;
        phase += TAU * (60.0 + 170.0 * (-t * 12.0).exp()) / sr;
        let thump = phase.sin() * (-t * 18.0).exp() * 0.6;
        out.push(slap + thump);
    }
    out
}

/// Tarjeta del árbitro: aire de la tarjeta, pitido corto y abucheo grave.
fn card(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0xCA2D_0001);
    let mut swish_lp = LowPass::new(900.0, sample_rate);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let swish = swish_lp.process(noise.next()) * attack_decay(t, 0.03, 9.0);
        let beep_env = (t / 0.005).min(1.0) * (1.0 - smooth_step(t, 0.12, 0.18));
        let beep_freq = 1400.0 - 500.0 * (t / 0.18).clamp(0.0, 1.0);
        phase += TAU * beep_freq / sr;
        let beep = phase.sin() * beep_env * 0.5;
        let boo = (TAU * 110.0 * t).sin() * (-t * 5.0).exp() * 0.3;
        out.push(swish + beep + boo);
    }
    out
}

/// Palo o travesaño: golpe seco más un "ping" metálico inarmónico que se apaga.
fn woodwork(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x9051_0001);
    let mut click_lp = LowPass::new(4200.0, sample_rate);
    let mut thud_phase = 0.0f32;
    let mut ring_phases = [0.0f32; 4];
    // Parciales inarmónicos típicos de un tubo metálico golpeado.
    let ring_freqs = [523.0f32, 1244.0, 1871.0, 2637.0];
    for i in 0..frames {
        let t = i as f32 / sr;
        let click = click_lp.process(noise.next()) * (-t * 260.0).exp() * 0.8;
        thud_phase += TAU * (70.0 + 60.0 * (-t * 25.0).exp()) / sr;
        let thud = thud_phase.sin() * (-t * 22.0).exp() * 0.7;
        let mut ring = 0.0f32;
        for (k, (phase, freq)) in ring_phases.iter_mut().zip(ring_freqs.iter()).enumerate() {
            *phase += TAU * freq / sr;
            ring += phase.sin() * (-t * (5.0 + 2.5 * k as f32)).exp();
        }
        out.push(click + thud + ring * 0.35);
    }
    out
}

/// Tarjeta roja: doble pitido seco, abucheo grave y golpe de estadio.
fn red_card(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x4EDC_0001);
    let mut boo_lp = LowPass::new(300.0, sample_rate);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let gate = burst_gate(t, 0.02, 0.16).max(burst_gate(t, 0.20, 0.34));
        phase += TAU * 1500.0 / sr;
        let beep = phase.sin() * gate * 0.5;
        let boo = boo_lp.process(noise.next())
            * smooth_step(t, 0.02, 0.15)
            * (1.0 - smooth_step(t, 0.36, 0.5))
            * 1.4;
        let thump = (TAU * 70.0 * t).sin() * (-t * 16.0).exp() * 0.5;
        out.push(beep + boo + thump);
    }
    out
}

/// Offside: pitido corto del linier y la tribuna quejándose ("uhhh").
fn offside(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = vec![0.0; frames];
    whistle_tone(&mut out, sample_rate, 2250.0, |t| {
        burst_gate(t, 0.02, 0.30) * 0.8
    });
    let mut noise = Noise::new(0x0FF5_1DE1);
    let mut lp = LowPass::new(900.0, sample_rate);
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let u = (t / dur).clamp(0.0, 1.0);
        let groan_env = smooth_step(t, 0.12, 0.3) * (1.0 - smooth_step(t, dur * 0.7, dur));
        // La queja baja de tono: el "uhhh" desilusionado.
        let wobble = 1.0 + 0.25 * (TAU * (7.0 - 4.0 * u) * t).sin();
        *slot += lp.process(noise.next()) * groan_env * wobble * 0.9;
    }
    out
}

/// Abucheo de tribuna: "uuuu" grave y nasal con vibrato, que sube y se apaga.
fn crowd_boo(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0xB00B_0001);
    let mut band_lp = LowPass::new(520.0, sample_rate);
    let mut band_hp = LowPass::new(120.0, sample_rate);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        // Entra rápido, se sostiene y se apaga antes del final.
        let env = smooth_step(t, 0.04, 0.22) * (1.0 - smooth_step(t, dur * 0.6, dur));
        let n = noise.next();
        // Banda del "uuu": ruido entre 120 y 520 Hz.
        let voice = (band_lp.process(n) - band_hp.process(n)) * 1.8;
        // Vibrato lento: la hinchada nunca sostiene la misma altura.
        let wobble = 1.0 + 0.18 * (TAU * 6.0 * t).sin();
        phase += TAU * 145.0 * wobble / sr;
        let tone = phase.sin() * 0.30 + (2.0 * phase).sin() * 0.12;
        out.push((voice + tone) * env);
    }
    out
}

/// Palmas dispersas: ráfagas cortas de ruido agudo en posiciones deterministas.
fn add_claps(out: &mut [f32], sample_rate: u32, seed: u32, count: usize, amp: f32) {
    let sr = sample_rate.max(1) as f32;
    let len = out.len();
    if len == 0 {
        return;
    }
    let mut noise = Noise::new(seed);
    let attack = ((0.0005 * sr) as usize).max(1);
    let duration = ((0.03 * sr) as usize).max(4);
    for _ in 0..count {
        let unit = |n: f32| n * 0.5 + 0.5; // [-1, 1) -> [0, 1)
        let start = (unit(noise.next()) * len as f32) as usize % len;
        let level = amp * (0.35 + 0.65 * unit(noise.next()));
        let mut lp = LowPass::new(3200.0, sample_rate);
        for k in 0..duration {
            let idx = start + k;
            if idx >= len {
                break;
            }
            let t = k as f32 / sr;
            let env = (k as f32 / attack as f32).min(1.0) * (-t * 130.0).exp();
            out[idx] += lp.process(noise.next()) * env * level;
        }
    }
}

/// Ovación: marea brillante de tribuna con palmas dispersas.
fn crowd_cheer(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0xC4EE_0001);
    let mut bright_lp = LowPass::new(3800.0, sample_rate);
    let mut body_lp = LowPass::new(320.0, sample_rate);
    for i in 0..frames {
        let t = i as f32 / sr;
        let env = smooth_step(t, 0.02, 0.35) * (1.0 - smooth_step(t, dur * 0.7, dur));
        let n = noise.next();
        let bright = bright_lp.process(n) - body_lp.process(n);
        let tremolo = 0.8 + 0.2 * (TAU * 7.0 * t).sin();
        out.push(bright * env * tremolo);
    }
    add_claps(&mut out, sample_rate, 0xC1A9_0001, 16, 0.6);
    out
}

/// Murmullo expectante: banda media baja que crece y se apaga, sin tono claro.
fn crowd_murmur(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x3A3A_0001);
    let mut lp = LowPass::new(950.0, sample_rate);
    let mut hp = LowPass::new(180.0, sample_rate);
    for i in 0..frames {
        let t = i as f32 / sr;
        let env = smooth_step(t, 0.05, 0.35) * (1.0 - smooth_step(t, dur * 0.55, dur));
        let n = noise.next();
        let voice = lp.process(n) - hp.process(n);
        // La masa se agita despacio: murmullo, no ruido estático.
        let wobble = 0.7 + 0.3 * (TAU * 3.5 * t).sin();
        out.push(voice * env * wobble);
    }
    out
}

/// Sustitución: clac del tablero electrónico y dos beeps ascendentes.
fn substitution(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x5AB5_0001);
    let mut clack_lp = LowPass::new(2500.0, sample_rate);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let clack = clack_lp.process(noise.next()) * (-t * 60.0).exp() * 0.5;
        let gate = burst_gate(t, 0.03, 0.18).max(burst_gate(t, 0.22, 0.42) * 0.8);
        let freq = if t < 0.2 { 660.0 } else { 990.0 };
        phase += TAU * freq / sr;
        let beep = (phase.sin() + 0.3 * (2.0 * phase).sin()) * gate;
        out.push(clack + beep * 0.7);
    }
    out
}

/// Golpe grave con ataque rápido y caída exponencial (latido, pisotón).
fn thump(dt: f32, freq: f32) -> f32 {
    if dt < 0.0 {
        return 0.0;
    }
    // Coseno invertido: arranca en cero con pendiente suave, sin click.
    (1.0 - (TAU * freq * dt).cos()) * 0.5 * (-dt * 16.0).exp()
}

/// Remate: la tribuna contiene el aliento, lo suelta en expectación y suena el
/// golpe de la pelota.
fn shot(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x5407_0001);
    let mut band = LowPass::new(2200.0, sample_rate);
    let mut body = LowPass::new(320.0, sample_rate);
    let mut phase = 0.0f32;
    // El remate ocurre a mitad del efecto: antes sube la expectación.
    let strike_at = dur * 0.55;
    for i in 0..frames {
        let t = i as f32 / sr;
        let rise = smooth_step(t, 0.0, strike_at);
        let env = smooth_step(t, 0.01, 0.16) * (1.0 - smooth_step(t, strike_at, dur));
        let n = noise.next();
        let crowd = (band.process(n) - body.process(n)) * env;
        // El "ohh" sube de tono con la expectación.
        let freq = 210.0 + 170.0 * rise;
        phase += TAU * freq / sr;
        let voice = phase.sin() * env * 0.5;
        out.push(crowd * 1.3 + voice + thump(t - strike_at, 95.0) * 0.9);
    }
    out
}

/// "Oh" colectivo de la tribuna: banda media que se desinfla y cae de tono.
fn crowd_oh(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x0F00_0001);
    let mut band = LowPass::new(900.0, sample_rate);
    let mut body = LowPass::new(240.0, sample_rate);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let u = (t / dur).clamp(0.0, 1.0);
        let env = smooth_step(t, 0.02, 0.10) * (1.0 - smooth_step(t, dur * 0.45, dur));
        let n = noise.next();
        let voice = (band.process(n) - body.process(n)) * 1.6;
        let freq = 330.0 * (1.0 - 0.35 * u);
        phase += TAU * freq / sr;
        let tone = phase.sin() * 0.4 + (2.0 * phase).sin() * 0.12;
        out.push((voice + tone) * env);
    }
    out
}

/// Falta: silbato del árbitro y protesta de la tribuna (silbidos y abucheo).
fn foul(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = vec![0.0; frames];
    whistle_tone(&mut out, sample_rate, 2320.0, |t| {
        burst_gate(t, 0.01, 0.24) * 0.8
    });
    let mut noise = Noise::new(0xF001_0001);
    let mut hiss = LowPass::new(3200.0, sample_rate);
    let mut band = LowPass::new(1900.0, sample_rate);
    let mut phase = 0.0f32;
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let env = smooth_step(t, 0.10, 0.28) * (1.0 - smooth_step(t, dur * 0.55, dur));
        let n = noise.next();
        let air = (hiss.process(n) - band.process(n)) * 1.1;
        // Silbidos de la hinchada: agudos, desafinados por el vibrato.
        let vibrato = 1.0 + 0.04 * (TAU * 7.0 * t).sin();
        phase += TAU * 2850.0 * vibrato / sr;
        let whistle = phase.sin() * 0.30;
        let boo = (TAU * 118.0 * t).sin() * 0.18;
        *slot += (air + whistle + boo) * env;
    }
    out
}

/// Tiro libre: silbato corto del árbitro y murmullo expectante de la tribuna.
///
/// Es más corto y menos protestón que la falta: la pelota queda quieta y el
/// estadio contiene el aliento mientras se arma la barrera.
fn free_kick(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = vec![0.0; frames];
    whistle_tone(&mut out, sample_rate, 2280.0, |t| {
        burst_gate(t, 0.01, 0.2) * 0.75
    });
    let mut noise = Noise::new(0xF7EE_0001);
    let mut murmur = LowPass::new(820.0, sample_rate);
    let mut body = LowPass::new(170.0, sample_rate);
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let env = smooth_step(t, 0.08, 0.32) * (1.0 - smooth_step(t, dur * 0.55, dur));
        let n = noise.next();
        let voice = (murmur.process(n) - body.process(n)) * env * 0.9;
        // La expectación sube: un tono grave que crece despacio.
        let swell = (TAU * 220.0 * t).sin() * env * 0.12;
        *slot += voice + swell;
    }
    out
}

/// Córner: la tribuna se alborota y arranca una ráfaga de palmas.
fn corner(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0xC04E_0001);
    let mut band = LowPass::new(1500.0, sample_rate);
    let mut body = LowPass::new(260.0, sample_rate);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let env = smooth_step(t, 0.03, 0.3) * (1.0 - smooth_step(t, dur * 0.6, dur));
        let n = noise.next();
        let voice = (band.process(n) - body.process(n)) * env;
        let freq = 180.0 + 60.0 * smooth_step(t, 0.0, dur * 0.4);
        phase += TAU * freq / sr;
        let tone = phase.sin() * env * 0.25;
        out.push(voice * 1.5 + tone);
    }
    add_claps(&mut out, sample_rate, 0xC0AE_0001, 12, 0.55);
    out
}

/// Tensión de penal: latido doble de la hinchada y drone que sube.
fn penalty_tension(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x3EAA_0001);
    let mut murmur = LowPass::new(700.0, sample_rate);
    let mut body = LowPass::new(150.0, sample_rate);
    let mut drone = 0.0f32;
    // Dos latidos dobles: la tensión crece hacia el final.
    let beats = [0.12f32, 0.38, 0.92, 1.18];
    for i in 0..frames {
        let t = i as f32 / sr;
        let u = (t / dur).clamp(0.0, 1.0);
        let n = noise.next();
        let env = smooth_step(t, 0.0, 0.25) * (1.0 - smooth_step(t, dur * 0.7, dur));
        let voice = (murmur.process(n) - body.process(n)) * env * 1.2;
        // El drone sube de tono a medida que se acerca el remate.
        drone += TAU * (70.0 + 40.0 * u) / sr;
        let drone_sample = drone.sin() * env * 0.22 * (0.7 + 0.3 * (TAU * 2.0 * t).sin());
        let heartbeat: f32 = beats.iter().map(|beat| thump(t - beat, 55.0) * 0.5).sum();
        out.push(voice + drone_sample + heartbeat);
    }
    out
}

/// Tiempo añadido: dos beeps del tablero electrónico y murmullo de tribuna.
fn added_time(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0xADD7_0001);
    let mut murmur = LowPass::new(850.0, sample_rate);
    let mut body = LowPass::new(200.0, sample_rate);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let n = noise.next();
        let env = smooth_step(t, 0.0, 0.2) * (1.0 - smooth_step(t, dur * 0.75, dur));
        let voice = (murmur.process(n) - body.process(n)) * env;
        // Dos beeps tipo tablero; el segundo más agudo.
        let gate = burst_gate(t, 0.02, 0.20).max(burst_gate(t, 0.28, 0.46) * 0.9);
        let freq = if t < 0.26 { 1040.0 } else { 1310.0 };
        phase += TAU * freq / sr;
        let beep = phase.sin() * gate * 0.45;
        out.push(voice * 1.4 + beep);
    }
    out
}

/// Aplausos de final: palmas densas y una ovación que se apaga.
fn applause(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0xA991_0001);
    let mut bright = LowPass::new(3600.0, sample_rate);
    let mut body = LowPass::new(300.0, sample_rate);
    for i in 0..frames {
        let t = i as f32 / sr;
        let env = smooth_step(t, 0.01, 0.15) * (1.0 - smooth_step(t, dur * 0.65, dur));
        let n = noise.next();
        let voice = (bright.process(n) - body.process(n)) * env * 0.8;
        let tremolo = 0.8 + 0.2 * (TAU * 6.0 * t).sin();
        out.push(voice * tremolo);
    }
    // Dos tandas de palmas: la segunda más dispersa.
    add_claps(&mut out, sample_rate, 0xA9A9_0001, 40, 0.7);
    add_claps(&mut out, sample_rate, 0x5151_0001, 24, 0.5);
    out
}

/// Parámetros del tejido de tribuna para cada humor.
///
/// Los cortes y profundidades crecen con la emoción: el "gol" es más brillante,
/// más modulado y con más energía que el estadio tranquilo.
struct CrowdTexture {
    seed: u32,
    low_pass_hz: f32,
    rumble_hz: f32,
    low_gain: f32,
    high_gain: f32,
    /// Ciclos enteros de la modulación lenta (no rompen la periodicidad).
    cycles: [f32; 2],
    depths: [f32; 2],
    /// Acorde que canta la tribuna: fundamental, tercera, quinta y octava.
    chord: [f32; 4],
    /// Nivel del coro armónico respecto del murmullo.
    choir_gain: f32,
    /// Ciclos enteros del vaivén del coro sobre el loop.
    swell_cycles: [f32; 2],
    /// Profundidad del vaivén del coro (respiración de la hinchada).
    swell_depth: f32,
}

fn crowd_texture(mood: CrowdMood) -> CrowdTexture {
    match mood {
        CrowdMood::Calm => CrowdTexture {
            seed: 0xC0FF_EE01,
            low_pass_hz: 700.0,
            rumble_hz: 120.0,
            low_gain: 0.7,
            high_gain: 0.8,
            cycles: [1.0, 3.0],
            depths: [0.12, 0.10],
            // Menor, grave y suave: la tribuna murmura más de lo que canta.
            chord: [130.81, 155.56, 196.00, 261.63],
            choir_gain: 0.42,
            swell_cycles: [1.0, 2.0],
            swell_depth: 0.30,
        },
        CrowdMood::Attack => CrowdTexture {
            seed: 0xA77A_0001,
            low_pass_hz: 1150.0,
            rumble_hz: 150.0,
            low_gain: 0.6,
            high_gain: 1.1,
            cycles: [4.0, 9.0],
            depths: [0.15, 0.12],
            // Mayor abierta: la hinchada empuja el canto.
            chord: [146.83, 185.00, 220.00, 293.66],
            choir_gain: 0.72,
            swell_cycles: [2.0, 3.0],
            swell_depth: 0.48,
        },
        CrowdMood::Goal => CrowdTexture {
            seed: 0x60A1_0001,
            low_pass_hz: 1700.0,
            rumble_hz: 180.0,
            low_gain: 0.5,
            high_gain: 1.3,
            cycles: [7.0, 17.0],
            depths: [0.20, 0.15],
            // Mayor brillante con octava: el pico del festejo.
            chord: [174.61, 220.00, 261.63, 349.23],
            choir_gain: 0.9,
            swell_cycles: [4.0, 7.0],
            swell_depth: 0.6,
        },
    }
}

/// Pico del loop según el humor: cuanto más intenso, más fuerte suena.
fn crowd_peak(mood: CrowdMood) -> f32 {
    let factor = match mood {
        CrowdMood::Calm => 1.0,
        CrowdMood::Attack => 1.3,
        CrowdMood::Goal => 1.45,
    };
    CROWD_PEAK * factor
}

/// Loop de ambiente de tribuna para un humor, perfectamente periódico.
///
/// La costura se crossfadea y la modulación lenta usa ciclos enteros sobre el
/// loop, así que al repetirlo no se escucha ningún corte.
pub fn render_crowd_loop_for(mood: CrowdMood, sample_rate: u32) -> Vec<f32> {
    let texture = crowd_texture(mood);
    let sr = sample_rate.max(1) as f32;
    let loop_len = (CROWD_LOOP_SECONDS * sr) as usize;
    // El crossfade de la costura necesita cola extra al final.
    let fade = ((0.25 * sr) as usize).max(1);
    let total = loop_len + fade;
    let mut noise = Noise::new(texture.seed);
    let mut lp = LowPass::new(texture.low_pass_hz, sample_rate);
    let mut hp = LowPass::new(texture.rumble_hz, sample_rate);
    let mut raw = Vec::with_capacity(total);
    for _ in 0..total {
        let n = noise.next();
        let low = lp.process(n);
        let high = low - hp.process(low);
        raw.push(low * texture.low_gain + high * texture.high_gain);
    }
    // Crossfade de la cola sobre el comienzo: el loop queda continuo.
    for i in 0..fade {
        let w = i as f32 / fade as f32;
        raw[i] = raw[i] * w + raw[loop_len + i] * (1.0 - w);
    }
    raw.truncate(loop_len);

    // Coro armónico: la hinchada canta un acorde sostenido, con voces
    // desafinadas (batido lento) y un vaivén que respira con el momento. Todas
    // las frecuencias se cuantizan a la grilla del loop (1/duration) para que
    // el patrón sea exactamente periódico y la costura siga siendo perfecta.
    let loop_seconds = loop_len as f32 / sr;
    let grid = 1.0 / loop_seconds;
    let chord: Vec<f32> = texture
        .chord
        .iter()
        .map(|freq| (freq * loop_seconds).round() / loop_seconds)
        .collect();
    for (i, sample) in raw.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let phase = i as f32 / loop_len as f32;
        let swell = 0.55
            + texture.swell_depth * (0.5 + 0.5 * (TAU * texture.swell_cycles[0] * phase).sin())
            + texture.swell_depth
                * 0.5
                * (0.5 + 0.5 * (TAU * texture.swell_cycles[1] * phase + 1.7).sin());
        let mut choir = 0.0f32;
        for (k, freq) in chord.iter().enumerate() {
            let offset = k as f32 * 0.9;
            // Cada nota respira a su propio ritmo (ciclos enteros): la hinchada
            // no canta un acorde estático, se mueve como una ola.
            let note_swell = 0.6
                + 0.4
                    * (0.5
                        + 0.5
                            * (TAU * (texture.swell_cycles[0] + k as f32) * phase
                                + k as f32 * 1.7)
                                .sin());
            // Dos voces por nota separadas una celda de la grilla: batido lento
            // y periódico, como una tribuna que no canta perfectamente al unísono.
            choir += note_swell * (TAU * *freq * t + offset).sin();
            choir += note_swell * 0.65 * (TAU * (*freq + grid) * t + offset * 1.3).sin();
            // Octava suave para el brillo del canto.
            choir += note_swell * 0.2 * (TAU * (*freq * 2.0) * t + offset * 0.7).sin();
        }
        *sample += choir * texture.choir_gain * swell * 0.25;
    }

    // Modulación lenta con ciclos enteros: no rompe la periodicidad.
    for (i, sample) in raw.iter_mut().enumerate() {
        let phase = i as f32 / loop_len as f32;
        let modulation = 0.78
            + texture.depths[0] * (TAU * texture.cycles[0] * phase).sin()
            + texture.depths[1] * (TAU * texture.cycles[1] * phase + 1.3).sin();
        *sample *= modulation;
    }
    normalize(&mut raw, crowd_peak(mood));
    raw
}

/// Loop de tribuna por defecto (estadio tranquilo).
pub fn render_crowd_loop(sample_rate: u32) -> Vec<f32> {
    render_crowd_loop_for(CrowdMood::Calm, sample_rate)
}

/// Lecho de lluvia: siseo de ruido en banda aguda más un cuerpo grave.
fn rain_bed(total: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate.max(1) as f32;
    // El corte se mantiene por debajo de Nyquist: a tasas bajas el siseo debe
    // seguir siendo ruido filtrado y no ruido blanco (que haría más áspera la
    // costura del loop).
    let hiss_hz = 4200.0_f32.min(sr * 0.30);
    let mut noise = Noise::new(0x2A1A_0001);
    let mut hiss_lp = LowPass::new(hiss_hz, sample_rate);
    let mut body_lp = LowPass::new(700.0, sample_rate);
    let mut rumble_lp = LowPass::new(110.0, sample_rate);
    let mut out = Vec::with_capacity(total);
    for _ in 0..total {
        let n = noise.next();
        let hiss = hiss_lp.process(n) - body_lp.process(n);
        let rumble = rumble_lp.process(hiss);
        out.push(hiss * 1.1 + rumble * 1.6);
    }
    out
}

/// Lecho de viento: ruido muy filtrado, con aire medio y cuerpo grave.
fn wind_bed(total: usize, sample_rate: u32) -> Vec<f32> {
    let mut noise = Noise::new(0x51DE_0001);
    let mut air_lp = LowPass::new(620.0, sample_rate);
    let mut body_lp = LowPass::new(160.0, sample_rate);
    let mut out = Vec::with_capacity(total);
    for _ in 0..total {
        let n = noise.next();
        let air = air_lp.process(n);
        let body = body_lp.process(air);
        out.push(air * 0.7 + body * 1.8);
    }
    out
}

/// Lecho de tormenta: lluvia intensa, viento y un cuerpo grave más presente.
fn storm_bed(total: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate.max(1) as f32;
    // El corte agudo queda por debajo de Nyquist a cualquier tasa.
    let hiss_hz = 4800.0_f32.min(sr * 0.30);
    let mut noise = Noise::new(0x5709_0001);
    let mut hiss_lp = LowPass::new(hiss_hz, sample_rate);
    let mut body_lp = LowPass::new(900.0, sample_rate);
    let mut rumble_lp = LowPass::new(120.0, sample_rate);
    let mut wind_lp = LowPass::new(420.0, sample_rate);
    let mut out = Vec::with_capacity(total);
    for _ in 0..total {
        let n = noise.next();
        let hiss = hiss_lp.process(n) - body_lp.process(n);
        let rumble = rumble_lp.process(hiss);
        let wind = wind_lp.process(n);
        out.push(hiss * 1.2 + rumble * 1.5 + wind * 0.8);
    }
    out
}

/// Ráfagas de lluvia: ciclos enteros sobre el loop para no romper el período.
fn modulate_rain(samples: &mut [f32]) {
    let len = samples.len().max(1) as f32;
    for (i, sample) in samples.iter_mut().enumerate() {
        let phase = i as f32 / len;
        let gust = 0.85 + 0.10 * (TAU * 3.0 * phase).sin() + 0.05 * (TAU * 7.0 * phase + 1.1).sin();
        *sample *= gust;
    }
}

/// Ráfagas de tormenta: viento más marcado que la lluvia, también periódico.
fn modulate_storm(samples: &mut [f32]) {
    let len = samples.len().max(1) as f32;
    for (i, sample) in samples.iter_mut().enumerate() {
        let phase = i as f32 / len;
        let gust = 0.78 + 0.14 * (TAU * 2.0 * phase).sin() + 0.08 * (TAU * 5.0 * phase + 0.4).sin();
        *sample *= gust;
    }
}

/// Ráfagas de viento: ciclos enteros sobre el loop para no romper el período.
fn modulate_wind(samples: &mut [f32]) {
    let len = samples.len().max(1) as f32;
    for (i, sample) in samples.iter_mut().enumerate() {
        let phase = i as f32 / len;
        let gust = 0.70 + 0.20 * (TAU * 2.0 * phase).sin() + 0.10 * (TAU * 5.0 * phase + 0.7).sin();
        *sample *= gust;
    }
}

/// Suma gotas de lluvia de forma circular: cada gota que cruza el final del
/// loop continúa al principio con la misma envolvente, así la costura queda
/// exacta.
fn add_rain_droplets(out: &mut [f32], sample_rate: u32) {
    let sr = sample_rate.max(1) as f32;
    let loop_len = out.len();
    if loop_len == 0 {
        return;
    }
    let mut noise = Noise::new(0xD20F_0001);
    // Unas 24 gotas por segundo de loop.
    let count = ((AMBIENCE_LOOP_SECONDS * 24.0) as usize).max(4);
    for _ in 0..count {
        let unit = |n: f32| n * 0.5 + 0.5; // [-1, 1) -> [0, 1)
        let start = (unit(noise.next()) * loop_len as f32) as usize % loop_len;
        let amp = 0.10 + 0.20 * unit(noise.next());
        // Techo por debajo de Nyquist para no aliasear a tasas bajas.
        let freq = (1_500.0 + 2_500.0 * unit(noise.next())).min(sr * 0.35);
        let length = (((0.02 + 0.02 * unit(noise.next())) * sr) as usize).max(8);
        let mut phase = 0.0f32;
        for k in 0..length {
            let t = k as f32 / sr;
            let u = k as f32 / (length - 1) as f32;
            // Ataque corto, caída exponencial y cierre exacto en cero.
            let env = (k as f32 / (0.001 * sr).max(1.0)).min(1.0) * (-t * 110.0).exp() * (1.0 - u);
            // La gota cae de tono: "tic" agudo que se apaga.
            let glide = (freq * (1.0 + 0.5 * (-t * 90.0).exp())).min(sr * 0.45);
            phase += TAU * glide / sr;
            let idx = (start + k) % loop_len;
            out[idx] += phase.sin() * env * amp;
        }
    }
}

/// Suma truenos de forma circular: el estruendo cruza la costura del loop sin
/// cortarse.
fn add_thunder(out: &mut [f32], sample_rate: u32) {
    let sr = sample_rate.max(1) as f32;
    let loop_len = out.len();
    if loop_len == 0 {
        return;
    }
    // Dos truenos por loop: uno lejano y uno cercano.
    let events = [(0.35f32, 0x7A11_0001u32, 0.7f32), (2.55, 0x7A11_0002, 1.0)];
    for &(start_s, seed, force) in &events {
        let mut noise = Noise::new(seed);
        let mut rumble_lp = LowPass::new(95.0, sample_rate);
        let mut crack_lp = LowPass::new(2600.0_f32.min(sr * 0.35), sample_rate);
        let mut crack_hp = LowPass::new(600.0, sample_rate);
        let start = ((start_s * sr) as usize) % loop_len;
        let length = ((2.2 * sr) as usize).max(8);
        for k in 0..length {
            let idx = (start + k) % loop_len;
            let t = k as f32 / sr;
            let u = k as f32 / length as f32;
            let n = noise.next();
            // Estruendo grave que se apaga con una ondulación lenta.
            let rumble_env = smooth_step(t, 0.0, 0.08) * (1.0 - u) * (1.0 - u);
            let wave = 0.65 + 0.35 * (TAU * 1.7 * t).sin();
            let rumble = rumble_lp.process(n) * rumble_env * wave * 2.6;
            // Chasquido inicial del rayo.
            let crack = (crack_lp.process(n) - crack_hp.process(n)) * (-t * 6.0).exp() * 1.2;
            out[idx] += (rumble + crack) * force;
        }
    }
}

/// Loop de ambiente climático (lluvia, viento o tormenta), periódico.
///
/// El lecho de ruido se sintetiza con un poco de cola extra y se crossfadea
/// sobre el comienzo (igual que la tribuna), así la costura no hace click. Las
/// gotas de lluvia y la modulación del viento se agregan después de recortar al
/// largo exacto del loop: las gotas se suman de forma circular y la modulación
/// usa ciclos enteros, de modo que la periodicidad se mantiene.
pub fn render_ambience_loop(kind: AmbienceKind, sample_rate: u32) -> Vec<f32> {
    let sample_rate = sample_rate.max(1);
    let sr = sample_rate as f32;
    let loop_len = ((AMBIENCE_LOOP_SECONDS * sr) as usize).max(2);
    // El crossfade de la costura necesita cola extra al final.
    let fade = ((0.25 * sr) as usize).max(1).min(loop_len);
    let total = loop_len + fade;
    let mut samples = match kind {
        AmbienceKind::Rain => rain_bed(total, sample_rate),
        AmbienceKind::Wind => wind_bed(total, sample_rate),
        AmbienceKind::Storm => storm_bed(total, sample_rate),
    };
    // Crossfade de la cola sobre el comienzo: el loop queda continuo.
    for i in 0..fade {
        let w = i as f32 / fade as f32;
        samples[i] = samples[i] * w + samples[loop_len + i] * (1.0 - w);
    }
    samples.truncate(loop_len);
    match kind {
        AmbienceKind::Rain => {
            add_rain_droplets(&mut samples, sample_rate);
            modulate_rain(&mut samples);
        }
        AmbienceKind::Wind => modulate_wind(&mut samples),
        AmbienceKind::Storm => {
            add_rain_droplets(&mut samples, sample_rate);
            add_thunder(&mut samples, sample_rate);
            modulate_storm(&mut samples);
        }
    }
    normalize(&mut samples, AMBIENCE_PEAK);
    samples
}

/// Suma una nota corta: ataque rápido, caída exponencial y release al final.
///
/// El release garantiza que la nota llegue a cero antes de terminar, así que
/// nunca deja un escalón entre el final del loop y su comienzo.
fn add_note(
    out: &mut [f32],
    sample_rate: u32,
    start: f32,
    duration: f32,
    freq: f32,
    amp: f32,
    decay: f32,
) {
    let sr = sample_rate.max(1) as f32;
    let first = (start * sr) as usize;
    let count = (duration * sr) as usize;
    let attack = ((0.008 * sr) as usize).max(1);
    let release = ((0.05 * sr) as usize).max(1);
    let mut phase = 0.0f32;
    for k in 0..count {
        let idx = first + k;
        if idx >= out.len() {
            break;
        }
        let t = k as f32 / sr;
        let env_attack = (k as f32 / attack as f32).min(1.0);
        let env_release = ((count - k) as f32 / release as f32).min(1.0);
        let env = env_attack * env_release * (-t * decay).exp();
        phase += TAU * freq / sr;
        out[idx] += phase.sin() * env * amp;
    }
}

/// Suma un acorde sostenido con ataque y release lentos (pad).
fn add_pad(
    out: &mut [f32],
    sample_rate: u32,
    start: f32,
    duration: f32,
    notes: [f32; 3],
    amp: f32,
) {
    let sr = sample_rate.max(1) as f32;
    let first = (start * sr) as usize;
    let count = (duration * sr) as usize;
    let attack = ((0.3 * sr) as usize).max(1);
    let release = ((0.35 * sr) as usize).max(1);
    let mut phases = [0.0f32; 3];
    for k in 0..count {
        let idx = first + k;
        if idx >= out.len() {
            break;
        }
        let env =
            (k as f32 / attack as f32).min(1.0) * ((count - k) as f32 / release as f32).min(1.0);
        let mut value = 0.0f32;
        for (phase, note) in phases.iter_mut().zip(notes.iter()) {
            *phase += TAU * note / sr;
            value += phase.sin();
        }
        out[idx] += value * env * amp / 3.0;
    }
}

/// Suma un golpe de shaker en banda aguda, corto y determinista.
fn add_shaker(out: &mut [f32], sample_rate: u32, start: f32, noise: &mut Noise, amp: f32) {
    let sr = sample_rate.max(1) as f32;
    let first = (start * sr) as usize;
    let count = (0.06 * sr) as usize;
    let mut lp = LowPass::new(6000.0, sample_rate);
    let mut hp = LowPass::new(2500.0, sample_rate);
    for k in 0..count {
        let idx = first + k;
        if idx >= out.len() {
            break;
        }
        let t = k as f32 / sr;
        let n = noise.next();
        let bright = lp.process(n) - hp.process(n);
        out[idx] += bright * (-t * 70.0).exp() * amp;
    }
}

/// Música de menú procedural en loop, en la pista principal.
///
/// Es un loop de 8 s (4 compases a 120 BPM sobre Am–F–C–G). Todas las notas
/// terminan dentro de su compás, así que la costura del loop queda en silencio
/// y no hace click al repetir.
pub fn render_menu_music(sample_rate: u32) -> Vec<f32> {
    render_menu_music_track(MenuTrack::Main, sample_rate)
}

/// Música de menú para una pista, en loop y de forma determinista.
///
/// Todas las pistas miden lo mismo ([`MENU_MUSIC_LOOP_SECONDS`]) y dejan la
/// costura en silencio, así que el mezclador puede cambiarlas al repetir sin
/// que se escuche un corte.
pub fn render_menu_music_track(track: MenuTrack, sample_rate: u32) -> Vec<f32> {
    let sample_rate = sample_rate.max(1);
    let frames = (MENU_MUSIC_LOOP_SECONDS * sample_rate as f32) as usize;
    let mut out = vec![0.0f32; frames];
    match track {
        MenuTrack::Main => menu_music_main(&mut out, sample_rate),
        MenuTrack::Calm => menu_music_calm(&mut out, sample_rate),
        MenuTrack::Tension => menu_music_tension(&mut out, sample_rate),
        MenuTrack::Victory => menu_music_victory(&mut out, sample_rate),
    }
    normalize(&mut out, MUSIC_PEAK);
    out
}

/// Tema principal: pad de acordes, bajo, arpegio y shaker.
fn menu_music_main(out: &mut [f32], sample_rate: u32) {
    let bar = MENU_MUSIC_LOOP_SECONDS / 4.0; // 2 s por compás
    let beat = bar / 4.0; // 0,5 s
    let chords = [
        [220.0f32, 261.63, 329.63], // Am
        [174.61, 220.0, 261.63],    // F
        [261.63, 329.63, 392.0],    // C
        [196.0, 246.94, 293.66],    // G
    ];
    let roots = [110.0f32, 87.31, 130.81, 98.0];
    let mut noise = Noise::new(0x3131_0001);
    for (bar_index, chord) in chords.iter().enumerate() {
        let start = bar_index as f32 * bar;
        // Pad sostenido del acorde.
        add_pad(out, sample_rate, start, bar, *chord, 0.30);
        for beat_index in 0..4 {
            let at = start + beat_index as f32 * beat;
            // Bajo en cada tiempo.
            add_note(
                out,
                sample_rate,
                at,
                beat * 0.9,
                roots[bar_index],
                0.22,
                3.0,
            );
            // Shaker en los contratiempos.
            add_shaker(out, sample_rate, at + beat * 0.5, &mut noise, 0.05);
        }
        // Arpegio de corcheas, una octava arriba del acorde.
        for step in 0..8 {
            let note = chord[[0usize, 1, 2, 1][step % 4]] * 2.0;
            add_note(
                out,
                sample_rate,
                start + step as f32 * (beat / 2.0),
                beat * 0.42,
                note,
                0.10,
                7.0,
            );
        }
    }
}

/// Versión tranquila: acordes largos, bajo sostenido y melodía dispersa.
fn menu_music_calm(out: &mut [f32], sample_rate: u32) {
    let bar = MENU_MUSIC_LOOP_SECONDS / 4.0;
    let chords = [
        [261.63f32, 329.63, 392.0], // C
        [220.0, 261.63, 329.63],    // Am7
        [174.61, 220.0, 261.63],    // Fmaj7
        [196.0, 246.94, 293.66],    // G
    ];
    let roots = [130.81f32, 110.0, 87.31, 98.0];
    for (bar_index, chord) in chords.iter().enumerate() {
        let start = bar_index as f32 * bar;
        add_pad(out, sample_rate, start, bar, *chord, 0.34);
        // Bajo largo: una nota por compás.
        add_note(
            out,
            sample_rate,
            start,
            bar * 0.9,
            roots[bar_index],
            0.20,
            1.6,
        );
        // Melodía dispersa: dos notas suaves por compás, una octava arriba.
        for (k, degree) in [1usize, 2].iter().enumerate() {
            let at = start + 0.4 + k as f32 * 0.8;
            add_note(out, sample_rate, at, 0.7, chord[*degree] * 2.0, 0.10, 2.4);
        }
    }
}

/// Versión tensa: menor, pulso grave obstinado y arpegio staccato.
fn menu_music_tension(out: &mut [f32], sample_rate: u32) {
    let bar = MENU_MUSIC_LOOP_SECONDS / 4.0;
    let beat = bar / 4.0;
    let chords = [
        [146.83f32, 174.61, 220.0], // Dm
        [116.54, 146.83, 174.61],   // Bb
        [98.0, 116.54, 146.83],     // Gm
        [110.0, 138.59, 164.81],    // A
    ];
    let roots = [73.42f32, 58.27, 49.0, 55.0];
    let mut noise = Noise::new(0x7E45_0001);
    for (bar_index, chord) in chords.iter().enumerate() {
        let start = bar_index as f32 * bar;
        add_pad(out, sample_rate, start, bar, *chord, 0.24);
        for step in 0..8 {
            let at = start + step as f32 * (beat / 2.0);
            // Pulso grave obstinado.
            add_note(
                out,
                sample_rate,
                at,
                beat * 0.35,
                roots[bar_index],
                0.16,
                7.0,
            );
            // Arpegio staccato una octava arriba.
            add_note(
                out,
                sample_rate,
                at + beat * 0.25,
                beat * 0.18,
                chord[step % 3] * 2.0,
                0.07,
                14.0,
            );
            if step % 2 == 0 {
                add_shaker(out, sample_rate, at, &mut noise, 0.035);
            }
        }
    }
}

/// Versión triunfal: fanfarria mayor, bajo caminante y redoble de tambor.
fn menu_music_victory(out: &mut [f32], sample_rate: u32) {
    let bar = MENU_MUSIC_LOOP_SECONDS / 4.0;
    let beat = bar / 4.0;
    let chords = [
        [261.63f32, 329.63, 392.0], // C
        [196.0, 246.94, 293.66],    // G
        [220.0, 261.63, 329.63],    // Am
        [174.61, 220.0, 261.63],    // F
    ];
    let roots = [130.81f32, 98.0, 110.0, 87.31];
    let mut noise = Noise::new(0x71C7_0001);
    for (bar_index, chord) in chords.iter().enumerate() {
        let start = bar_index as f32 * bar;
        add_pad(out, sample_rate, start, bar, *chord, 0.28);
        for beat_index in 0..4 {
            let at = start + beat_index as f32 * beat;
            // Bajo caminante en cada tiempo.
            add_note(
                out,
                sample_rate,
                at,
                beat * 0.8,
                roots[bar_index],
                0.20,
                4.0,
            );
            add_shaker(out, sample_rate, at + beat * 0.5, &mut noise, 0.04);
        }
        // Fanfarria ascendente sobre el acorde, una octava arriba.
        for (k, degree) in [0usize, 1, 2, 1].iter().enumerate() {
            add_note(
                out,
                sample_rate,
                start + k as f32 * (beat * 0.75),
                beat * 0.6,
                chord[*degree] * 2.0,
                0.12,
                5.0,
            );
        }
        // Redoble que cierra el compás.
        for k in 0..4 {
            add_shaker(
                out,
                sample_rate,
                start + bar - 0.25 + k as f32 * 0.06,
                &mut noise,
                0.05,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Cantos de tribuna
// ---------------------------------------------------------------------------

/// Agrega una sílaba cantada de tribuna: voz con armónicos, vibrato y release
/// exacto a cero.
fn add_chant_note(
    out: &mut [f32],
    sample_rate: u32,
    start: f32,
    duration: f32,
    freq: f32,
    amp: f32,
) {
    let sr = sample_rate.max(1) as f32;
    let first = (start * sr) as usize;
    let count = (duration * sr) as usize;
    if count == 0 {
        return;
    }
    let mut phases = [0.0f32; 3];
    // Segunda voz levemente desafinada: engorda el coro (no suena a sintetizador
    // solista). La diferencia de fase es de pocos cents, así que no desafina.
    let mut chorus_phase = 0.0f32;
    for k in 0..count {
        let idx = first + k;
        if idx >= out.len() {
            break;
        }
        let t = k as f32 / sr;
        let attack = (k as f32 / (0.03 * sr).max(1.0)).min(1.0);
        let release = ((count - k) as f32 / (0.10 * sr).max(1.0)).min(1.0);
        let env = attack * release * (-t * 0.8).exp();
        let vibrato = 1.0 + 0.012 * (TAU * 5.5 * t).sin();
        let mut value = 0.0f32;
        for (harmonic, phase) in phases.iter_mut().enumerate() {
            *phase += TAU * freq * vibrato * (harmonic + 1) as f32 / sr;
            value += phase.sin() / ((harmonic + 1) as f32 * 1.2);
        }
        chorus_phase += TAU * freq * 1.0025 * vibrato / sr;
        value += 0.45 * chorus_phase.sin();
        out[idx] += value * env * amp;
    }
}

/// Agrega un acorde cantado: la nota base y sus intervalos (ratios de frecuencia).
///
/// Es la armonía de la tribuna: la melodía nunca va sola, la acompaña el acorde
/// de la hinchada. Los intervalos más agudos suenan más bajos, como un coro.
fn add_chant_harmony(
    out: &mut [f32],
    sample_rate: u32,
    start: f32,
    duration: f32,
    freq: f32,
    amp: f32,
    intervals: &[f32],
) {
    for (k, interval) in intervals.iter().enumerate() {
        add_chant_note(
            out,
            sample_rate,
            start + 0.008 * k as f32,
            duration,
            freq * interval,
            amp / (1.0 + k as f32 * 0.7),
        );
    }
}

/// Agrega un drone sostenido de tribuna (tónica o quinta) con entrada y salida
/// suaves, vibrato lento y sin cortes: mantiene la tonalidad de toda la vuelta.
fn add_chant_drone(out: &mut [f32], sample_rate: u32, freq: f32, amp: f32) {
    let sr = sample_rate.max(1) as f32;
    let count = out.len();
    if count == 0 {
        return;
    }
    let seconds = count as f32 / sr;
    let mut phase = 0.0f32;
    for (k, sample) in out.iter_mut().enumerate() {
        let t = k as f32 / sr;
        let attack = (t / 0.8).min(1.0);
        let release = ((seconds - t) / 1.0).clamp(0.0, 1.0);
        let vibrato = 1.0 + 0.006 * (TAU * 4.0 * t).sin();
        phase += TAU * freq * vibrato / sr;
        *sample += phase.sin() * attack * release * amp;
    }
}

/// Agrega una palma seca en una posición exacta (determinista).
fn add_clap_at(out: &mut [f32], sample_rate: u32, start: f32, amp: f32, seed: u32) {
    let sr = sample_rate.max(1) as f32;
    let first = (start * sr) as usize;
    let count = ((0.025 * sr) as usize).max(4);
    let mut noise = Noise::new(seed);
    let mut lp = LowPass::new(3000.0, sample_rate);
    let mut hp = LowPass::new(900.0, sample_rate);
    for k in 0..count {
        let idx = first + k;
        if idx >= out.len() {
            break;
        }
        let t = k as f32 / sr;
        let env = (k as f32 / (0.001 * sr).max(1.0)).min(1.0) * (-t * 140.0).exp();
        let n = noise.next();
        out[idx] += (lp.process(n) - hp.process(n)) * env * amp;
    }
}

/// Agrega un pisotón grave de tribuna en una posición exacta.
fn add_stomp_at(out: &mut [f32], sample_rate: u32, start: f32, amp: f32) {
    let sr = sample_rate.max(1) as f32;
    let first = (start * sr) as usize;
    let count = ((0.12 * sr) as usize).max(8);
    let mut phase = 0.0f32;
    for k in 0..count {
        let idx = first + k;
        if idx >= out.len() {
            break;
        }
        let t = k as f32 / sr;
        let attack = (k as f32 / (0.004 * sr).max(1.0)).min(1.0);
        let env = attack * (-t * 30.0).exp();
        phase += TAU * (70.0 - 30.0 * t).max(20.0) / sr;
        out[idx] += phase.sin() * env * amp;
    }
}

/// Agrega un silbido colectivo: tono agudo con vibrato y algo de aire.
fn add_chant_whistle(
    out: &mut [f32],
    sample_rate: u32,
    start: f32,
    duration: f32,
    freq: f32,
    amp: f32,
) {
    let sr = sample_rate.max(1) as f32;
    let first = (start * sr) as usize;
    let count = (duration * sr) as usize;
    if count == 0 {
        return;
    }
    let mut noise = Noise::new(0x3B1D_0001);
    let mut air_lp = LowPass::new(4000.0, sample_rate);
    let mut air_hp = LowPass::new(2000.0, sample_rate);
    let mut phase = 0.0f32;
    for k in 0..count {
        let idx = first + k;
        if idx >= out.len() {
            break;
        }
        let t = k as f32 / sr;
        let attack = (k as f32 / (0.05 * sr).max(1.0)).min(1.0);
        let release = ((count - k) as f32 / (0.15 * sr).max(1.0)).min(1.0);
        let vibrato = 1.0 + 0.02 * (TAU * 6.0 * t).sin();
        phase += TAU * freq * vibrato / sr;
        let n = noise.next();
        let air = (air_lp.process(n) - air_hp.process(n)) * 0.15;
        out[idx] += (phase.sin() * 0.7 + air) * attack * release * amp;
    }
}

/// Canto de cancha: frases de "olé" que rotan con la ronda y el momento.
fn chant_song(out: &mut [f32], voice: StandVoice, mood: CrowdMood, round: u32, sample_rate: u32) {
    let root = match voice {
        StandVoice::Home => 196.0,
        StandVoice::Away => 174.61,
    };
    let energy = 0.55 + 0.45 * mood.intensity();
    let mood_shift = (mood.intensity() * 2.0).round() as usize;
    let scale = [1.0f32, 1.125, 1.25, 1.5, 1.6875, 2.0];
    // Progresión sobre la escala: tónica, dominante, mediante y supertónica.
    // Da movimiento armónico sin perder la tonalidad.
    let progression = [0usize, 3, 2, 1];
    // La tercera define el color: menor en calma, mayor cuando hay empuje.
    let third = match mood {
        CrowdMood::Calm => 1.2,
        _ => 1.25,
    };
    // Drone de tónica: la tonalidad se mantiene toda la vuelta (estable) aunque
    // las frases cambien ronda a ronda.
    add_chant_drone(out, sample_rate, root, 0.07 * energy);
    add_chant_drone(out, sample_rate, root * 1.5, 0.035 * energy);
    let phrase_len = CHANT_LOOP_SECONDS / 4.0;
    for phrase in 0..4 {
        let start = phrase as f32 * phrase_len;
        let variant = (round as usize + phrase + mood_shift) % 3;
        // Dinámica de la frase: crece hacia la mitad del loop y afloja al final.
        let dynamics = 0.75 + 0.25 * (0.5 + 0.5 * (TAU * phrase as f32 / 4.0 - 1.2).sin());
        let degree = progression[(phrase + round as usize) % progression.len()];
        let base = root * scale[degree];
        // Acorde sostenido debajo de la frase: la tribuna armoniza el canto.
        add_chant_harmony(
            out,
            sample_rate,
            start,
            phrase_len * 0.9,
            base,
            0.15 * energy * dynamics,
            &[1.0, third, 1.5],
        );
        // Cada variante cambia las sílabas: el loop nunca se repite igual.
        let syllables: &[(f32, f32, usize)] = match variant {
            0 => &[(0.0, 0.55, 0), (0.75, 0.45, 2), (1.35, 0.5, 1)],
            1 => &[(0.0, 0.45, 1), (0.6, 0.5, 3), (1.25, 0.55, 2)],
            _ => &[(0.0, 0.5, 2), (0.65, 0.4, 1), (1.2, 0.6, 4)],
        };
        for &(offset, duration, degree) in syllables {
            let freq = base * scale[degree % scale.len()] * (1.0 + 0.01 * phrase as f32);
            add_chant_note(
                out,
                sample_rate,
                start + offset,
                duration,
                freq,
                0.42 * energy * dynamics,
            );
            // Quinta de la hinchada: armonía simple y "de cancha".
            add_chant_note(
                out,
                sample_rate,
                start + offset + 0.01,
                duration,
                freq * 1.5,
                0.18 * energy * dynamics,
            );
        }
        // Palmas en los contratiempos, con más ganas cuanto más intenso.
        for (k, at) in [0.25f32, 1.0, 1.5].iter().enumerate() {
            let seed = 0x50A6_0001 + (phrase * 4 + k) as u32;
            add_clap_at(out, sample_rate, start + at, 0.30 * energy * dynamics, seed);
        }
    }
}

/// Aplausos rítmicos: patrón de palmas y pisotones que rota con la ronda.
fn chant_claps(out: &mut [f32], voice: StandVoice, mood: CrowdMood, round: u32, sample_rate: u32) {
    let energy = 0.5 + 0.5 * mood.intensity();
    let beat = 0.5f32;
    let offset = voice.beat_offset();
    let root = match voice {
        StandVoice::Home => 146.83,
        StandVoice::Away => 130.81,
    };
    let accents = [
        1.0f32, 0.5, 0.8, 0.5, 1.0, 0.5, 0.8, 0.5, 1.0, 0.5, 0.8, 0.5, 1.0, 0.9, 0.8, 0.9,
    ];
    let rotation = round as usize % accents.len();
    let mood_shift = (mood.intensity() * 2.0).round() as usize;
    for step in 0..16 {
        // El desplazamiento por equipo da la vuelta al loop sin perder eventos.
        let at = (step as f32 * beat + offset) % CHANT_LOOP_SECONDS;
        let accent = accents[(step + rotation + mood_shift) % accents.len()] * energy;
        // Grito de tribuna sobre los golpes fuertes ("¡dale!"), en coro.
        if step % 4 == 0 {
            add_chant_harmony(
                out,
                sample_rate,
                at,
                0.24,
                root * if step % 8 == 0 { 1.0 } else { 1.5 },
                0.14 * accent,
                &[1.0, 1.5],
            );
        }
        add_clap_at(
            out,
            sample_rate,
            at,
            0.5 * accent,
            0xC1A9_0001 + step as u32,
        );
        if step % 4 == 0 {
            add_stomp_at(out, sample_rate, at, 0.5 * energy);
        }
    }
}

/// Silbidos colectivos: llamada y respuesta entre dos grupos de la tribuna.
fn chant_whistles(
    out: &mut [f32],
    voice: StandVoice,
    mood: CrowdMood,
    round: u32,
    sample_rate: u32,
) {
    let energy = 0.5 + 0.5 * mood.intensity();
    let root = match voice {
        StandVoice::Home => 2600.0,
        StandVoice::Away => 2350.0,
    };
    let mood_shift = (mood.intensity() * 2.0).round() as usize;
    let calls = [
        (0.2f32, 0.5f32),
        (1.2, 0.4),
        (2.6, 0.6),
        (4.0, 0.5),
        (5.2, 0.4),
        (6.4, 0.7),
    ];
    for (k, &(start, duration)) in calls.iter().enumerate() {
        // Dos grupos alternados: la ronda intercambia quién llama.
        let group = (k + round as usize + mood_shift) % 2;
        // El momento estira la altura: más tensión, silbido más agudo.
        let pitch = 1.0 + 0.04 * mood.intensity();
        let freq = root * pitch * if group == 0 { 1.0 } else { 0.88 };
        add_chant_whistle(out, sample_rate, start, duration, freq, 0.55 * energy);
        // Respuesta armónica del otro grupo, una quinta arriba y más suave.
        add_chant_whistle(
            out,
            sample_rate,
            start + 0.03,
            duration * 0.85,
            freq * 1.5,
            0.2 * energy,
        );
    }
}

/// Himno: acordes largos, llamada del solista y respuesta del coro.
///
/// Es el patrón más armónico del repertorio: la tribuna sostiene un acorde a
/// cuatro voces por frase y contesta con una melodía corta. La progresión rota
/// con la ronda (nunca es el mismo himno dos veces) y el momento decide la
/// energía y el color de la tercera (menor en calma, mayor con empuje).
fn chant_anthem(out: &mut [f32], voice: StandVoice, mood: CrowdMood, round: u32, sample_rate: u32) {
    let root = match voice {
        StandVoice::Home => 174.61,
        StandVoice::Away => 155.56,
    };
    let energy = 0.55 + 0.45 * mood.intensity();
    let mood_shift = (mood.intensity() * 2.0).round() as usize;
    let scale = [1.0f32, 1.125, 1.25, 1.5, 1.6875, 2.0];
    // Progresión de himno: tónica, dominante, relativa menor y subdominante.
    let progression = [0usize, 4, 2, 3];
    let third = match mood {
        CrowdMood::Calm => 1.2,
        _ => 1.25,
    };
    // Drone de tónica y quinta: mantiene la tonalidad toda la vuelta.
    add_chant_drone(out, sample_rate, root, 0.06 * energy);
    add_chant_drone(out, sample_rate, root * 1.5, 0.03 * energy);
    let phrase_len = CHANT_LOOP_SECONDS / 4.0;
    for phrase in 0..4 {
        let start = phrase as f32 * phrase_len;
        let degree = progression[(phrase + round as usize + mood_shift) % progression.len()];
        let base = root * scale[degree];
        // Acorde sostenido a cuatro voces: la tribuna canta el himno.
        add_chant_harmony(
            out,
            sample_rate,
            start,
            phrase_len * 0.85,
            base,
            0.22 * energy,
            &[1.0, third, 1.5, 2.0],
        );
        // Llamada del solista al abrir la frase.
        add_chant_note(
            out,
            sample_rate,
            start + 0.05,
            0.5,
            base * 2.0,
            0.35 * energy,
        );
        // Respuesta del coro en contratiempo, con variante por ronda y frase.
        let response: &[(f32, f32, usize)] = match (round as usize + phrase) % 3 {
            0 => &[(0.8, 0.35, 2), (1.25, 0.5, 1)],
            1 => &[(0.7, 0.4, 1), (1.15, 0.55, 3)],
            _ => &[(0.9, 0.45, 3), (1.4, 0.4, 2)],
        };
        for &(offset, duration, degree) in response {
            add_chant_note(
                out,
                sample_rate,
                start + offset,
                duration,
                base * scale[degree % scale.len()],
                0.30 * energy,
            );
        }
        // Pisotones lentos del himno y una palma en el último tiempo.
        add_stomp_at(out, sample_rate, start, 0.35 * energy);
        add_stomp_at(out, sample_rate, start + phrase_len * 0.5, 0.25 * energy);
        add_clap_at(
            out,
            sample_rate,
            start + phrase_len * 0.75,
            0.30 * energy,
            0xA17E_0001 + phrase as u32 + round,
        );
    }
}

/// Loop de canto de tribuna, periódico y con variación interna.
///
/// - `voice`: variación por equipo (tonalidad, timbre y desplazamiento rítmico).
/// - `mood`: variación por momento (energía, frases y densidad).
/// - `round`: rota las frases; dos loops consecutivos nunca son idénticos.
///
/// Es determinista: los mismos argumentos devuelven exactamente las mismas
/// muestras. Los bordes se funden a cero para que el loop empalme sin click.
pub fn render_chant_loop(
    chant: Chant,
    voice: StandVoice,
    mood: CrowdMood,
    round: u32,
    sample_rate: u32,
) -> Vec<f32> {
    let sample_rate = sample_rate.max(1);
    let frames = ((CHANT_LOOP_SECONDS * sample_rate as f32) as usize).max(2);
    let mut out = vec![0.0f32; frames];
    match chant {
        Chant::Song => chant_song(&mut out, voice, mood, round, sample_rate),
        Chant::Clap => chant_claps(&mut out, voice, mood, round, sample_rate),
        Chant::Whistle => chant_whistles(&mut out, voice, mood, round, sample_rate),
        Chant::Anthem => chant_anthem(&mut out, voice, mood, round, sample_rate),
    }
    // Fundido corto en los bordes: garantiza la costura silenciosa del loop.
    let edge = ((0.02 * sample_rate as f32) as usize)
        .max(1)
        .min(frames / 2);
    for i in 0..edge {
        let w = i as f32 / edge as f32;
        out[i] *= w;
        out[frames - 1 - i] *= w;
    }
    normalize(&mut out, CHANT_PEAK);
    out
}

/// Condición del césped que tiñe el foley del partido.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PitchCondition {
    /// Césped seco: roce áspero y apagado.
    #[default]
    Dry,
    /// Césped húmedo: roce más brillante y salpicado.
    Wet,
}

impl PitchCondition {
    /// Cantidad de condiciones.
    pub const COUNT: usize = 2;

    /// Todas las condiciones.
    pub const ALL: [PitchCondition; PitchCondition::COUNT] =
        [PitchCondition::Dry, PitchCondition::Wet];

    /// Índice estable de la condición.
    pub fn index(self) -> usize {
        match self {
            PitchCondition::Dry => 0,
            PitchCondition::Wet => 1,
        }
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            PitchCondition::Dry => "Césped seco",
            PitchCondition::Wet => "Césped húmedo",
        }
    }

    /// Condición que corresponde al clima ambiental activo.
    ///
    /// Lluvia y tormenta mojan el césped; despejado y viento (nieve) lo dejan
    /// seco. El mapeo vive acá para que la app no tenga que saberlo.
    pub fn from_ambience(kind: Option<AmbienceKind>) -> Self {
        match kind {
            Some(AmbienceKind::Rain) | Some(AmbienceKind::Storm) => PitchCondition::Wet,
            _ => PitchCondition::Dry,
        }
    }
}

/// Golpe de foley del partido (no musical): roce con el pasto y metal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoleySound {
    /// Barrida: roce largo del botín contra el pasto.
    SlideTackle,
    /// Pase raso: golpe corto y rodada de la pelota.
    GroundPass,
    /// Pique: zancada corta con varios apoyos.
    Sprint,
    /// Impacto metálico resonante del balón en poste o travesaño.
    WoodworkImpact,
}

impl FoleySound {
    /// Cantidad de golpes de foley.
    pub const COUNT: usize = 4;

    /// Todos los golpes de foley.
    pub const ALL: [FoleySound; FoleySound::COUNT] = [
        FoleySound::SlideTackle,
        FoleySound::GroundPass,
        FoleySound::Sprint,
        FoleySound::WoodworkImpact,
    ];

    /// Índice estable del golpe.
    pub fn index(self) -> usize {
        match self {
            FoleySound::SlideTackle => 0,
            FoleySound::GroundPass => 1,
            FoleySound::Sprint => 2,
            FoleySound::WoodworkImpact => 3,
        }
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            FoleySound::SlideTackle => "Barrida",
            FoleySound::GroundPass => "Pase raso",
            FoleySound::Sprint => "Pique",
            FoleySound::WoodworkImpact => "Impacto en el poste",
        }
    }

    /// Duración del golpe, en segundos.
    pub fn duration_seconds(self) -> f32 {
        match self {
            FoleySound::SlideTackle => 0.35,
            FoleySound::GroundPass => 0.18,
            FoleySound::Sprint => 0.60,
            FoleySound::WoodworkImpact => 0.80,
        }
    }
}

/// Pico al que se normaliza cada foley (deja margen para mezclar varios).
const FOLEY_PEAK: f32 = 0.8;

/// Genera el foley de un golpe, teñido por la condición del césped.
///
/// Es determinista: mismos argumentos, mismas muestras. El clima cambia los
/// filtros del roce con el pasto (la humedad aporta agudos y salpicadura); el
/// impacto del poste es metal y no depende del césped.
pub fn render_foley(foley: FoleySound, pitch: PitchCondition, sample_rate: u32) -> Vec<f32> {
    let sample_rate = sample_rate.max(1);
    let frames = frames_for(foley.duration_seconds(), sample_rate);
    let mut samples = match foley {
        FoleySound::SlideTackle => foley_slide(frames, sample_rate, pitch),
        FoleySound::GroundPass => foley_pass(frames, sample_rate, pitch),
        FoleySound::Sprint => foley_sprint(frames, sample_rate, pitch),
        FoleySound::WoodworkImpact => foley_woodwork(frames, sample_rate),
    };
    samples.resize(frames, 0.0);
    normalize(&mut samples, FOLEY_PEAK);
    samples
}

/// Corte del ruido de roce según el césped (húmedo = más brillante).
fn pitch_cutoff(pitch: PitchCondition, dry_hz: f32, wet_hz: f32) -> f32 {
    match pitch {
        PitchCondition::Dry => dry_hz,
        PitchCondition::Wet => wet_hz,
    }
}

/// Barrida: roce largo del botín con el cuerpo grave del golpe.
fn foley_slide(frames: usize, sample_rate: u32, pitch: PitchCondition) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let wet = pitch == PitchCondition::Wet;
    let cutoff = pitch_cutoff(pitch, 800.0, 2_800.0);
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x51D3_0001);
    let mut band = LowPass::new(cutoff, sample_rate);
    let mut body = LowPass::new(if wet { 260.0 } else { 140.0 }, sample_rate);
    let mut thump_phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let env = smooth_step(t, 0.0, 0.03) * (1.0 - smooth_step(t, dur * 0.65, dur));
        let n = noise.next();
        let friction = band.process(n) - body.process(n);
        // El pasto húmedo salpica (cola aguda); el seco raspa y se apaga antes.
        let texture = if wet {
            friction * ((-t * 8.0).exp() * 1.5 + (-t * 40.0).exp() * 0.8)
        } else {
            friction * (-t * 16.0).exp()
        };
        thump_phase += TAU * (68.0 + 30.0 * (-t * 12.0).exp()) / sr;
        let thump = thump_phase.sin() * (-t * 12.0).exp() * 0.6;
        out.push((texture + thump) * env);
    }
    out
}

/// Pase raso: golpe corto de la pelota y rodada sobre el pasto.
fn foley_pass(frames: usize, sample_rate: u32, pitch: PitchCondition) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let wet = pitch == PitchCondition::Wet;
    let cutoff = pitch_cutoff(pitch, 500.0, 1_900.0);
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x9A55_0001);
    let mut roll = LowPass::new(cutoff, sample_rate);
    let mut body = LowPass::new(120.0, sample_rate);
    let mut phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let hit = attack_decay(t, 0.004, 26.0);
        let rolling = smooth_step(t, 0.0, 0.01) * (1.0 - smooth_step(t, dur * 0.5, dur));
        let n = noise.next();
        let texture = roll.process(n) - body.process(n);
        phase += TAU * (95.0 + 60.0 * (-t * 30.0).exp()) / sr;
        let thump = phase.sin() * (-t * 26.0).exp() * 0.8;
        // La humedad hace que la pelota patine: más roce agudo y más largo.
        let texture_gain = if wet { 1.3 } else { 0.8 };
        out.push(thump * hit + texture * rolling * texture_gain);
    }
    out
}

/// Pique: varios apoyos cortos, cada uno con su golpe y su roce.
fn foley_sprint(frames: usize, sample_rate: u32, pitch: PitchCondition) -> Vec<f32> {
    let sr = sample_rate as f32;
    let dur = frames as f32 / sr;
    let wet = pitch == PitchCondition::Wet;
    let cutoff = pitch_cutoff(pitch, 900.0, 2_600.0);
    let steps = 6;
    let step_seconds = dur / steps as f32;
    let mut out = vec![0.0f32; frames];
    let mut noise = Noise::new(0x5B17_0001);
    let mut band = LowPass::new(cutoff, sample_rate);
    let mut body = LowPass::new(180.0, sample_rate);
    for step in 0..steps {
        let start = step as f32 * step_seconds;
        let strength = 0.6 + 0.4 * (step as f32 / steps as f32);
        let mut phase = 0.0f32;
        for (i, slot) in out.iter_mut().enumerate() {
            let t = i as f32 / sr;
            let dt = t - start;
            if !(0.0..=step_seconds * 1.1).contains(&dt) {
                continue;
            }
            let env = attack_decay(dt, 0.003, if wet { 26.0 } else { 38.0 });
            let n = noise.next();
            let texture = (band.process(n) - body.process(n)) * env * strength;
            phase += TAU * (90.0 + 40.0 * (-dt * 30.0).exp()) / sr;
            let thump = phase.sin() * (-dt * 30.0).exp() * 0.7 * strength;
            *slot += texture + thump;
        }
    }
    out
}

/// Impacto en poste o travesaño: modos inarmónicos de un tubo metálico.
///
/// No depende del césped: el clima tiñe el roce con el pasto, no el metal.
fn foley_woodwork(frames: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut out = Vec::with_capacity(frames);
    let mut noise = Noise::new(0x9051_0002);
    let mut click = LowPass::new(5_000.0, sample_rate);
    // Parciales inarmónicos con su decaimiento y su peso.
    let modes = [
        (523.0f32, 3.0f32, 1.0f32),
        (1244.0, 4.5, 0.7),
        (1871.0, 6.0, 0.5),
        (2637.0, 8.0, 0.35),
        (3311.0, 10.0, 0.25),
    ];
    let mut phases = [0.0f32; 5];
    let mut thud_phase = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / sr;
        let transient = click.process(noise.next()) * (-t * 300.0).exp() * 0.9;
        let mut ring = 0.0f32;
        for (k, (freq, decay, amp)) in modes.iter().enumerate() {
            phases[k] += TAU * freq / sr;
            ring += phases[k].sin() * (-t * decay).exp() * amp;
        }
        thud_phase += TAU * (62.0 + 40.0 * (-t * 18.0).exp()) / sr;
        let thud = thud_phase.sin() * (-t * 16.0).exp() * 0.6;
        out.push(transient + thud + ring * 0.4);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_deterministic() {
        let mut a = Noise::new(7);
        let mut b = Noise::new(7);
        for _ in 0..1000 {
            assert_eq!(a.next(), b.next());
        }
    }

    #[test]
    fn crowd_loop_is_periodic_and_bounded() {
        let sr = 44_100;
        let crowd = render_crowd_loop(sr);
        assert_eq!(crowd.len(), CROWD_LOOP_SECONDS as usize * sr as usize);
        assert!(crowd.iter().all(|s| s.abs() <= 1.0));
        // La costura es continua: el último sample empalma con el primero.
        let seam = (crowd[0] - crowd[crowd.len() - 1]).abs();
        assert!(seam < 0.2, "costura del loop demasiado grande: {seam}");
        // Hay señal real, no silencio.
        let peak = crowd.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.4, "loop de tribuna casi mudo: pico {peak}");
    }

    #[test]
    fn ambience_loops_are_seamless_bounded_and_distinct() {
        let sr = 44_100;
        let expected = (AMBIENCE_LOOP_SECONDS * sr as f32) as usize;
        let mut loops = Vec::new();
        for kind in AmbienceKind::ALL {
            let samples = render_ambience_loop(kind, sr);
            assert_eq!(samples.len(), expected, "{kind:?}: largo inesperado");
            assert!(
                samples.iter().all(|s| s.abs() <= 1.0),
                "{kind:?} fuera de rango"
            );
            // La costura empalma: el último sample continúa en el primero.
            let seam = (samples[0] - samples[samples.len() - 1]).abs();
            assert!(seam < 0.1, "{kind:?}: costura del loop {seam}");
            let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.3, "{kind:?}: loop casi mudo (pico {peak})");
            assert_eq!(
                samples,
                render_ambience_loop(kind, sr),
                "{kind:?} no es determinista"
            );
            loops.push(samples);
        }
        for i in 0..loops.len() {
            for j in (i + 1)..loops.len() {
                assert_ne!(loops[i], loops[j], "dos ambientes suenan igual");
            }
        }
    }

    #[test]
    fn ambience_renders_at_other_sample_rates_too() {
        let sr = 8_000;
        for kind in AmbienceKind::ALL {
            let samples = render_ambience_loop(kind, sr);
            assert_eq!(samples.len(), (AMBIENCE_LOOP_SECONDS * sr as f32) as usize);
            assert!(samples.iter().all(|s| s.abs() <= 1.0));
            assert_eq!(samples, render_ambience_loop(kind, sr));
            // A 8 kHz el siseo es relativamente más agudo y el salto normal
            // entre muestras vecinas es mayor: la costura se exige estricta a
            // la tasa real del motor (ver el test de 44,1 kHz).
            let seam = (samples[0] - samples[samples.len() - 1]).abs();
            assert!(seam < 0.25, "{kind:?} a 8 kHz: costura {seam}");
        }
    }

    #[test]
    fn chant_loops_are_deterministic_bounded_and_seamless() {
        let sr = 8_000;
        let expected = (CHANT_LOOP_SECONDS * sr as f32) as usize;
        for chant in Chant::ALL {
            for voice in StandVoice::ALL {
                for mood in CrowdMood::ALL {
                    let samples = render_chant_loop(chant, voice, mood, 0, sr);
                    assert_eq!(
                        samples.len(),
                        expected,
                        "{chant:?}/{voice:?}/{mood:?}: largo inesperado"
                    );
                    assert!(samples.iter().all(|s| s.abs() <= 1.0));
                    // La costura queda en silencio: el loop empalma sin click.
                    let seam = (samples[0] - samples[samples.len() - 1]).abs();
                    assert!(seam < 0.05, "{chant:?}: costura {seam}");
                    let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
                    assert!(peak > 0.2, "{chant:?}: casi mudo (pico {peak})");
                    assert_eq!(
                        samples,
                        render_chant_loop(chant, voice, mood, 0, sr),
                        "{chant:?} no es determinista"
                    );
                }
            }
        }
    }

    #[test]
    fn chant_varies_with_round_voice_and_moment() {
        let sr = 8_000;
        for chant in Chant::ALL {
            let base = render_chant_loop(chant, StandVoice::Home, CrowdMood::Calm, 0, sr);
            assert_ne!(
                base,
                render_chant_loop(chant, StandVoice::Home, CrowdMood::Calm, 1, sr),
                "{chant:?}: la ronda no varía el patrón (bucle monótono)"
            );
            assert_ne!(
                base,
                render_chant_loop(chant, StandVoice::Away, CrowdMood::Calm, 0, sr),
                "{chant:?}: el equipo no varía el patrón"
            );
            assert_ne!(
                base,
                render_chant_loop(chant, StandVoice::Home, CrowdMood::Goal, 0, sr),
                "{chant:?}: el momento no varía el patrón"
            );
        }
    }

    /// Energía de una frecuencia en una señal (Goertzel con ventana de Hann).
    ///
    /// La ventana reduce la fuga entre armónicos vecinos, así que sirve para
    /// comparar "hay un tono acá" contra "acá sólo hay ruido".
    fn tone_energy(samples: &[f32], sample_rate: u32, freq: f32) -> f64 {
        let n = samples.len().max(1);
        let coeff = 2.0 * (TAU * freq / sample_rate as f32).cos() as f64;
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for (i, sample) in samples.iter().enumerate() {
            let window = 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos();
            let s0 = *sample as f64 * window as f64 + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        s1 * s1 + s2 * s2 - coeff * s1 * s2
    }

    #[test]
    fn crowd_loops_sing_a_harmonic_chord() {
        let sr = 8_000;
        for mood in CrowdMood::ALL {
            let samples = render_crowd_loop_for(mood, sr);
            let texture = crowd_texture(mood);
            let loop_seconds = samples.len() as f32 / sr as f32;
            for freq in texture.chord {
                // La frecuencia cae en la grilla del loop: es un tono exacto.
                let tuned = (freq * loop_seconds).round() / loop_seconds;
                let chord = tone_energy(&samples, sr, tuned);
                // Dos hertz al lado ya no es parte del acorde: ahí sólo hay ruido.
                let noise = tone_energy(&samples, sr, tuned + 2.0);
                assert!(
                    chord > noise * 2.0,
                    "{mood:?}: {tuned} Hz no canta sobre el murmullo ({chord} vs {noise})"
                );
            }
        }
    }

    #[test]
    fn chant_song_keeps_the_tonic_across_rounds() {
        let sr = 8_000;
        let root = 196.0;
        let mut tonic_energies = Vec::new();
        let mut loops = Vec::new();
        for round in 0..4 {
            let samples =
                render_chant_loop(Chant::Song, StandVoice::Home, CrowdMood::Calm, round, sr);
            let tonic = tone_energy(&samples, sr, root);
            let fifth = tone_energy(&samples, sr, root * 1.5);
            // Un semitono arriba no pertenece a la escala del canto.
            let off = tone_energy(&samples, sr, root * 1.06);
            assert!(tonic > off * 3.0, "ronda {round}: la tónica no manda");
            assert!(fifth > off, "ronda {round}: falta la quinta de la hinchada");
            // Participación de la tónica en la energía total: comparable entre
            // rondas aunque cada una se normalice con su propio pico.
            let total: f64 = samples
                .iter()
                .map(|sample| (*sample as f64) * (*sample as f64))
                .sum();
            tonic_energies.push(tonic / total.max(1e-12));
            loops.push(samples);
        }
        // La tonalidad se mantiene estable ronda a ronda...
        let max = tonic_energies.iter().cloned().fold(0.0f64, f64::max);
        let min = tonic_energies.iter().cloned().fold(f64::MAX, f64::min);
        assert!(
            min > max * 0.5,
            "la tónica perdió peso entre rondas: {min} vs {max}"
        );
        // ...aunque el patrón cambia (no es un bucle idéntico).
        assert!(
            loops.windows(2).all(|pair| pair[0] != pair[1]),
            "el canto no varía entre rondas"
        );
    }

    #[test]
    fn anthem_chant_is_harmonic_and_distinct_from_song() {
        let sr = 8_000;
        let anthem = render_chant_loop(Chant::Anthem, StandVoice::Home, CrowdMood::Attack, 0, sr);
        let song = render_chant_loop(Chant::Song, StandVoice::Home, CrowdMood::Attack, 0, sr);
        assert_ne!(anthem, song, "el himno suena igual que el canto");
        let loop_seconds = anthem.len() as f32 / sr as f32;
        let tuned = |freq: f32| (freq * loop_seconds).round() / loop_seconds;
        let root = 174.61;
        // Un semitono arriba no pertenece a la armonía del himno.
        let off = tone_energy(&anthem, sr, tuned(root * 1.06));
        for ratio in [1.0f32, 1.5] {
            let energy = tone_energy(&anthem, sr, tuned(root * ratio));
            assert!(
                energy > off * 2.0,
                "el himno no canta {ratio}x la tónica ({energy} vs {off})"
            );
        }
    }

    #[test]
    fn menu_tracks_are_distinct_seamless_and_deterministic() {
        let sr = 8_000;
        let expected = (MENU_MUSIC_LOOP_SECONDS * sr as f32) as usize;
        let mut tracks = Vec::new();
        for track in MenuTrack::ALL {
            let samples = render_menu_music_track(track, sr);
            assert_eq!(samples.len(), expected, "{track:?}: largo inesperado");
            assert!(
                samples.iter().all(|s| s.abs() <= 1.0),
                "{track:?} fuera de rango"
            );
            // La costura empalma: el final del loop continúa en el comienzo.
            let seam = (samples[0] - samples[samples.len() - 1]).abs();
            assert!(seam < 0.05, "{track:?}: costura {seam}");
            let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.2, "{track:?}: casi muda (pico {peak})");
            assert_eq!(
                samples,
                render_menu_music_track(track, sr),
                "{track:?} no es determinista"
            );
            tracks.push(samples);
        }
        for i in 0..tracks.len() {
            for j in (i + 1)..tracks.len() {
                assert_ne!(tracks[i], tracks[j], "dos pistas de menú suenan igual");
            }
        }
        // El tema principal es el que expone la API histórica.
        assert_eq!(render_menu_music(sr), tracks[0]);
    }

    #[test]
    fn menu_track_catalog_rotates() {
        assert_eq!(MenuTrack::ALL.len(), MenuTrack::COUNT);
        let mut track = MenuTrack::Main;
        for _ in 0..MenuTrack::COUNT {
            track = track.next();
        }
        assert_eq!(track, MenuTrack::Main, "la rotación de pistas no cierra");
        let mut labels: Vec<&str> = MenuTrack::ALL.iter().map(|t| t.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), MenuTrack::COUNT);
    }

    #[test]
    fn thunder_is_only_in_the_storm() {
        let sr = 8_000;
        let storm = render_ambience_loop(AmbienceKind::Storm, sr);
        let rain = render_ambience_loop(AmbienceKind::Rain, sr);
        let wind = render_ambience_loop(AmbienceKind::Wind, sr);
        assert_ne!(storm, rain);
        assert_ne!(storm, wind);
        // La tormenta tiene más energía grave (truenos) que la lluvia: se mide
        // pasando ambas por un pasabajos y comparando la energía resultante.
        let low_energy = |samples: &[f32]| {
            let mut lp = LowPass::new(120.0, sr);
            let sum: f64 = samples
                .iter()
                .map(|s| {
                    let low = lp.process(*s) as f64;
                    low * low
                })
                .sum();
            sum
        };
        assert!(
            low_energy(&storm) > low_energy(&rain),
            "la tormenta no aporta más grave que la lluvia"
        );
    }

    #[test]
    fn foley_catalog_is_complete() {
        assert_eq!(FoleySound::ALL.len(), FoleySound::COUNT);
        assert_eq!(PitchCondition::ALL.len(), PitchCondition::COUNT);
        let mut indices: Vec<usize> = FoleySound::ALL.iter().map(|f| f.index()).collect();
        indices.sort_unstable();
        indices.dedup();
        assert_eq!(indices.len(), FoleySound::COUNT);
        let mut labels: Vec<&str> = FoleySound::ALL.iter().map(|f| f.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), FoleySound::COUNT);
        for foley in FoleySound::ALL {
            assert!(foley.duration_seconds() > 0.0);
        }
        // El clima activo decide el césped.
        assert_eq!(PitchCondition::from_ambience(None), PitchCondition::Dry);
        assert_eq!(
            PitchCondition::from_ambience(Some(AmbienceKind::Wind)),
            PitchCondition::Dry
        );
        assert_eq!(
            PitchCondition::from_ambience(Some(AmbienceKind::Rain)),
            PitchCondition::Wet
        );
        assert_eq!(
            PitchCondition::from_ambience(Some(AmbienceKind::Storm)),
            PitchCondition::Wet
        );
        assert_ne!(
            PitchCondition::Dry.label(),
            PitchCondition::Wet.label(),
            "las condiciones deben distinguirse en la UI"
        );
    }

    #[test]
    fn foley_is_deterministic_and_bounded() {
        let sr = 8_000;
        for foley in FoleySound::ALL {
            for pitch in PitchCondition::ALL {
                let samples = render_foley(foley, pitch, sr);
                let expected = (foley.duration_seconds() * sr as f32) as usize;
                assert_eq!(samples.len(), expected, "{foley:?}/{pitch:?}: largo");
                assert!(
                    samples.iter().all(|sample| sample.abs() <= 1.0),
                    "{foley:?}/{pitch:?} fuera de rango"
                );
                let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
                assert!(peak > 0.2, "{foley:?}/{pitch:?}: casi mudo");
                assert_eq!(
                    samples,
                    render_foley(foley, pitch, sr),
                    "{foley:?}/{pitch:?} no es determinista"
                );
            }
        }
    }

    #[test]
    fn wet_pitch_is_brighter_than_dry() {
        let crossings = |samples: &[f32]| {
            samples
                .windows(2)
                .filter(|pair| (pair[0] >= 0.0) != (pair[1] >= 0.0))
                .count()
        };
        let sr = 8_000;
        for foley in [
            FoleySound::SlideTackle,
            FoleySound::GroundPass,
            FoleySound::Sprint,
        ] {
            let dry = render_foley(foley, PitchCondition::Dry, sr);
            let wet = render_foley(foley, PitchCondition::Wet, sr);
            assert_ne!(dry, wet, "{foley:?}: el clima no cambió el foley");
            assert!(
                crossings(&wet) > crossings(&dry),
                "{foley:?}: el césped húmedo no suena más brillante"
            );
        }
        // El metal del poste no lo tiñe el césped.
        assert_eq!(
            render_foley(FoleySound::WoodworkImpact, PitchCondition::Dry, sr),
            render_foley(FoleySound::WoodworkImpact, PitchCondition::Wet, sr)
        );
    }

    #[test]
    fn woodwork_impact_resonates_and_is_distinct() {
        let sr = 44_100;
        let impact = render_foley(FoleySound::WoodworkImpact, PitchCondition::Dry, sr);
        // El ataque es el pico; después la resonancia sigue sonando.
        let half = impact.len() / 2;
        let tail_peak = impact[half..].iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(tail_peak > 0.01, "el impacto no resuena: cola {tail_peak}");
        for foley in [
            FoleySound::SlideTackle,
            FoleySound::GroundPass,
            FoleySound::Sprint,
        ] {
            assert_ne!(
                impact,
                render_foley(foley, PitchCondition::Dry, sr),
                "{foley:?} suena igual que el poste"
            );
        }
        // La resonancia se mantiene determinista entre llamadas.
        assert_eq!(
            impact,
            render_foley(FoleySound::WoodworkImpact, PitchCondition::Dry, sr)
        );
    }
}
