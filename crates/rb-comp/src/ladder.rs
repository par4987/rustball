//! Modo escalera: carrera por divisiones con temporadas cortas.
//!
//! La escalera es un modo de progresión individual: cada temporada se juegan
//! `matches_per_season` partidos (10 por defecto) contra rivales de dificultad
//! creciente y, al cerrarla, los puntos deciden si se asciende, se desciende o
//! se mantiene la división. Es la base lógica del modo: no simula partidos, solo
//! genera el calendario, registra resultados y evalúa la temporada.
//!
//! Decisiones tomadas (el diseño no cierra estos puntos):
//!
//! - **División 1 = máxima categoría** (misma convención que `level` en
//!   [`crate::season`]). Ascender baja el número (5 -> 4) y descender lo sube
//!   (5 -> 6); la división siempre queda acotada a
//!   [`LADDER_MIN_DIVISION`]..=[`LADDER_MAX_DIVISION`].
//! - `LadderSpec::division` es la división **inicial** de la configuración;
//!   `LadderState::division` es la **actual** y cambia con cada temporada.
//! - Al cerrar la temporada: `puntos >= promote_at` asciende y
//!   `puntos <= relegate_at` desciende. En los extremos de la escalera el
//!   umbral se ignora (no se puede subir de 1 ni bajar de 10) y el veredicto es
//!   [`LadderVerdict::Stayed`].
//! - El calendario es determinista: sale de `seed_base`, de la temporada y del
//!   índice de partido. La dificultad del rival crece a lo largo de la
//!   temporada (de [`Difficulty::Beginner`] a [`Difficulty::Superstar`]) salvo
//!   que `difficulty_per_match` fije una lista explícita.
//! - El rival no se materializa en este crate: cada partido lleva su
//!   dificultad y su semilla; la capa de presentación elige el equipo real que
//!   corresponda.
//! - El JSON es compatible con guardados: los campos faltantes toman su valor
//!   por defecto. `seed_base` se guarda como string decimal para no perder
//!   precisión (un `f64` solo representa enteros hasta 2^53); al leer también
//!   se acepta un número.

use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_data::jsonable::Jsonable;
use rb_data::{Difficulty, InjuryBook};

// ---------------------------------------------------------------------------
// Límites y constantes
// ---------------------------------------------------------------------------

/// División máxima categoría (la cima de la escalera).
pub const LADDER_MIN_DIVISION: u8 = 1;
/// División mínima categoría (el fondo de la escalera).
pub const LADDER_MAX_DIVISION: u8 = 10;
/// Partidos por temporada cuando no se configura otra cosa.
pub const DEFAULT_MATCHES_PER_SEASON: u8 = 10;
/// Temporada inicial de una escalera nueva.
pub const DEFAULT_SEASON: u32 = 1;

/// Dificultades en orden creciente, de la más fácil a la más difícil.
pub const DIFFICULTY_LEVELS: [Difficulty; 6] = [
    Difficulty::Beginner,
    Difficulty::Amateur,
    Difficulty::Regular,
    Difficulty::Professional,
    Difficulty::TopPlayer,
    Difficulty::Superstar,
];

/// Nivel 0-based de una dificultad dentro de [`DIFFICULTY_LEVELS`]
/// (0 = la más fácil).
pub fn difficulty_level(difficulty: Difficulty) -> u8 {
    match difficulty {
        Difficulty::Beginner => 0,
        Difficulty::Amateur => 1,
        Difficulty::Regular => 2,
        Difficulty::Professional => 3,
        Difficulty::TopPlayer => 4,
        Difficulty::Superstar => 5,
    }
}

// ---------------------------------------------------------------------------
// Resultado de un partido y veredicto de temporada
// ---------------------------------------------------------------------------

/// Resultado de un partido de escalera desde el punto de vista del jugador.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LadderResult {
    Win,
    Draw,
    Loss,
}

impl LadderResult {
    /// Puntos que otorga (3 - 1 - 0).
    pub fn points(self) -> u32 {
        match self {
            LadderResult::Win => 3,
            LadderResult::Draw => 1,
            LadderResult::Loss => 0,
        }
    }

    /// Letra que usan las pantallas: G (ganado), E (empatado), P (perdido).
    pub fn letter(self) -> char {
        match self {
            LadderResult::Win => 'G',
            LadderResult::Draw => 'E',
            LadderResult::Loss => 'P',
        }
    }

    /// Nombre estable para guardar en JSON.
    pub fn name(self) -> &'static str {
        match self {
            LadderResult::Win => "Win",
            LadderResult::Draw => "Draw",
            LadderResult::Loss => "Loss",
        }
    }

    pub fn from_name(name: &str) -> Result<Self, String> {
        match name {
            "Win" => Ok(LadderResult::Win),
            "Draw" => Ok(LadderResult::Draw),
            "Loss" => Ok(LadderResult::Loss),
            other => Err(format!("resultado de escalera desconocido '{other}'")),
        }
    }

    pub fn to_json(self) -> Json {
        Json::Str(self.name().into())
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let name = j
            .as_str()
            .ok_or_else(|| "se esperaba un string para el resultado".to_string())?;
        Self::from_name(name)
    }
}

/// Qué pasó con la división al cerrar una temporada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LadderVerdict {
    /// Se subió de división (número menor).
    Promoted,
    /// Se bajó de división (número mayor).
    Relegated,
    /// Se mantuvo la división.
    Stayed,
}

impl LadderVerdict {
    pub fn name(self) -> &'static str {
        match self {
            LadderVerdict::Promoted => "Promoted",
            LadderVerdict::Relegated => "Relegated",
            LadderVerdict::Stayed => "Stayed",
        }
    }

    pub fn from_name(name: &str) -> Result<Self, String> {
        match name {
            "Promoted" => Ok(LadderVerdict::Promoted),
            "Relegated" => Ok(LadderVerdict::Relegated),
            "Stayed" => Ok(LadderVerdict::Stayed),
            other => Err(format!("veredicto de temporada desconocido '{other}'")),
        }
    }

    /// Etiqueta corta en español para la UI.
    pub fn label(self) -> &'static str {
        match self {
            LadderVerdict::Promoted => "Ascenso",
            LadderVerdict::Relegated => "Descenso",
            LadderVerdict::Stayed => "Se mantiene",
        }
    }
}

// ---------------------------------------------------------------------------
// Especificación
// ---------------------------------------------------------------------------

/// Configuración de la escalera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LadderSpec {
    /// División inicial (1 = máxima, 10 = mínima).
    pub division: u8,
    /// Partidos que se juegan en cada temporada.
    pub matches_per_season: u8,
    /// Puntos mínimos para ascender al cerrar la temporada.
    pub promote_at: u8,
    /// Puntos máximos para descender al cerrar la temporada.
    pub relegate_at: u8,
    /// Dificultad de cada partido, en orden. Vacío = rampa automática de
    /// [`Difficulty::Beginner`] a [`Difficulty::Superstar`] a lo largo de la
    /// temporada. Si tiene valores, debe tener exactamente
    /// `matches_per_season` entradas.
    pub difficulty_per_match: Vec<Difficulty>,
}

impl Default for LadderSpec {
    fn default() -> Self {
        Self {
            division: LADDER_MAX_DIVISION,
            matches_per_season: DEFAULT_MATCHES_PER_SEASON,
            promote_at: 18,
            relegate_at: 6,
            difficulty_per_match: Vec::new(),
        }
    }
}

impl LadderSpec {
    /// Problemas de configuración (vacío si la escalera es jugable).
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if !(LADDER_MIN_DIVISION..=LADDER_MAX_DIVISION).contains(&self.division) {
            problems.push(format!(
                "la división debe estar entre {LADDER_MIN_DIVISION} y {LADDER_MAX_DIVISION} (es {})",
                self.division
            ));
        }
        if self.matches_per_season == 0 {
            problems.push("la temporada necesita al menos 1 partido".into());
        }
        if self.promote_at <= self.relegate_at {
            problems.push(format!(
                "promote_at ({}) debe ser mayor que relegate_at ({})",
                self.promote_at, self.relegate_at
            ));
        }
        if !self.difficulty_per_match.is_empty()
            && self.difficulty_per_match.len() != self.matches_per_season as usize
        {
            problems.push(format!(
                "difficulty_per_match tiene {} entradas y la temporada tiene {} partidos",
                self.difficulty_per_match.len(),
                self.matches_per_season
            ));
        }
        problems
    }

    pub fn is_valid(&self) -> bool {
        self.validate().is_empty()
    }

    /// Dificultad del partido `index` (0-based).
    ///
    /// Si hay una lista explícita se usa esa; si no, se reparte la rampa de
    /// dificultades en la temporada. Un índice fuera de la temporada devuelve
    /// como máximo [`Difficulty::Superstar`].
    pub fn difficulty_at(&self, index: usize) -> Difficulty {
        if let Some(difficulty) = self.difficulty_per_match.get(index) {
            return *difficulty;
        }
        let count = self.matches_per_season.max(1) as usize;
        let last = DIFFICULTY_LEVELS.len() - 1;
        let position = index.min(count - 1);
        let level = position * last / (count - 1).max(1);
        DIFFICULTY_LEVELS[level.min(last)]
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("division".into(), Json::Num(self.division as f64)),
            (
                "matches_per_season".into(),
                Json::Num(self.matches_per_season as f64),
            ),
            ("promote_at".into(), Json::Num(self.promote_at as f64)),
            ("relegate_at".into(), Json::Num(self.relegate_at as f64)),
            (
                "difficulty_per_match".into(),
                Json::Arr(
                    self.difficulty_per_match
                        .iter()
                        .map(|difficulty| difficulty.to_json())
                        .collect(),
                ),
            ),
        ])
    }

    /// Lee una configuración; los campos faltantes usan [`LadderSpec::default`].
    pub fn from_json(j: &Json) -> Result<Self, String> {
        let defaults = Self::default();
        Ok(Self {
            division: opt_u8(j, "division")?.unwrap_or(defaults.division),
            matches_per_season: opt_u8(j, "matches_per_season")?
                .unwrap_or(defaults.matches_per_season),
            promote_at: opt_u8(j, "promote_at")?.unwrap_or(defaults.promote_at),
            relegate_at: opt_u8(j, "relegate_at")?.unwrap_or(defaults.relegate_at),
            difficulty_per_match: match j.get("difficulty_per_match") {
                Some(value) => as_array(value)?
                    .iter()
                    .map(Difficulty::from_json)
                    .collect::<Result<_, _>>()?,
                None => Vec::new(),
            },
        })
    }
}

// ---------------------------------------------------------------------------
// Partido generado
// ---------------------------------------------------------------------------

/// Un partido del calendario de la escalera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LadderMatch {
    /// Índice 0-based dentro de la temporada.
    pub index: u8,
    /// Dificultad del rival: crece con el índice.
    pub rival_difficulty: Difficulty,
    /// Semilla para simular el partido de forma reproducible.
    pub seed: u64,
    /// Resultado, si ya se jugó.
    pub result: Option<LadderResult>,
}

impl LadderMatch {
    pub fn is_played(&self) -> bool {
        self.result.is_some()
    }

    /// Puntos del jugador en este partido (0 si todavía no se jugó).
    pub fn points(&self) -> u32 {
        self.result.map(LadderResult::points).unwrap_or(0)
    }
}

// ---------------------------------------------------------------------------
// Estado
// ---------------------------------------------------------------------------

/// Resumen de una temporada cerrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LadderSeasonRecord {
    /// Número de temporada (arranca en [`DEFAULT_SEASON`]).
    pub season: u32,
    /// División con la que se jugó.
    pub division: u8,
    /// División para la temporada siguiente (acotada).
    pub next_division: u8,
    /// Puntos de la temporada cerrada.
    pub points: u32,
    /// Victorias de la temporada cerrada.
    pub wins: u32,
    /// Empates de la temporada cerrada.
    pub draws: u32,
    /// Derrotas de la temporada cerrada.
    pub losses: u32,
    /// Qué pasó con la división.
    pub verdict: LadderVerdict,
}

impl LadderSeasonRecord {
    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("season".into(), Json::Num(self.season as f64)),
            ("division".into(), Json::Num(self.division as f64)),
            ("next_division".into(), Json::Num(self.next_division as f64)),
            ("points".into(), Json::Num(self.points as f64)),
            ("wins".into(), Json::Num(self.wins as f64)),
            ("draws".into(), Json::Num(self.draws as f64)),
            ("losses".into(), Json::Num(self.losses as f64)),
            ("verdict".into(), Json::Str(self.verdict.name().into())),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let division = opt_u8(j, "division")?.unwrap_or(LADDER_MIN_DIVISION);
        Ok(Self {
            season: opt_u32(j, "season")?.unwrap_or(0),
            division,
            next_division: opt_u8(j, "next_division")?.unwrap_or(division),
            points: opt_u32(j, "points")?.unwrap_or(0),
            wins: opt_u32(j, "wins")?.unwrap_or(0),
            draws: opt_u32(j, "draws")?.unwrap_or(0),
            losses: opt_u32(j, "losses")?.unwrap_or(0),
            verdict: match j.get("verdict") {
                Some(value) => LadderVerdict::from_name(
                    value
                        .as_str()
                        .ok_or_else(|| "se esperaba un string para el veredicto".to_string())?,
                )?,
                None => LadderVerdict::Stayed,
            },
        })
    }
}

/// Progreso completo de una escalera: temporada actual e historial.
///
/// Se puede guardar y recuperar en cualquier momento; los resultados jugados y
/// las temporadas cerradas se conservan en el JSON, junto al parte médico de
/// los partidos de escalera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LadderState {
    /// Configuración de la escalera.
    pub spec: LadderSpec,
    /// Semilla base de la que salen los calendarios de cada temporada.
    pub seed_base: u64,
    /// Temporada actual (1-based).
    pub season: u32,
    /// División actual.
    pub division: u8,
    /// Puntos de la temporada actual.
    pub points: u32,
    /// Victorias de la temporada actual.
    pub wins: u32,
    /// Empates de la temporada actual.
    pub draws: u32,
    /// Derrotas de la temporada actual.
    pub losses: u32,
    /// Partidos jugados en la temporada actual.
    pub played: u32,
    /// Resultados de la temporada actual, en orden de partido.
    pub results: Vec<LadderResult>,
    /// Temporadas cerradas, de la más vieja a la más nueva.
    pub history: Vec<LadderSeasonRecord>,
    /// Lesiones en curso del jugador y sus equipos de escalera. Se guarda con
    /// la escalera para que las bajas sigan dejando fuera a los jugadores al
    /// reanudar una temporada.
    pub injuries: InjuryBook,
}

impl LadderState {
    /// Crea una escalera nueva en la división inicial de `spec`.
    pub fn new(spec: LadderSpec, seed_base: u64) -> Result<Self, String> {
        let problems = spec.validate();
        if !problems.is_empty() {
            return Err(format!("escalera inválida: {}", problems.join("; ")));
        }
        Ok(Self {
            division: spec.division,
            spec,
            seed_base,
            season: DEFAULT_SEASON,
            points: 0,
            wins: 0,
            draws: 0,
            losses: 0,
            played: 0,
            results: Vec::new(),
            history: Vec::new(),
            injuries: InjuryBook::new(),
        })
    }

    /// Partidos de la temporada actual.
    pub fn match_count(&self) -> u8 {
        self.spec.matches_per_season
    }

    /// Partidos que faltan jugar en la temporada.
    pub fn remaining(&self) -> u32 {
        (self.match_count() as u32).saturating_sub(self.played)
    }

    /// Semilla del partido `index`: estable para (semilla base, temporada, índice).
    pub fn match_seed(&self, index: u8) -> u64 {
        let salt = ((self.season as u64) << 8) | index as u64;
        Rng::from_parts(self.seed_base, salt).next_u64()
    }

    /// Calendario completo de la temporada, con resultados ya jugados.
    pub fn schedule(&self) -> Vec<LadderMatch> {
        (0..self.match_count())
            .map(|index| LadderMatch {
                index,
                rival_difficulty: self.spec.difficulty_at(index as usize),
                seed: self.match_seed(index),
                result: self.results.get(index as usize).copied(),
            })
            .collect()
    }

    /// Próximo partido a jugar, si queda alguno.
    pub fn next_match(&self) -> Option<LadderMatch> {
        self.schedule().into_iter().find(|m| !m.is_played())
    }

    /// La temporada terminó cuando se jugaron todos los partidos.
    pub fn is_season_complete(&self) -> bool {
        self.played >= self.match_count() as u32
    }

    /// Registra el resultado del partido `index`.
    ///
    /// Los partidos se juegan en orden: `index` debe ser el próximo pendiente.
    pub fn record_result(&mut self, index: u8, result: LadderResult) -> Result<(), String> {
        if self.is_season_complete() {
            return Err("la temporada ya tiene todos los partidos jugados".into());
        }
        if index as u32 != self.played {
            return Err(format!(
                "hay que jugar los partidos en orden: se esperaba {} y llegó {index}",
                self.played
            ));
        }
        self.results.push(result);
        self.played += 1;
        match result {
            LadderResult::Win => {
                self.wins += 1;
                self.points += result.points();
            }
            LadderResult::Draw => {
                self.draws += 1;
                self.points += result.points();
            }
            LadderResult::Loss => self.losses += 1,
        }
        Ok(())
    }

    /// Registra el resultado del próximo partido pendiente.
    pub fn record_next(&mut self, result: LadderResult) -> Result<(), String> {
        let index = self.played as u8;
        self.record_result(index, result)
    }

    /// Veredicto que tendría la temporada con los puntos actuales.
    ///
    /// Es una consulta pura: no modifica el estado ni exige la temporada
    /// completa. En los extremos de la escalera los umbrales se ignoran.
    pub fn evaluate(&self) -> LadderVerdict {
        if self.points >= self.spec.promote_at as u32 && self.division > LADDER_MIN_DIVISION {
            LadderVerdict::Promoted
        } else if self.points <= self.spec.relegate_at as u32 && self.division < LADDER_MAX_DIVISION
        {
            LadderVerdict::Relegated
        } else {
            LadderVerdict::Stayed
        }
    }

    /// Cierra la temporada: evalúa ascenso/descenso, guarda el resumen en el
    /// historial, aplica la división resultante y deja todo listo para la
    /// temporada siguiente.
    pub fn finish_season(&mut self) -> Result<LadderSeasonRecord, String> {
        if !self.is_season_complete() {
            return Err(format!(
                "faltan {} partidos para cerrar la temporada",
                self.remaining()
            ));
        }
        let verdict = self.evaluate();
        let next_division = match verdict {
            LadderVerdict::Promoted => self.division - 1,
            LadderVerdict::Relegated => self.division + 1,
            LadderVerdict::Stayed => self.division,
        };
        let record = LadderSeasonRecord {
            season: self.season,
            division: self.division,
            next_division,
            points: self.points,
            wins: self.wins,
            draws: self.draws,
            losses: self.losses,
            verdict,
        };
        self.history.push(record);
        self.season = self.season.saturating_add(1);
        self.division = next_division;
        self.points = 0;
        self.wins = 0;
        self.draws = 0;
        self.losses = 0;
        self.played = 0;
        self.results.clear();
        Ok(record)
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("spec".into(), self.spec.to_json()),
            ("seed_base".into(), seed_to_json(self.seed_base)),
            ("season".into(), Json::Num(self.season as f64)),
            ("division".into(), Json::Num(self.division as f64)),
            ("points".into(), Json::Num(self.points as f64)),
            ("wins".into(), Json::Num(self.wins as f64)),
            ("draws".into(), Json::Num(self.draws as f64)),
            ("losses".into(), Json::Num(self.losses as f64)),
            ("played".into(), Json::Num(self.played as f64)),
            (
                "results".into(),
                Json::Arr(self.results.iter().map(|r| r.to_json()).collect()),
            ),
            (
                "history".into(),
                Json::Arr(self.history.iter().map(|r| r.to_json()).collect()),
            ),
            ("injuries".into(), self.injuries.to_json()),
        ])
    }

    /// Recupera una escalera guardada. Los campos faltantes usan su valor por
    /// defecto; la configuración resultante debe ser válida.
    pub fn from_json(j: &Json) -> Result<Self, String> {
        let spec = match j.get("spec") {
            Some(value) => LadderSpec::from_json(value)?,
            None => LadderSpec::default(),
        };
        let problems = spec.validate();
        if !problems.is_empty() {
            return Err(format!("escalera inválida: {}", problems.join("; ")));
        }
        let division = opt_u8(j, "division")?.unwrap_or(spec.division);
        if !(LADDER_MIN_DIVISION..=LADDER_MAX_DIVISION).contains(&division) {
            return Err(format!(
                "división fuera de rango: {division} (se espera {LADDER_MIN_DIVISION}..={LADDER_MAX_DIVISION})"
            ));
        }
        Ok(Self {
            spec,
            seed_base: match j.get("seed_base") {
                Some(value) => seed_from_json(value)?,
                None => 0,
            },
            season: opt_u32(j, "season")?.unwrap_or(DEFAULT_SEASON),
            division,
            points: opt_u32(j, "points")?.unwrap_or(0),
            wins: opt_u32(j, "wins")?.unwrap_or(0),
            draws: opt_u32(j, "draws")?.unwrap_or(0),
            losses: opt_u32(j, "losses")?.unwrap_or(0),
            played: opt_u32(j, "played")?.unwrap_or(0),
            results: match j.get("results") {
                Some(value) => as_array(value)?
                    .iter()
                    .map(LadderResult::from_json)
                    .collect::<Result<_, _>>()?,
                None => Vec::new(),
            },
            history: match j.get("history") {
                Some(value) => as_array(value)?
                    .iter()
                    .map(LadderSeasonRecord::from_json)
                    .collect::<Result<_, _>>()?,
                None => Vec::new(),
            },
            // Guardados viejos sin parte médico: libro vacío.
            injuries: match j.get("injuries") {
                Some(value) => InjuryBook::from_json(value)?,
                None => InjuryBook::new(),
            },
        })
    }
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

fn opt_f64(j: &Json, key: &str) -> Result<Option<f64>, String> {
    match j.get(key) {
        Some(value) => value
            .as_f64()
            .map(Some)
            .ok_or_else(|| format!("'{key}' debe ser un número en el JSON de la escalera")),
        None => Ok(None),
    }
}

fn opt_u8(j: &Json, key: &str) -> Result<Option<u8>, String> {
    Ok(opt_f64(j, key)?.map(|n| n as u8))
}

fn opt_u32(j: &Json, key: &str) -> Result<Option<u32>, String> {
    Ok(opt_f64(j, key)?.map(|n| n as u32))
}

fn as_array(j: &Json) -> Result<&[Json], String> {
    j.as_arr()
        .ok_or_else(|| "se esperaba un array JSON".to_string())
}

/// Las semillas se guardan como string decimal para conservar los 64 bits.
fn seed_to_json(seed: u64) -> Json {
    Json::Str(seed.to_string())
}

fn seed_from_json(j: &Json) -> Result<u64, String> {
    match j {
        Json::Str(text) => text
            .parse::<u64>()
            .map_err(|_| format!("semilla inválida '{text}'")),
        Json::Num(value) => {
            if *value < 0.0 || value.fract() != 0.0 {
                return Err(format!("semilla inválida '{value}'"));
            }
            Ok(*value as u64)
        }
        _ => Err("se esperaba una semilla (string decimal o número)".into()),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> LadderSpec {
        LadderSpec {
            division: 5,
            ..LadderSpec::default()
        }
    }

    fn state(seed: u64) -> LadderState {
        LadderState::new(spec(), seed).unwrap()
    }

    /// Juega la temporada completa con el mismo resultado.
    fn play_season(state: &mut LadderState, result: LadderResult) {
        while !state.is_season_complete() {
            state.record_next(result).unwrap();
        }
    }

    #[test]
    fn default_spec_is_valid_with_ten_matches() {
        let spec = LadderSpec::default();
        assert!(spec.is_valid(), "{:?}", spec.validate());
        assert_eq!(spec.matches_per_season, 10);
        assert!((LADDER_MIN_DIVISION..=LADDER_MAX_DIVISION).contains(&spec.division));
    }

    #[test]
    fn spec_validation_rejects_out_of_range_values() {
        let invalid = |f: &dyn Fn(&mut LadderSpec)| {
            let mut spec = LadderSpec::default();
            f(&mut spec);
            assert!(!spec.is_valid(), "debería ser inválida: {spec:?}");
            assert!(LadderState::new(spec, 1).is_err());
        };
        invalid(&|s| s.division = 0);
        invalid(&|s| s.division = LADDER_MAX_DIVISION + 1);
        invalid(&|s| s.matches_per_season = 0);
        invalid(&|s| s.promote_at = s.relegate_at);
        invalid(&|s| s.relegate_at = s.promote_at + 1);
        invalid(&|s| s.difficulty_per_match = vec![Difficulty::Regular; 3]);
    }

    #[test]
    fn spec_accepts_boundary_divisions_and_custom_difficulties() {
        for division in [LADDER_MIN_DIVISION, LADDER_MAX_DIVISION] {
            let spec = LadderSpec {
                division,
                difficulty_per_match: vec![Difficulty::Regular; 10],
                ..LadderSpec::default()
            };
            assert!(spec.is_valid(), "{:?}", spec.validate());
        }
    }

    #[test]
    fn schedule_is_deterministic_and_seeded() {
        let a = state(1234);
        let b = state(1234);
        let c = state(9999);
        assert_eq!(a.schedule(), b.schedule());
        assert_eq!(a.schedule(), a.schedule());
        let seeds_a: Vec<u64> = a.schedule().iter().map(|m| m.seed).collect();
        let seeds_c: Vec<u64> = c.schedule().iter().map(|m| m.seed).collect();
        assert_ne!(seeds_a, seeds_c, "otra semilla base, otro calendario");
        let mut unique = seeds_a.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), seeds_a.len(), "cada partido tiene su semilla");
    }

    #[test]
    fn schedule_difficulty_grows_across_the_season() {
        let state = state(7);
        let schedule = state.schedule();
        assert_eq!(schedule.len(), 10);
        assert_eq!(schedule[0].rival_difficulty, Difficulty::Beginner);
        assert_eq!(
            schedule[schedule.len() - 1].rival_difficulty,
            Difficulty::Superstar
        );
        let levels: Vec<u8> = schedule
            .iter()
            .map(|m| difficulty_level(m.rival_difficulty))
            .collect();
        assert!(
            levels.windows(2).all(|pair| pair[0] <= pair[1]),
            "la dificultad no puede bajar: {levels:?}"
        );
        assert_eq!(
            schedule.iter().map(|m| m.index).collect::<Vec<_>>(),
            (0..10).collect::<Vec<_>>()
        );
    }

    #[test]
    fn custom_difficulty_list_overrides_the_ramp() {
        let spec = LadderSpec {
            difficulty_per_match: vec![Difficulty::Superstar; 10],
            ..spec()
        };
        let state = LadderState::new(spec, 1).unwrap();
        assert!(state
            .schedule()
            .iter()
            .all(|m| m.rival_difficulty == Difficulty::Superstar));
    }

    #[test]
    fn recording_results_updates_aggregates_in_order() {
        let mut state = state(1);
        state.record_next(LadderResult::Win).unwrap();
        state.record_next(LadderResult::Draw).unwrap();
        state.record_next(LadderResult::Win).unwrap();
        state.record_next(LadderResult::Loss).unwrap();
        assert_eq!(state.played, 4);
        assert_eq!(state.wins, 2);
        assert_eq!(state.draws, 1);
        assert_eq!(state.losses, 1);
        assert_eq!(state.points, 7); // 3 + 1 + 3 + 0
        assert_eq!(state.remaining(), 6);

        // Fuera de orden.
        assert!(state.record_result(6, LadderResult::Win).is_err());
        // Repetido.
        assert!(state.record_result(0, LadderResult::Win).is_err());
        assert_eq!(state.played, 4);

        // El calendario refleja los resultados jugados.
        let schedule = state.schedule();
        assert_eq!(schedule[0].result, Some(LadderResult::Win));
        assert_eq!(schedule[3].result, Some(LadderResult::Loss));
        assert!(!schedule[4].is_played());
        assert_eq!(schedule[0].points(), 3);
        assert_eq!(schedule[4].points(), 0);
    }

    #[test]
    fn cannot_record_more_than_a_season() {
        let mut state = state(1);
        play_season(&mut state, LadderResult::Win);
        assert!(state.is_season_complete());
        assert!(state.record_next(LadderResult::Win).is_err());
        assert_eq!(state.results.len(), 10);
    }

    #[test]
    fn promotion_moves_up_one_division() {
        let mut state = state(5); // división 5
        play_season(&mut state, LadderResult::Win); // 30 puntos >= 18
        assert_eq!(state.evaluate(), LadderVerdict::Promoted);
        let record = state.finish_season().unwrap();
        assert_eq!(record.verdict, LadderVerdict::Promoted);
        assert_eq!(record.division, 5);
        assert_eq!(record.next_division, 4);
        assert_eq!(record.points, 30);
        assert_eq!(record.wins, 10);
        assert_eq!(state.division, 4);
        assert_eq!(state.season, 2);
        assert_eq!(state.history, vec![record]);
        // La temporada nueva arranca en cero.
        assert_eq!(state.points, 0);
        assert_eq!(state.played, 0);
        assert!(state.results.is_empty());
        assert_eq!(state.wins + state.draws + state.losses, 0);
    }

    #[test]
    fn relegation_moves_down_one_division() {
        let mut state = state(5);
        play_season(&mut state, LadderResult::Loss); // 0 puntos <= 6
        let record = state.finish_season().unwrap();
        assert_eq!(record.verdict, LadderVerdict::Relegated);
        assert_eq!(record.next_division, 6);
        assert_eq!(state.division, 6);
    }

    #[test]
    fn thresholds_are_inclusive() {
        // Exactamente promote_at: asciende.
        let mut state = LadderState::new(
            LadderSpec {
                promote_at: 9,
                relegate_at: 3,
                ..spec()
            },
            1,
        )
        .unwrap();
        for _ in 0..3 {
            state.record_next(LadderResult::Win).unwrap();
        }
        assert_eq!(state.points, 9);
        assert_eq!(state.evaluate(), LadderVerdict::Promoted);

        // Exactamente relegate_at: desciende.
        let mut state = LadderState::new(
            LadderSpec {
                promote_at: 9,
                relegate_at: 3,
                ..spec()
            },
            1,
        )
        .unwrap();
        for _ in 0..3 {
            state.record_next(LadderResult::Draw).unwrap();
        }
        assert_eq!(state.points, 3);
        assert_eq!(state.evaluate(), LadderVerdict::Relegated);
    }

    #[test]
    fn staying_between_thresholds_keeps_division() {
        let mut state = state(5);
        for _ in 0..3 {
            state.record_next(LadderResult::Win).unwrap(); // 9
        }
        state.record_next(LadderResult::Draw).unwrap(); // 10
        for _ in 0..6 {
            state.record_next(LadderResult::Loss).unwrap();
        }
        assert_eq!(state.points, 10);
        assert_eq!(state.evaluate(), LadderVerdict::Stayed);
        let record = state.finish_season().unwrap();
        assert_eq!(record.verdict, LadderVerdict::Stayed);
        assert_eq!(state.division, 5);
    }

    #[test]
    fn division_is_clamped_at_both_ends() {
        let mut top = LadderState::new(
            LadderSpec {
                division: LADDER_MIN_DIVISION,
                ..LadderSpec::default()
            },
            1,
        )
        .unwrap();
        play_season(&mut top, LadderResult::Win);
        let record = top.finish_season().unwrap();
        assert_eq!(record.verdict, LadderVerdict::Stayed);
        assert_eq!(top.division, LADDER_MIN_DIVISION);

        let mut bottom = LadderState::new(
            LadderSpec {
                division: LADDER_MAX_DIVISION,
                ..LadderSpec::default()
            },
            1,
        )
        .unwrap();
        play_season(&mut bottom, LadderResult::Loss);
        let record = bottom.finish_season().unwrap();
        assert_eq!(record.verdict, LadderVerdict::Stayed);
        assert_eq!(bottom.division, LADDER_MAX_DIVISION);
    }

    #[test]
    fn finish_requires_a_complete_season() {
        let mut state = state(1);
        assert!(state.finish_season().is_err());
        state.record_next(LadderResult::Win).unwrap();
        assert!(state.finish_season().is_err());
        assert!(state.history.is_empty());
    }

    #[test]
    fn history_accumulates_across_seasons() {
        let mut state = state(5);
        play_season(&mut state, LadderResult::Win);
        state.finish_season().unwrap();
        play_season(&mut state, LadderResult::Loss);
        state.finish_season().unwrap();
        assert_eq!(state.history.len(), 2);
        assert_eq!(state.history[0].season, 1);
        assert_eq!(state.history[0].next_division, 4);
        assert_eq!(state.history[1].season, 2);
        assert_eq!(state.history[1].division, 4);
        assert_eq!(state.history[1].next_division, 5);
        assert_eq!(state.division, 5);
        assert_eq!(state.season, 3);
    }

    #[test]
    fn json_roundtrip_recovers_progress() {
        let mut state = state(2017);
        // Una temporada cerrada y otra a medias.
        play_season(&mut state, LadderResult::Win);
        state.finish_season().unwrap();
        state.record_next(LadderResult::Win).unwrap();
        state.record_next(LadderResult::Draw).unwrap();
        state.record_next(LadderResult::Loss).unwrap();

        let text = state.to_json().to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let mut back = LadderState::from_json(&parsed).unwrap();
        assert_eq!(state, back);

        // El calendario y el progreso futuro coinciden.
        assert_eq!(state.schedule(), back.schedule());
        assert_eq!(state.next_match(), back.next_match());
        play_season(&mut state, LadderResult::Win);
        play_season(&mut back, LadderResult::Win);
        assert_eq!(
            state.finish_season().unwrap(),
            back.finish_season().unwrap()
        );
        assert_eq!(state, back);
    }

    #[test]
    fn json_missing_fields_use_defaults() {
        let empty = Json::obj();
        assert_eq!(
            LadderSpec::from_json(&empty).unwrap(),
            LadderSpec::default()
        );

        let state = LadderState::from_json(&empty).unwrap();
        assert_eq!(state.spec, LadderSpec::default());
        assert_eq!(state.seed_base, 0);
        assert_eq!(state.season, DEFAULT_SEASON);
        assert_eq!(state.division, LadderSpec::default().division);
        assert_eq!(state.points, 0);
        assert_eq!(state.played, 0);
        assert!(state.results.is_empty());
        assert!(state.history.is_empty());

        // Un campo presente pisa el default y el resto queda por defecto.
        let partial = rb_core::json::parse(r#"{"spec":{"division":3},"played":1}"#).unwrap();
        let state = LadderState::from_json(&partial).unwrap();
        assert_eq!(state.spec.division, 3);
        assert_eq!(state.division, 3);
        assert_eq!(state.played, 1);
        assert_eq!(state.spec.matches_per_season, 10);
    }

    #[test]
    fn json_roundtrip_keeps_injuries_and_old_saves_load_empty() {
        use rb_data::{Injury, InjuryKind, PlayerId, TeamId};

        let mut state = state(2017);
        let team = TeamId(1);
        let player = PlayerId(4);
        state.injuries.register(
            team,
            player,
            Injury {
                kind: InjuryKind::Ligament,
                matches_out: 5,
            },
        );
        state.record_next(LadderResult::Win).unwrap();
        let parsed = rb_core::json::parse(&state.to_json().to_string_pretty()).unwrap();
        let back = LadderState::from_json(&parsed).unwrap();
        assert_eq!(back, state);
        assert_eq!(back.injuries.injury(team, player).unwrap().matches_out, 5);

        // Un guardado viejo (sin parte médico) carga con el libro vacío.
        let old = rb_core::json::parse(r#"{"spec":{},"played":2}"#).unwrap();
        assert!(LadderState::from_json(&old).unwrap().injuries.is_empty());
    }

    #[test]
    fn json_keeps_full_u64_seed() {
        let mut state = state(u64::MAX);
        state.record_next(LadderResult::Win).unwrap();
        let text = state.to_json().to_string_compact();
        let parsed = rb_core::json::parse(&text).unwrap();
        let back = LadderState::from_json(&parsed).unwrap();
        assert_eq!(back.seed_base, u64::MAX);
        assert_eq!(back, state);

        let numeric = rb_core::json::parse(r#"{"seed_base":12345}"#).unwrap();
        assert_eq!(LadderState::from_json(&numeric).unwrap().seed_base, 12345);
    }

    #[test]
    fn json_rejects_invalid_saved_spec() {
        for text in [
            r#"{"spec":{"division":0}}"#,
            r#"{"spec":{"division":11}}"#,
            r#"{"spec":{"matches_per_season":0}}"#,
            r#"{"spec":{"promote_at":5,"relegate_at":5}}"#,
            r#"{"division":0}"#,
        ] {
            let parsed = rb_core::json::parse(text).unwrap();
            assert!(
                LadderState::from_json(&parsed).is_err(),
                "debería fallar: {text}"
            );
        }
    }

    #[test]
    fn season_record_json_roundtrip() {
        let record = LadderSeasonRecord {
            season: 3,
            division: 4,
            next_division: 3,
            points: 21,
            wins: 7,
            draws: 0,
            losses: 3,
            verdict: LadderVerdict::Promoted,
        };
        let parsed = rb_core::json::parse(&record.to_json().to_string_compact()).unwrap();
        assert_eq!(LadderSeasonRecord::from_json(&parsed).unwrap(), record);

        // Campo faltante = default.
        let empty = LadderSeasonRecord::from_json(&Json::obj()).unwrap();
        assert_eq!(empty.verdict, LadderVerdict::Stayed);
        assert_eq!(empty.division, LADDER_MIN_DIVISION);
        assert_eq!(empty.next_division, LADDER_MIN_DIVISION);
    }

    #[test]
    fn results_and_verdicts_have_stable_names() {
        for (result, letter) in [
            (LadderResult::Win, 'G'),
            (LadderResult::Draw, 'E'),
            (LadderResult::Loss, 'P'),
        ] {
            assert_eq!(LadderResult::from_name(result.name()).unwrap(), result);
            assert_eq!(result.letter(), letter);
        }
        assert_eq!(LadderResult::Win.points(), 3);
        assert_eq!(LadderResult::Draw.points(), 1);
        assert_eq!(LadderResult::Loss.points(), 0);
        for verdict in [
            LadderVerdict::Promoted,
            LadderVerdict::Relegated,
            LadderVerdict::Stayed,
        ] {
            assert_eq!(LadderVerdict::from_name(verdict.name()).unwrap(), verdict);
        }
        assert!(LadderResult::from_name("Tie").is_err());
        assert!(LadderVerdict::from_name("Unknown").is_err());
    }

    #[test]
    fn difficulty_ramp_covers_all_levels_in_ten_matches() {
        let spec = LadderSpec::default();
        let levels: Vec<u8> = (0..10)
            .map(|index| difficulty_level(spec.difficulty_at(index)))
            .collect();
        assert_eq!(levels[0], 0);
        assert_eq!(levels[9], DIFFICULTY_LEVELS.len() as u8 - 1);
        let mut unique = levels.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), DIFFICULTY_LEVELS.len());
    }
}
