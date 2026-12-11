//! Síntesis determinista y pura de los efectos y del ambiente de tribuna.
//!
//! No depende del reloj, del azar del sistema ni de estado global: el "ruido"
//! sale de un xorshift con semilla fija, así que dos llamadas con los mismos
//! argumentos devuelven exactamente las mismas muestras. Eso permite testear
//! todo sin abrir un dispositivo de audio.

use std::f32::consts::TAU;

use crate::{AmbienceKind, CrowdMood, Sound};

/// Duración del loop de ambiente de tribuna, en segundos.
pub const CROWD_LOOP_SECONDS: f32 = 4.0;

/// Duración del loop de ambiente climático, en segundos.
pub const AMBIENCE_LOOP_SECONDS: f32 = 4.0;

/// Duración del loop de música de menú, en segundos (4 compases a 120 BPM).
pub const MENU_MUSIC_LOOP_SECONDS: f32 = 8.0;

/// Pico al que se normaliza cada efecto: deja margen para mezclar varios.
const SOUND_PEAK: f32 = 0.85;
/// Pico del loop de tribuna (el ambiente va por debajo de los efectos).
const CROWD_PEAK: f32 = 0.55;
/// Pico del loop de ambiente climático (aún más bajo que la tribuna).
const AMBIENCE_PEAK: f32 = 0.45;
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
}

fn crowd_texture(mood: CrowdMood) -> CrowdTexture {
    match mood {
        CrowdMood::Calm => CrowdTexture {
            seed: 0xC0FF_EE01,
            low_pass_hz: 700.0,
            rumble_hz: 120.0,
            low_gain: 0.7,
            high_gain: 0.9,
            cycles: [1.0, 3.0],
            depths: [0.12, 0.10],
        },
        CrowdMood::Attack => CrowdTexture {
            seed: 0xA77A_0001,
            low_pass_hz: 1150.0,
            rumble_hz: 150.0,
            low_gain: 0.6,
            high_gain: 1.1,
            cycles: [4.0, 9.0],
            depths: [0.15, 0.12],
        },
        CrowdMood::Goal => CrowdTexture {
            seed: 0x60A1_0001,
            low_pass_hz: 1700.0,
            rumble_hz: 180.0,
            low_gain: 0.5,
            high_gain: 1.3,
            cycles: [7.0, 17.0],
            depths: [0.20, 0.15],
        },
    }
}

/// Pico del loop según el humor: cuanto más intenso, más fuerte suena.
fn crowd_peak(mood: CrowdMood) -> f32 {
    let factor = match mood {
        CrowdMood::Calm => 1.0,
        CrowdMood::Attack => 1.1,
        CrowdMood::Goal => 1.3,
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

/// Loop de ambiente climático (lluvia o viento), perfectamente periódico.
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
    };
    // Crossfade de la cola sobre el comienzo: el loop queda continuo.
    for i in 0..fade {
        let w = i as f32 / fade as f32;
        samples[i] = samples[i] * w + samples[loop_len + i] * (1.0 - w);
    }
    samples.truncate(loop_len);
    match kind {
        AmbienceKind::Rain => add_rain_droplets(&mut samples, sample_rate),
        AmbienceKind::Wind => modulate_wind(&mut samples),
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

/// Música de menú procedural en loop: pad de acordes, bajo, arpegio y shaker.
///
/// Es un loop de 8 s (4 compases a 120 BPM sobre Am–F–C–G). Todas las notas
/// terminan dentro de su compás, así que la costura del loop queda en silencio
/// y no hace click al repetir.
pub fn render_menu_music(sample_rate: u32) -> Vec<f32> {
    let sample_rate = sample_rate.max(1);
    let sr = sample_rate as f32;
    let frames = (MENU_MUSIC_LOOP_SECONDS * sr) as usize;
    let mut out = vec![0.0f32; frames];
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
        add_pad(&mut out, sample_rate, start, bar, *chord, 0.30);
        for beat_index in 0..4 {
            let at = start + beat_index as f32 * beat;
            // Bajo en cada tiempo.
            add_note(
                &mut out,
                sample_rate,
                at,
                beat * 0.9,
                roots[bar_index],
                0.22,
                3.0,
            );
            // Shaker en los contratiempos.
            add_shaker(&mut out, sample_rate, at + beat * 0.5, &mut noise, 0.05);
        }
        // Arpegio de corcheas, una octava arriba del acorde.
        for step in 0..8 {
            let note = chord[[0usize, 1, 2, 1][step % 4]] * 2.0;
            add_note(
                &mut out,
                sample_rate,
                start + step as f32 * (beat / 2.0),
                beat * 0.42,
                note,
                0.10,
                7.0,
            );
        }
    }
    normalize(&mut out, MUSIC_PEAK);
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
        for kind in [crate::AmbienceKind::Rain, crate::AmbienceKind::Wind] {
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
        assert_ne!(loops[0], loops[1], "lluvia y viento suenan igual");
    }

    #[test]
    fn ambience_renders_at_other_sample_rates_too() {
        let sr = 8_000;
        for kind in [crate::AmbienceKind::Rain, crate::AmbienceKind::Wind] {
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
}
