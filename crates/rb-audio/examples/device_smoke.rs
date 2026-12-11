//! Smoke test del backend de reproducción: abre el dispositivo, encola
//! buffers y lo cierra limpio. Sirve para QA manual de `waveOut`.
//!
//! Por defecto corre en silencio (volumen 0); con `--audible` reproduce de
//! verdad un golpe, el silbato, la tribuna con sus humores y reacciones, el
//! ambiente climático y la música de menú.
//!
//! Uso: `cargo run -p rb-audio --example device_smoke [-- --audible]`

use std::thread::sleep;
use std::time::Duration;

use rb_audio::{AmbienceKind, AudioEngine, CrowdMood, CrowdReaction, Sound};

fn main() {
    let audible = std::env::args().any(|arg| arg == "--audible");
    let mut engine = AudioEngine::new().expect("no se pudo abrir el dispositivo");
    println!("dispositivo abierto: {}", engine.is_available());
    engine.set_volume(if audible { 0.5 } else { 0.0 });

    engine.play(Sound::Kick);
    sleep(Duration::from_millis(150));
    engine.update();

    engine.play(Sound::Whistle);
    engine.start_crowd();
    for _ in 0..20 {
        engine.update();
        sleep(Duration::from_millis(20));
    }

    // La tribuna reacciona al ataque y al gol con transiciones suaves.
    for mood in [CrowdMood::Attack, CrowdMood::Goal] {
        engine.set_crowd_mood(mood);
        for _ in 0..10 {
            engine.update();
            sleep(Duration::from_millis(20));
        }
    }

    // Reacciones de tribuna: abucheo, ovación y murmullo.
    for reaction in CrowdReaction::ALL {
        engine.react_crowd(reaction);
        for _ in 0..10 {
            engine.update();
            sleep(Duration::from_millis(20));
        }
    }

    // Ambiente climático: lluvia, cambio a viento y apagado con fundidos.
    engine.set_weather_ambience(Some(AmbienceKind::Rain));
    for _ in 0..20 {
        engine.update();
        sleep(Duration::from_millis(20));
    }
    engine.set_weather_ambience(Some(AmbienceKind::Wind));
    for _ in 0..30 {
        engine.update();
        sleep(Duration::from_millis(20));
    }
    engine.set_weather_ambience(None);

    // Música de menú en loop, con fundido de entrada y salida.
    engine.start_menu_music();
    for _ in 0..10 {
        engine.update();
        sleep(Duration::from_millis(20));
    }
    engine.stop_menu_music();

    engine.stop_crowd();
    for _ in 0..20 {
        engine.update();
        sleep(Duration::from_millis(20));
    }

    drop(engine);
    println!("backend cerrado limpio");
}
