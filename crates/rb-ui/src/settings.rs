//! Edición de los ajustes del juego (`GameSettings`).

use rb_data::{Difficulty, GameSettings};

use crate::fields::{parse_bool, parse_choice, parse_integer, ValueKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsField {
    /// Sólo se conserva para leer guardados viejos: el juego está en español
    /// y no hay localización que consuma otro idioma, así que no se edita.
    Language,
    Difficulty,
    HalfMinutes,
    Sound,
    Music,
    Fullscreen,
    ResolutionWidth,
    ResolutionHeight,
    CameraHeight,
    /// Sólo se conserva por compatibilidad: no existe un autoguardado que
    /// consuma el valor, así que no se edita desde Ajustes.
    AutoSave,
}

/// Campos editables en la pantalla de Ajustes.
///
/// Se dejan fuera `Language` y `AutoSave` porque no tienen efecto en el juego
/// (ver sus comentarios): mostrar un interruptor que no hace nada confunde.
pub const SETTINGS_FIELDS: [SettingsField; 8] = [
    SettingsField::Difficulty,
    SettingsField::HalfMinutes,
    SettingsField::Sound,
    SettingsField::Music,
    SettingsField::Fullscreen,
    SettingsField::ResolutionWidth,
    SettingsField::ResolutionHeight,
    SettingsField::CameraHeight,
];

pub fn difficulty_options() -> Vec<String> {
    [
        Difficulty::Beginner,
        Difficulty::Amateur,
        Difficulty::Regular,
        Difficulty::Professional,
        Difficulty::TopPlayer,
        Difficulty::Superstar,
    ]
    .iter()
    .map(|d| d.label().to_string())
    .collect()
}

pub fn difficulties() -> [Difficulty; 6] {
    [
        Difficulty::Beginner,
        Difficulty::Amateur,
        Difficulty::Regular,
        Difficulty::Professional,
        Difficulty::TopPlayer,
        Difficulty::Superstar,
    ]
}

impl SettingsField {
    pub fn label(self) -> &'static str {
        match self {
            SettingsField::Language => "Idioma",
            SettingsField::Difficulty => "Dificultad",
            // Sólo el amistoso toma la duración de acá: competiciones y
            // carrera usan la duración de sus propias reglas.
            SettingsField::HalfMinutes => "Minutos por tiempo (amistoso)",
            SettingsField::Sound => "Sonido",
            SettingsField::Music => "Música",
            SettingsField::Fullscreen => "Pantalla completa",
            SettingsField::ResolutionWidth => "Ancho de resolución",
            SettingsField::ResolutionHeight => "Alto de resolución",
            SettingsField::CameraHeight => "Altura de cámara",
            SettingsField::AutoSave => "Guardado automático",
        }
    }

    pub fn kind(self) -> ValueKind {
        match self {
            SettingsField::Language => ValueKind::Text,
            SettingsField::Difficulty => ValueKind::Choice(difficulty_options()),
            SettingsField::HalfMinutes => ValueKind::Integer { min: 1, max: 90 },
            SettingsField::Sound
            | SettingsField::Music
            | SettingsField::Fullscreen
            | SettingsField::AutoSave => ValueKind::Bool,
            SettingsField::ResolutionWidth => ValueKind::Integer {
                min: 640,
                max: 7680,
            },
            SettingsField::ResolutionHeight => ValueKind::Integer {
                min: 480,
                max: 4320,
            },
            SettingsField::CameraHeight => ValueKind::Text,
        }
    }

    pub fn current(self, settings: &GameSettings) -> String {
        match self {
            SettingsField::Language => settings.language.clone(),
            SettingsField::Difficulty => settings.difficulty.label().to_string(),
            SettingsField::HalfMinutes => settings.half_minutes.to_string(),
            SettingsField::Sound => yes_no(settings.sound_enabled),
            SettingsField::Music => yes_no(settings.music_enabled),
            SettingsField::Fullscreen => yes_no(settings.fullscreen),
            SettingsField::ResolutionWidth => settings.resolution_width.to_string(),
            SettingsField::ResolutionHeight => settings.resolution_height.to_string(),
            SettingsField::CameraHeight => format!("{:.1}", settings.camera_height),
            SettingsField::AutoSave => yes_no(settings.auto_save),
        }
    }

    pub fn apply(self, settings: &mut GameSettings, raw: &str) -> Result<String, String> {
        match self {
            SettingsField::Language => {
                let value = raw.trim();
                if value.is_empty() {
                    return Err("idioma vacío".into());
                }
                settings.language = value.to_string();
                Ok(format!("idioma: {value}"))
            }
            SettingsField::Difficulty => {
                let options = difficulty_options();
                let index = parse_choice(raw, &options)?;
                settings.difficulty = difficulties()[index];
                Ok(format!("dificultad: {}", settings.difficulty.label()))
            }
            SettingsField::HalfMinutes => {
                let value = parse_integer(raw, 1, 90, "minutos por tiempo")? as u8;
                settings.half_minutes = value;
                Ok(format!("minutos por tiempo: {value}"))
            }
            SettingsField::Sound => {
                settings.sound_enabled = parse_bool(raw)?;
                Ok(format!("sonido: {}", yes_no(settings.sound_enabled)))
            }
            SettingsField::Music => {
                settings.music_enabled = parse_bool(raw)?;
                Ok(format!("música: {}", yes_no(settings.music_enabled)))
            }
            SettingsField::Fullscreen => {
                settings.fullscreen = parse_bool(raw)?;
                Ok(format!(
                    "pantalla completa: {}",
                    yes_no(settings.fullscreen)
                ))
            }
            SettingsField::ResolutionWidth => {
                settings.resolution_width = parse_integer(raw, 640, 7680, "ancho")? as u32;
                Ok(format!("ancho: {}", settings.resolution_width))
            }
            SettingsField::ResolutionHeight => {
                settings.resolution_height = parse_integer(raw, 480, 4320, "alto")? as u32;
                Ok(format!("alto: {}", settings.resolution_height))
            }
            SettingsField::CameraHeight => {
                let value: f32 = raw
                    .trim()
                    .parse()
                    .map_err(|_| format!("«{}» no es un número", raw.trim()))?;
                if !(1.0..=200.0).contains(&value) {
                    return Err("la altura de cámara debe estar entre 1 y 200".into());
                }
                settings.camera_height = value;
                Ok(format!("altura de cámara: {value:.1}"))
            }
            SettingsField::AutoSave => {
                settings.auto_save = parse_bool(raw)?;
                Ok(format!(
                    "guardado automático: {}",
                    yes_no(settings.auto_save)
                ))
            }
        }
    }
}

fn yes_no(value: bool) -> String {
    if value {
        "sí".into()
    } else {
        "no".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_has_label_kind_and_current() {
        let settings = GameSettings::default();
        for field in SETTINGS_FIELDS {
            assert!(!field.label().is_empty());
            assert!(!field.current(&settings).is_empty());
            let _ = field.kind();
        }
    }

    #[test]
    fn editable_settings_omit_fields_without_effect() {
        // Idioma y autoguardado se conservan en el modelo por compatibilidad,
        // pero no se ofrecen si no tienen efecto.
        assert!(!SETTINGS_FIELDS.contains(&SettingsField::Language));
        assert!(!SETTINGS_FIELDS.contains(&SettingsField::AutoSave));
        assert_eq!(SETTINGS_FIELDS.len(), 8);
        // La duración editable aclara que es la del amistoso.
        assert_eq!(
            SettingsField::HalfMinutes.label(),
            "Minutos por tiempo (amistoso)"
        );
    }

    #[test]
    fn apply_updates_settings() {
        let mut settings = GameSettings::default();
        SettingsField::Difficulty.apply(&mut settings, "5").unwrap();
        assert_eq!(settings.difficulty, Difficulty::TopPlayer);
        SettingsField::Sound.apply(&mut settings, "n").unwrap();
        assert!(!settings.sound_enabled);
        SettingsField::ResolutionWidth
            .apply(&mut settings, "1920")
            .unwrap();
        assert_eq!(settings.resolution_width, 1920);
        SettingsField::CameraHeight
            .apply(&mut settings, "25.5")
            .unwrap();
        assert_eq!(settings.camera_height, 25.5);
    }

    #[test]
    fn apply_rejects_invalid_values() {
        let mut settings = GameSettings::default();
        assert!(SettingsField::Difficulty
            .apply(&mut settings, "99")
            .is_err());
        assert!(SettingsField::HalfMinutes
            .apply(&mut settings, "0")
            .is_err());
        assert!(SettingsField::CameraHeight
            .apply(&mut settings, "999")
            .is_err());
        assert!(SettingsField::Sound.apply(&mut settings, "quizás").is_err());
    }
}
