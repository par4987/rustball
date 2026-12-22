//! Demo de la voz del relato: detecta el motor TTS disponible, sintetiza una
//! línea y, si hay voz, la guarda como WAV escuchable.
//!
//! No abre dispositivo de audio: sirve para verificar la detección de
//! Piper/SAPI y la síntesis en esta máquina.
//!
//! Uso: `cargo run -p rb-audio --example voice_demo`

use rb_audio::{Commentary, Scoreline, StadiumEvent, VoiceEngine, SAMPLE_RATE};

fn main() {
    let mut voice = VoiceEngine::from_environment(SAMPLE_RATE);
    println!("motor de voz: {:?}", voice.backend());
    println!("disponible: {}", voice.is_available());
    if let Some(notice) = voice.notice() {
        println!("aviso: {notice}");
    }

    let mut commentary = Commentary::with_teams("Río Plate", "Boca del Sur");
    let line = commentary
        .on_event(
            StadiumEvent::Goal { home: true },
            600.0,
            Scoreline::new(1, 0),
        )
        .expect("el relato está prendido");
    println!("relato: {}", line.text);

    voice.set_prefix("Relator");
    if voice.enqueue_line(&line) {
        // La síntesis corre en un worker: acá esperamos el clip (herramienta).
        match voice.wait_for_clip(std::time::Duration::from_secs(10)) {
            Some(clip) => {
                let path = rb_core::testing::tmp_root().join("rustball_voice_demo.wav");
                match std::fs::write(&path, clip.to_wav(SAMPLE_RATE)) {
                    Ok(()) => println!(
                        "clip de {} muestras escrito en {}",
                        clip.samples.len(),
                        path.display()
                    ),
                    Err(error) => println!("no se pudo escribir el WAV: {error}"),
                }
            }
            None => println!("el motor no pudo sintetizar la frase (fallback a texto)"),
        }
    } else {
        println!("sin voz disponible: el relato queda como texto");
    }
}
