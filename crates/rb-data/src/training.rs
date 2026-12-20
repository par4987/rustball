//! Catálogo único de entrenamiento: ejercicios, dificultad y medallas.
//!
//! Lo comparten la simulación (`rb-sim`) y la interfaz (`rb-ui`): un solo enum
//! evita catálogos paralelos y traducciones a mano entre ambos. Acá vive el
//! vocabulario estable del juego; las mecánicas (umbrales, duración, puntaje,
//! semilla de la sesión) quedan en `rb-sim`.

use rb_core::json::Json;

/// Ejercicios de la academia y del modo entrenamiento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrainingDrill {
    Shooting,
    FreeKick,
    Passing,
    Dribbling,
    Sprint,
    Goalkeeping,
    /// Definición desde el punto penal contra el arquero.
    Penalty,
    /// Remate con rivales que se acercan a presionar.
    FinishingPressure,
    /// Cancha libre: sin reloj, se reinicia a mano.
    FreeArena,
}

impl TrainingDrill {
    /// Catálogo completo, en el orden en que se presenta.
    pub const ALL: [TrainingDrill; 9] = [
        TrainingDrill::Shooting,
        TrainingDrill::FreeKick,
        TrainingDrill::Passing,
        TrainingDrill::Dribbling,
        TrainingDrill::Sprint,
        TrainingDrill::Goalkeeping,
        TrainingDrill::Penalty,
        TrainingDrill::FinishingPressure,
        TrainingDrill::FreeArena,
    ];

    /// Nombre legible.
    pub fn label(self) -> &'static str {
        match self {
            TrainingDrill::Shooting => "Remate",
            TrainingDrill::FreeKick => "Tiro libre",
            TrainingDrill::Passing => "Pases",
            TrainingDrill::Dribbling => "Gambeta",
            TrainingDrill::Sprint => "Velocidad",
            TrainingDrill::Goalkeeping => "Arquero",
            TrainingDrill::Penalty => "Penal",
            TrainingDrill::FinishingPressure => "Definición con presión",
            TrainingDrill::FreeArena => "Arena libre",
        }
    }

    /// Descripción corta para menús.
    ///
    /// Vive junto a la etiqueta en el catálogo para que cualquier frontend
    /// muestre el mismo texto sin mantener su propia copia.
    pub fn description(self) -> &'static str {
        match self {
            TrainingDrill::Shooting => "Definí al ángulo: cuenta la definición y el remate.",
            TrainingDrill::FreeKick => "Barrera y efecto: cuenta el remate y la visión.",
            TrainingDrill::Passing => "Rondos de precisión: cuenta el pase y la visión.",
            TrainingDrill::Dribbling => "Eludí rivales: cuenta la gambeta y el control.",
            TrainingDrill::Sprint => "Arranque y velocidad sostenida: ritmo y aceleración.",
            TrainingDrill::Goalkeeping => "Voladas y manos: reflejos y manos del arquero.",
            TrainingDrill::Penalty => "Penal: definí desde los once metros contra el arquero.",
            TrainingDrill::FinishingPressure => "Definición con presión: rematá con rivales encima.",
            TrainingDrill::FreeArena => "Arena libre: cancha abierta y sin reloj para probar.",
        }
    }

    /// Clave estable (JSON, perfil y récords): no cambia con las etiquetas.
    pub fn key(self) -> &'static str {
        match self {
            TrainingDrill::Shooting => "shooting",
            TrainingDrill::FreeKick => "free-kick",
            TrainingDrill::Passing => "passing",
            TrainingDrill::Dribbling => "dribbling",
            TrainingDrill::Sprint => "sprint",
            TrainingDrill::Goalkeeping => "goalkeeping",
            TrainingDrill::Penalty => "penalty",
            TrainingDrill::FinishingPressure => "finishing-pressure",
            TrainingDrill::FreeArena => "free-arena",
        }
    }

    /// Ejercicio a partir de su clave estable.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|drill| drill.key() == key)
    }
}

/// Exigencia de una sesión de entrenamiento.
///
/// Se llama `TrainingDifficulty` para no chocar con [`crate::Difficulty`], la
/// dificultad general del juego. `rb-sim` la re-exporta como `Difficulty`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum TrainingDifficulty {
    Easy,
    #[default]
    Normal,
    Hard,
}

impl TrainingDifficulty {
    pub const ALL: [TrainingDifficulty; 3] = [
        TrainingDifficulty::Easy,
        TrainingDifficulty::Normal,
        TrainingDifficulty::Hard,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TrainingDifficulty::Easy => "Fácil",
            TrainingDifficulty::Normal => "Normal",
            TrainingDifficulty::Hard => "Difícil",
        }
    }

    /// Clave estable en el perfil.
    pub fn key(self) -> &'static str {
        match self {
            TrainingDifficulty::Easy => "easy",
            TrainingDifficulty::Normal => "normal",
            TrainingDifficulty::Hard => "hard",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|difficulty| difficulty.key() == key)
    }
}

/// Medalla de una sesión o de una actividad del perfil.
///
/// El orden de declaración es el orden de valor (`Bronze < Silver < Gold`), así
/// una medalla nunca baja. Es el mismo tipo para la simulación, la UI y el
/// perfil: no hay conversiones entre medallas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Medal {
    Bronze,
    Silver,
    Gold,
}

impl Medal {
    pub const ALL: [Medal; 3] = [Medal::Bronze, Medal::Silver, Medal::Gold];

    /// Posición de la medalla (0 = bronce).
    pub fn rank(self) -> u8 {
        match self {
            Medal::Bronze => 0,
            Medal::Silver => 1,
            Medal::Gold => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Medal::Bronze => "Bronce",
            Medal::Silver => "Plata",
            Medal::Gold => "Oro",
        }
    }

    /// Estrellas de la medalla (1..=3).
    pub fn stars(self) -> u8 {
        self.rank() + 1
    }

    /// Clave estable en el JSON del perfil.
    pub fn key(self) -> &'static str {
        match self {
            Medal::Bronze => "bronze",
            Medal::Silver => "silver",
            Medal::Gold => "gold",
        }
    }

    /// Lee la clave; acepta también los nombres viejos en español para que un
    /// `profile.json` anterior siga cargando.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "bronze" | "bronce" => Some(Medal::Bronze),
            "silver" | "plata" => Some(Medal::Silver),
            "gold" | "oro" => Some(Medal::Gold),
            _ => None,
        }
    }

    /// Medalla alcanzada por un valor con umbrales `[bronce, plata, oro]`.
    pub fn for_value(value: u32, thresholds: [u32; 3]) -> Option<Medal> {
        let mut reached = None;
        for (medal, threshold) in Self::ALL.into_iter().zip(thresholds) {
            if value >= threshold {
                reached = Some(medal);
            }
        }
        reached
    }

    pub fn to_json(self) -> Json {
        Json::Str(self.key().into())
    }

    pub fn from_json(value: &Json) -> Option<Self> {
        value.as_str().and_then(Self::from_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drill_catalog_has_unique_keys_and_labels() {
        assert_eq!(TrainingDrill::ALL.len(), 9);
        for (index, drill) in TrainingDrill::ALL.into_iter().enumerate() {
            assert!(!drill.label().is_empty());
            assert!(!drill.description().is_empty());
            assert_eq!(TrainingDrill::from_key(drill.key()), Some(drill));
            for other in TrainingDrill::ALL.into_iter().skip(index + 1) {
                assert_ne!(drill.key(), other.key());
                assert_ne!(drill.label(), other.label());
            }
        }
        assert_eq!(TrainingDrill::from_key("no-existe"), None);
    }

    #[test]
    fn difficulty_catalog_roundtrips() {
        assert_eq!(TrainingDifficulty::default(), TrainingDifficulty::Normal);
        for difficulty in TrainingDifficulty::ALL {
            assert!(!difficulty.label().is_empty());
            assert_eq!(
                TrainingDifficulty::from_key(difficulty.key()),
                Some(difficulty)
            );
        }
        assert_eq!(TrainingDifficulty::from_key("imposible"), None);
    }

    #[test]
    fn medal_order_stars_and_thresholds() {
        assert_eq!(Medal::ALL, [Medal::Bronze, Medal::Silver, Medal::Gold]);
        assert!(Medal::Bronze < Medal::Silver && Medal::Silver < Medal::Gold);
        assert_eq!(Medal::Bronze.rank(), 0);
        assert_eq!(Medal::Gold.rank(), 2);
        assert_eq!(Medal::Bronze.stars(), 1);
        assert_eq!(Medal::Silver.stars(), 2);
        assert_eq!(Medal::Gold.stars(), 3);

        let thresholds = [10, 20, 30];
        assert_eq!(Medal::for_value(9, thresholds), None);
        assert_eq!(Medal::for_value(10, thresholds), Some(Medal::Bronze));
        assert_eq!(Medal::for_value(25, thresholds), Some(Medal::Silver));
        assert_eq!(Medal::for_value(30, thresholds), Some(Medal::Gold));
        assert_eq!(Medal::for_value(99, thresholds), Some(Medal::Gold));
    }

    #[test]
    fn medal_json_roundtrip_keeps_profile_keys() {
        for medal in Medal::ALL {
            let json = medal.to_json();
            assert_eq!(json.as_str(), Some(medal.key()));
            assert_eq!(Medal::from_json(&json), Some(medal));
        }
        // Compatibilidad con perfiles viejos en español.
        assert_eq!(Medal::from_key("bronce"), Some(Medal::Bronze));
        assert_eq!(Medal::from_key("plata"), Some(Medal::Silver));
        assert_eq!(Medal::from_key("oro"), Some(Medal::Gold));
        assert_eq!(Medal::from_key("platino"), None);
        assert_eq!(Medal::from_json(&Json::Null), None);
    }
}
