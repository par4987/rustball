//! Modo serie: enfrentamiento al mejor de X partidos.
//!
//! Una serie es el clásico "al mejor de 3/5/7" entre dos equipos: gana el
//! primero que llega a la mayoría de victorias (`best_of / 2 + 1`). El estado
//! guarda lo mínimo para reanudar en cualquier momento: victorias de cada lado,
//! partidos jugados y la semilla base de la que se deriva la semilla de cada
//! partido.
//!
//! Decisiones tomadas (el diseño no cierra estos puntos):
//!
//! - `best_of` debe ser impar y >= 1 (1, 3, 5, 7...). Así siempre hay un
//!   ganador posible y el máximo de partidos coincide con `best_of`.
//! - `home` y `away` son los dos equipos de la serie. La serie no modela
//!   cambios de localía: en los resultados, los goles "de local" son de `home`.
//! - Un partido empatado sin penales no define ganador y se rechaza: la serie
//!   necesita un vencedor por partido.
//! - La semilla del próximo partido se deriva de `seed_base` y de la cantidad
//!   de partidos jugados con [`Rng::from_parts`]: es reproducible y distinta
//!   en cada partido.
//! - El JSON es compatible con guardados: los campos faltantes toman su valor
//!   por defecto. `seed_base` se guarda como string decimal para no perder
//!   precisión (un `f64` solo representa enteros hasta 2^53); al leer también
//!   se acepta un número.

use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_data::TeamId;

use crate::result::MatchResult;

// ---------------------------------------------------------------------------
// Lado de la serie
// ---------------------------------------------------------------------------

/// Lado de la serie que se lleva un partido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SeriesSide {
    /// Gana el equipo `home` de la especificación.
    Home,
    /// Gana el equipo `away` de la especificación.
    Away,
}

impl SeriesSide {
    /// Equipo que representa este lado en la serie.
    pub fn team(self, spec: &SeriesSpec) -> TeamId {
        match self {
            SeriesSide::Home => spec.home,
            SeriesSide::Away => spec.away,
        }
    }

    /// Nombre estable para guardar en JSON y mostrar en la UI.
    pub fn name(self) -> &'static str {
        match self {
            SeriesSide::Home => "Home",
            SeriesSide::Away => "Away",
        }
    }

    /// Lado opuesto.
    pub fn opposite(self) -> Self {
        match self {
            SeriesSide::Home => SeriesSide::Away,
            SeriesSide::Away => SeriesSide::Home,
        }
    }

    /// Lee un lado desde su nombre estable (`"Home"`/`"Away"`).
    pub fn from_name(name: &str) -> Result<Self, String> {
        match name {
            "Home" => Ok(SeriesSide::Home),
            "Away" => Ok(SeriesSide::Away),
            other => Err(format!("lado de serie desconocido '{other}'")),
        }
    }
}

// ---------------------------------------------------------------------------
// Especificación
// ---------------------------------------------------------------------------

/// Configuración de una serie: formato y equipos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SeriesSpec {
    /// Partidos máximos de la serie (impar). 3 = al mejor de 3, 5 = al mejor
    /// de 5, etc.
    pub best_of: u8,
    /// Primer equipo de la serie.
    pub home: TeamId,
    /// Segundo equipo de la serie.
    pub away: TeamId,
}

impl Default for SeriesSpec {
    fn default() -> Self {
        Self {
            best_of: Self::DEFAULT_BEST_OF,
            home: TeamId(0),
            away: TeamId(0),
        }
    }
}

impl SeriesSpec {
    /// `best_of` que se usa cuando el campo falta en un guardado.
    pub const DEFAULT_BEST_OF: u8 = 3;

    pub const fn new(best_of: u8, home: TeamId, away: TeamId) -> Self {
        Self {
            best_of,
            home,
            away,
        }
    }

    /// Problemas de configuración (vacío si la serie es jugable).
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.best_of.is_multiple_of(2) {
            problems.push(format!(
                "best_of debe ser impar y >= 1 (es {})",
                self.best_of
            ));
        }
        problems
    }

    pub fn is_valid(&self) -> bool {
        self.validate().is_empty()
    }

    /// Victorias necesarias para ganar la serie.
    pub fn wins_needed(&self) -> u8 {
        self.best_of / 2 + 1
    }

    /// Máximo de partidos que puede durar la serie (2 * victorias - 1).
    ///
    /// Con `best_of` impar coincide con `best_of`.
    pub fn max_games(&self) -> u8 {
        self.wins_needed().saturating_mul(2).saturating_sub(1)
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("best_of".into(), Json::Num(self.best_of as f64)),
            ("home".into(), Json::Num(self.home.0 as f64)),
            ("away".into(), Json::Num(self.away.0 as f64)),
        ])
    }

    /// Lee una especificación; los campos faltantes usan [`SeriesSpec::default`].
    pub fn from_json(j: &Json) -> Result<Self, String> {
        let defaults = Self::default();
        Ok(Self {
            best_of: opt_u8(j, "best_of")?.unwrap_or(defaults.best_of),
            home: TeamId(opt_u32(j, "home")?.unwrap_or(defaults.home.0)),
            away: TeamId(opt_u32(j, "away")?.unwrap_or(defaults.away.0)),
        })
    }
}

// ---------------------------------------------------------------------------
// Estado
// ---------------------------------------------------------------------------

/// Progreso de una serie en curso.
///
/// Se puede guardar y recuperar en cualquier momento: todo lo necesario para
/// continuarla (victorias, partidos jugados y semilla) es serializable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesState {
    /// Formato y equipos de la serie.
    pub spec: SeriesSpec,
    /// Victorias del equipo `home`.
    pub wins_home: u8,
    /// Victorias del equipo `away`.
    pub wins_away: u8,
    /// Partidos jugados (suma de ambas victorias).
    pub games_played: u8,
    /// Semilla base de la que se derivan las semillas de los partidos.
    pub seed_base: u64,
}

impl SeriesState {
    /// Crea una serie sin partidos jugados.
    pub fn new(spec: SeriesSpec, seed_base: u64) -> Result<Self, String> {
        let problems = spec.validate();
        if !problems.is_empty() {
            return Err(format!("serie inválida: {}", problems.join("; ")));
        }
        Ok(Self {
            spec,
            wins_home: 0,
            wins_away: 0,
            games_played: 0,
            seed_base,
        })
    }

    /// Victorias necesarias para ganar la serie.
    pub fn wins_needed(&self) -> u8 {
        self.spec.wins_needed()
    }

    /// La serie terminó cuando un lado llegó a las victorias necesarias.
    pub fn is_finished(&self) -> bool {
        self.wins_home >= self.wins_needed() || self.wins_away >= self.wins_needed()
    }

    /// Lado ganador, si la serie terminó.
    pub fn winner_side(&self) -> Option<SeriesSide> {
        if !self.is_finished() {
            return None;
        }
        if self.wins_home >= self.wins_away {
            Some(SeriesSide::Home)
        } else {
            Some(SeriesSide::Away)
        }
    }

    /// Equipo ganador, si la serie terminó.
    pub fn winner(&self) -> Option<TeamId> {
        self.winner_side().map(|side| side.team(&self.spec))
    }

    /// Equipo perdedor, si la serie terminó.
    pub fn loser(&self) -> Option<TeamId> {
        self.winner_side()
            .map(|side| side.opposite().team(&self.spec))
    }

    /// Semilla del próximo partido.
    ///
    /// Se deriva de `seed_base` y de `games_played`, así que es reproducible
    /// (mismo estado => misma semilla) y distinta en cada partido de la serie.
    pub fn next_seed(&self) -> u64 {
        Rng::from_parts(self.seed_base, self.games_played as u64).next_u64()
    }

    /// Registra el resultado de un partido y devuelve el lado que ganó.
    ///
    /// `result.home_goals`/`result.away_goals` se interpretan desde
    /// `spec.home`/`spec.away`; los penales definen un empate.
    pub fn record_game(&mut self, result: MatchResult) -> Result<SeriesSide, String> {
        let winner = result
            .winner(self.spec.home, self.spec.away)
            .ok_or_else(|| "el partido no definió ganador (empate sin penales)".to_string())?;
        let side = if winner == self.spec.home {
            SeriesSide::Home
        } else {
            SeriesSide::Away
        };
        self.record_winner(side)?;
        Ok(side)
    }

    /// Atajo de [`SeriesState::record_game`] para un marcador sin penales.
    pub fn record_score(&mut self, home_goals: u8, away_goals: u8) -> Result<SeriesSide, String> {
        self.record_game(MatchResult::new(home_goals, away_goals))
    }

    /// Registra una victoria del lado indicado.
    pub fn record_winner(&mut self, side: SeriesSide) -> Result<(), String> {
        if self.is_finished() {
            return Err("la serie ya terminó".into());
        }
        match side {
            SeriesSide::Home => self.wins_home += 1,
            SeriesSide::Away => self.wins_away += 1,
        }
        self.games_played += 1;
        Ok(())
    }

    /// Reinicia el progreso conservando formato y semilla base.
    pub fn reset(&mut self) {
        self.wins_home = 0;
        self.wins_away = 0;
        self.games_played = 0;
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("spec".into(), self.spec.to_json()),
            ("wins_home".into(), Json::Num(self.wins_home as f64)),
            ("wins_away".into(), Json::Num(self.wins_away as f64)),
            ("games_played".into(), Json::Num(self.games_played as f64)),
            ("seed_base".into(), seed_to_json(self.seed_base)),
        ])
    }

    /// Recupera una serie guardada. Los campos faltantes usan su valor por
    /// defecto; la especificación resultante debe ser válida.
    pub fn from_json(j: &Json) -> Result<Self, String> {
        let spec = match j.get("spec") {
            Some(value) => SeriesSpec::from_json(value)?,
            None => SeriesSpec::default(),
        };
        let state = Self {
            spec,
            wins_home: opt_u8(j, "wins_home")?.unwrap_or(0),
            wins_away: opt_u8(j, "wins_away")?.unwrap_or(0),
            games_played: opt_u8(j, "games_played")?.unwrap_or(0),
            seed_base: match j.get("seed_base") {
                Some(value) => seed_from_json(value)?,
                None => 0,
            },
        };
        let problems = state.spec.validate();
        if !problems.is_empty() {
            return Err(format!("serie inválida: {}", problems.join("; ")));
        }
        Ok(state)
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
            .ok_or_else(|| format!("'{key}' debe ser un número en el JSON de la serie")),
        None => Ok(None),
    }
}

fn opt_u8(j: &Json, key: &str) -> Result<Option<u8>, String> {
    Ok(opt_f64(j, key)?.map(|n| n as u8))
}

fn opt_u32(j: &Json, key: &str) -> Result<Option<u32>, String> {
    Ok(opt_f64(j, key)?.map(|n| n as u32))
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

    fn spec(best_of: u8) -> SeriesSpec {
        SeriesSpec::new(best_of, TeamId(1), TeamId(2))
    }

    fn state(best_of: u8, seed: u64) -> SeriesState {
        SeriesState::new(spec(best_of), seed).unwrap()
    }

    #[test]
    fn best_of_must_be_odd_and_positive() {
        for best_of in [0, 2, 4, 6] {
            assert!(
                !spec(best_of).is_valid(),
                "best_of {best_of} debería ser inválido"
            );
            assert!(SeriesState::new(spec(best_of), 1).is_err());
        }
        for best_of in [1, 3, 5, 7, 9] {
            assert!(
                spec(best_of).is_valid(),
                "best_of {best_of} debería ser válido"
            );
            assert!(SeriesState::new(spec(best_of), 1).is_ok());
        }
    }

    #[test]
    fn wins_needed_and_max_games_follow_best_of() {
        assert_eq!(spec(1).wins_needed(), 1);
        assert_eq!(spec(3).wins_needed(), 2);
        assert_eq!(spec(5).wins_needed(), 3);
        assert_eq!(spec(7).wins_needed(), 4);
        for best_of in [1, 3, 5, 7, 9] {
            assert_eq!(spec(best_of).max_games(), best_of);
        }
    }

    #[test]
    fn series_finishes_when_a_side_reaches_needed_wins() {
        let mut state = state(3, 42);
        assert!(!state.is_finished());
        assert_eq!(state.winner(), None);

        state.record_winner(SeriesSide::Home).unwrap();
        assert!(!state.is_finished());
        assert_eq!(state.games_played, 1);

        state.record_winner(SeriesSide::Away).unwrap();
        assert!(!state.is_finished());

        state.record_winner(SeriesSide::Home).unwrap();
        assert!(state.is_finished());
        assert_eq!(state.winner_side(), Some(SeriesSide::Home));
        assert_eq!(state.winner(), Some(TeamId(1)));
        assert_eq!(state.loser(), Some(TeamId(2)));
        assert_eq!(state.games_played, 3);
        // Una vez terminada no se pueden registrar más partidos.
        assert!(state.record_winner(SeriesSide::Away).is_err());
        assert!(state.record_score(1, 0).is_err());
    }

    #[test]
    fn best_of_five_can_end_in_five_games() {
        let mut state = state(5, 7);
        let winners = [
            SeriesSide::Home,
            SeriesSide::Away,
            SeriesSide::Home,
            SeriesSide::Away,
        ];
        for side in winners {
            state.record_winner(side).unwrap();
        }
        assert!(!state.is_finished());
        state.record_winner(SeriesSide::Away).unwrap();
        assert!(state.is_finished());
        assert_eq!(state.winner_side(), Some(SeriesSide::Away));
        assert_eq!(state.games_played, 5);
        assert_eq!(state.wins_home, 2);
        assert_eq!(state.wins_away, 3);
    }

    #[test]
    fn draws_without_penalties_are_rejected() {
        let mut state = state(3, 1);
        assert!(state.record_score(1, 1).is_err());
        assert_eq!(state.games_played, 0);

        // Con penales sí hay ganador.
        let side = state
            .record_game(MatchResult::new(1, 1).with_penalties(4, 3))
            .unwrap();
        assert_eq!(side, SeriesSide::Home);
        assert_eq!(state.wins_home, 1);
        assert_eq!(state.games_played, 1);
    }

    #[test]
    fn next_seed_is_reproducible_and_distinct_per_game() {
        let mut a = state(7, 0xDEAD_BEEF);
        let mut b = state(7, 0xDEAD_BEEF);
        let mut seeds = Vec::new();
        while !a.is_finished() {
            let seed = a.next_seed();
            assert_eq!(seed, b.next_seed(), "misma serie, misma semilla");
            seeds.push(seed);
            a.record_winner(SeriesSide::Home).unwrap();
            b.record_winner(SeriesSide::Home).unwrap();
        }
        assert_eq!(seeds.len(), 4); // best_of 7 => 4 victorias
        let mut unique = seeds.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), seeds.len(), "cada partido tiene su semilla");

        // Reiniciar vuelve al comienzo de la secuencia.
        a.reset();
        assert_eq!(a.next_seed(), seeds[0]);
    }

    #[test]
    fn json_roundtrip_restores_progress() {
        let mut state = state(5, 2017);
        state.record_winner(SeriesSide::Home).unwrap();
        state.record_winner(SeriesSide::Away).unwrap();

        let text = state.to_json().to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let mut back = SeriesState::from_json(&parsed).unwrap();
        assert_eq!(state, back);
        assert_eq!(state.next_seed(), back.next_seed());

        // Ambas copias terminan igual.
        for side in [SeriesSide::Home, SeriesSide::Away, SeriesSide::Home] {
            state.record_winner(side).unwrap();
            back.record_winner(side).unwrap();
        }
        assert_eq!(state, back);
        assert_eq!(state.winner(), back.winner());
    }

    #[test]
    fn json_missing_fields_use_defaults() {
        let empty = Json::obj();
        let spec = SeriesSpec::from_json(&empty).unwrap();
        assert_eq!(spec, SeriesSpec::default());
        assert_eq!(spec.best_of, 3);

        let state = SeriesState::from_json(&empty).unwrap();
        assert_eq!(state.spec, SeriesSpec::default());
        assert_eq!((state.wins_home, state.wins_away), (0, 0));
        assert_eq!(state.games_played, 0);
        assert_eq!(state.seed_base, 0);

        // Los campos presentes pisan el default; el resto queda por defecto.
        let partial = rb_core::json::parse(r#"{"spec":{"best_of":5},"wins_home":2}"#).unwrap();
        let state = SeriesState::from_json(&partial).unwrap();
        assert_eq!(state.spec.best_of, 5);
        assert_eq!(state.spec.home, TeamId(0));
        assert_eq!(state.wins_home, 2);
        assert_eq!(state.wins_away, 0);
    }

    #[test]
    fn json_keeps_full_u64_seed() {
        let mut state = state(3, u64::MAX);
        state.record_winner(SeriesSide::Home).unwrap();
        let text = state.to_json().to_string_compact();
        let parsed = rb_core::json::parse(&text).unwrap();
        let back = SeriesState::from_json(&parsed).unwrap();
        assert_eq!(back.seed_base, u64::MAX);
        assert_eq!(back, state);

        // También se acepta un número JSON (compatibilidad con saves viejos).
        let numeric = rb_core::json::parse(r#"{"seed_base":12345}"#).unwrap();
        assert_eq!(SeriesState::from_json(&numeric).unwrap().seed_base, 12345);
    }

    #[test]
    fn json_rejects_invalid_saved_spec() {
        let invalid = rb_core::json::parse(r#"{"spec":{"best_of":4}}"#).unwrap();
        assert!(SeriesState::from_json(&invalid).is_err());
    }

    #[test]
    fn sides_map_to_teams_and_back() {
        let spec = spec(3);
        assert_eq!(SeriesSide::Home.team(&spec), TeamId(1));
        assert_eq!(SeriesSide::Away.team(&spec), TeamId(2));
        assert_eq!(SeriesSide::Home.opposite(), SeriesSide::Away);
        assert_eq!(SeriesSide::from_name("Away").unwrap(), SeriesSide::Away);
        assert!(SeriesSide::from_name("Mid").is_err());
    }
}
