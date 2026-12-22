//! Configuración de audio persistida: volúmenes y mutes por bus.
//!
//! El juego guarda las opciones de sonido en un archivo de texto chico con
//! encabezado de versión. El formato es a propósito simple y estable:
//!
//! ```text
//! rb-audio-settings 1
//! bus.master.volume=0.700
//! bus.master.muted=0
//! bus.effects.volume=1.000
//! bus.effects.muted=0
//! voice.speed=1.500
//! ...
//! ```
//!
//! Las claves desconocidas se ignoran (una versión nueva puede agregar opciones
//! sin romper a las viejas), los valores inválidos son error y lo que falta se
//! completa con los valores por defecto. [`AudioConfig::save`] y
//! [`AudioConfig::load`] lo leen y escriben del disco.

use std::path::Path;

use crate::AudioBus;

/// Primera línea del archivo: nombre y versión del formato.
pub const AUDIO_SETTINGS_HEADER: &str = "rb-audio-settings 1";

/// Volumen maestro por defecto (el mismo con el que arranca el mezclador).
pub const DEFAULT_MASTER_VOLUME: f32 = 0.7;

/// Velocidad de relato por defecto (~1,5x: la voz llega con la jugada).
pub const DEFAULT_COMMENTARY_SPEED: f32 = 1.5;

/// Velocidad mínima aceptada para el relato.
pub const MIN_COMMENTARY_SPEED: f32 = 0.5;

/// Velocidad máxima aceptada para el relato (más que esto no se entiende).
pub const MAX_COMMENTARY_SPEED: f32 = 2.5;

/// Volúmenes y mutes de todos los buses de audio.
///
/// Es el estado persistible de las opciones de sonido:
/// [`crate::AudioEngine::config`] lo lee del motor y
/// [`crate::AudioEngine::apply_config`] lo aplica.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioConfig {
    volumes: [f32; AudioBus::COUNT],
    mutes: [bool; AudioBus::COUNT],
    commentary_speed: f32,
}

impl AudioConfig {
    /// Bus que maneja el volumen del relato.
    ///
    /// El relato suena por el bus de voz, así que su volumen se configura como
    /// el de cualquier otro bus (y se guarda en el mismo archivo).
    pub const COMMENTARY_BUS: AudioBus = AudioBus::Voice;

    /// Configuración por defecto: maestro a [`DEFAULT_MASTER_VOLUME`], el resto
    /// de los buses al máximo y nada muteado.
    pub fn new() -> Self {
        let mut config = Self {
            volumes: [1.0; AudioBus::COUNT],
            mutes: [false; AudioBus::COUNT],
            commentary_speed: DEFAULT_COMMENTARY_SPEED,
        };
        config.volumes[AudioBus::Master.index()] = DEFAULT_MASTER_VOLUME;
        config
    }

    /// Volumen de un bus, en [0, 1].
    pub fn volume(&self, bus: AudioBus) -> f32 {
        self.volumes[bus.index()]
    }

    /// ¿El bus está muteado?
    pub fn muted(&self, bus: AudioBus) -> bool {
        self.mutes[bus.index()]
    }

    /// Volumen del relato en [0, 1].
    pub fn commentary_volume(&self) -> f32 {
        self.volume(Self::COMMENTARY_BUS)
    }

    /// Ajusta el volumen del relato (se recorta a [0, 1]).
    pub fn set_commentary_volume(&mut self, volume: f32) {
        self.set_volume(Self::COMMENTARY_BUS, volume);
    }

    /// Velocidad del relato (1.0 = normal, 1.5 = 50% más rápido).
    ///
    /// Se aplica al PCM de la voz (ver [`crate::VoiceEngine::set_speed`]) y se
    /// guarda en el mismo archivo que los volúmenes.
    pub fn commentary_speed(&self) -> f32 {
        self.commentary_speed
    }

    /// Ajusta la velocidad del relato.
    ///
    /// Se recorta a [`MIN_COMMENTARY_SPEED`]..=[`MAX_COMMENTARY_SPEED`]; un
    /// valor no finito (NaN/infinito) vuelve al valor por defecto.
    pub fn set_commentary_speed(&mut self, speed: f32) {
        self.commentary_speed = if speed.is_finite() {
            speed.clamp(MIN_COMMENTARY_SPEED, MAX_COMMENTARY_SPEED)
        } else {
            DEFAULT_COMMENTARY_SPEED
        };
    }

    /// Ajusta el volumen de un bus (se recorta a [0, 1]).
    pub fn set_volume(&mut self, bus: AudioBus, volume: f32) {
        self.volumes[bus.index()] = volume.clamp(0.0, 1.0);
    }

    /// Mutea o desmutea un bus.
    pub fn set_muted(&mut self, bus: AudioBus, muted: bool) {
        self.mutes[bus.index()] = muted;
    }

    /// Vuelve un bus a su valor por defecto.
    pub fn reset_bus(&mut self, bus: AudioBus) {
        self.volumes[bus.index()] = if bus == AudioBus::Master {
            DEFAULT_MASTER_VOLUME
        } else {
            1.0
        };
        self.mutes[bus.index()] = false;
    }

    /// Serializa la configuración al formato de texto.
    pub fn encode(&self) -> String {
        let mut out = String::from(AUDIO_SETTINGS_HEADER);
        out.push('\n');
        out.push_str(&format!("voice.speed={:.3}\n", self.commentary_speed()));
        for bus in AudioBus::ALL {
            out.push_str(&format!(
                "bus.{}.volume={:.3}\n",
                bus.key(),
                self.volume(bus)
            ));
            out.push_str(&format!(
                "bus.{}.muted={}\n",
                bus.key(),
                u8::from(self.muted(bus))
            ));
        }
        out
    }

    /// Parsea una configuración serializada.
    ///
    /// Acepta comentarios (`#`) y líneas en blanco, ignora claves desconocidas
    /// y completa con los valores por defecto lo que no aparezca. Rechaza un
    /// encabezado faltante o de otra versión, líneas sin `=` y valores
    /// inválidos o fuera de rango.
    pub fn decode(text: &str) -> Result<Self, String> {
        let mut config = Self::new();
        let mut header_seen = false;
        for (number, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if !header_seen {
                if line != AUDIO_SETTINGS_HEADER {
                    return Err(format!(
                        "línea {}: se esperaba el encabezado «{}», no «{}»",
                        number + 1,
                        AUDIO_SETTINGS_HEADER,
                        line
                    ));
                }
                header_seen = true;
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(format!("línea {}: falta el «=» en «{}»", number + 1, line));
            };
            let key = key.trim();
            let value = value.trim();
            if key == "voice.speed" {
                let speed: f32 = value
                    .parse()
                    .map_err(|_| format!("línea {}: velocidad inválida «{}»", number + 1, value))?;
                if !(MIN_COMMENTARY_SPEED..=MAX_COMMENTARY_SPEED).contains(&speed) {
                    return Err(format!(
                        "línea {}: velocidad fuera de rango «{}»",
                        number + 1,
                        value
                    ));
                }
                config.set_commentary_speed(speed);
                continue;
            }
            let mut parts = key.split('.');
            if parts.next() != Some("bus") {
                continue; // clave desconocida: se ignora
            }
            let (Some(slug), Some(field), None) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            let Some(bus) = AudioBus::ALL.iter().copied().find(|bus| bus.key() == slug) else {
                continue;
            };
            match field {
                "volume" => {
                    let volume: f32 = value.parse().map_err(|_| {
                        format!("línea {}: volumen inválido «{}»", number + 1, value)
                    })?;
                    if !(0.0..=1.0).contains(&volume) {
                        return Err(format!(
                            "línea {}: volumen fuera de rango «{}»",
                            number + 1,
                            value
                        ));
                    }
                    config.set_volume(bus, volume);
                }
                "muted" => {
                    let muted = match value {
                        "0" | "false" => false,
                        "1" | "true" => true,
                        _ => {
                            return Err(format!("línea {}: mute inválido «{}»", number + 1, value))
                        }
                    };
                    config.set_muted(bus, muted);
                }
                _ => {} // campo desconocido: se ignora
            }
        }
        if !header_seen {
            return Err("configuración vacía: falta el encabezado".to_string());
        }
        Ok(config)
    }

    /// Guarda la configuración en `path`.
    pub fn save(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::write(path, self.encode())
    }

    /// Carga la configuración de `path`.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let text = std::fs::read_to_string(path.as_ref())
            .map_err(|error| format!("no se pudo leer la configuración: {error}"))?;
        Self::decode(&text)
    }
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_matches_the_mixer_defaults() {
        let config = AudioConfig::default();
        for bus in AudioBus::ALL {
            assert!(!config.muted(bus), "{bus:?} arrancó muteado");
            let expected = if bus == AudioBus::Master {
                DEFAULT_MASTER_VOLUME
            } else {
                1.0
            };
            assert_eq!(config.volume(bus), expected, "{bus:?}");
        }
    }

    #[test]
    fn volumes_and_mutes_are_per_bus_and_clamped() {
        let mut config = AudioConfig::new();
        config.set_volume(AudioBus::Music, 0.4);
        config.set_muted(AudioBus::Music, true);
        assert_eq!(config.volume(AudioBus::Music), 0.4);
        assert!(config.muted(AudioBus::Music));
        // Los demás buses no se tocan.
        assert_eq!(config.volume(AudioBus::Crowd), 1.0);
        assert!(!config.muted(AudioBus::Crowd));
        config.set_volume(AudioBus::Music, 5.0);
        assert_eq!(config.volume(AudioBus::Music), 1.0);
        config.set_volume(AudioBus::Music, -2.0);
        assert_eq!(config.volume(AudioBus::Music), 0.0);
        config.reset_bus(AudioBus::Music);
        assert_eq!(config.volume(AudioBus::Music), 1.0);
        assert!(!config.muted(AudioBus::Music));
    }

    #[test]
    fn commentary_volume_is_the_voice_bus() {
        let mut config = AudioConfig::new();
        assert_eq!(AudioConfig::COMMENTARY_BUS, AudioBus::Voice);
        assert_eq!(config.commentary_volume(), 1.0);
        config.set_commentary_volume(0.4);
        assert_eq!(config.volume(AudioBus::Voice), 0.4);
        assert_eq!(config.commentary_volume(), 0.4);
        // Se recorta como cualquier volumen.
        config.set_commentary_volume(2.0);
        assert_eq!(config.commentary_volume(), 1.0);
        config.set_commentary_volume(-1.0);
        assert_eq!(config.commentary_volume(), 0.0);
    }

    #[test]
    fn commentary_speed_defaults_clamps_and_round_trips() {
        let mut config = AudioConfig::new();
        assert_eq!(config.commentary_speed(), DEFAULT_COMMENTARY_SPEED);
        config.set_commentary_speed(2.0);
        assert_eq!(config.commentary_speed(), 2.0);
        config.set_commentary_speed(99.0);
        assert_eq!(config.commentary_speed(), MAX_COMMENTARY_SPEED);
        config.set_commentary_speed(-1.0);
        assert_eq!(config.commentary_speed(), MIN_COMMENTARY_SPEED);
        // Un valor no finito no rompe la configuración: vuelve al default.
        config.set_commentary_speed(f32::NAN);
        assert_eq!(config.commentary_speed(), DEFAULT_COMMENTARY_SPEED);
        config.set_commentary_speed(f32::INFINITY);
        assert_eq!(config.commentary_speed(), DEFAULT_COMMENTARY_SPEED);
        config.set_commentary_speed(1.5);
        let encoded = config.encode();
        assert!(encoded.contains("voice.speed=1.500"), "{encoded}");
        let decoded = AudioConfig::decode(&encoded).expect("la configuración propia parsea");
        assert_eq!(decoded, config);
        // El resto de la configuración no se toca al cambiar la velocidad.
        assert_eq!(decoded.volume(AudioBus::Master), DEFAULT_MASTER_VOLUME);
    }

    #[test]
    fn decode_reads_speed_and_rejects_invalid_values() {
        let text = format!("{AUDIO_SETTINGS_HEADER}\nvoice.speed=1.250\n");
        let config = AudioConfig::decode(&text).expect("velocidad válida");
        assert_eq!(config.commentary_speed(), 1.25);
        // Un archivo viejo sin la clave queda con el default.
        assert_eq!(
            AudioConfig::decode(AUDIO_SETTINGS_HEADER)
                .expect("encabezado solo")
                .commentary_speed(),
            DEFAULT_COMMENTARY_SPEED
        );
        for broken in ["abc", "0.1", "9", "NaN", ""] {
            let text = format!("{AUDIO_SETTINGS_HEADER}\nvoice.speed={broken}\n");
            assert!(
                AudioConfig::decode(&text).is_err(),
                "«{broken}» debería fallar"
            );
        }
    }

    #[test]
    fn encode_decode_round_trips() {
        let mut config = AudioConfig::new();
        config.set_volume(AudioBus::Master, 0.25);
        config.set_muted(AudioBus::Effects, true);
        config.set_volume(AudioBus::Crowd, 0.625);
        config.set_muted(AudioBus::Voice, true);
        let encoded = config.encode();
        assert!(encoded.starts_with(AUDIO_SETTINGS_HEADER));
        let decoded =
            AudioConfig::decode(&encoded).expect("la configuración propia debería parsear");
        assert_eq!(decoded, config);
        // El encoding es determinista y estable.
        assert_eq!(decoded.encode(), encoded);
    }

    #[test]
    fn decode_ignores_unknown_keys_and_comments() {
        let text = format!(
            "{AUDIO_SETTINGS_HEADER}\n\
             # comentario\n\
             \n\
             bus.music.volume=0.500\n\
             bus.inexistente.volume=0.100\n\
             otra.clave=7\n\
             bus.music.pan=-1\n"
        );
        let config = AudioConfig::decode(&text).expect("las claves extra no deberían romper");
        assert_eq!(config.volume(AudioBus::Music), 0.5);
        // Lo que falta queda en su valor por defecto.
        assert_eq!(config.volume(AudioBus::Crowd), 1.0);
        assert_eq!(config.volume(AudioBus::Master), DEFAULT_MASTER_VOLUME);
    }

    #[test]
    fn decode_rejects_broken_files() {
        assert!(AudioConfig::decode("").is_err());
        assert!(AudioConfig::decode("rb-audio-settings 99\n").is_err());
        assert!(AudioConfig::decode(&format!("{AUDIO_SETTINGS_HEADER}\nsin igual\n")).is_err());
        assert!(
            AudioConfig::decode(&format!("{AUDIO_SETTINGS_HEADER}\nbus.music.volume=abc\n"))
                .is_err()
        );
        assert!(
            AudioConfig::decode(&format!("{AUDIO_SETTINGS_HEADER}\nbus.music.volume=3\n")).is_err()
        );
        assert!(AudioConfig::decode(&format!(
            "{AUDIO_SETTINGS_HEADER}\nbus.music.muted=quizás\n"
        ))
        .is_err());
        // Un archivo con sólo el encabezado es válido: todo por defecto.
        assert_eq!(
            AudioConfig::decode(AUDIO_SETTINGS_HEADER).expect("encabezado solo"),
            AudioConfig::default()
        );
    }

    #[test]
    fn bus_keys_are_unique_and_stable() {
        let mut keys: Vec<&str> = AudioBus::ALL.iter().map(|bus| bus.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), AudioBus::COUNT);
        // El formato usa las claves: cada bus aparece una sola vez.
        let encoded = AudioConfig::default().encode();
        for bus in AudioBus::ALL {
            assert_eq!(
                encoded
                    .matches(&format!("bus.{}.volume=", bus.key()))
                    .count(),
                1,
                "{bus:?}"
            );
        }
    }

    #[test]
    fn save_and_load_round_trip() {
        let mut path = rb_core::testing::tmp_root();
        path.push(format!(
            "rb-audio-settings-{}-{}.cfg",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        let mut config = AudioConfig::new();
        config.set_volume(AudioBus::Chant, 0.3);
        config.set_muted(AudioBus::Ambience, true);
        config.save(&path).expect("guardar la configuración");
        let loaded = AudioConfig::load(&path).expect("cargar la configuración");
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded, config);
    }

    #[test]
    fn load_reports_missing_files() {
        let mut path = rb_core::testing::tmp_root();
        path.push("rb-audio-settings-no-existe.cfg");
        let _ = std::fs::remove_file(&path);
        assert!(AudioConfig::load(&path).is_err());
    }
}
