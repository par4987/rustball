//! Academia de entrenamiento: configuración de la sesión y registro del
//! resultado en el perfil local.
//!
//! La sesión jugable la aporta `rb-sim` ([`rb_sim::TrainingAcademy`]); acá se
//! elige ejercicio, dificultad y duración (o arena libre), se muestran los
//! umbrales de medalla y el mejor récord del perfil, y al terminar se guarda la
//! medalla y las estrellas en [`LocalProfile`].
//!
//! Es lógica pura: no dibuja nada. [`AcademySetup`] describe la selección y
//! [`AcademySetup::register_result`] hace el alta en el perfil; la pantalla solo
//! muestra filas y manda acciones.

use rb_sim::{Difficulty, Medal, TrainingDrill, TrainingResult, TrainingSpec};

use crate::profile::{AcademyRecord, LocalProfile, Medal as ProfileMedal};

/// Duraciones ofrecidas para los ejercicios con reloj, en segundos.
pub const ACADEMY_DURATIONS: [f32; 4] = [30.0, 60.0, 90.0, 120.0];

/// Campo configurable de la academia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AcademyField {
    Drill,
    Difficulty,
    Duration,
}

impl AcademyField {
    /// Campos en el orden en que se muestran.
    pub const ALL: [AcademyField; 3] = [
        AcademyField::Drill,
        AcademyField::Difficulty,
        AcademyField::Duration,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AcademyField::Drill => "Ejercicio",
            AcademyField::Difficulty => "Dificultad",
            AcademyField::Duration => "Duración",
        }
    }

    /// Ayuda breve de la fila para el pie de pantalla.
    pub fn hint(self) -> &'static str {
        match self {
            AcademyField::Drill => "rotá los ejercicios · la arena libre no tiene reloj",
            AcademyField::Difficulty => "más dificultad, más exigencia y umbrales más altos",
            AcademyField::Duration => "elegí cuánto dura la sesión con reloj",
        }
    }

    /// Índice del campo dentro de [`AcademyField::ALL`].
    pub fn index(self) -> usize {
        match self {
            AcademyField::Drill => 0,
            AcademyField::Difficulty => 1,
            AcademyField::Duration => 2,
        }
    }
}

/// Selección de la pantalla de academia.
#[derive(Debug, Clone, PartialEq)]
pub struct AcademySetup {
    pub drill: TrainingDrill,
    pub difficulty: Difficulty,
    /// Índice dentro de [`AcademySetup::duration_options`].
    pub duration_index: usize,
}

impl Default for AcademySetup {
    fn default() -> Self {
        Self {
            drill: TrainingDrill::Shooting,
            difficulty: Difficulty::Normal,
            duration_index: 1,
        }
    }
}

impl AcademySetup {
    pub fn new() -> Self {
        Self::default()
    }

    /// Duraciones disponibles para el ejercicio elegido: la arena libre solo
    /// tiene «sin reloj».
    pub fn duration_options(&self) -> Vec<Option<f32>> {
        if self.drill.is_timed_by_default() {
            ACADEMY_DURATIONS.into_iter().map(Some).collect()
        } else {
            vec![None]
        }
    }

    /// Duración elegida (`None` = sin reloj).
    pub fn duration(&self) -> Option<f32> {
        let options = self.duration_options();
        options[self.duration_index.min(options.len() - 1)]
    }

    /// Texto de la duración para la fila.
    pub fn duration_label(&self) -> String {
        match self.duration() {
            Some(seconds) => format!("{} s", seconds.round() as u32),
            None => "Sin reloj (arena libre)".to_string(),
        }
    }

    /// Rota el valor del campo. `forward = false` va hacia atrás (tecla
    /// izquierda / hombro del gamepad).
    pub fn cycle(&mut self, field: AcademyField, forward: bool) {
        let delta = if forward { 1 } else { -1 };
        match field {
            AcademyField::Drill => {
                let all = TrainingDrill::ALL;
                let index = all
                    .iter()
                    .position(|drill| *drill == self.drill)
                    .unwrap_or(0);
                let next = step_index(index, delta, all.len());
                self.drill = all[next];
            }
            AcademyField::Difficulty => {
                let all = Difficulty::ALL;
                let index = all
                    .iter()
                    .position(|difficulty| *difficulty == self.difficulty)
                    .unwrap_or(0);
                self.difficulty = all[step_index(index, delta, all.len())];
            }
            AcademyField::Duration => {
                let len = self.duration_options().len();
                self.duration_index = step_index(self.duration_index.min(len - 1), delta, len);
            }
        }
    }

    /// Texto del valor actual del campo.
    pub fn value(&self, field: AcademyField) -> String {
        match field {
            AcademyField::Drill => self.drill.label().to_string(),
            AcademyField::Difficulty => self.difficulty.label().to_string(),
            AcademyField::Duration => self.duration_label(),
        }
    }

    /// Umbrales `[bronce, plata, oro]` del ejercicio y dificultad elegidos.
    pub fn thresholds(&self) -> [u32; 3] {
        rb_sim::medal_thresholds(self.drill, self.difficulty)
    }

    /// Línea con los umbrales de medalla (o el aviso de arena libre).
    pub fn thresholds_line(&self) -> String {
        if !self.drill.is_timed_by_default() {
            return "Arena libre: sin reloj ni medallas; terminá cuando quieras.".into();
        }
        let [bronze, silver, gold] = self.thresholds();
        format!("Medallas: bronce {bronze} · plata {silver} · oro {gold} puntos")
    }

    /// Clave estable del récord en el perfil.
    pub fn record_key(&self) -> String {
        format!(
            "{}-{}",
            drill_key(self.drill),
            difficulty_key(self.difficulty)
        )
    }

    /// Mejor récord guardado para esta combinación.
    pub fn best_record<'a>(&self, profile: &'a LocalProfile) -> Option<&'a AcademyRecord> {
        profile.academy_record(&self.record_key())
    }

    /// Línea con el mejor récord del perfil para la combinación elegida.
    pub fn best_line(&self, profile: &LocalProfile) -> String {
        match self.best_record(profile) {
            Some(record) => format!(
                "Tu récord: {} pts · {} estrella(s) · medalla {}",
                record.best_score,
                record.best_stars,
                record
                    .medal
                    .map(ProfileMedal::label)
                    .unwrap_or("sin medalla")
            ),
            None => "Tu récord: todavía sin sesiones en esta combinación.".into(),
        }
    }

    /// Especificación para `rb-sim`, con semilla explícita y reproducible.
    pub fn spec(&self, seed: u64) -> TrainingSpec {
        TrainingSpec::new(self.drill)
            .with_difficulty(self.difficulty)
            .with_duration(self.duration())
            .with_seed(seed)
    }

    /// Guarda el resultado de la sesión en el perfil y arma el resumen.
    ///
    /// Además del récord de academia suma el intento al récord de entrenamiento
    /// (puntos y aciertos), que es lo que alimenta la medalla de la actividad.
    pub fn register_result(
        &self,
        profile: &mut LocalProfile,
        result: TrainingResult,
    ) -> AcademyResult {
        let key = self.record_key();
        let previous = profile.academy_record(&key).copied();
        let medal = result.medal.map(profile_medal);
        let improved = profile.record_academy_result(&key, result.score, result.stars, medal);
        profile.record_training_result(self.drill.label(), result.score, result.medal.is_some());
        let best = profile.academy_record(&key).copied().unwrap_or_default();
        AcademyResult {
            drill: self.drill,
            difficulty: self.difficulty,
            score: result.score,
            combo: result.combo,
            medal: result.medal,
            stars: result.stars,
            improved,
            previous_best: previous.map(|record| record.best_score).unwrap_or(0),
            best_score: best.best_score,
            best_stars: best.best_stars,
        }
    }
}

/// Resumen del resultado de una sesión de academia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcademyResult {
    pub drill: TrainingDrill,
    pub difficulty: Difficulty,
    pub score: u32,
    pub combo: u32,
    pub medal: Option<Medal>,
    pub stars: u8,
    /// El resultado mejoró el récord guardado.
    pub improved: bool,
    pub previous_best: u32,
    pub best_score: u32,
    pub best_stars: u8,
}

impl AcademyResult {
    /// Estrellas en ASCII (la fuente bitmap de la ventana no dibuja ★).
    pub fn stars_ascii(&self) -> String {
        stars_ascii(self.stars)
    }

    /// Líneas del resumen para la pantalla de resultado.
    pub fn lines(&self) -> Vec<String> {
        let medal = self
            .medal
            .map(|medal| format!("{} · {}", medal.label(), self.stars_ascii()))
            .unwrap_or_else(|| "Sin medalla".to_string());
        let mut lines = vec![
            format!(
                "{} · {} · {} puntos",
                self.drill.label(),
                self.difficulty.label(),
                self.score
            ),
            format!("Medalla: {medal} · mejor combo {}", self.combo),
            format!(
                "Récord: {} pts · {} estrella(s){}",
                self.best_score,
                self.best_stars,
                if self.improved {
                    format!(" · ¡mejoraste tu marca de {}!", self.previous_best)
                } else {
                    format!(" · tu marca previa era {}", self.previous_best)
                }
            ),
        ];
        if self.medal.is_none() {
            lines.push("No llegaste al bronce: probá otra dificultad o repetí.".into());
        }
        lines
    }
}

/// Estrellas en ASCII: `**·` para dos de tres.
pub fn stars_ascii(stars: u8) -> String {
    let stars = stars.min(3);
    format!(
        "{}{}",
        "*".repeat(stars as usize),
        ".".repeat(3 - stars as usize)
    )
}

/// Clave estable de un ejercicio (sin depender de la etiqueta traducida).
pub fn drill_key(drill: TrainingDrill) -> &'static str {
    match drill {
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

/// Clave estable de una dificultad.
pub fn difficulty_key(difficulty: Difficulty) -> &'static str {
    match difficulty {
        Difficulty::Easy => "easy",
        Difficulty::Normal => "normal",
        Difficulty::Hard => "hard",
    }
}

fn profile_medal(medal: Medal) -> ProfileMedal {
    match medal {
        Medal::Bronze => ProfileMedal::Bronze,
        Medal::Silver => ProfileMedal::Silver,
        Medal::Gold => ProfileMedal::Gold,
    }
}

/// Avanza `delta` posiciones con vuelta en una lista de `len`.
fn step_index(index: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    (index as isize + delta).rem_euclid(len as isize) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_setup_has_thresholds_and_a_60s_clock() {
        let setup = AcademySetup::new();
        assert_eq!(setup.drill, TrainingDrill::Shooting);
        assert_eq!(setup.difficulty, Difficulty::Normal);
        assert_eq!(setup.duration(), Some(60.0));
        assert_eq!(
            setup.thresholds(),
            rb_sim::medal_thresholds(TrainingDrill::Shooting, Difficulty::Normal)
        );
        assert!(setup.thresholds_line().contains("oro"));
        assert!(setup.best_line(&LocalProfile::new()).contains("todavía"));
    }

    #[test]
    fn cycling_changes_each_field_and_wraps() {
        let mut setup = AcademySetup::new();
        setup.cycle(AcademyField::Drill, true);
        assert_ne!(setup.drill, TrainingDrill::Shooting);
        // Ya se movió una posición: faltan len - 1 pasos para volver.
        for _ in 0..TrainingDrill::ALL.len() - 1 {
            setup.cycle(AcademyField::Drill, true);
        }
        assert_eq!(setup.drill, TrainingDrill::Shooting, "da la vuelta");

        let difficulty = setup.difficulty;
        setup.cycle(AcademyField::Difficulty, true);
        assert_ne!(setup.difficulty, difficulty);
        setup.cycle(AcademyField::Difficulty, false);
        assert_eq!(setup.difficulty, difficulty);

        let duration = setup.duration();
        setup.cycle(AcademyField::Duration, true);
        assert_ne!(setup.duration(), duration);
    }

    #[test]
    fn free_arena_forces_no_clock() {
        let mut setup = AcademySetup::new();
        while setup.drill != TrainingDrill::FreeArena {
            setup.cycle(AcademyField::Drill, true);
        }
        assert_eq!(setup.duration(), None);
        assert_eq!(setup.duration_options(), vec![None]);
        assert!(setup.thresholds_line().contains("Arena libre"));
        setup.cycle(AcademyField::Duration, true);
        assert_eq!(setup.duration(), None, "no hay otra opción");
        assert_eq!(setup.spec(7).duration, None);
        assert_eq!(setup.spec(7).drill, TrainingDrill::FreeArena);
    }

    #[test]
    fn spec_carries_the_selection_and_seed() {
        let mut setup = AcademySetup::new();
        setup.cycle(AcademyField::Drill, true);
        setup.cycle(AcademyField::Difficulty, true);
        setup.cycle(AcademyField::Duration, true);
        let spec = setup.spec(0xABC);
        assert_eq!(spec.drill, setup.drill);
        assert_eq!(spec.difficulty, setup.difficulty);
        assert_eq!(spec.duration, setup.duration());
        assert_eq!(spec.seed, 0xABC);
    }

    #[test]
    fn registering_a_result_updates_the_profile() {
        let mut profile = LocalProfile::new();
        let setup = AcademySetup::new();
        let result = TrainingResult::new(500, 4, Some(Medal::Gold));
        let summary = setup.register_result(&mut profile, result);
        assert!(summary.improved);
        assert_eq!(summary.medal, Some(Medal::Gold));
        assert_eq!(summary.stars, 3);
        assert_eq!(summary.stars_ascii(), "***");
        assert_eq!(summary.best_score, 500);
        assert_eq!(summary.best_stars, 3);

        let record = profile.academy_record(&setup.record_key()).unwrap();
        assert_eq!(record.best_score, 500);
        assert_eq!(record.medal, Some(ProfileMedal::Gold));
        // También suma al récord de entrenamiento de la actividad.
        assert_eq!(
            profile
                .drill_record(TrainingDrill::Shooting.label())
                .unwrap()
                .attempts,
            1
        );
        assert_eq!(profile.stats.trainings, 1);

        // Un resultado peor no baja el récord.
        let worse = setup.register_result(
            &mut profile,
            TrainingResult::new(100, 1, Some(Medal::Bronze)),
        );
        assert!(!worse.improved);
        assert_eq!(worse.best_score, 500);
        assert_eq!(worse.previous_best, 500);
        assert_eq!(
            profile.academy_record(&setup.record_key()).unwrap().medal,
            Some(ProfileMedal::Gold)
        );
    }

    #[test]
    fn record_keys_are_stable_and_distinct() {
        let mut setup = AcademySetup::new();
        let first = setup.record_key();
        assert_eq!(first, "shooting-normal");
        setup.cycle(AcademyField::Difficulty, true);
        assert_ne!(setup.record_key(), first);
        assert_eq!(drill_key(TrainingDrill::FreeArena), "free-arena");
        assert_eq!(difficulty_key(Difficulty::Hard), "hard");
    }
}
