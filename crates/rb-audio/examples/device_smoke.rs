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

use rb_audio::{
    AmbienceKind, AudioBus, AudioEngine, Chant, CrowdMood, CrowdReaction, MenuTrack, Scoreline,
    Sound, StadiumEvent, StandVoice,
};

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

    // Eventos del partido: la tribuna reacciona a cada jugada. El marcador
    // tensiona la mezcla (local perdiendo) y cada evento deja su línea de
    // relato en la cola.
    engine.set_scoreline(Scoreline::new(0, 1));
    engine.set_commentary_teams("Río Plate", "Boca del Sur");
    let mut clock = 12.0f32;
    for event in [
        StadiumEvent::Shot { on_target: true },
        StadiumEvent::Save,
        StadiumEvent::Foul,
        StadiumEvent::Corner,
        StadiumEvent::Penalty,
        StadiumEvent::Card { red: false },
        StadiumEvent::AddedTime,
        StadiumEvent::FullTime,
    ] {
        if let Some(line) = engine.call_event(event, clock) {
            println!("relato agendado [{}]: {}", line.clock_label(), line.text);
        }
        for _ in 0..12 {
            engine.update();
            sleep(Duration::from_millis(20));
        }
        while let Some(line) = engine.next_commentary(clock + 1.0) {
            println!("relato [{}]: {}", line.clock_label(), line.text);
        }
        clock += 4.0;
    }
    engine.set_scoreline(Scoreline::new(2, 1));

    // Cantos de tribuna: canto, aplausos y silbidos, alternando equipo y
    // momento. Cada vuelta del loop rota la frase.
    engine.set_stand_voice(StandVoice::Home);
    engine.set_crowd_mood(CrowdMood::Attack);
    for chant in Chant::ALL {
        engine.set_stand_chant(Some(chant));
        for _ in 0..15 {
            engine.update();
            sleep(Duration::from_millis(20));
        }
    }
    engine.set_stand_chant(None);

    // Rotación automática de cantos: el fondo de tribuna cambia solo.
    engine.set_auto_chant(true);
    for _ in 0..20 {
        engine.update();
        sleep(Duration::from_millis(20));
    }
    engine.set_auto_chant(false);
    engine.set_stand_chant(None);

    // Ambiente climático: lluvia, tormenta con truenos, cambio a viento y
    // apagado con fundidos.
    engine.set_weather_ambience(Some(AmbienceKind::Rain));
    for _ in 0..20 {
        engine.update();
        sleep(Duration::from_millis(20));
    }
    engine.set_weather_ambience(Some(AmbienceKind::Storm));
    for _ in 0..30 {
        engine.update();
        sleep(Duration::from_millis(20));
    }
    engine.set_weather_ambience(Some(AmbienceKind::Wind));
    for _ in 0..30 {
        engine.update();
        sleep(Duration::from_millis(20));
    }
    engine.set_weather_ambience(None);

    // Música de menú en loop, con pistas y volumen por bus.
    engine.set_bus_volume(AudioBus::Music, 0.6);
    engine.start_menu_music_track(MenuTrack::Calm);
    for _ in 0..10 {
        engine.update();
        sleep(Duration::from_millis(20));
    }
    engine.set_menu_music_track(MenuTrack::Tension);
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
