//! Forma reciente, rachas y tablas de local/visitante.
//!
//! Enriquece la información de temporada que consumen las pantallas sin
//! agregar estado nuevo: todo se calcula bajo demanda a partir de los
//! [`SeasonMatch`] ya registrados en [`CompetitionSeason`]. Como los
//! resultados son la fuente de verdad (y ya se serializan en `season.rs`), la
//! forma no se guarda y no puede quedar desincronizada.
//!
//! Decisiones tomadas (el diseño no cierra estos puntos):
//!
//! - La forma y la racha consideran **todos** los partidos jugados de la
//!   competición (liga, grupos, llave y tercer puesto), ordenados por fecha y,
//!   a igual fecha, por orden de calendario. La forma se lista del partido más
//!   viejo al más reciente y se recorta a los últimos `n`.
//! - El resultado de la forma sale del marcador reglamentario: los penales no
//!   convierten un empate en victoria (mismo criterio que el resultado oficial).
//! - Las tablas de local y visitante consideran solo la fase de liga/grupos, el
//!   mismo universo que las tablas generales de [`CompetitionSeason`]. Así,
//!   local + visitante suma exactamente la general de cada equipo y la general
//!   nunca se modifica.
//! - Los puntos salen de [`CompetitionPoints`] de la competición.
//! - `n = 0` devuelve una forma vacía; un equipo sin partidos jugados también.
//! - La mini tabla incluye a todos los equipos de la competición, ordenados por
//!   puntos, diferencia de gol, goles a favor e id (desempate determinista).

use std::collections::BTreeSet;

use rb_core::json::Json;
use rb_data::TeamId;

use crate::season::{CompetitionPoints, CompetitionSeason, MatchPhase, SeasonMatch};

// ---------------------------------------------------------------------------
// Resultado y entrada de forma
// ---------------------------------------------------------------------------

/// Resultado de un partido desde el punto de vista de un equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FormOutcome {
    Win,
    Draw,
    Loss,
}

impl FormOutcome {
    /// Resultado según los goles a favor y en contra del equipo.
    pub fn from_goals(goals_for: u8, goals_against: u8) -> Self {
        match goals_for.cmp(&goals_against) {
            std::cmp::Ordering::Greater => FormOutcome::Win,
            std::cmp::Ordering::Equal => FormOutcome::Draw,
            std::cmp::Ordering::Less => FormOutcome::Loss,
        }
    }

    /// Letra que usan las pantallas: G (ganado), E (empatado), P (perdido).
    pub fn letter(self) -> char {
        match self {
            FormOutcome::Win => 'G',
            FormOutcome::Draw => 'E',
            FormOutcome::Loss => 'P',
        }
    }

    /// Nombre en español para la UI.
    pub fn name(self) -> &'static str {
        match self {
            FormOutcome::Win => "Ganado",
            FormOutcome::Draw => "Empatado",
            FormOutcome::Loss => "Perdido",
        }
    }

    /// Puntos que otorga el resultado según las reglas de la competición.
    pub fn points(self, rules: CompetitionPoints) -> u32 {
        match self {
            FormOutcome::Win => rules.win as u32,
            FormOutcome::Draw => rules.draw as u32,
            FormOutcome::Loss => rules.loss as u32,
        }
    }
}

/// Un partido jugado visto desde un equipo: rival, localía, marcador y puntos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormEntry {
    pub team: TeamId,
    pub opponent: TeamId,
    /// `true` si el equipo jugó de local.
    pub home: bool,
    pub goals_for: u8,
    pub goals_against: u8,
    pub outcome: FormOutcome,
    pub points: u32,
}

impl FormEntry {
    pub fn new(
        team: TeamId,
        opponent: TeamId,
        home: bool,
        goals_for: u8,
        goals_against: u8,
        rules: CompetitionPoints,
    ) -> Self {
        let outcome = FormOutcome::from_goals(goals_for, goals_against);
        Self {
            team,
            opponent,
            home,
            goals_for,
            goals_against,
            outcome,
            points: outcome.points(rules),
        }
    }

    pub fn goal_diff(&self) -> i32 {
        self.goals_for as i32 - self.goals_against as i32
    }

    /// Marcador desde la perspectiva del equipo, ej. `"2-1"`.
    pub fn score(&self) -> String {
        format!("{}-{}", self.goals_for, self.goals_against)
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("team".into(), Json::Num(self.team.0 as f64)),
            ("opponent".into(), Json::Num(self.opponent.0 as f64)),
            ("home".into(), Json::Bool(self.home)),
            ("goals_for".into(), Json::Num(self.goals_for as f64)),
            ("goals_against".into(), Json::Num(self.goals_against as f64)),
            ("points".into(), Json::Num(self.points as f64)),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let team = TeamId(json_u32(json_field(j, "team")?)?);
        let opponent = TeamId(json_u32(json_field(j, "opponent")?)?);
        let home = json_bool(json_field(j, "home")?)?;
        let goals_for = json_u8(json_field(j, "goals_for")?)?;
        let goals_against = json_u8(json_field(j, "goals_against")?)?;
        let points = json_u32(json_field(j, "points")?)?;
        Ok(Self {
            team,
            opponent,
            home,
            goals_for,
            goals_against,
            outcome: FormOutcome::from_goals(goals_for, goals_against),
            points,
        })
    }
}

// ---------------------------------------------------------------------------
// Racha
// ---------------------------------------------------------------------------

/// Racha actual: cuántos partidos consecutivos con el mismo resultado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Streak {
    /// Resultado repetido; `None` si todavía no jugó.
    pub outcome: Option<FormOutcome>,
    pub length: u32,
}

impl Streak {
    /// Racha que termina en el último partido de `entries` (del más viejo al
    /// más reciente).
    pub fn from_entries(entries: &[FormEntry]) -> Self {
        let mut iter = entries.iter().rev();
        let Some(first) = iter.next() else {
            return Self::default();
        };
        let outcome = first.outcome;
        let mut length = 1;
        for entry in iter {
            if entry.outcome != outcome {
                break;
            }
            length += 1;
        }
        Self {
            outcome: Some(outcome),
            length,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.outcome.is_none()
    }

    /// Etiqueta corta para la UI, ej. `"3G"`, `"2E"`, `"1P"`; vacía sin partidos.
    pub fn label(&self) -> String {
        match self.outcome {
            Some(outcome) => format!("{}{}", self.length, outcome.letter()),
            None => String::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Widget de forma
// ---------------------------------------------------------------------------

/// Forma reciente de un equipo: últimos `n` partidos, racha y puntos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormWidget {
    pub team: TeamId,
    /// Partidos del más viejo al más reciente (como máximo `n`).
    pub entries: Vec<FormEntry>,
}

impl FormWidget {
    pub fn empty(team: TeamId) -> Self {
        Self {
            team,
            entries: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn played(&self) -> u32 {
        self.entries.len() as u32
    }

    pub fn wins(&self) -> u32 {
        self.count(FormOutcome::Win)
    }

    pub fn draws(&self) -> u32 {
        self.count(FormOutcome::Draw)
    }

    pub fn losses(&self) -> u32 {
        self.count(FormOutcome::Loss)
    }

    fn count(&self, outcome: FormOutcome) -> u32 {
        self.entries
            .iter()
            .filter(|entry| entry.outcome == outcome)
            .count() as u32
    }

    /// Puntos sumados en los últimos `n` partidos.
    pub fn points(&self) -> u32 {
        self.entries.iter().map(|entry| entry.points).sum()
    }

    pub fn goals_for(&self) -> u32 {
        self.entries
            .iter()
            .map(|entry| entry.goals_for as u32)
            .sum()
    }

    pub fn goals_against(&self) -> u32 {
        self.entries
            .iter()
            .map(|entry| entry.goals_against as u32)
            .sum()
    }

    pub fn goal_diff(&self) -> i32 {
        self.goals_for() as i32 - self.goals_against() as i32
    }

    /// Forma como letras sin separar, ej. `"GEP"` (viejo -> reciente).
    pub fn letters(&self) -> String {
        self.entries
            .iter()
            .map(|entry| entry.outcome.letter())
            .collect()
    }

    /// Forma para mostrar, ej. `"G E P"` (viejo -> reciente).
    pub fn display(&self) -> String {
        self.entries
            .iter()
            .map(|entry| entry.outcome.letter().to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Racha actual dentro de la ventana de últimos `n`.
    pub fn streak(&self) -> Streak {
        Streak::from_entries(&self.entries)
    }

    pub fn latest(&self) -> Option<&FormEntry> {
        self.entries.last()
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("team".into(), Json::Num(self.team.0 as f64)),
            (
                "entries".into(),
                Json::Arr(self.entries.iter().map(FormEntry::to_json).collect()),
            ),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let team = TeamId(json_u32(json_field(j, "team")?)?);
        let entries = json_array(json_field(j, "entries")?)?
            .iter()
            .map(FormEntry::from_json)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { team, entries })
    }
}

// ---------------------------------------------------------------------------
// Tablas de local y visitante
// ---------------------------------------------------------------------------

/// Lado de la cancha desde el que se arma una tabla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchSide {
    Home,
    Away,
}

/// Fila de la tabla de local o de visitante.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideEntry {
    pub team: TeamId,
    pub played: u32,
    pub won: u32,
    pub drawn: u32,
    pub lost: u32,
    pub goals_for: u32,
    pub goals_against: u32,
    pub points: u32,
}

impl SideEntry {
    pub fn new(team: TeamId) -> Self {
        Self {
            team,
            played: 0,
            won: 0,
            drawn: 0,
            lost: 0,
            goals_for: 0,
            goals_against: 0,
            points: 0,
        }
    }

    pub fn goal_diff(&self) -> i32 {
        self.goals_for as i32 - self.goals_against as i32
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("team".into(), Json::Num(self.team.0 as f64)),
            ("played".into(), Json::Num(self.played as f64)),
            ("won".into(), Json::Num(self.won as f64)),
            ("drawn".into(), Json::Num(self.drawn as f64)),
            ("lost".into(), Json::Num(self.lost as f64)),
            ("goals_for".into(), Json::Num(self.goals_for as f64)),
            ("goals_against".into(), Json::Num(self.goals_against as f64)),
            ("points".into(), Json::Num(self.points as f64)),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            team: TeamId(json_u32(json_field(j, "team")?)?),
            played: json_u32(json_field(j, "played")?)?,
            won: json_u32(json_field(j, "won")?)?,
            drawn: json_u32(json_field(j, "drawn")?)?,
            lost: json_u32(json_field(j, "lost")?)?,
            goals_for: json_u32(json_field(j, "goals_for")?)?,
            goals_against: json_u32(json_field(j, "goals_against")?)?,
            points: json_u32(json_field(j, "points")?)?,
        })
    }
}

/// Tabla de una sola localía (local o visitante), independiente de la general.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SideTable {
    entries: Vec<SideEntry>,
}

impl SideTable {
    pub fn new(teams: &[TeamId]) -> Self {
        Self {
            entries: teams.iter().map(|team| SideEntry::new(*team)).collect(),
        }
    }

    /// Suma los resultados de `matches` desde el lado indicado. Los partidos sin
    /// resultado y los equipos que no están en `teams` se ignoran.
    pub fn from_matches<'a>(
        teams: &[TeamId],
        matches: impl IntoIterator<Item = &'a SeasonMatch>,
        side: MatchSide,
        points: CompetitionPoints,
    ) -> Self {
        let mut table = Self::new(teams);
        for m in matches {
            let Some(result) = m.result else {
                continue;
            };
            let (team, goals_for, goals_against) = match side {
                MatchSide::Home => (m.home, result.home_goals, result.away_goals),
                MatchSide::Away => (m.away, result.away_goals, result.home_goals),
            };
            table.record(team, goals_for, goals_against, points);
        }
        table
    }

    fn record(&mut self, team: TeamId, goals_for: u8, goals_against: u8, rules: CompetitionPoints) {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.team == team) else {
            return;
        };
        let outcome = FormOutcome::from_goals(goals_for, goals_against);
        entry.played += 1;
        entry.goals_for += goals_for as u32;
        entry.goals_against += goals_against as u32;
        entry.points += outcome.points(rules);
        match outcome {
            FormOutcome::Win => entry.won += 1,
            FormOutcome::Draw => entry.drawn += 1,
            FormOutcome::Loss => entry.lost += 1,
        }
    }

    pub fn entries(&self) -> &[SideEntry] {
        &self.entries
    }

    pub fn entry(&self, team: TeamId) -> Option<&SideEntry> {
        self.entries.iter().find(|entry| entry.team == team)
    }

    /// Mismo orden que [`crate::table::LeagueTable::sorted`]: puntos,
    /// diferencia de gol, goles a favor, victorias e id.
    pub fn sorted(&self) -> Vec<&SideEntry> {
        let mut out: Vec<&SideEntry> = self.entries.iter().collect();
        out.sort_by(|a, b| {
            b.points
                .cmp(&a.points)
                .then(b.goal_diff().cmp(&a.goal_diff()))
                .then(b.goals_for.cmp(&a.goals_for))
                .then(b.won.cmp(&a.won))
                .then(a.team.cmp(&b.team))
        });
        out
    }

    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(|entry| entry.played == 0)
    }

    pub fn total_points(&self) -> u32 {
        self.entries.iter().map(|entry| entry.points).sum()
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![(
            "entries".into(),
            Json::Arr(self.entries.iter().map(SideEntry::to_json).collect()),
        )])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let entries = json_array(json_field(j, "entries")?)?
            .iter()
            .map(SideEntry::from_json)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { entries })
    }
}

// ---------------------------------------------------------------------------
// Integración en CompetitionSeason
// ---------------------------------------------------------------------------

impl CompetitionSeason {
    /// Equipos únicos de la competición en orden determinista (orden de grupos).
    pub fn teams(&self) -> Vec<TeamId> {
        let mut seen = BTreeSet::new();
        self.groups
            .iter()
            .flatten()
            .copied()
            .filter(|team| seen.insert(*team))
            .collect()
    }

    /// Forma de los últimos `n` partidos jugados del equipo (viejo -> reciente).
    pub fn form_of(&self, team: TeamId, n: usize) -> FormWidget {
        let played = played_matches_of(&self.matches, team);
        let start = played.len().saturating_sub(n);
        let entries = played[start..]
            .iter()
            .filter_map(|m| form_entry(m, team, self.points))
            .collect();
        FormWidget { team, entries }
    }

    /// Racha actual del equipo sobre todos sus partidos jugados.
    pub fn streak(&self, team: TeamId) -> Streak {
        let entries: Vec<FormEntry> = played_matches_of(&self.matches, team)
            .iter()
            .filter_map(|m| form_entry(m, team, self.points))
            .collect();
        Streak::from_entries(&entries)
    }

    /// Tabla de local de toda la competición (fase de liga/grupos).
    ///
    /// Con varios grupos devuelve una única tabla combinada; cada equipo
    /// aparece una sola vez.
    pub fn home_table(&self) -> SideTable {
        self.side_table(MatchSide::Home)
    }

    /// Tabla de visitante de toda la competición (fase de liga/grupos).
    pub fn away_table(&self) -> SideTable {
        self.side_table(MatchSide::Away)
    }

    fn side_table(&self, side: MatchSide) -> SideTable {
        SideTable::from_matches(
            &self.teams(),
            self.matches
                .iter()
                .filter(|m| m.phase == MatchPhase::League),
            side,
            self.points,
        )
    }

    /// Mini tabla de los últimos `n` partidos de cada equipo, ordenada como la
    /// tabla general (puntos, diferencia de gol, goles a favor, id).
    pub fn mini_table(&self, n: usize) -> Vec<FormWidget> {
        let mut widgets: Vec<FormWidget> = self
            .teams()
            .into_iter()
            .map(|team| self.form_of(team, n))
            .collect();
        widgets.sort_by(|a, b| {
            b.points()
                .cmp(&a.points())
                .then(b.goal_diff().cmp(&a.goal_diff()))
                .then(b.goals_for().cmp(&a.goals_for()))
                .then(a.team.cmp(&b.team))
        });
        widgets
    }
}

/// Partidos jugados de un equipo, ordenados por fecha y orden de calendario.
fn played_matches_of(matches: &[SeasonMatch], team: TeamId) -> Vec<&SeasonMatch> {
    let mut played: Vec<(usize, &SeasonMatch)> = matches
        .iter()
        .enumerate()
        .filter(|(_, m)| m.result.is_some() && m.involves(team))
        .collect();
    played.sort_by_key(|(index, m)| (m.date, *index));
    played.into_iter().map(|(_, m)| m).collect()
}

/// Entrada de forma de un partido jugado, o `None` si todavía no tiene resultado.
fn form_entry(m: &SeasonMatch, team: TeamId, rules: CompetitionPoints) -> Option<FormEntry> {
    let result = m.result?;
    let (home, goals_for, goals_against, opponent) = if m.home == team {
        (true, result.home_goals, result.away_goals, m.away)
    } else if m.away == team {
        (false, result.away_goals, result.home_goals, m.home)
    } else {
        return None;
    };
    Some(FormEntry::new(
        team,
        opponent,
        home,
        goals_for,
        goals_against,
        rules,
    ))
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

fn json_field<'a>(j: &'a Json, key: &str) -> Result<&'a Json, String> {
    j.get(key)
        .ok_or_else(|| format!("campo faltante: '{key}' en el JSON de forma"))
}

fn json_array(j: &Json) -> Result<&[Json], String> {
    j.as_arr()
        .ok_or_else(|| "se esperaba un array JSON".to_string())
}

fn json_num(j: &Json) -> Result<f64, String> {
    j.as_f64()
        .ok_or_else(|| "se esperaba un número JSON".to_string())
}

fn json_u8(j: &Json) -> Result<u8, String> {
    Ok(json_num(j)? as u8)
}

fn json_u32(j: &Json) -> Result<u32, String> {
    Ok(json_num(j)? as u32)
}

fn json_bool(j: &Json) -> Result<bool, String> {
    j.as_bool()
        .ok_or_else(|| "se esperaba un booleano JSON".to_string())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::time::GameDate;
    use rb_data::{CompetitionId, CompetitionKind};

    use crate::result::MatchResult;
    use crate::season::{MatchPhase, SeasonMatch};
    use crate::table::LeagueTable;

    /// Competición de liga armada a mano: resultados en orden cronológico.
    /// Permite controlar exactamente la secuencia que ve la forma.
    fn competition_with(teams: &[u32], results: &[(u32, u32, u8, u8)]) -> CompetitionSeason {
        let teams: Vec<TeamId> = teams.iter().map(|t| TeamId(*t)).collect();
        let points = CompetitionPoints::default();
        let mut competition = CompetitionSeason {
            id: CompetitionId(1),
            name: "Liga de prueba".into(),
            kind: CompetitionKind::League,
            international: None,
            active: true,
            level: 1,
            legs: 1,
            away_goals: false,
            third_place_match: false,
            neutral_final: false,
            group_count: 0,
            qualify_per_group: 0,
            points,
            groups: vec![teams.clone()],
            tables: vec![LeagueTable::new(&teams, &points.rules())],
            knockout: None,
            matches: Vec::new(),
            qualifiers: Vec::new(),
            champion: None,
            qualifies_to: None,
            international_slots: 0,
        };
        let start = GameDate::new(2026, 8, 1);
        for (i, (home, away, home_goals, away_goals)) in results.iter().enumerate() {
            competition.matches.push(SeasonMatch {
                round: i as u32,
                phase: MatchPhase::League,
                group: Some(0),
                bracket_round: None,
                tie: None,
                leg: 0,
                home: TeamId(*home),
                away: TeamId(*away),
                date: start.add_days(i as i64),
                result: Some(MatchResult::new(*home_goals, *away_goals)),
            });
        }
        // La tabla general se arma igual que en una temporada real.
        for index in 0..competition.matches.len() {
            let (home, away, result) = {
                let m = &competition.matches[index];
                (m.home, m.away, m.result)
            };
            if let Some(result) = result {
                competition.tables[0]
                    .record(home, away, result.home_goals, result.away_goals)
                    .unwrap();
            }
        }
        competition
    }

    /// Doble rueda de 4 equipos: todos juegan 3 de local y 3 de visitante.
    fn double_round_robin() -> CompetitionSeason {
        competition_with(
            &[1, 2, 3, 4],
            &[
                (1, 2, 2, 1),
                (2, 1, 0, 0),
                (3, 4, 1, 3),
                (4, 3, 2, 2),
                (1, 3, 0, 2),
                (3, 1, 1, 1),
                (2, 4, 3, 1),
                (4, 2, 0, 1),
                (1, 4, 1, 1),
                (4, 1, 4, 0),
                (2, 3, 2, 2),
                (3, 2, 0, 1),
            ],
        )
    }

    #[test]
    fn outcome_letters_and_custom_points() {
        assert_eq!(FormOutcome::from_goals(3, 1).letter(), 'G');
        assert_eq!(FormOutcome::from_goals(1, 1).letter(), 'E');
        assert_eq!(FormOutcome::from_goals(0, 2).letter(), 'P');
        assert_eq!(FormOutcome::from_goals(2, 0).name(), "Ganado");

        let rules = CompetitionPoints {
            win: 2,
            draw: 1,
            loss: 0,
        };
        let entry = FormEntry::new(TeamId(1), TeamId(2), true, 1, 1, rules);
        assert_eq!(entry.outcome, FormOutcome::Draw);
        assert_eq!(entry.points, 1);
        assert_eq!(entry.score(), "1-1");
        assert_eq!(entry.goal_diff(), 0);
    }

    #[test]
    fn form_lists_recent_results_in_order() {
        let competition = competition_with(
            &[1, 2, 3, 4],
            &[
                (1, 2, 2, 1),
                (3, 4, 0, 0),
                (1, 3, 0, 2),
                (2, 4, 1, 0),
                (1, 4, 1, 1),
                (4, 1, 3, 0),
            ],
        );
        let form = competition.form_of(TeamId(1), 10);
        assert_eq!(form.letters(), "GPEP");
        assert_eq!(form.display(), "G P E P");
        assert_eq!(form.played(), 4);
        assert_eq!(form.wins(), 1);
        assert_eq!(form.draws(), 1);
        assert_eq!(form.losses(), 2);
        assert_eq!(form.points(), 4); // 3 + 0 + 1 + 0
        assert_eq!(form.goals_for(), 3); // 2 + 0 + 1 + 0
        assert_eq!(form.goals_against(), 7); // 1 + 2 + 1 + 3
        assert_eq!(form.goal_diff(), -4);
        assert_eq!(
            form.streak(),
            Streak {
                outcome: Some(FormOutcome::Loss),
                length: 1
            }
        );
        assert_eq!(
            form.entries.iter().map(|e| e.home).collect::<Vec<_>>(),
            vec![true, true, true, false]
        );
        assert_eq!(form.latest().unwrap().opponent, TeamId(4));
    }

    #[test]
    fn form_limits_to_last_n() {
        let competition = competition_with(
            &[1, 2, 3, 4],
            &[
                (1, 2, 2, 1),
                (3, 4, 0, 0),
                (1, 3, 0, 2),
                (2, 4, 1, 0),
                (1, 4, 1, 1),
                (4, 1, 3, 0),
            ],
        );
        let last_two = competition.form_of(TeamId(1), 2);
        assert_eq!(last_two.letters(), "EP");
        assert_eq!(last_two.points(), 1);
        assert_eq!(last_two.streak().label(), "1P");

        assert!(competition.form_of(TeamId(1), 0).is_empty());
        assert_eq!(
            competition.form_of(TeamId(1), 99),
            competition.form_of(TeamId(1), 10)
        );
    }

    #[test]
    fn streak_breaks_on_loss_and_draw() {
        let wins = competition_with(&[1, 2, 3], &[(1, 2, 1, 0), (1, 3, 2, 0), (2, 3, 0, 0)]);
        assert_eq!(
            wins.streak(TeamId(1)),
            Streak {
                outcome: Some(FormOutcome::Win),
                length: 2
            }
        );

        let loss = competition_with(&[1, 2, 3], &[(1, 2, 1, 0), (1, 3, 2, 0), (1, 2, 0, 1)]);
        assert_eq!(
            loss.streak(TeamId(1)),
            Streak {
                outcome: Some(FormOutcome::Loss),
                length: 1
            }
        );

        let draw = competition_with(&[1, 2, 3], &[(1, 2, 1, 0), (1, 3, 2, 0), (1, 2, 2, 2)]);
        assert_eq!(
            draw.streak(TeamId(1)),
            Streak {
                outcome: Some(FormOutcome::Draw),
                length: 1
            }
        );
    }

    #[test]
    fn home_and_away_tables_sum_the_general_table() {
        let competition = double_round_robin();
        let general = competition.tables[0].clone();

        let home = competition.home_table();
        let away = competition.away_table();

        // Consultar las tablas derivadas no toca la general.
        assert_eq!(competition.tables[0], general);

        for entry in general.entries() {
            let h = home.entry(entry.team).expect("fila de local");
            let a = away.entry(entry.team).expect("fila de visitante");
            assert_eq!(h.played + a.played, entry.played);
            assert_eq!(h.won + a.won, entry.won);
            assert_eq!(h.drawn + a.drawn, entry.drawn);
            assert_eq!(h.lost + a.lost, entry.lost);
            assert_eq!(h.goals_for + a.goals_for, entry.goals_for);
            assert_eq!(h.goals_against + a.goals_against, entry.goals_against);
            assert_eq!(h.points + a.points, entry.points);
        }

        // Cada partido suma un local y un visitante.
        let matches = competition.matches.len() as u32;
        assert_eq!(
            home.entries().iter().map(|e| e.played).sum::<u32>(),
            matches
        );
        assert_eq!(
            away.entries().iter().map(|e| e.played).sum::<u32>(),
            matches
        );
        assert_eq!(
            home.total_points() + away.total_points(),
            general.entries().iter().map(|e| e.points).sum::<u32>()
        );
    }

    #[test]
    fn side_tables_only_count_league_matches() {
        let mut competition = competition_with(&[1, 2], &[(1, 2, 2, 0)]);
        // Un partido de llave no entra en las tablas local/visitante.
        competition.matches.push(SeasonMatch {
            round: 9,
            phase: MatchPhase::Knockout,
            group: None,
            bracket_round: Some(0),
            tie: Some(0),
            leg: 0,
            home: TeamId(2),
            away: TeamId(1),
            date: GameDate::new(2026, 9, 1),
            result: Some(MatchResult::new(5, 0)),
        });
        let home = competition.home_table();
        assert_eq!(home.entry(TeamId(1)).unwrap().played, 1);
        assert_eq!(home.entry(TeamId(2)).unwrap().played, 0);
        assert_eq!(home.entry(TeamId(1)).unwrap().goals_for, 2);
    }

    #[test]
    fn team_without_matches_has_empty_form() {
        let competition = competition_with(&[1, 2, 3], &[(1, 2, 1, 0)]);
        let form = competition.form_of(TeamId(3), 5);
        assert!(form.is_empty());
        assert_eq!(form.letters(), "");
        assert_eq!(form.display(), "");
        assert_eq!(form.points(), 0);
        assert_eq!(form.streak(), Streak::default());
        assert_eq!(competition.streak(TeamId(3)), Streak::default());
        assert_eq!(competition.home_table().entry(TeamId(3)).unwrap().played, 0);
        assert_eq!(competition.away_table().entry(TeamId(3)).unwrap().played, 0);
    }

    #[test]
    fn mini_table_ranks_last_n_by_points() {
        let competition = double_round_robin();
        let mini = competition.mini_table(2);
        assert_eq!(mini.len(), competition.teams().len());
        assert!(mini.iter().all(|widget| widget.entries.len() <= 2));
        for pair in mini.windows(2) {
            let key =
                |widget: &FormWidget| (widget.points(), widget.goal_diff(), widget.goals_for());
            assert!(key(&pair[0]) >= key(&pair[1]));
        }
        // Cada fila coincide con la forma individual del equipo.
        for widget in &mini {
            assert_eq!(*widget, competition.form_of(widget.team, 2));
        }
    }

    #[test]
    fn form_is_deterministic() {
        let a = double_round_robin();
        let b = double_round_robin();
        let team = TeamId(2);
        assert_eq!(a.form_of(team, 3), b.form_of(team, 3));
        assert_eq!(a.streak(team), b.streak(team));
        assert_eq!(a.home_table(), b.home_table());
        assert_eq!(a.away_table(), b.away_table());
        assert_eq!(a.mini_table(4), b.mini_table(4));
        // Repetir la consulta tampoco cambia nada.
        assert_eq!(a.form_of(team, 3), a.form_of(team, 3));
        assert_eq!(a.home_table(), a.home_table());
    }

    #[test]
    fn json_roundtrip_preserves_form_and_side_tables() {
        let competition = double_round_robin();
        for n in [0, 2, 10] {
            let widget = competition.form_of(TeamId(1), n);
            let parsed = rb_core::json::parse(&widget.to_json().to_string_compact()).unwrap();
            assert_eq!(FormWidget::from_json(&parsed).unwrap(), widget);
        }

        let home = competition.home_table();
        let parsed = rb_core::json::parse(&home.to_json().to_string_compact()).unwrap();
        assert_eq!(SideTable::from_json(&parsed).unwrap(), home);
    }
}
