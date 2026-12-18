//! Perfil local de progreso: medallas, récords y estadísticas acumuladas.
//!
//! El perfil es único por instalación y se guarda en `saves/profile.json` con
//! el JSON legible de [`rb_core::json`]. La carga es tolerante a propósito: si
//! el archivo no existe o está corrupto se arranca con un perfil vacío para no
//! romper el inicio del juego. El guardado es atómico (`.tmp` + rename).
//!
//! Este módulo es lógica pura: no conoce pantallas ni frontends. [`LocalProfile`]
//! expone la API de altas/consultas que usan [`crate::screen::AppState`] y la
//! pantalla de progreso.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rb_core::json::Json;

/// Nombre del archivo del perfil dentro del directorio de partidas.
pub const PROFILE_FILE: &str = "profile.json";
/// Versión del formato en disco.
pub const PROFILE_VERSION: u32 = 1;

/// Actividades que otorgan medalla.
pub const ACTIVITY_TRAINING: &str = "entrenamiento";
pub const ACTIVITY_FRIENDLY: &str = "amistoso";
pub const ACTIVITY_COMPETITION: &str = "competicion";
pub const ACTIVITY_CAREER: &str = "carrera";
pub const ACTIVITY_LEGEND: &str = "leyenda";
pub const ACTIVITY_CHALLENGES: &str = "desafios";

/// Todas las actividades con medalla, en orden de presentación.
pub const ACTIVITIES: [&str; 6] = [
    ACTIVITY_TRAINING,
    ACTIVITY_FRIENDLY,
    ACTIVITY_COMPETITION,
    ACTIVITY_CAREER,
    ACTIVITY_LEGEND,
    ACTIVITY_CHALLENGES,
];

/// Nombre legible de una actividad.
pub fn activity_label(activity: &str) -> &str {
    match activity {
        ACTIVITY_TRAINING => "Entrenamiento",
        ACTIVITY_FRIENDLY => "Amistosos",
        ACTIVITY_COMPETITION => "Competiciones",
        ACTIVITY_CAREER => "Carrera",
        ACTIVITY_LEGEND => "Ser leyenda",
        ACTIVITY_CHALLENGES => "Desafíos",
        other => other,
    }
}

/// Umbrales `[bronce, plata, oro]` de cada actividad.
pub fn activity_thresholds(activity: &str) -> [u32; 3] {
    match activity {
        ACTIVITY_TRAINING => [30, 90, 200],
        ACTIVITY_FRIENDLY => [1, 5, 15],
        ACTIVITY_COMPETITION => [1, 3, 8],
        ACTIVITY_CAREER => [2, 5, 12],
        ACTIVITY_LEGEND => [2, 5, 12],
        ACTIVITY_CHALLENGES => [1, 5, 15],
        _ => [1, 3, 8],
    }
}

// ---------------------------------------------------------------------------
// Medallas
// ---------------------------------------------------------------------------

/// Medalla de una actividad. El orden de declaración es el orden de valor:
/// `Bronze < Silver < Gold`, así una medalla nunca baja.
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

    /// Clave estable en el JSON.
    pub fn key(self) -> &'static str {
        match self {
            Medal::Bronze => "bronze",
            Medal::Silver => "silver",
            Medal::Gold => "gold",
        }
    }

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

// ---------------------------------------------------------------------------
// Récords
// ---------------------------------------------------------------------------

/// Récord de un ejercicio de entrenamiento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DrillRecord {
    /// Mejor puntaje en un intento.
    pub best: u32,
    /// Intentos totales.
    pub attempts: u32,
    /// Intentos exitosos.
    pub successes: u32,
    /// Puntos acumulados.
    pub total_points: u32,
}

impl DrillRecord {
    /// Precisión en porcentaje (0 si no hubo intentos).
    pub fn accuracy(&self) -> u32 {
        if self.attempts == 0 {
            0
        } else {
            (self.successes as u64 * 100 / self.attempts as u64) as u32
        }
    }

    pub fn to_json(&self) -> Json {
        obj([
            ("best", num(self.best)),
            ("attempts", num(self.attempts)),
            ("successes", num(self.successes)),
            ("total_points", num(self.total_points)),
        ])
    }

    pub fn from_json(value: &Json) -> Self {
        Self {
            best: u32_of(value, "best"),
            attempts: u32_of(value, "attempts"),
            successes: u32_of(value, "successes"),
            total_points: u32_of(value, "total_points"),
        }
    }
}

/// Récord de un escenario (competición o desafío jugado).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScenarioRecord {
    /// Veces jugado.
    pub plays: u32,
    /// Veces completado.
    pub completions: u32,
    /// Mejor puntaje obtenido.
    pub best_score: u32,
    /// Mejor cantidad de estrellas obtenidas (0..=3).
    pub best_stars: u8,
}

impl ScenarioRecord {
    pub fn to_json(&self) -> Json {
        obj([
            ("plays", num(self.plays)),
            ("completions", num(self.completions)),
            ("best_score", num(self.best_score)),
            ("best_stars", num(self.best_stars)),
        ])
    }

    pub fn from_json(value: &Json) -> Self {
        Self {
            plays: u32_of(value, "plays"),
            completions: u32_of(value, "completions"),
            best_score: u32_of(value, "best_score"),
            best_stars: u32_of(value, "best_stars").min(3) as u8,
        }
    }
}

/// Récord de la academia: mejor resultado por ejercicio y dificultad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AcademyRecord {
    /// Sesiones jugadas en esta combinación.
    pub plays: u32,
    /// Mejor puntaje.
    pub best_score: u32,
    /// Mejor cantidad de estrellas (0..=3).
    pub best_stars: u8,
    /// Mejor medalla (nunca baja).
    pub medal: Option<Medal>,
}

impl AcademyRecord {
    /// Suma una sesión y devuelve `true` si mejoró el récord.
    pub fn record(&mut self, score: u32, stars: u8, medal: Option<Medal>) -> bool {
        self.plays += 1;
        let mut improved = false;
        if score > self.best_score {
            self.best_score = score;
            improved = true;
        }
        if stars > self.best_stars {
            self.best_stars = stars;
            improved = true;
        }
        if let Some(medal) = medal {
            if self.medal.map(|current| medal > current).unwrap_or(true) {
                self.medal = Some(medal);
                improved = true;
            }
        }
        improved
    }

    pub fn to_json(&self) -> Json {
        obj([
            ("plays", num(self.plays)),
            ("best_score", num(self.best_score)),
            ("best_stars", num(self.best_stars)),
            (
                "medal",
                self.medal.map(Medal::to_json).unwrap_or(Json::Null),
            ),
        ])
    }

    pub fn from_json(value: &Json) -> Self {
        Self {
            plays: u32_of(value, "plays"),
            best_score: u32_of(value, "best_score"),
            best_stars: u32_of(value, "best_stars").min(3) as u8,
            medal: value.get("medal").and_then(Medal::from_json),
        }
    }
}

/// Récord de la escalera de carrera (puesto, victorias y títulos).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LadderRecord {
    /// Fechas jugadas en la escalera.
    pub rounds: u32,
    pub wins: u32,
    pub losses: u32,
    /// Mejor puesto alcanzado (0 = sin dato).
    pub best_position: u32,
    pub titles: u32,
}

impl LadderRecord {
    pub fn to_json(&self) -> Json {
        obj([
            ("rounds", num(self.rounds)),
            ("wins", num(self.wins)),
            ("losses", num(self.losses)),
            ("best_position", num(self.best_position)),
            ("titles", num(self.titles)),
        ])
    }

    pub fn from_json(value: &Json) -> Self {
        Self {
            rounds: u32_of(value, "rounds"),
            wins: u32_of(value, "wins"),
            losses: u32_of(value, "losses"),
            best_position: u32_of(value, "best_position"),
            titles: u32_of(value, "titles"),
        }
    }
}

/// Récord de la serie de temporadas de la leyenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SeriesRecord {
    pub seasons: u32,
    pub matches: u32,
    pub goals: u32,
    pub titles: u32,
}

impl SeriesRecord {
    pub fn to_json(&self) -> Json {
        obj([
            ("seasons", num(self.seasons)),
            ("matches", num(self.matches)),
            ("goals", num(self.goals)),
            ("titles", num(self.titles)),
        ])
    }

    pub fn from_json(value: &Json) -> Self {
        Self {
            seasons: u32_of(value, "seasons"),
            matches: u32_of(value, "matches"),
            goals: u32_of(value, "goals"),
            titles: u32_of(value, "titles"),
        }
    }
}

// ---------------------------------------------------------------------------
// Estadísticas
// ---------------------------------------------------------------------------

/// Estadísticas acumuladas del jugador local.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProfileStats {
    pub matches_played: u32,
    pub matches_won: u32,
    pub matches_drawn: u32,
    pub matches_lost: u32,
    pub goals_for: u32,
    pub goals_against: u32,
    pub trainings: u32,
    pub challenges_completed: u32,
}

impl ProfileStats {
    pub fn goal_difference(&self) -> i32 {
        self.goals_for as i32 - self.goals_against as i32
    }

    /// Porcentaje de victorias sobre partidos jugados.
    pub fn win_rate(&self) -> u32 {
        if self.matches_played == 0 {
            0
        } else {
            (self.matches_won as u64 * 100 / self.matches_played as u64) as u32
        }
    }

    /// Suma un partido desde la perspectiva del equipo propio.
    pub fn record_match(&mut self, goals_for: u8, goals_against: u8) {
        self.matches_played += 1;
        self.goals_for += goals_for as u32;
        self.goals_against += goals_against as u32;
        match goals_for.cmp(&goals_against) {
            std::cmp::Ordering::Greater => self.matches_won += 1,
            std::cmp::Ordering::Equal => self.matches_drawn += 1,
            std::cmp::Ordering::Less => self.matches_lost += 1,
        }
    }

    pub fn to_json(&self) -> Json {
        obj([
            ("matches_played", num(self.matches_played)),
            ("matches_won", num(self.matches_won)),
            ("matches_drawn", num(self.matches_drawn)),
            ("matches_lost", num(self.matches_lost)),
            ("goals_for", num(self.goals_for)),
            ("goals_against", num(self.goals_against)),
            ("trainings", num(self.trainings)),
            ("challenges_completed", num(self.challenges_completed)),
        ])
    }

    pub fn from_json(value: &Json) -> Self {
        Self {
            matches_played: u32_of(value, "matches_played"),
            matches_won: u32_of(value, "matches_won"),
            matches_drawn: u32_of(value, "matches_drawn"),
            matches_lost: u32_of(value, "matches_lost"),
            goals_for: u32_of(value, "goals_for"),
            goals_against: u32_of(value, "goals_against"),
            trainings: u32_of(value, "trainings"),
            challenges_completed: u32_of(value, "challenges_completed"),
        }
    }
}

// ---------------------------------------------------------------------------
// Progreso de una actividad
// ---------------------------------------------------------------------------

/// Progreso de una actividad hacia la próxima medalla.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActivityProgress {
    pub value: u32,
    pub medal: Option<Medal>,
    pub next: Option<Medal>,
    /// Valor necesario para la próxima medalla (o el del oro si ya la tiene).
    pub target: u32,
}

impl ActivityProgress {
    /// Fracción 0..1 del progreso hacia la próxima medalla.
    pub fn fraction(&self) -> f32 {
        if self.target == 0 {
            0.0
        } else {
            (self.value as f32 / self.target as f32).clamp(0.0, 1.0)
        }
    }

    /// Barra de texto con la convención de [`crate::text::bar`].
    pub fn bar(&self, width: usize) -> String {
        crate::text::bar(self.value, self.target.max(1), width)
    }

    /// Barra ASCII: la fuente bitmap de la ventana no dibuja los bloques de
    /// [`crate::text::bar`], así que las pantallas usan esta variante.
    pub fn ascii_bar(&self, width: usize) -> String {
        let width = width.max(1);
        let target = self.target.max(1);
        let filled = ((self.value.min(target) as usize) * width) / target as usize;
        let percent = (self.fraction() * 100.0).round() as u32;
        format!(
            "[{}{}] {percent}%",
            "#".repeat(filled),
            "-".repeat(width - filled)
        )
    }
}

// ---------------------------------------------------------------------------
// Perfil
// ---------------------------------------------------------------------------

/// Perfil local único de progreso.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalProfile {
    /// Mejor medalla por actividad.
    pub medals: BTreeMap<String, Medal>,
    /// Récords por ejercicio de entrenamiento.
    pub drill_records: BTreeMap<String, DrillRecord>,
    /// Récords por escenario.
    pub scenario_records: BTreeMap<String, ScenarioRecord>,
    /// Récords de la academia por ejercicio y dificultad.
    pub academy_records: BTreeMap<String, AcademyRecord>,
    pub ladder_record: Option<LadderRecord>,
    pub series_record: Option<SeriesRecord>,
    pub stats: ProfileStats,
}

impl LocalProfile {
    pub fn new() -> Self {
        Self::default()
    }

    // -- medallas ---------------------------------------------------------

    /// Agrega una medalla; solo sube (bronce < plata < oro).
    ///
    /// Devuelve `true` si la medalla cambió.
    pub fn add_medal(&mut self, activity: &str, medal: Medal) -> bool {
        match self.medals.get(activity).copied() {
            Some(current) if current >= medal => false,
            _ => {
                self.medals.insert(activity.to_string(), medal);
                true
            }
        }
    }

    /// Recalcula la medalla de una actividad a partir de un valor y sus
    /// umbrales. Devuelve la medalla alcanzada (si hay).
    pub fn update_medal(&mut self, activity: &str, value: u32) -> Option<Medal> {
        let medal = Medal::for_value(value, activity_thresholds(activity))?;
        self.add_medal(activity, medal);
        Some(medal)
    }

    /// Medalla actual de una actividad.
    pub fn medal(&self, activity: &str) -> Option<Medal> {
        self.medals.get(activity).copied()
    }

    /// Medalla actual de una actividad (alias explícito de [`Self::medal`]).
    pub fn medals_for(&self, activity: &str) -> Option<Medal> {
        self.medal(activity)
    }

    /// Cuántas actividades tienen una medalla dada.
    pub fn medal_count(&self, medal: Medal) -> usize {
        self.medals.values().filter(|value| **value == medal).count()
    }

    /// Métrica que alimenta la medalla de una actividad.
    pub fn activity_metric(&self, activity: &str) -> u32 {
        match activity {
            ACTIVITY_TRAINING => self.training_points(),
            ACTIVITY_FRIENDLY => self.stats.matches_won,
            ACTIVITY_COMPETITION => self.scenario_completions(),
            ACTIVITY_CAREER => self
                .ladder_record
                .map(|ladder| ladder.titles * 3 + ladder.rounds / 3)
                .unwrap_or(0),
            ACTIVITY_LEGEND => self
                .series_record
                .map(|series| series.titles * 3 + series.seasons)
                .unwrap_or(0),
            ACTIVITY_CHALLENGES => self.stats.challenges_completed,
            _ => 0,
        }
    }

    /// Progreso de una actividad hacia la próxima medalla.
    pub fn activity_progress(&self, activity: &str) -> ActivityProgress {
        let thresholds = activity_thresholds(activity);
        let value = self.activity_metric(activity);
        let medal = self.medal(activity);
        let next = Medal::ALL
            .into_iter()
            .find(|candidate| medal.map(|current| *candidate > current).unwrap_or(true));
        let target = next
            .map(|medal| thresholds[medal.rank() as usize])
            .unwrap_or(thresholds[2]);
        ActivityProgress {
            value,
            medal,
            next,
            target,
        }
    }

    // -- entrenamiento ----------------------------------------------------

    /// Suma de los mejores puntajes de todos los ejercicios.
    pub fn training_points(&self) -> u32 {
        self.drill_records.values().map(|record| record.best).sum()
    }

    /// Registra un intento de entrenamiento y actualiza el récord del
    /// ejercicio solo si mejora. Devuelve `true` si el récord subió.
    pub fn update_drill(&mut self, drill: &str, points: u32, success: bool) -> bool {
        let record = self.drill_records.entry(drill.to_string()).or_default();
        record.attempts += 1;
        record.total_points += points;
        if success {
            record.successes += 1;
        }
        if points > record.best {
            record.best = points;
            true
        } else {
            false
        }
    }

    pub fn drill_record(&self, drill: &str) -> Option<&DrillRecord> {
        self.drill_records.get(drill)
    }

    /// Suma un entrenamiento completo: estadística, récord y medalla.
    pub fn record_training_result(&mut self, drill: &str, points: u32, success: bool) -> bool {
        self.stats.trainings += 1;
        let improved = self.update_drill(drill, points, success);
        self.update_medal(ACTIVITY_TRAINING, self.training_points());
        improved
    }

    // -- escenarios -------------------------------------------------------

    /// Total de escenarios completados.
    pub fn scenario_completions(&self) -> u32 {
        self.scenario_records
            .values()
            .map(|record| record.completions)
            .sum()
    }

    /// Registra una partida de escenario. Devuelve `true` si el mejor puntaje
    /// subió.
    pub fn update_scenario(&mut self, scenario: &str, score: u32, completed: bool) -> bool {
        let record = self
            .scenario_records
            .entry(scenario.to_string())
            .or_default();
        record.plays += 1;
        if completed {
            record.completions += 1;
        }
        if score > record.best_score {
            record.best_score = score;
            true
        } else {
            false
        }
    }

    pub fn scenario_record(&self, scenario: &str) -> Option<&ScenarioRecord> {
        self.scenario_records.get(scenario)
    }

    /// Suma un escenario jugado: récord, desafío completado y medalla.
    pub fn record_scenario_result(&mut self, scenario: &str, score: u32, completed: bool) -> bool {
        let improved = self.update_scenario(scenario, score, completed);
        if completed {
            self.stats.challenges_completed += 1;
        }
        self.update_medal(ACTIVITY_COMPETITION, self.scenario_completions());
        improved
    }

    /// Registra el resultado de un escenario con sus estrellas. Devuelve si
    /// mejoró el récord.
    pub fn record_scenario_outcome(
        &mut self,
        scenario: &str,
        score: u32,
        stars: u8,
        completed: bool,
    ) -> bool {
        let improved = self.record_scenario_result(scenario, score, completed);
        let record = self
            .scenario_records
            .entry(scenario.to_string())
            .or_default();
        let stars_improved = stars > record.best_stars;
        if stars_improved {
            record.best_stars = stars.min(3);
        }
        improved || stars_improved
    }

    // -- academia ---------------------------------------------------------

    /// Récord de la academia de un ejercicio y dificultad.
    pub fn academy_record(&self, key: &str) -> Option<&AcademyRecord> {
        self.academy_records.get(key)
    }

    /// Suma una sesión de academia: medalla, estrellas y mejor puntaje.
    /// Devuelve `true` si mejoró algún récord.
    pub fn record_academy_result(
        &mut self,
        key: &str,
        score: u32,
        stars: u8,
        medal: Option<Medal>,
    ) -> bool {
        self.academy_records
            .entry(key.to_string())
            .or_default()
            .record(score, stars, medal)
    }

    // -- escalera y serie --------------------------------------------------

    /// Registra una fecha de carrera en la escalera. Devuelve `true` si cambió
    /// algún récord (mejor puesto o título).
    pub fn update_ladder(&mut self, position: u32, won: bool, title: bool) -> bool {
        let ladder = self.ladder_record.get_or_insert_with(LadderRecord::default);
        ladder.rounds += 1;
        if won {
            ladder.wins += 1;
        } else {
            ladder.losses += 1;
        }
        let mut improved = false;
        if position > 0 && (ladder.best_position == 0 || position < ladder.best_position) {
            ladder.best_position = position;
            improved = true;
        }
        if title {
            ladder.titles += 1;
            improved = true;
        }
        self.update_medal(ACTIVITY_CAREER, self.activity_metric(ACTIVITY_CAREER));
        improved
    }

    pub fn ladder(&self) -> Option<&LadderRecord> {
        self.ladder_record.as_ref()
    }

    /// Registra el avance de la leyenda en su serie de temporadas. Devuelve
    /// `true` si cambió algún récord.
    pub fn update_series(&mut self, season: u32, matches: u32, goals: u32, titles: u32) -> bool {
        let series = self.series_record.get_or_insert_with(SeriesRecord::default);
        let previous = *series;
        series.seasons = series.seasons.max(season);
        series.matches = series.matches.max(matches);
        series.goals = series.goals.max(goals);
        series.titles = series.titles.max(titles);
        let improved = *series != previous;
        self.update_medal(ACTIVITY_LEGEND, self.activity_metric(ACTIVITY_LEGEND));
        improved
    }

    pub fn series(&self) -> Option<&SeriesRecord> {
        self.series_record.as_ref()
    }

    // -- estadísticas -----------------------------------------------------

    /// Suma un partido desde la perspectiva del equipo propio.
    pub fn record_match(&mut self, goals_for: u8, goals_against: u8) {
        self.stats.record_match(goals_for, goals_against);
        self.update_medal(ACTIVITY_FRIENDLY, self.stats.matches_won);
    }

    /// Suma un entrenamiento suelto (sin récord de ejercicio).
    pub fn record_training(&mut self) {
        self.stats.trainings += 1;
    }

    /// Suma un desafío completado.
    pub fn complete_challenge(&mut self) {
        self.stats.challenges_completed += 1;
        self.update_medal(ACTIVITY_CHALLENGES, self.stats.challenges_completed);
    }

    // -- persistencia -----------------------------------------------------

    /// Ruta del perfil dentro del directorio de partidas.
    pub fn path(dir: &Path) -> PathBuf {
        dir.join(PROFILE_FILE)
    }

    /// Guarda el perfil en `dir/profile.json` de forma atómica.
    pub fn save(&self, dir: &Path) -> Result<PathBuf, String> {
        self.save_to(Self::path(dir))
    }

    /// Guarda el perfil en una ruta exacta: escribe `<ruta>.tmp` y la renombra.
    pub fn save_to(&self, path: impl AsRef<Path>) -> Result<PathBuf, String> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
            }
        }
        let tmp = path.with_extension("json.tmp");
        let text = self.to_json().to_string_pretty();
        if let Err(error) = fs::write(&tmp, text) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("no se pudo escribir {}: {error}", tmp.display()));
        }
        if let Err(error) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("no se pudo renombrar a {}: {error}", path.display()));
        }
        Ok(path)
    }

    /// Carga el perfil de `dir/profile.json`. Archivo ausente o corrupto
    /// devuelve un perfil vacío (el arranque nunca falla por esto).
    pub fn load(dir: &Path) -> Self {
        Self::load_from(Self::path(dir))
    }

    /// Carga el perfil de una ruta exacta con la misma tolerancia.
    pub fn load_from(path: impl AsRef<Path>) -> Self {
        let Ok(text) = fs::read_to_string(path.as_ref()) else {
            return Self::new();
        };
        let Ok(value) = rb_core::json::parse(&text) else {
            return Self::new();
        };
        Self::from_json(&value).unwrap_or_default()
    }

    pub fn to_json(&self) -> Json {
        let medals = self
            .medals
            .iter()
            .map(|(activity, medal)| (activity.clone(), medal.to_json()))
            .collect();
        let drills = self
            .drill_records
            .iter()
            .map(|(drill, record)| (drill.clone(), record.to_json()))
            .collect();
        let scenarios = self
            .scenario_records
            .iter()
            .map(|(scenario, record)| (scenario.clone(), record.to_json()))
            .collect();
        let academy = self
            .academy_records
            .iter()
            .map(|(key, record)| (key.clone(), record.to_json()))
            .collect();
        obj([
            ("version", num(PROFILE_VERSION)),
            ("medals", Json::Obj(medals)),
            ("drill_records", Json::Obj(drills)),
            ("scenario_records", Json::Obj(scenarios)),
            ("academy_records", Json::Obj(academy)),
            (
                "ladder_record",
                self.ladder_record
                    .map(|ladder| ladder.to_json())
                    .unwrap_or(Json::Null),
            ),
            (
                "series_record",
                self.series_record
                    .map(|series| series.to_json())
                    .unwrap_or(Json::Null),
            ),
            ("stats", self.stats.to_json()),
        ])
    }

    /// Lee un perfil tolerando campos faltantes o de tipo inesperado.
    pub fn from_json(value: &Json) -> Result<Self, String> {
        if value.as_obj().is_none() {
            return Err("el perfil debe ser un objeto JSON".into());
        }
        let mut profile = Self::new();
        if let Some(entries) = value.get("medals").and_then(Json::as_obj) {
            for (activity, medal) in entries {
                if let Some(medal) = Medal::from_json(medal) {
                    profile
                        .medals
                        .insert(activity.clone(), medal);
                }
            }
        }
        if let Some(entries) = value.get("drill_records").and_then(Json::as_obj) {
            for (drill, record) in entries {
                profile
                    .drill_records
                    .insert(drill.clone(), DrillRecord::from_json(record));
            }
        }
        if let Some(entries) = value.get("scenario_records").and_then(Json::as_obj) {
            for (scenario, record) in entries {
                profile
                    .scenario_records
                    .insert(scenario.clone(), ScenarioRecord::from_json(record));
            }
        }
        if let Some(entries) = value.get("academy_records").and_then(Json::as_obj) {
            for (key, record) in entries {
                profile
                    .academy_records
                    .insert(key.clone(), AcademyRecord::from_json(record));
            }
        }
        profile.ladder_record = value
            .get("ladder_record")
            .filter(|value| !value.is_null())
            .map(LadderRecord::from_json);
        profile.series_record = value
            .get("series_record")
            .filter(|value| !value.is_null())
            .map(SeriesRecord::from_json);
        if let Some(stats) = value.get("stats") {
            profile.stats = ProfileStats::from_json(stats);
        }
        Ok(profile)
    }
}

// ---------------------------------------------------------------------------
// Helpers de JSON
// ---------------------------------------------------------------------------

fn obj<const N: usize>(fields: [(&str, Json); N]) -> Json {
    Json::Obj(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

fn num(value: impl Into<f64>) -> Json {
    Json::Num(value.into())
}

fn u32_of(value: &Json, key: &str) -> u32 {
    value
        .get(key)
        .and_then(Json::as_f64)
        .filter(|number| number.is_finite() && *number >= 0.0)
        .map(|number| number as u32)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("rustball-profile-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn populated() -> LocalProfile {
        let mut profile = LocalProfile::new();
        profile.add_medal(ACTIVITY_TRAINING, Medal::Gold);
        profile.add_medal(ACTIVITY_FRIENDLY, Medal::Silver);
        profile.update_drill("Remate", 42, true);
        profile.update_drill("Remate", 18, false);
        profile.update_scenario("Liga de prueba", 7, true);
        profile.record_scenario_outcome("Escenario de prueba", 3, 2, true);
        profile.record_academy_result("shooting-normal", 320, 2, Some(Medal::Silver));
        profile.update_ladder(3, true, false);
        profile.update_series(2, 20, 14, 1);
        profile.record_match(3, 1);
        profile.record_match(0, 0);
        profile.record_match(1, 2);
        profile.record_training();
        profile.complete_challenge();
        profile
    }

    #[test]
    fn json_roundtrip_preserves_everything() {
        let profile = populated();
        let text = profile.to_json().to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let loaded = LocalProfile::from_json(&parsed).unwrap();
        assert_eq!(loaded, profile);
        assert_eq!(loaded.medal(ACTIVITY_TRAINING), Some(Medal::Gold));
        assert_eq!(loaded.drill_record("Remate").unwrap().best, 42);
        assert_eq!(loaded.scenario_record("Liga de prueba").unwrap().plays, 1);
        assert_eq!(
            loaded.scenario_record("Escenario de prueba").unwrap().best_stars,
            2
        );
        assert_eq!(
            loaded.academy_record("shooting-normal").unwrap().best_score,
            320
        );
        assert_eq!(loaded.ladder().unwrap().best_position, 3);
        assert_eq!(loaded.series().unwrap().goals, 14);
        assert_eq!(loaded.stats.matches_played, 3);
    }

    #[test]
    fn missing_file_loads_default_profile() {
        let dir = temp_dir("missing");
        let profile = LocalProfile::load(&dir);
        assert_eq!(profile, LocalProfile::default());
        assert!(profile.medals.is_empty());
    }

    #[test]
    fn corrupt_file_loads_default_profile() {
        let dir = temp_dir("corrupt");
        fs::create_dir_all(&dir).unwrap();
        fs::write(LocalProfile::path(&dir), "{ esto no es json").unwrap();
        assert_eq!(LocalProfile::load(&dir), LocalProfile::default());
        // JSON válido pero con forma inesperada: también cae al perfil vacío.
        fs::write(LocalProfile::path(&dir), "[1,2,3]").unwrap();
        assert_eq!(LocalProfile::load(&dir), LocalProfile::default());
        // Campos de tipo inesperado se ignoran sin romper.
        fs::write(
            LocalProfile::path(&dir),
            r#"{"medals":{"amistoso":"oro"},"stats":{"matches_won":"x"}}"#,
        )
        .unwrap();
        let profile = LocalProfile::load(&dir);
        assert_eq!(profile.medal(ACTIVITY_FRIENDLY), Some(Medal::Gold));
        assert_eq!(profile.stats.matches_won, 0);
    }

    #[test]
    fn medals_only_go_up() {
        let mut profile = LocalProfile::new();
        assert!(profile.add_medal(ACTIVITY_FRIENDLY, Medal::Bronze));
        assert!(!profile.add_medal(ACTIVITY_FRIENDLY, Medal::Bronze));
        assert!(profile.add_medal(ACTIVITY_FRIENDLY, Medal::Silver));
        assert!(!profile.add_medal(ACTIVITY_FRIENDLY, Medal::Bronze));
        assert_eq!(profile.medals_for(ACTIVITY_FRIENDLY), Some(Medal::Silver));
        assert!(profile.add_medal(ACTIVITY_FRIENDLY, Medal::Gold));
        assert_eq!(profile.medals_for(ACTIVITY_FRIENDLY), Some(Medal::Gold));
        assert!(!profile.add_medal(ACTIVITY_FRIENDLY, Medal::Silver));
        assert!(Medal::Bronze < Medal::Silver && Medal::Silver < Medal::Gold);
    }

    #[test]
    fn records_only_update_when_improved() {
        let mut profile = LocalProfile::new();
        assert!(profile.update_drill("Pases", 30, true));
        assert!(!profile.update_drill("Pases", 10, false));
        let record = profile.drill_record("Pases").unwrap();
        assert_eq!(record.best, 30);
        assert_eq!(record.attempts, 2);
        assert_eq!(record.successes, 1);
        assert_eq!(record.total_points, 40);
        assert!(profile.update_drill("Pases", 55, true));
        assert_eq!(profile.drill_record("Pases").unwrap().best, 55);

        assert!(profile.update_scenario("Copa", 5, true));
        assert!(!profile.update_scenario("Copa", 2, false));
        let scenario = profile.scenario_record("Copa").unwrap();
        assert_eq!(scenario.best_score, 5);
        assert_eq!(scenario.plays, 2);
        assert_eq!(scenario.completions, 1);

        // Academia: el récord guarda el mejor puntaje, las mejores estrellas y
        // la mejor medalla; nunca baja.
        assert!(profile.record_academy_result("passing-hard", 120, 1, Some(Medal::Bronze)));
        assert!(!profile.record_academy_result("passing-hard", 80, 1, Some(Medal::Bronze)));
        assert!(profile.record_academy_result("passing-hard", 90, 2, Some(Medal::Silver)));
        assert!(!profile.record_academy_result("passing-hard", 60, 0, None));
        let academy = profile.academy_record("passing-hard").unwrap();
        assert_eq!(academy.best_score, 120);
        assert_eq!(academy.best_stars, 2);
        assert_eq!(academy.medal, Some(Medal::Silver));
        assert_eq!(academy.plays, 4);
    }

    #[test]
    fn stats_accumulate_by_result() {
        let mut profile = LocalProfile::new();
        profile.record_match(2, 0);
        profile.record_match(1, 1);
        profile.record_match(0, 3);
        let stats = profile.stats;
        assert_eq!(stats.matches_played, 3);
        assert_eq!(stats.matches_won, 1);
        assert_eq!(stats.matches_drawn, 1);
        assert_eq!(stats.matches_lost, 1);
        assert_eq!(stats.goals_for, 3);
        assert_eq!(stats.goals_against, 4);
        assert_eq!(stats.goal_difference(), -1);
        assert_eq!(stats.win_rate(), 33);
        profile.record_training_result("Remate", 25, true);
        profile.complete_challenge();
        assert_eq!(profile.stats.trainings, 1);
        assert_eq!(profile.stats.challenges_completed, 1);
    }

    #[test]
    fn save_and_reload_between_sessions() {
        let dir = temp_dir("session");
        let mut profile = populated();
        let path = profile.save(&dir).unwrap();
        assert_eq!(path, LocalProfile::path(&dir));
        assert!(path.exists());
        // No queda el archivo temporal del guardado atómico.
        assert!(!path.with_extension("json.tmp").exists());

        // «Nueva sesión»: se vuelve a cargar desde disco.
        let loaded = LocalProfile::load(&dir);
        assert_eq!(loaded, profile);

        // Los cambios de la segunda sesión se persisten encima.
        profile.record_match(4, 2);
        profile.save(&dir).unwrap();
        let reloaded = LocalProfile::load(&dir);
        assert_eq!(reloaded.stats.matches_played, 4);
    }

    #[test]
    fn progress_tracks_next_medal() {
        let mut profile = LocalProfile::new();
        let start = profile.activity_progress(ACTIVITY_FRIENDLY);
        assert_eq!(start.medal, None);
        assert_eq!(start.next, Some(Medal::Bronze));
        assert_eq!(start.value, 0);
        assert_eq!(start.fraction(), 0.0); // target = 1 → 0/1
        profile.record_match(1, 0);
        let after = profile.activity_progress(ACTIVITY_FRIENDLY);
        assert_eq!(after.medal, Some(Medal::Bronze));
        assert_eq!(after.next, Some(Medal::Silver));
        assert!(after.fraction() > 0.0 && after.fraction() < 1.0);
        assert!(after.bar(8).contains('%'));
    }
}
