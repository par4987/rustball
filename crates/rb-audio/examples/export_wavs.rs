//! Exporta todos los efectos, los loops de tribuna por humor, los cantos de
//! tribuna, los ambientes climáticos y la música de menú a WAV para escuchar y
//! hacer QA.
//!
//! Uso:
//! `cargo run -p rb-audio --example export_wavs [directorio-de-salida]`
//!
//! Si no se indica directorio se usa la carpeta temporal del sistema.

use std::fs;
use std::path::{Path, PathBuf};

use rb_audio::{
    encode_wav, render_ambience_loop, render_chant_loop, render_crowd_loop, render_crowd_loop_for,
    render_menu_music, render_menu_music_track, render_sound, AmbienceKind, Chant, CrowdMood,
    MenuTrack, Sound, StandVoice, SAMPLE_RATE,
};

fn write_wav(base: &Path, name: &str, samples: &[f32]) {
    let path = base.join(format!("{name}.wav"));
    fs::write(&path, encode_wav(samples, SAMPLE_RATE)).expect("no se pudo escribir el WAV");
    println!("{}", path.display());
}

fn main() {
    let base = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| rb_core::testing::tmp_root().join("rustball-audio-qa"));
    fs::create_dir_all(&base).expect("no se pudo crear el directorio de salida");

    for sound in Sound::ALL {
        write_wav(
            &base,
            &format!("{sound:?}"),
            &render_sound(sound, SAMPLE_RATE),
        );
    }

    write_wav(&base, "Crowd", &render_crowd_loop(SAMPLE_RATE));
    for mood in CrowdMood::ALL {
        write_wav(
            &base,
            &format!("Crowd-{mood:?}"),
            &render_crowd_loop_for(mood, SAMPLE_RATE),
        );
    }
    // Cantos de tribuna: patrón, equipo y momento (dos rondas para escuchar
    // cómo cambia la frase al repetir el loop).
    for chant in Chant::ALL {
        for voice in StandVoice::ALL {
            for mood in CrowdMood::ALL {
                for round in 0..2 {
                    write_wav(
                        &base,
                        &format!("Chant-{chant:?}-{voice:?}-{mood:?}-r{round}"),
                        &render_chant_loop(chant, voice, mood, round, SAMPLE_RATE),
                    );
                }
            }
        }
    }
    for kind in AmbienceKind::ALL {
        write_wav(
            &base,
            &format!("Ambience-{kind:?}"),
            &render_ambience_loop(kind, SAMPLE_RATE),
        );
    }
    write_wav(&base, "MenuMusic", &render_menu_music(SAMPLE_RATE));
    for track in MenuTrack::ALL {
        write_wav(
            &base,
            &format!("MenuMusic-{track:?}"),
            &render_menu_music_track(track, SAMPLE_RATE),
        );
    }
}
