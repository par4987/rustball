//! Torneo local para varios humanos en la misma máquina.
//!
//! Un torneo local reúne de 2 a 4 humanos (cada uno con su equipo) y,
//! opcionalmente, completa la grilla hasta 8 equipos con equipos manejados por
//! la IA. El estado se apoya en [`Season`]: la temporada ya arma el calendario,
//! las tablas y la llave, así que este módulo solo agrega el sorteo de
//! participantes, la asignación de humanos a los lados de cada partido y la
//! serialización del torneo completo.
//!
//! Decisiones tomadas (el diseño no cierra estos puntos):
//!
//! - Cada humano juega con un equipo distinto: no hay co-op dentro del torneo
//!   (un partido siempre tiene un humano por lado como máximo).
//! - `ai_fill` completa la grilla hasta [`AI_FILL_TEAMS`] (8) con equipos del
//!   mundo elegidos de forma determinista a partir de `seed`.
//! - `seed` define el sorteo de posiciones y la elección de equipos IA: mismo
//!   mundo + misma semilla => mismo calendario y mismos cruces.
//! - `legs` es 1 (una rueda) o 2 (ida y vuelta), tanto en liga/grupos como en
//!   la llave.
//! - No se aplica la regla de gol de visitante. Si una serie de la llave queda
//!   empatada, [`LocalTournamentState::record_result`] la rechaza y hay que
//!   definirla con [`LocalTournamentState::record_result_with_penalties`].
//! - El JSON guarda especificación, participantes y la temporada interna; las
//!   tablas y la llave se reconstruyen al cargar (igual que en [`Season`]).

use std::collections::BTreeSet;

use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_core::time::GameDate;
use rb_data::{
    Competition, CompetitionId, CompetitionKind, CompetitionRules, InjuryBook, TeamId, World,
};

use crate::custom::CustomCompetitionSpec;
use crate::knockout::KnockoutBracket;
use crate::result::MatchResult;
use crate::season::{CompetitionSeason, MatchPhase, Season, SeasonConfig, SeasonMatch};
use crate::table::{LeagueTable, TableEntry};

// ---------------------------------------------------------------------------
// Límites y constantes
// ---------------------------------------------------------------------------

/// Mínimo de jugadores humanos de un torneo local.
pub const MIN_HUMANS: usize = 2;
/// Máximo de jugadores humanos de un torneo local.
pub const MAX_HUMANS: usize = 4;
/// Equipos que tiene la grilla cuando `ai_fill` completa con IA.
pub const AI_FILL_TEAMS: usize = 8;
/// Semilla por defecto del sorteo.
pub const DEFAULT_SEED: u64 = 2017;
/// Id de la competición interna que guarda el torneo dentro de la [`Season`].
pub const LOCAL_COMPETITION_ID: CompetitionId = CompetitionId(1);
/// Año de la temporada interna (solo define las fechas del calendario).
pub const LOCAL_SEASON_YEAR: i32 = 2026;
/// Días entre jornadas de la temporada interna.
pub const LOCAL_ROUND_DAYS: i64 = 3;
/// Días entre la ida y la vuelta de una serie.
pub const LOCAL_LEG_DAYS: i64 = 2;

// Salts del sorteo determinista: separan los usos de la misma semilla.
const AI_DRAW_SALT: u64 = 0xA11F_1111_0000_0001;
const PARTICIPANT_DRAW_SALT: u64 = 0xD4A7_0000_0000_0002;

// ---------------------------------------------------------------------------
// Formato
// ---------------------------------------------------------------------------

/// Formato de un torneo local.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LocalTournamentFormat {
    /// Todos contra todos y campeón por tabla.
    League,
    /// Eliminación directa con llave.
    Knockout,
    /// Fase de grupos y después eliminación directa.
    GroupsThenKnockout,
}

impl LocalTournamentFormat {
    pub const ALL: [LocalTournamentFormat; 3] = [
        LocalTournamentFormat::League,
        LocalTournamentFormat::Knockout,
        LocalTournamentFormat::GroupsThenKnockout,
    ];

    /// Nombre estable para guardar en JSON.
    pub fn name(self) -> &'static str {
        match self {
            LocalTournamentFormat::League => "League",
            LocalTournamentFormat::Knockout => "Knockout",
            LocalTournamentFormat::GroupsThenKnockout => "GroupsThenKnockout",
        }
    }

    /// Nombre en español para la UI.
    pub fn label(self) -> &'static str {
        match self {
            LocalTournamentFormat::League => "Liga",
            LocalTournamentFormat::Knockout => "Eliminación directa",
            LocalTournamentFormat::GroupsThenKnockout => "Grupos + eliminación",
        }
    }

    /// Descripción corta para el menú.
    pub fn description(self) -> &'static str {
        match self {
            LocalTournamentFormat::League => "Todos contra todos; gana el líder de la tabla.",
            LocalTournamentFormat::Knockout => "Llave eliminatoria; gana la final.",
            LocalTournamentFormat::GroupsThenKnockout => {
                "Grupos primero y después la llave con los clasificados."
            }
        }
    }

    pub fn from_name(name: &str) -> Result<Self, String> {
        match name {
            "League" => Ok(LocalTournamentFormat::League),
            "Knockout" => Ok(LocalTournamentFormat::Knockout),
            "GroupsThenKnockout" => Ok(LocalTournamentFormat::GroupsThenKnockout),
            other => Err(format!("formato de torneo local desconocido '{other}'")),
        }
    }

    pub fn to_json(self) -> Json {
        Json::Str(self.name().into())
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Self::from_name(json_str(j)?)
    }
}

// ---------------------------------------------------------------------------
// Entrada de un humano
// ---------------------------------------------------------------------------

/// Un humano anotado al torneo con su nombre y su equipo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanEntry {
    pub name: String,
    pub team: TeamId,
}

impl HumanEntry {
    pub fn new(name: impl Into<String>, team: TeamId) -> Self {
        Self {
            name: name.into(),
            team,
        }
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("name".into(), Json::Str(self.name.clone())),
            ("team".into(), Json::Num(self.team.0 as f64)),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            name: json_str(json_field(j, "name")?)?.to_string(),
            team: TeamId(json_u32(json_field(j, "team")?)?),
        })
    }
}

// ---------------------------------------------------------------------------
// Especificación
// ---------------------------------------------------------------------------

/// Configuración de un torneo local.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTournamentSpec {
    /// Formato del torneo.
    pub format: LocalTournamentFormat,
    /// Humanos anotados (2 a 4), cada uno con un equipo distinto.
    pub players: Vec<HumanEntry>,
    /// Completa la grilla hasta [`AI_FILL_TEAMS`] con equipos IA del mundo.
    pub ai_fill: bool,
    /// Semilla del sorteo y de la elección de equipos IA.
    pub seed: u64,
    /// Partidos de cada cruce: 1 = una rueda, 2 = ida y vuelta.
    pub legs: u8,
}

impl Default for LocalTournamentSpec {
    fn default() -> Self {
        Self {
            format: LocalTournamentFormat::League,
            players: Vec::new(),
            ai_fill: false,
            seed: DEFAULT_SEED,
            legs: 1,
        }
    }
}

impl LocalTournamentSpec {
    pub fn new(format: LocalTournamentFormat, players: Vec<HumanEntry>) -> Self {
        Self {
            format,
            players,
            ..Self::default()
        }
    }

    /// Cantidad de humanos anotados.
    pub fn human_count(&self) -> usize {
        self.players.len()
    }

    /// Equipos que jugarán el torneo: los humanos o la grilla completa de 8.
    pub fn participant_count(&self) -> usize {
        if self.ai_fill {
            AI_FILL_TEAMS
        } else {
            self.players.len()
        }
    }

    /// Problemas de configuración (vacío si el torneo es jugable).
    ///
    /// Solo valida la estructura: que los equipos existan en el mundo lo
    /// comprueba [`LocalTournamentState::start`].
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if !(MIN_HUMANS..=MAX_HUMANS).contains(&self.players.len()) {
            problems.push(format!(
                "se necesitan entre {MIN_HUMANS} y {MAX_HUMANS} humanos (hay {})",
                self.players.len()
            ));
        }
        let mut teams = BTreeSet::new();
        for player in &self.players {
            if !teams.insert(player.team) {
                problems.push(format!(
                    "el equipo {} está asignado a más de un humano",
                    player.team
                ));
            }
        }
        if !(1..=2).contains(&self.legs) {
            problems.push(format!("legs debe ser 1 o 2 (es {})", self.legs));
        }
        problems
    }

    pub fn is_valid(&self) -> bool {
        self.validate().is_empty()
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("format".into(), self.format.to_json()),
            (
                "players".into(),
                Json::Arr(self.players.iter().map(HumanEntry::to_json).collect()),
            ),
            ("ai_fill".into(), Json::Bool(self.ai_fill)),
            ("seed".into(), seed_to_json(self.seed)),
            ("legs".into(), Json::Num(self.legs as f64)),
        ])
    }

    /// Lee una especificación; los campos faltantes usan su valor por defecto.
    pub fn from_json(j: &Json) -> Result<Self, String> {
        let defaults = Self::default();
        Ok(Self {
            format: match j.get("format") {
                Some(value) => LocalTournamentFormat::from_json(value)?,
                None => defaults.format,
            },
            players: match j.get("players") {
                Some(value) => json_array(value)?
                    .iter()
                    .map(HumanEntry::from_json)
                    .collect::<Result<_, _>>()?,
                None => Vec::new(),
            },
            ai_fill: opt_bool(j, "ai_fill")?.unwrap_or(defaults.ai_fill),
            seed: match j.get("seed") {
                Some(value) => seed_from_json(value)?,
                None => defaults.seed,
            },
            legs: opt_u8(j, "legs")?.unwrap_or(defaults.legs),
        })
    }
}

// ---------------------------------------------------------------------------
// Participante
// ---------------------------------------------------------------------------

/// Quién maneja a un participante: un humano anotado o la IA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LocalParticipantKind {
    /// Humano, con su índice dentro de [`LocalTournamentSpec::players`].
    Human { index: usize },
    /// Equipo manejado por la IA.
    Ai,
}

impl LocalParticipantKind {
    /// Nombre estable para guardar en JSON.
    pub fn name(self) -> &'static str {
        match self {
            LocalParticipantKind::Human { .. } => "Human",
            LocalParticipantKind::Ai => "Ai",
        }
    }

    pub fn is_human(self) -> bool {
        matches!(self, LocalParticipantKind::Human { .. })
    }

    pub fn human_index(self) -> Option<usize> {
        match self {
            LocalParticipantKind::Human { index } => Some(index),
            LocalParticipantKind::Ai => None,
        }
    }

    /// Lee el tipo desde su nombre estable y el índice humano opcional.
    pub fn from_name(name: &str, human: Option<usize>) -> Result<Self, String> {
        match name {
            "Human" => {
                let index = human.ok_or_else(|| "un humano necesita su índice".to_string())?;
                Ok(LocalParticipantKind::Human { index })
            }
            "Ai" => {
                if human.is_some() {
                    return Err("un participante IA no lleva índice humano".into());
                }
                Ok(LocalParticipantKind::Ai)
            }
            other => Err(format!("tipo de participante desconocido '{other}'")),
        }
    }
}

/// Un equipo que juega el torneo, sea de un humano o de la IA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalParticipant {
    pub team: TeamId,
    /// Nombre para mostrar: el del humano o el del equipo IA.
    pub name: String,
    pub kind: LocalParticipantKind,
}

impl LocalParticipant {
    pub fn new(team: TeamId, name: impl Into<String>, kind: LocalParticipantKind) -> Self {
        Self {
            team,
            name: name.into(),
            kind,
        }
    }

    pub fn is_human(&self) -> bool {
        self.kind.is_human()
    }

    pub fn human_index(&self) -> Option<usize> {
        self.kind.human_index()
    }

    /// Etiqueta para la UI: nombre y origen.
    pub fn label(&self) -> String {
        match self.kind {
            LocalParticipantKind::Human { index } => {
                format!("{} (humano {})", self.name, index + 1)
            }
            LocalParticipantKind::Ai => format!("{} (IA)", self.name),
        }
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("team".into(), Json::Num(self.team.0 as f64)),
            ("name".into(), Json::Str(self.name.clone())),
            ("kind".into(), Json::Str(self.kind.name().into())),
            (
                "human".into(),
                self.kind
                    .human_index()
                    .map(|index| Json::Num(index as f64))
                    .unwrap_or(Json::Null),
            ),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let team = TeamId(json_u32(json_field(j, "team")?)?);
        let name = json_str(json_field(j, "name")?)?.to_string();
        let kind_name = json_str(json_field(j, "kind")?)?;
        let human = match j.get("human") {
            None | Some(Json::Null) => None,
            Some(value) => Some(json_usize(value)?),
        };
        let kind = LocalParticipantKind::from_name(kind_name, human)?;
        Ok(Self { team, name, kind })
    }
}

// ---------------------------------------------------------------------------
// Partido
// ---------------------------------------------------------------------------

/// Un partido del calendario con los humanos que juegan cada lado.
///
/// Es una vista derivada del partido de la [`Season`]: no se guarda aparte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalMatch {
    /// Índice dentro del calendario de la competición interna.
    pub index: usize,
    /// Ronda del calendario (0-based).
    pub round: u32,
    pub phase: MatchPhase,
    /// Grupo de la fase de grupos (0-based); `None` en liga pura y llave.
    pub group: Option<u8>,
    /// Ronda de la llave, si es partido eliminatorio.
    pub bracket_round: Option<usize>,
    /// Serie dentro de la ronda de la llave.
    pub tie: Option<usize>,
    /// 0 = ida, 1 = vuelta.
    pub leg: u8,
    pub home: TeamId,
    pub away: TeamId,
    /// Humano que juega de local (`None` si el local es IA).
    pub home_human: Option<usize>,
    /// Humano que juega de visitante (`None` si el visitante es IA).
    pub away_human: Option<usize>,
    /// Resultado, si ya se jugó.
    pub result: Option<MatchResult>,
}

impl LocalMatch {
    pub fn is_played(&self) -> bool {
        self.result.is_some()
    }

    /// ¿Juega al menos un humano? Si no, la IA resuelve el partido sola.
    pub fn is_human_match(&self) -> bool {
        self.home_human.is_some() || self.away_human.is_some()
    }

    /// ¿Los dos lados son humanos?
    pub fn is_human_vs_human(&self) -> bool {
        self.home_human.is_some() && self.away_human.is_some()
    }

    /// ¿Ningún lado es humano? La IA la simula sola.
    pub fn is_ai_vs_ai(&self) -> bool {
        self.home_human.is_none() && self.away_human.is_none()
    }

    /// Humanos que juegan el partido, local primero.
    pub fn humans(&self) -> Vec<usize> {
        [self.home_human, self.away_human]
            .into_iter()
            .flatten()
            .collect()
    }

    /// Ganador del partido, si el marcador lo define (penales incluidos).
    pub fn winner(&self) -> Option<TeamId> {
        self.result
            .and_then(|result| result.winner(self.home, self.away))
    }
}

// ---------------------------------------------------------------------------
// Estado
// ---------------------------------------------------------------------------

/// Estado completo de un torneo local.
///
/// Se puede guardar y recuperar en cualquier momento: la especificación, los
/// participantes, el parte médico del torneo y la temporada interna
/// (calendario, resultados, tablas y llave) viajan en el JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTournamentState {
    pub spec: LocalTournamentSpec,
    /// Equipos del torneo en orden de sorteo; los humanos conservan su índice.
    pub participants: Vec<LocalParticipant>,
    /// Id de la competición interna dentro de [`Self::season`].
    pub competition: CompetitionId,
    /// Parte médico del torneo: lesiones en curso y partidos que le quedan a
    /// cada jugador de los equipos humanos. Sobrevive entre partidos y se
    /// guarda con el torneo, así al reanudarlo las bajas siguen dejando fuera a
    /// los jugadores.
    pub injuries: InjuryBook,
    /// Temporada interna: calendario, resultados, tablas y llave.
    pub season: Season,
}

impl LocalTournamentState {
    /// Arma un torneo local: valida, sortea participantes y programa el
    /// calendario en una [`Season`] interna.
    pub fn start(world: &World, spec: LocalTournamentSpec) -> Result<Self, String> {
        let problems = spec.validate();
        if !problems.is_empty() {
            return Err(format!("torneo local inválido: {}", problems.join("; ")));
        }
        let participants = build_participants(world, &spec)?;
        let season = build_season(&spec, &participants)?;
        Ok(Self {
            spec,
            participants,
            competition: LOCAL_COMPETITION_ID,
            injuries: InjuryBook::new(),
            season,
        })
    }

    /// Participantes del torneo en orden de sorteo.
    pub fn participants(&self) -> &[LocalParticipant] {
        &self.participants
    }

    /// Participante que usa `team`.
    pub fn participant(&self, team: TeamId) -> Option<&LocalParticipant> {
        self.participants.iter().find(|p| p.team == team)
    }

    /// Participante del humano `index` (0-based, según la especificación).
    pub fn human(&self, index: usize) -> Option<&LocalParticipant> {
        self.participants
            .iter()
            .find(|p| p.human_index() == Some(index))
    }

    /// Cantidad de humanos que juegan el torneo.
    pub fn human_count(&self) -> usize {
        self.participants.iter().filter(|p| p.is_human()).count()
    }

    /// Competición interna, si el estado está íntegro.
    pub fn competition_state(&self) -> Option<&CompetitionSeason> {
        self.season.competition(self.competition)
    }

    /// Todos los partidos del calendario, jugados y pendientes, en orden.
    pub fn matches(&self) -> Vec<LocalMatch> {
        let mut out = Vec::new();
        for competition in &self.season.competitions {
            for (index, m) in competition.matches.iter().enumerate() {
                out.push(self.local_match(index, m));
            }
        }
        out
    }

    /// Partido `index` del calendario.
    pub fn match_at(&self, index: usize) -> Option<LocalMatch> {
        self.competition_state()
            .and_then(|competition| competition.matches.get(index))
            .map(|m| self.local_match(index, m))
    }

    /// Próximo partido pendiente, con qué humano juega cada lado.
    pub fn next_match(&self) -> Option<LocalMatch> {
        for competition in &self.season.competitions {
            for (index, m) in competition.matches.iter().enumerate() {
                if m.result.is_none() {
                    return Some(self.local_match(index, m));
                }
            }
        }
        None
    }

    /// Registra el marcador del próximo partido pendiente.
    pub fn record_result(&mut self, home_goals: u8, away_goals: u8) -> Result<LocalMatch, String> {
        self.record_match(MatchResult::new(home_goals, away_goals))
    }

    /// Registra el próximo partido con definición por penales.
    pub fn record_result_with_penalties(
        &mut self,
        home_goals: u8,
        away_goals: u8,
        home_penalties: u8,
        away_penalties: u8,
    ) -> Result<LocalMatch, String> {
        self.record_match(
            MatchResult::new(home_goals, away_goals)
                .with_penalties(home_penalties, away_penalties),
        )
    }

    /// Registra el próximo partido pendiente con un resultado completo.
    pub fn record_match(&mut self, result: MatchResult) -> Result<LocalMatch, String> {
        let next = self
            .next_match()
            .ok_or_else(|| "el torneo ya terminó: no quedan partidos".to_string())?;
        self.season
            .record_result(self.competition, next.index, result)?;
        let played = self
            .season
            .match_at(self.competition, next.index)
            .ok_or_else(|| format!("partido {} inexistente", next.index))?;
        Ok(self.local_match(next.index, played))
    }

    /// ¿Se jugó todo y, si hay llave, la final?
    pub fn is_finished(&self) -> bool {
        self.season.is_complete()
    }

    /// Campeón, si el torneo terminó.
    pub fn champion(&self) -> Option<TeamId> {
        self.season.champion(self.competition)
    }

    /// Participante campeón, si el torneo terminó.
    pub fn champion_participant(&self) -> Option<&LocalParticipant> {
        self.champion().and_then(|team| self.participant(team))
    }

    /// Tablas ordenadas de cada grupo (la única tabla en liga).
    ///
    /// En eliminación directa no hay tabla y devuelve una lista vacía.
    pub fn standings(&self) -> Vec<Vec<TableEntry>> {
        if self.spec.format == LocalTournamentFormat::Knockout {
            return Vec::new();
        }
        self.competition_state()
            .map(|competition| {
                competition
                    .tables
                    .iter()
                    .map(|table| table.sorted().into_iter().cloned().collect())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Tabla de un grupo (0 en liga; `None` si no existe).
    pub fn table(&self, group: usize) -> Option<&LeagueTable> {
        self.competition_state()
            .and_then(|competition| competition.tables.get(group))
    }

    /// Llave eliminatoria, si el formato la tiene y ya se armó.
    pub fn bracket(&self) -> Option<&KnockoutBracket> {
        self.competition_state()
            .and_then(|competition| competition.knockout.as_ref())
    }

    /// Partidos totales del calendario.
    pub fn match_count(&self) -> usize {
        self.season
            .competitions
            .iter()
            .map(|competition| competition.matches.len())
            .sum()
    }

    /// Partidos ya jugados.
    pub fn played_count(&self) -> usize {
        self.season
            .competitions
            .iter()
            .flat_map(|competition| competition.matches.iter())
            .filter(|m| m.result.is_some())
            .count()
    }

    /// Partidos que faltan jugar.
    pub fn remaining(&self) -> usize {
        self.match_count().saturating_sub(self.played_count())
    }

    fn local_match(&self, index: usize, m: &SeasonMatch) -> LocalMatch {
        LocalMatch {
            index,
            round: m.round,
            phase: m.phase,
            group: m.group,
            bracket_round: m.bracket_round,
            tie: m.tie,
            leg: m.leg,
            home: m.home,
            away: m.away,
            home_human: self.participant(m.home).and_then(|p| p.human_index()),
            away_human: self.participant(m.away).and_then(|p| p.human_index()),
            result: m.result,
        }
    }

    // -----------------------------------------------------------------------
    // Persistencia
    // -----------------------------------------------------------------------

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("version".into(), Json::Num(1.0)),
            ("spec".into(), self.spec.to_json()),
            (
                "participants".into(),
                Json::Arr(self.participants.iter().map(LocalParticipant::to_json).collect()),
            ),
            (
                "competition".into(),
                Json::Num(self.competition.0 as f64),
            ),
            ("injuries".into(), self.injuries.to_json()),
            ("season".into(), self.season.to_json()),
        ])
    }

    /// Recupera un torneo guardado y lo deja listo para retomar.
    ///
    /// Valida la especificación, los participantes y la coherencia entre ambos
    /// y la temporada interna. Las tablas y la llave se reconstruyen solas.
    pub fn from_json(j: &Json) -> Result<Self, String> {
        let spec = LocalTournamentSpec::from_json(json_field(j, "spec")?)?;
        let problems = spec.validate();
        if !problems.is_empty() {
            return Err(format!("torneo local inválido: {}", problems.join("; ")));
        }
        let participants: Vec<LocalParticipant> = json_array(json_field(j, "participants")?)?
            .iter()
            .map(LocalParticipant::from_json)
            .collect::<Result<_, _>>()?;
        validate_participants(&spec, &participants)?;

        let competition = match j.get("competition") {
            None | Some(Json::Null) => LOCAL_COMPETITION_ID,
            Some(value) => CompetitionId(json_u32(value)?),
        };
        let season = Season::from_json(json_field(j, "season")?)?;
        // Guardados viejos sin parte médico: libro vacío.
        let injuries = match j.get("injuries") {
            Some(value) => InjuryBook::from_json(value)?,
            None => InjuryBook::new(),
        };
        if season.competitions.len() != 1 {
            return Err(format!(
                "el torneo local guarda una sola competición (hay {})",
                season.competitions.len()
            ));
        }
        let competition_state = season.competition(competition).ok_or_else(|| {
            format!("la competición {competition} no está en la temporada guardada")
        })?;
        let season_teams: BTreeSet<TeamId> = competition_state
            .groups
            .iter()
            .flatten()
            .copied()
            .collect();
        let participant_teams: BTreeSet<TeamId> =
            participants.iter().map(|p| p.team).collect();
        if season_teams != participant_teams {
            return Err(
                "los participantes guardados no coinciden con los equipos de la temporada".into(),
            );
        }

        Ok(Self {
            spec,
            participants,
            competition,
            injuries,
            season,
        })
    }

    pub fn save(&self, path: impl AsRef<std::path::Path>) -> Result<(), String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
            }
        }
        std::fs::write(path, self.to_json().to_string_pretty())
            .map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))
    }

    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
        let json = rb_core::json::parse(&text)
            .map_err(|e| format!("JSON inválido en {}: {e}", path.display()))?;
        Self::from_json(&json)
    }
}

/// Atajo de [`LocalTournamentState::start`].
pub fn start(world: &World, spec: LocalTournamentSpec) -> Result<LocalTournamentState, String> {
    LocalTournamentState::start(world, spec)
}

// ---------------------------------------------------------------------------
// Construcción
// ---------------------------------------------------------------------------

/// Arma la lista de participantes: primero los humanos, después los equipos IA
/// que hagan falta, y por último un sorteo determinista de posiciones.
fn build_participants(
    world: &World,
    spec: &LocalTournamentSpec,
) -> Result<Vec<LocalParticipant>, String> {
    let mut used = BTreeSet::new();
    let mut participants = Vec::new();
    for (index, human) in spec.players.iter().enumerate() {
        if world.team(human.team).is_none() {
            return Err(format!(
                "el equipo {} del humano '{}' no existe en el mundo",
                human.team, human.name
            ));
        }
        if !used.insert(human.team) {
            return Err(format!(
                "el equipo {} está asignado a más de un humano",
                human.team
            ));
        }
        participants.push(LocalParticipant::new(
            human.team,
            human.name.clone(),
            LocalParticipantKind::Human { index },
        ));
    }

    let target = spec.participant_count();
    if target > participants.len() {
        let mut candidates: Vec<TeamId> = world
            .teams
            .keys()
            .copied()
            .filter(|team| !used.contains(team))
            .collect();
        let mut rng = Rng::from_parts(spec.seed, AI_DRAW_SALT);
        rng.shuffle(&mut candidates);
        for team in candidates {
            if participants.len() >= target {
                break;
            }
            let name = world
                .team(team)
                .map(|t| t.name.clone())
                .unwrap_or_else(|| format!("Equipo {}", team.0));
            participants.push(LocalParticipant::new(team, name, LocalParticipantKind::Ai));
        }
        if participants.len() < target {
            return Err(format!(
                "el torneo necesita {target} equipos y el mundo solo ofrece {}",
                participants.len()
            ));
        }
    }

    // Sorteo de posiciones: misma semilla, mismo orden.
    let mut rng = Rng::from_parts(spec.seed, PARTICIPANT_DRAW_SALT);
    rng.shuffle(&mut participants);
    Ok(participants)
}

/// Plan de grupos para la fase inicial: (cantidad de grupos, clasificados por
/// grupo). Los clasificados totales siempre son una potencia de dos.
fn groups_plan(participants: usize) -> Result<(u8, u8), String> {
    match participants {
        2 | 3 => Ok((1, 2)),
        4..=7 => Ok((2, 1)),
        8 => Ok((2, 2)),
        other => Err(format!(
            "no hay plan de grupos para {other} participantes"
        )),
    }
}

/// Reglas de la competición interna: puntos clásicos y sin gol de visitante.
fn local_rules() -> CompetitionRules {
    CompetitionRules {
        away_goals: false,
        ..CompetitionRules::league()
    }
}

fn season_config() -> SeasonConfig {
    SeasonConfig {
        start: GameDate::new(LOCAL_SEASON_YEAR, 7, 1),
        league_round_days: LOCAL_ROUND_DAYS,
        cup_round_days: LOCAL_ROUND_DAYS,
        cup_leg_days: LOCAL_LEG_DAYS,
        promotion_slots: 0,
        relegation_slots: 0,
        continental_slots: 0,
        international_windows: Vec::new(),
    }
}

/// Programa el calendario del torneo en una temporada nueva.
///
/// Liga y grupos salen de una competición custom (que ya usa `round_robin` y
/// `LeagueTable`); la eliminación directa arma una copa para reutilizar
/// [`KnockoutBracket`] dentro de la misma temporada.
fn build_season(
    spec: &LocalTournamentSpec,
    participants: &[LocalParticipant],
) -> Result<Season, String> {
    let teams: Vec<TeamId> = participants.iter().map(|p| p.team).collect();
    let mut season = Season::new(LOCAL_SEASON_YEAR, season_config());
    let competition = LOCAL_COMPETITION_ID;

    match spec.format {
        LocalTournamentFormat::League => {
            let custom = CustomCompetitionSpec {
                name: "Torneo local".into(),
                short_name: "LOC".into(),
                country: "Local".into(),
                teams,
                group_count: 0,
                qualify_per_group: 0,
                legs: spec.legs,
                third_place_match: false,
                neutral_final: false,
                rules: local_rules(),
            };
            season.add_custom(&custom, competition)?;
        }
        LocalTournamentFormat::GroupsThenKnockout => {
            let (group_count, qualify_per_group) = groups_plan(teams.len())?;
            let custom = CustomCompetitionSpec {
                name: "Torneo local".into(),
                short_name: "LOC".into(),
                country: "Local".into(),
                teams,
                group_count,
                qualify_per_group,
                legs: spec.legs,
                third_place_match: false,
                neutral_final: false,
                rules: local_rules(),
            };
            season.add_custom(&custom, competition)?;
        }
        LocalTournamentFormat::Knockout => {
            // La temporada arma la llave para las copas; se arma la copa en un
            // mundo temporal para no tocar el mundo real.
            let mut temporary = World::empty();
            let mut cup = Competition::empty(competition);
            cup.name = "Torneo local".into();
            cup.short_name = "LOC".into();
            cup.kind = CompetitionKind::Cup;
            cup.country = "Local".into();
            cup.teams = teams;
            cup.rules = local_rules();
            cup.format.legs = spec.legs;
            cup.format.third_place_match = false;
            cup.format.neutral_final = false;
            temporary.add_competition(cup);
            season.add_competition(&temporary, competition)?;
        }
    }
    Ok(season)
}

/// Valida la coherencia entre la especificación y los participantes guardados.
fn validate_participants(
    spec: &LocalTournamentSpec,
    participants: &[LocalParticipant],
) -> Result<(), String> {
    let target = spec.participant_count();
    if participants.len() != target {
        return Err(format!(
            "se esperaban {target} participantes y hay {}",
            participants.len()
        ));
    }
    let mut teams = BTreeSet::new();
    for participant in participants {
        if !teams.insert(participant.team) {
            return Err(format!("equipo repetido en el torneo: {}", participant.team));
        }
    }
    let mut humans = BTreeSet::new();
    for participant in participants {
        if let Some(index) = participant.human_index() {
            let human = spec
                .players
                .get(index)
                .ok_or_else(|| format!("humano {index} fuera de rango"))?;
            if !humans.insert(index) {
                return Err(format!("humano {index} repetido en el torneo"));
            }
            if participant.team != human.team {
                return Err(format!(
                    "el humano {index} juega con un equipo distinto al de la especificación"
                ));
            }
        }
    }
    if humans.len() != spec.players.len() {
        return Err("faltan humanos en el torneo guardado".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

fn json_field<'a>(j: &'a Json, key: &str) -> Result<&'a Json, String> {
    j.get(key)
        .ok_or_else(|| format!("campo faltante: '{key}' en el JSON del torneo local"))
}

fn json_array(j: &Json) -> Result<&[Json], String> {
    j.as_arr()
        .ok_or_else(|| "se esperaba un array JSON".to_string())
}

fn json_str(j: &Json) -> Result<&str, String> {
    j.as_str()
        .ok_or_else(|| "se esperaba un string".to_string())
}

fn json_number(j: &Json) -> Result<f64, String> {
    j.as_f64()
        .ok_or_else(|| "se esperaba un número".to_string())
}

fn json_u32(j: &Json) -> Result<u32, String> {
    number_to_u32(json_number(j)?)
}

fn json_usize(j: &Json) -> Result<usize, String> {
    Ok(json_u32(j)? as usize)
}

fn opt_num(j: &Json, key: &str) -> Result<Option<f64>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .map(Some)
            .ok_or_else(|| format!("'{key}' debe ser un número en el JSON del torneo local")),
    }
}

fn opt_u8(j: &Json, key: &str) -> Result<Option<u8>, String> {
    match opt_num(j, key)? {
        None => Ok(None),
        Some(value) => {
            let number = number_to_u32(value)?;
            u8::try_from(number)
                .map(Some)
                .map_err(|_| format!("{number} no entra en un u8"))
        }
    }
}

fn opt_bool(j: &Json, key: &str) -> Result<Option<bool>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(value) => value
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("'{key}' debe ser booleano")),
    }
}

fn number_to_u32(value: f64) -> Result<u32, String> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > u32::MAX as f64 {
        return Err(format!("número inválido '{value}'"));
    }
    Ok(value as u32)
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
            if !value.is_finite()
                || *value < 0.0
                || value.fract() != 0.0
                || *value > u64::MAX as f64
            {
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
    use crate::knockout::bracket_order;
    use std::collections::BTreeMap;

    fn world() -> World {
        let mut world = World::empty();
        for index in 1..=10 {
            world.create_team(format!("Equipo {index}"));
        }
        world
    }

    fn small_world(teams: u32) -> World {
        let mut world = World::empty();
        for index in 1..=teams {
            world.create_team(format!("Equipo {index}"));
        }
        world
    }

    fn spec(
        format: LocalTournamentFormat,
        humans: usize,
        ai_fill: bool,
        legs: u8,
        seed: u64,
    ) -> LocalTournamentSpec {
        LocalTournamentSpec {
            format,
            players: (0..humans)
                .map(|index| {
                    HumanEntry::new(format!("Humano {}", index + 1), TeamId(index as u32 + 1))
                })
                .collect(),
            ai_fill,
            seed,
            legs,
        }
    }

    fn started(
        format: LocalTournamentFormat,
        humans: usize,
        ai_fill: bool,
        legs: u8,
        seed: u64,
    ) -> LocalTournamentState {
        LocalTournamentState::start(&world(), spec(format, humans, ai_fill, legs, seed)).unwrap()
    }

    /// Juega todo el torneo con resultados deterministas.
    fn play_all(state: &mut LocalTournamentState) {
        let mut guard = 0;
        while !state.is_finished() {
            guard += 1;
            assert!(guard < 500, "el torneo no avanza");
            let next = state.next_match().expect("si no terminó hay partido");
            let (home, away) = match next.phase {
                MatchPhase::League => ((next.index % 4) as u8, (next.index % 3) as u8),
                MatchPhase::Knockout | MatchPhase::ThirdPlace => {
                    // El equipo A de la serie gana siempre: en la ida es local
                    // y en la vuelta es visitante.
                    if next.leg == 0 {
                        (2, 0)
                    } else {
                        (0, 2)
                    }
                }
            };
            state.record_result(home, away).unwrap();
        }
    }

    #[test]
    fn spec_needs_two_to_four_humans() {
        for humans in [0, 1] {
            let spec = spec(LocalTournamentFormat::League, humans, false, 1, 7);
            assert!(!spec.is_valid(), "{humans} humanos debería ser inválido");
            assert!(LocalTournamentState::start(&world(), spec).is_err());
        }
        for humans in [2, 3, 4] {
            let spec = spec(LocalTournamentFormat::League, humans, false, 1, 7);
            assert!(spec.is_valid(), "{humans} humanos debería ser válido");
            assert!(LocalTournamentState::start(&world(), spec).is_ok());
        }
        let too_many = spec(LocalTournamentFormat::League, 5, false, 1, 7);
        assert!(!too_many.is_valid());
        assert!(LocalTournamentState::start(&world(), too_many).is_err());
    }

    #[test]
    fn spec_validation_rejects_duplicate_teams_and_bad_legs() {
        let mut duplicate = spec(LocalTournamentFormat::League, 2, false, 1, 7);
        duplicate.players[1].team = duplicate.players[0].team;
        assert!(!duplicate.is_valid());
        assert!(LocalTournamentState::start(&world(), duplicate).is_err());

        for legs in [0, 3] {
            let bad = spec(LocalTournamentFormat::League, 2, false, legs, 7);
            assert!(!bad.is_valid(), "legs {legs} debería ser inválido");
            assert!(LocalTournamentState::start(&world(), bad).is_err());
        }
        for legs in [1, 2] {
            let good = spec(LocalTournamentFormat::League, 2, false, legs, 7);
            assert!(good.is_valid());
        }
    }

    #[test]
    fn start_requires_existing_teams_and_enough_ai_teams() {
        let mut unknown = spec(LocalTournamentFormat::League, 2, false, 1, 7);
        unknown.players[0].team = TeamId(99);
        assert!(LocalTournamentState::start(&world(), unknown).is_err());

        // Con 3 equipos en el mundo no alcanza para completar la grilla de 8.
        let fill = spec(LocalTournamentFormat::League, 2, true, 1, 7);
        assert!(LocalTournamentState::start(&small_world(3), fill.clone()).is_err());
        assert!(LocalTournamentState::start(&small_world(8), fill).is_ok());
    }

    #[test]
    fn ai_fill_completes_to_eight_unique_teams() {
        let state = started(LocalTournamentFormat::League, 3, true, 1, 7);
        assert_eq!(state.participants.len(), AI_FILL_TEAMS);
        assert_eq!(state.human_count(), 3);
        let teams: BTreeSet<TeamId> = state.participants.iter().map(|p| p.team).collect();
        assert_eq!(teams.len(), AI_FILL_TEAMS);
        for participant in &state.participants {
            assert!(world().team(participant.team).is_some());
        }
        for (index, human) in state.spec.players.iter().enumerate() {
            let participant = state.human(index).unwrap();
            assert_eq!(participant.team, human.team);
            assert_eq!(participant.name, human.name);
        }
        assert_eq!(
            state
                .participants
                .iter()
                .filter(|p| p.kind == LocalParticipantKind::Ai)
                .count(),
            5
        );

        // Sin ai_fill juegan solo los humanos.
        let small = started(LocalTournamentFormat::League, 3, false, 1, 7);
        assert_eq!(small.participants.len(), 3);
    }

    #[test]
    fn calendar_is_deterministic_for_the_same_seed() {
        let a = started(LocalTournamentFormat::League, 4, true, 2, 7);
        let b = started(LocalTournamentFormat::League, 4, true, 2, 7);
        assert_eq!(a, b, "misma semilla y mismo mundo => mismo torneo");
        assert_eq!(a.matches(), b.matches());

        let c = started(LocalTournamentFormat::League, 4, true, 2, 8);
        assert_ne!(
            a.participants, c.participants,
            "otra semilla cambia el sorteo de posiciones"
        );
        assert_ne!(a.matches(), c.matches());
    }

    #[test]
    fn league_plays_everyone_once() {
        let state = started(LocalTournamentFormat::League, 4, false, 1, 7);
        let matches = state.matches();
        assert_eq!(matches.len(), 6, "4 equipos => 6 partidos");
        let mut pairs = BTreeSet::new();
        for m in &matches {
            let pair = if m.home.0 < m.away.0 {
                (m.home.0, m.away.0)
            } else {
                (m.away.0, m.home.0)
            };
            assert!(pairs.insert(pair), "par repetido {pair:?}");
            assert!(!m.is_played());
        }
        assert_eq!(pairs.len(), 6);
        for team in 1..=4 {
            assert_eq!(
                matches
                    .iter()
                    .filter(|m| m.home.0 == team || m.away.0 == team)
                    .count(),
                3
            );
        }

        // Ida y vuelta: cada par juega dos veces, una en cada cancha.
        let double = started(LocalTournamentFormat::League, 4, false, 2, 7);
        let matches = double.matches();
        assert_eq!(matches.len(), 12);
        let mut ordered: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for m in &matches {
            *ordered.entry((m.home.0, m.away.0)).or_insert(0) += 1;
        }
        for a in 1..=4 {
            for b in 1..=4 {
                if a == b {
                    continue;
                }
                assert_eq!(
                    ordered.get(&(a, b)),
                    Some(&1),
                    "falta {a} vs {b} de local"
                );
            }
        }
    }

    #[test]
    fn knockout_pairings_follow_the_seed_order() {
        let state = started(LocalTournamentFormat::Knockout, 4, true, 1, 7);
        assert_eq!(state.participants.len(), 8);
        let seeds: Vec<TeamId> = state.participants.iter().map(|p| p.team).collect();
        let expected: Vec<(TeamId, TeamId)> = bracket_order(8)
            .chunks(2)
            .map(|pair| {
                (
                    seeds[(pair[0] - 1) as usize],
                    seeds[(pair[1] - 1) as usize],
                )
            })
            .collect();
        let first_round: Vec<(TeamId, TeamId)> = state
            .matches()
            .iter()
            .filter(|m| m.bracket_round == Some(0) && m.leg == 0)
            .map(|m| (m.home, m.away))
            .collect();
        assert_eq!(first_round, expected);
        assert!(state.standings().is_empty(), "la llave no tiene tabla");
    }

    #[test]
    fn human_sides_do_not_repeat() {
        let state = started(LocalTournamentFormat::League, 4, true, 2, 7);
        let matches = state.matches();
        for m in &matches {
            assert_ne!(m.home, m.away);
            if let (Some(home), Some(away)) = (m.home_human, m.away_human) {
                assert_ne!(home, away, "un humano no puede jugar los dos lados");
            }
        }
        // 8 participantes, ida y vuelta: cada humano juega 14 partidos, 7 de
        // local y 7 de visitante.
        for human in 0..4 {
            let games: Vec<&LocalMatch> = matches
                .iter()
                .filter(|m| m.humans().contains(&human))
                .collect();
            assert_eq!(games.len(), 14);
            assert_eq!(games.iter().filter(|m| m.home_human == Some(human)).count(), 7);
            assert_eq!(games.iter().filter(|m| m.away_human == Some(human)).count(), 7);
        }
        // Cada par de humanos se enfrenta una vez de ida y otra de vuelta.
        for a in 0..4 {
            for b in (a + 1)..4 {
                let count = matches
                    .iter()
                    .filter(|m| m.humans().contains(&a) && m.humans().contains(&b))
                    .count();
                assert_eq!(count, 2, "humanos {a} y {b}");
            }
        }
        assert!(matches.iter().any(|m| m.is_ai_vs_ai()));
        assert!(matches.iter().any(|m| m.is_human_vs_human()));
    }

    #[test]
    fn two_legged_human_tie_swaps_sides() {
        let mut state = started(LocalTournamentFormat::Knockout, 2, false, 2, 7);
        let first = state.next_match().unwrap();
        assert!(first.is_human_vs_human());
        assert_eq!(first.leg, 0);
        let home = first.home_human.unwrap();
        let away = first.away_human.unwrap();
        state.record_result(1, 0).unwrap();

        let second = state.next_match().unwrap();
        assert_eq!(second.leg, 1);
        assert_eq!(second.home_human, Some(away));
        assert_eq!(second.away_human, Some(home));
        state.record_result(0, 1).unwrap();
        assert!(state.is_finished());
        assert_eq!(state.champion(), Some(first.home));
    }

    #[test]
    fn league_result_updates_the_table_and_the_champion() {
        let mut state = started(LocalTournamentFormat::League, 4, false, 1, 7);
        let next = state.next_match().unwrap();
        state.record_result(3, 0).unwrap();

        let standings = state.standings();
        assert_eq!(standings.len(), 1);
        let leader = &standings[0][0];
        assert_eq!(leader.team, next.home);
        assert_eq!(leader.points, 3);
        assert_eq!(leader.played, 1);
        assert_eq!(leader.goals_for, 3);
        let loser = standings[0].iter().find(|e| e.team == next.away).unwrap();
        assert_eq!(loser.points, 0);
        assert_eq!(loser.goals_against, 3);

        play_all(&mut state);
        assert!(state.is_finished());
        assert!(state.next_match().is_none());
        assert!(state.record_result(1, 0).is_err());
        let champion = state.champion().expect("la liga tiene campeón");
        assert_eq!(champion, state.standings()[0][0].team);
        assert_eq!(
            state.champion_participant().map(|p| p.team),
            Some(champion)
        );
        assert_eq!(state.played_count(), state.match_count());
        assert_eq!(state.remaining(), 0);
    }

    #[test]
    fn knockout_results_advance_the_bracket() {
        let mut state = started(LocalTournamentFormat::Knockout, 3, true, 1, 7);
        let first_round = state.matches().len();
        assert_eq!(first_round, 4, "8 equipos => 4 cruces en la primera ronda");
        let expected_winners: Vec<TeamId> =
            state.matches().iter().map(|m| m.home).collect();

        for _ in 0..first_round {
            state.record_result(2, 0).unwrap();
        }
        let bracket = state.bracket().unwrap();
        assert_eq!(bracket.rounds.len(), 2, "se agregó la ronda de semifinales");
        assert_eq!(bracket.rounds[1].ties.len(), 2);
        for (index, tie) in bracket.rounds[0].ties.iter().enumerate() {
            assert_eq!(tie.winner, Some(expected_winners[index]));
        }

        play_all(&mut state);
        assert!(state.is_finished());
        let champion = state.champion().unwrap();
        assert_eq!(champion, state.bracket().unwrap().champion().unwrap());
    }

    #[test]
    fn groups_then_knockout_forms_the_bracket() {
        let mut state = started(LocalTournamentFormat::GroupsThenKnockout, 4, true, 1, 7);
        assert_eq!(state.standings().len(), 2, "8 equipos => 2 grupos de 4");
        assert!(state.bracket().is_none(), "todavía no hay llave");
        let group_matches = state
            .matches()
            .iter()
            .filter(|m| m.phase == MatchPhase::League)
            .count();
        assert_eq!(group_matches, 12, "2 grupos de 4 => 6 partidos cada uno");

        while state
            .matches()
            .iter()
            .any(|m| m.phase == MatchPhase::League && !m.is_played())
        {
            let next = state.next_match().unwrap();
            assert_eq!(next.phase, MatchPhase::League);
            state
                .record_result((next.index % 3) as u8 + 1, (next.index % 2) as u8)
                .unwrap();
        }

        let bracket = state.bracket().expect("la llave se arma al terminar los grupos");
        assert_eq!(bracket.rounds[0].ties.len(), 2, "4 clasificados => 2 cruces");
        let qualified: BTreeSet<TeamId> = state
            .standings()
            .iter()
            .flat_map(|group| group.iter().take(2).map(|entry| entry.team))
            .collect();
        let seeded: BTreeSet<TeamId> = bracket.rounds[0]
            .ties
            .iter()
            .flat_map(|tie| [tie.team_a, tie.team_b])
            .flatten()
            .collect();
        assert_eq!(qualified, seeded);

        play_all(&mut state);
        assert!(state.is_finished());
        assert_eq!(
            state.champion(),
            state.bracket().unwrap().champion(),
            "el campeón del torneo es el de la final"
        );
    }

    #[test]
    fn drawn_knockout_decider_asks_for_penalties() {
        let mut state = started(LocalTournamentFormat::Knockout, 2, false, 1, 7);
        let next = state.next_match().unwrap();
        assert!(state.record_result(1, 1).is_err());
        assert_eq!(
            state.next_match(),
            Some(next.clone()),
            "un resultado inválido no se registra"
        );

        let played = state.record_result_with_penalties(1, 1, 4, 5).unwrap();
        assert!(played.is_played());
        assert!(state.is_finished());
        assert_eq!(state.champion(), Some(next.away));
    }

    #[test]
    fn league_draws_are_allowed() {
        let mut state = started(LocalTournamentFormat::League, 2, false, 1, 7);
        state.record_result(1, 1).unwrap();
        let standings = state.standings();
        assert_eq!(standings[0][0].points, 1);
        assert_eq!(standings[0][1].points, 1);
        assert!(state.is_finished());
    }

    #[test]
    fn json_roundtrip_resumes_mid_tournament() {
        let mut state = started(LocalTournamentFormat::League, 4, true, 2, 1234);
        for _ in 0..5 {
            let next = state.next_match().unwrap();
            state
                .record_result((next.index % 4) as u8, (next.index % 3) as u8)
                .unwrap();
        }
        let text = state.to_json().to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let mut back = LocalTournamentState::from_json(&parsed).unwrap();
        assert_eq!(state, back, "el estado guardado se recupera idéntico");
        assert_eq!(state.next_match(), back.next_match());
        assert_eq!(state.standings(), back.standings());

        // Las dos copias terminan igual.
        play_all(&mut state);
        play_all(&mut back);
        assert_eq!(state, back);
        assert_eq!(state.champion(), back.champion());
    }

    #[test]
    fn json_keeps_full_u64_seed() {
        let mut spec = spec(LocalTournamentFormat::League, 2, false, 1, u64::MAX);
        spec.ai_fill = true;
        let state = LocalTournamentState::start(&world(), spec).unwrap();
        let parsed = rb_core::json::parse(&state.to_json().to_string_compact()).unwrap();
        let back = LocalTournamentState::from_json(&parsed).unwrap();
        assert_eq!(back.spec.seed, u64::MAX);
        assert_eq!(state, back);

        // También se acepta una semilla numérica.
        let numeric = rb_core::json::parse(r#"{"seed":12345}"#).unwrap();
        assert_eq!(LocalTournamentSpec::from_json(&numeric).unwrap().seed, 12345);
    }

    #[test]
    fn json_roundtrip_keeps_injuries_and_old_saves_load_empty() {
        use rb_data::{Injury, InjuryKind, PlayerId};

        let mut state = started(LocalTournamentFormat::League, 2, false, 1, 7);
        let team = state.participants[0].team;
        let player = PlayerId(1);
        state.injuries.register(
            team,
            player,
            Injury {
                kind: InjuryKind::Muscle,
                matches_out: 3,
            },
        );
        let parsed = rb_core::json::parse(&state.to_json().to_string_pretty()).unwrap();
        let back = LocalTournamentState::from_json(&parsed).unwrap();
        assert_eq!(back.injuries, state.injuries);
        assert_eq!(back.injuries.injury(team, player).unwrap().matches_out, 3);

        // Guardado viejo sin el campo: libro vacío y el resto intacto.
        let mut old = state.to_json();
        if let Json::Obj(fields) = &mut old {
            fields.retain(|(key, _)| key != "injuries");
        }
        let back = LocalTournamentState::from_json(&old).unwrap();
        assert!(back.injuries.is_empty());
        assert_eq!(back.season, state.season);
        assert_eq!(back.participants, state.participants);
    }

    #[test]
    fn json_missing_fields_use_defaults() {
        let empty = Json::obj();
        let spec = LocalTournamentSpec::from_json(&empty).unwrap();
        assert_eq!(spec, LocalTournamentSpec::default());
        assert_eq!(spec.format, LocalTournamentFormat::League);
        assert_eq!(spec.legs, 1);
        assert_eq!(spec.seed, DEFAULT_SEED);
        assert!(!spec.ai_fill);

        // El estado necesita su temporada: un JSON vacío no alcanza.
        assert!(LocalTournamentState::from_json(&empty).is_err());
    }

    #[test]
    fn json_rejects_inconsistent_saves() {
        let state = started(LocalTournamentFormat::League, 3, true, 1, 7);
        let valid = state.to_json();

        // Falta la temporada.
        let mut without_season = valid.clone();
        if let Json::Obj(fields) = &mut without_season {
            fields.retain(|(key, _)| key != "season");
        }
        assert!(LocalTournamentState::from_json(&without_season).is_err());

        // Falta un participante.
        let mut missing_participant = valid.clone();
        if let Some(Json::Arr(items)) = missing_participant.get_mut("participants") {
            items.pop();
        }
        assert!(LocalTournamentState::from_json(&missing_participant).is_err());

        // Equipo de participante cambiado: no coincide con la temporada.
        let mut changed = valid.clone();
        if let Some(Json::Arr(items)) = changed.get_mut("participants") {
            if let Json::Obj(fields) = &mut items[0] {
                for (key, value) in fields.iter_mut() {
                    if key == "team" {
                        *value = Json::Num(9999.0);
                    }
                }
            }
        }
        assert!(LocalTournamentState::from_json(&changed).is_err());

        // Especificación inválida (un solo humano).
        let mut one_human = valid;
        if let Some(Json::Obj(spec)) = one_human.get_mut("spec") {
            for (key, value) in spec.iter_mut() {
                if key == "players" {
                    if let Json::Arr(players) = value {
                        players.truncate(1);
                    }
                }
            }
        }
        assert!(LocalTournamentState::from_json(&one_human).is_err());
    }

    #[test]
    fn json_spec_roundtrip() {
        let spec = LocalTournamentSpec {
            format: LocalTournamentFormat::GroupsThenKnockout,
            players: vec![
                HumanEntry::new("Ana", TeamId(3)),
                HumanEntry::new("Beto", TeamId(7)),
            ],
            ai_fill: true,
            seed: 99,
            legs: 2,
        };
        let back = LocalTournamentSpec::from_json(&spec.to_json()).unwrap();
        assert_eq!(spec, back);
    }

    #[test]
    fn format_names_roundtrip() {
        for format in LocalTournamentFormat::ALL {
            assert_eq!(
                LocalTournamentFormat::from_name(format.name()).unwrap(),
                format
            );
            assert_eq!(LocalTournamentFormat::from_json(&format.to_json()).unwrap(), format);
            assert!(!format.label().is_empty());
            assert!(!format.description().is_empty());
        }
        assert!(LocalTournamentFormat::from_name("Mini").is_err());
    }

    #[test]
    fn participant_names_roundtrip() {
        for kind in [
            LocalParticipantKind::Human { index: 2 },
            LocalParticipantKind::Ai,
        ] {
            assert_eq!(
                LocalParticipantKind::from_name(kind.name(), kind.human_index()).unwrap(),
                kind
            );
        }
        assert!(LocalParticipantKind::from_name("Human", None).is_err());
        assert!(LocalParticipantKind::from_name("Ai", Some(0)).is_err());
        assert!(LocalParticipantKind::from_name("Bot", None).is_err());
    }
}
