//! Opciones de sonido de la app: carga y guardado de la configuración de buses.
//!
//! [`rb_audio::AudioConfig`] guarda volumen y mute de cada bus del mezclador en
//! un archivo de texto chico (`saves/audio.cfg`), separado de la configuración
//! de pantalla (`display.json`) y del guardado del mundo. Al arrancar se aplica
//! al motor de audio y cada cambio del menú de opciones se persiste al instante.

use std::path::{Path, PathBuf};

use rb_audio::AudioConfig;

/// Nombre del archivo de configuración de audio dentro de `saves/`.
pub const AUDIO_FILE: &str = "audio.cfg";

/// Ruta del archivo de configuración de audio en `dir`.
pub fn audio_path(dir: &Path) -> PathBuf {
    dir.join(AUDIO_FILE)
}

/// Lee la configuración guardada.
///
/// Si no hay archivo (primera ejecución) o está roto se usan los valores por
/// defecto: el juego arranca con sonido en vez de fallar por una preferencia.
pub fn load(dir: &Path) -> AudioConfig {
    AudioConfig::load(audio_path(dir)).unwrap_or_default()
}

/// Persiste la configuración (crea el directorio de guardado si hace falta).
pub fn save(dir: &Path, config: &AudioConfig) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    config.save(audio_path(dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_audio::AudioBus;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball_audio_settings_{name}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn missing_file_falls_back_to_the_defaults() {
        let dir = temp_dir("missing");
        let config = load(&dir);
        assert_eq!(config, AudioConfig::default());
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = temp_dir("roundtrip");
        let mut config = AudioConfig::new();
        config.set_volume(AudioBus::Music, 0.35);
        config.set_muted(AudioBus::Crowd, true);
        save(&dir, &config).expect("guardar");
        assert_eq!(load(&dir), config);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_file_falls_back_to_the_defaults() {
        let dir = temp_dir("broken");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(audio_path(&dir), "no es una configuración").unwrap();
        assert_eq!(load(&dir), AudioConfig::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
