//! Draft clásico offline: dos mánagers eligen de un pool común hasta armar un
//! once válido cada uno. Sin monetización: el pool sale del [`World`] y no hay
//! compras ni sobres.
//!
//! El flujo es el de un draft serpentina:
//!
//! 1. [`start`] arma el pool desde el mundo (filtrado, sin duplicados y
//!    barajado con la semilla) y crea los dos equipos vacíos.
//! 2. En cada turno el humano llama a [`DraftState::pick`] y la IA a
//!    [`DraftState::ai_pick`], que elige de forma determinista cubriendo primero
//!    el puesto más restringido con el mejor jugador disponible.
//! 3. Cuando se jugaron todas las rondas (o ambos onces están completos),
//!    [`DraftState::is_finished`] da `true` y [`DraftState::teams`] devuelve los
//!    dos planteles.
//! 4. [`DraftState::build_tournament`] arma un mini torneo de 4 u 8 equipos con
//!    el [`KnockoutBracket`] ya existente y [`DraftState::build_final`] una
//!    final única contra un equipo ideal generado.
//!
//! Decisiones tomadas (el diseño no cierra estos puntos):
//!
//! - El draft tiene dos lados ([`DraftSide`]) y cada ronda da un pick por lado.
//!   `human_first` define quién arranca y las rondas pares alternan el orden:
//!   con `rounds = 11` cada uno termina con 11 jugadores. Con menos rondas el
//!   draft termina igual pero los onces quedan incompletos (la validación lo
//!   informa); con más, termina en cuanto ambos onces están completos.
//! - [`PoolFilter::budget`] es el tope de gasto **por equipo**, no un filtro por
//!   jugador: cada jugador cuesta [`DraftPlayer::cost`] y un pick se rechaza si
//!   supera lo gastado + su costo. `0` desactiva el tope.
//! - El nivel de [`PoolFilter`] es la media ([`Player::overall`]) del jugador.
//! - La IA no tiene azar propio: siempre elige el mejor candidato del puesto más
//!   restringido y los empates se resuelven por el orden del pool, que ya está
//!   barajado por la semilla. Así mismo estado => misma elección.
//! - El JSON guarda especificación, pool y picks; los dos equipos se
//!   reconstruyen re-aplicando los picks, sin estado duplicado que pueda
//!   desincronizarse.
//! - El torneo posterior usa ids de equipo sintéticos
//!   ([`TOURNAMENT_TEAM_BASE`] en adelante): no crea equipos en el mundo. Los
//!   rivales "ideales" se generan con los mejores jugadores que quedaron en el
//!   pool.

use std::collections::BTreeSet;

use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_data::{CompetitionId, InjuryBook, Player, PlayerId, Position, TeamId, World};

use crate::knockout::KnockoutBracket;

/// Jugadores que integran un once.
pub const DRAFT_SQUAD_SIZE: usize = 11;
/// Rondas por defecto: una por puesto del once.
pub const DEFAULT_DRAFT_ROUNDS: u8 = 11;
/// Semilla por defecto del draft.
pub const DEFAULT_DRAFT_SEED: u64 = 2017;
/// Base de los ids de equipo sintéticos del torneo posterior.
///
/// Los ids del torneo no existen en el [`World`]; se usan solo para el
/// [`KnockoutBracket`]. Un mundo realista tiene muchos menos equipos que esto.
pub const TOURNAMENT_TEAM_BASE: u32 = 1_000_000;

// ---------------------------------------------------------------------------
// Lado del draft
// ---------------------------------------------------------------------------

/// Lado que elige en un turno.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DraftSide {
    /// El mánager humano.
    Human,
    /// La IA.
    Ai,
}

impl DraftSide {
    pub const ALL: [DraftSide; 2] = [DraftSide::Human, DraftSide::Ai];

    /// Lado opuesto.
    pub fn opposite(self) -> Self {
        match self {
            DraftSide::Human => DraftSide::Ai,
            DraftSide::Ai => DraftSide::Human,
        }
    }

    /// Nombre estable para JSON.
    pub fn name(self) -> &'static str {
        match self {
            DraftSide::Human => "Human",
            DraftSide::Ai => "Ai",
        }
    }

    /// Nombre en español para la UI.
    pub fn label(self) -> &'static str {
        match self {
            DraftSide::Human => "Humano",
            DraftSide::Ai => "IA",
        }
    }

    /// Lee un lado desde su nombre estable (`"Human"`/`"Ai"`).
    pub fn from_name(name: &str) -> Result<Self, String> {
        match name {
            "Human" => Ok(DraftSide::Human),
            "Ai" => Ok(DraftSide::Ai),
            other => Err(format!("lado de draft desconocido '{other}'")),
        }
    }
}

// ---------------------------------------------------------------------------
// Jugador del pool
// ---------------------------------------------------------------------------

/// Copia del jugador que necesita el draft.
///
/// El pool se arma una vez desde el mundo y se guarda entero con el estado: así
/// un draft a medias se retoma sin depender de que el mundo no haya cambiado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftPlayer {
    pub id: PlayerId,
    pub name: String,
    pub team: Option<TeamId>,
    /// Media del jugador en su puesto principal ([`Player::overall`]).
    pub overall: u8,
    /// Puesto principal.
    pub primary: Position,
    /// Puestos en los que puede jugar: principal + secundarios, sin repetir.
    pub positions: Vec<Position>,
    /// Costo contra el presupuesto. Por ahora es la media del jugador.
    pub cost: u32,
}

impl DraftPlayer {
    /// Arma la entrada del pool desde un jugador del mundo.
    pub fn from_player(player: &Player) -> Self {
        let mut positions = vec![player.position];
        for position in &player.secondary_positions {
            if !positions.contains(position) {
                positions.push(*position);
            }
        }
        let overall = player.overall();
        Self {
            id: player.id,
            name: player.display_name().to_string(),
            team: player.team,
            overall,
            primary: player.position,
            positions,
            cost: overall as u32,
        }
    }

    /// ¿Puede ocupar `position`? Es el puesto principal o uno secundario.
    pub fn can_play(&self, position: Position) -> bool {
        self.positions.contains(&position)
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("id".into(), Json::Num(self.id.0 as f64)),
            ("name".into(), Json::Str(self.name.clone())),
            (
                "team".into(),
                self.team
                    .map(|team| Json::Num(team.0 as f64))
                    .unwrap_or(Json::Null),
            ),
            ("overall".into(), Json::Num(self.overall as f64)),
            ("primary".into(), position_to_json(self.primary)),
            (
                "positions".into(),
                Json::Arr(
                    self.positions
                        .iter()
                        .map(|p| position_to_json(*p))
                        .collect(),
                ),
            ),
            ("cost".into(), Json::Num(self.cost as f64)),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let primary = match j.get("primary") {
            Some(value) => position_from_json(value)?,
            None => Position::Cmf,
        };
        let mut positions = match j.get("positions") {
            Some(value) => json_array(value)?
                .iter()
                .map(position_from_json)
                .collect::<Result<Vec<_>, _>>()?,
            None => vec![primary],
        };
        if !positions.contains(&primary) {
            positions.insert(0, primary);
        }
        let overall = match j.get("overall") {
            Some(value) => json_u8(value)?,
            None => 1,
        };
        Ok(Self {
            id: PlayerId(match j.get("id") {
                Some(value) => json_u32(value)?,
                None => return Err("falta 'id' en el jugador del pool".into()),
            }),
            name: match j.get("name") {
                Some(value) => json_str(value)?.to_string(),
                None => String::new(),
            },
            team: match j.get("team") {
                Some(Json::Null) | None => None,
                Some(value) => Some(TeamId(json_u32(value)?)),
            },
            overall,
            primary,
            positions,
            cost: match j.get("cost") {
                Some(value) => json_u32(value)?,
                None => overall as u32,
            },
        })
    }
}

// ---------------------------------------------------------------------------
// Filtro del pool
// ---------------------------------------------------------------------------

/// Filtro con el que [`start`] arma el pool desde el mundo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolFilter {
    /// Liga de origen: solo jugadores de equipos de esa competición. `None` =
    /// todo el mundo.
    pub competition: Option<CompetitionId>,
    /// Nivel mínimo (media del jugador, inclusive).
    pub min_level: u8,
    /// Nivel máximo (media del jugador, inclusive).
    pub max_level: u8,
    /// Tope de gasto por equipo. `0` = sin tope.
    pub budget: u32,
}

impl Default for PoolFilter {
    fn default() -> Self {
        Self {
            competition: None,
            min_level: 1,
            max_level: 99,
            budget: 0,
        }
    }
}

impl PoolFilter {
    /// Problemas del filtro (vacío si es válido).
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.min_level == 0 {
            problems.push("el nivel mínimo arranca en 1".into());
        }
        if self.min_level > self.max_level {
            problems.push(format!(
                "el nivel mínimo ({}) supera al máximo ({})",
                self.min_level, self.max_level
            ));
        }
        if self.max_level == 0 {
            problems.push("el nivel máximo debe ser al menos 1".into());
        }
        problems
    }

    pub fn is_valid(&self) -> bool {
        self.validate().is_empty()
    }

    /// ¿Entra `player` al pool con este filtro?
    ///
    /// La liga se resuelve contra la competición del mundo: si no existe, el
    /// jugador queda afuera (y [`start`] devuelve un error más claro).
    pub fn matches(&self, world: &World, player: &Player) -> bool {
        let level = player.overall();
        if level < self.min_level || level > self.max_level {
            return false;
        }
        match self.competition {
            None => true,
            Some(id) => world.competition(id).is_some_and(|competition| {
                player
                    .team
                    .is_some_and(|team| competition.teams.contains(&team))
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// Formación requerida
// ---------------------------------------------------------------------------

/// Formación que debe completar cada equipo: once puestos y mínimos por línea.
///
/// Los mínimos son estructurales: los puestos de la formación deben cubrirlos
/// ([`DraftFormation::validate`]). Un plantel es válido si llena los once
/// puestos con jugadores elegibles, un solo arquero, y respeta el presupuesto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftFormation {
    /// Once puestos titulares, en orden.
    pub slots: Vec<Position>,
    pub min_goalkeepers: u8,
    pub min_defenders: u8,
    pub min_midfielders: u8,
    pub min_forwards: u8,
}

impl Default for DraftFormation {
    fn default() -> Self {
        Self::classic_442()
    }
}

impl DraftFormation {
    /// 4-4-2 clásico.
    pub fn classic_442() -> Self {
        use Position::*;
        Self {
            slots: vec![Gk, Lb, Cb, Cb, Rb, Lmf, Cmf, Cmf, Rmf, Cf, Cf],
            min_goalkeepers: 1,
            min_defenders: 4,
            min_midfielders: 4,
            min_forwards: 2,
        }
    }

    /// 4-3-3.
    pub fn classic_433() -> Self {
        use Position::*;
        Self {
            slots: vec![Gk, Lb, Cb, Cb, Rb, Dmf, Cmf, Cmf, Lwf, Cf, Rwf],
            min_goalkeepers: 1,
            min_defenders: 4,
            min_midfielders: 3,
            min_forwards: 3,
        }
    }

    /// Arma la formación y deriva los mínimos de los puestos (un mínimo por
    /// puesto de cada línea, con al menos un arquero).
    pub fn from_slots(slots: impl IntoIterator<Item = Position>) -> Self {
        let slots: Vec<Position> = slots.into_iter().collect();
        let (goalkeepers, defenders, midfielders, forwards) = count_lines(&slots);
        Self {
            slots,
            min_goalkeepers: goalkeepers.max(1),
            min_defenders: defenders,
            min_midfielders: midfielders,
            min_forwards: forwards,
        }
    }

    /// Cantidad de puestos por línea: `(arqueros, defensores, medios, delanteros)`.
    pub fn line_counts(&self) -> (u8, u8, u8, u8) {
        count_lines(&self.slots)
    }

    /// Problemas de la formación (vacío si es válida).
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.slots.len() != DRAFT_SQUAD_SIZE {
            problems.push(format!(
                "la formación necesita {DRAFT_SQUAD_SIZE} puestos (tiene {})",
                self.slots.len()
            ));
        }
        let (goalkeepers, defenders, midfielders, forwards) = self.line_counts();
        if self.min_goalkeepers == 0 {
            problems.push("se necesita al menos un arquero".into());
        }
        if goalkeepers < self.min_goalkeepers {
            problems.push(format!(
                "faltan arqueros: {} puestos para un mínimo de {}",
                goalkeepers, self.min_goalkeepers
            ));
        }
        if defenders < self.min_defenders {
            problems.push(format!(
                "faltan defensores: {} puestos para un mínimo de {}",
                defenders, self.min_defenders
            ));
        }
        if midfielders < self.min_midfielders {
            problems.push(format!(
                "faltan medios: {} puestos para un mínimo de {}",
                midfielders, self.min_midfielders
            ));
        }
        if forwards < self.min_forwards {
            problems.push(format!(
                "faltan delanteros: {} puestos para un mínimo de {}",
                forwards, self.min_forwards
            ));
        }
        let minimum_total = self.min_goalkeepers as usize
            + self.min_defenders as usize
            + self.min_midfielders as usize
            + self.min_forwards as usize;
        if minimum_total > DRAFT_SQUAD_SIZE {
            problems.push(format!(
                "los mínimos suman {minimum_total} y el once tiene {DRAFT_SQUAD_SIZE}"
            ));
        }
        problems
    }

    pub fn is_valid(&self) -> bool {
        self.validate().is_empty()
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            (
                "slots".into(),
                Json::Arr(self.slots.iter().map(|p| position_to_json(*p)).collect()),
            ),
            (
                "min_goalkeepers".into(),
                Json::Num(self.min_goalkeepers as f64),
            ),
            ("min_defenders".into(), Json::Num(self.min_defenders as f64)),
            (
                "min_midfielders".into(),
                Json::Num(self.min_midfielders as f64),
            ),
            ("min_forwards".into(), Json::Num(self.min_forwards as f64)),
        ])
    }

    /// Lee una formación. Los campos faltantes se derivan de los puestos.
    pub fn from_json(j: &Json) -> Result<Self, String> {
        let slots: Vec<Position> = match j.get("slots") {
            Some(value) => json_array(value)?
                .iter()
                .map(position_from_json)
                .collect::<Result<_, _>>()?,
            None => Self::classic_442().slots,
        };
        let derived = Self::from_slots(slots.clone());
        Ok(Self {
            slots,
            min_goalkeepers: opt_u8(j, "min_goalkeepers")?.unwrap_or(derived.min_goalkeepers),
            min_defenders: opt_u8(j, "min_defenders")?.unwrap_or(derived.min_defenders),
            min_midfielders: opt_u8(j, "min_midfielders")?.unwrap_or(derived.min_midfielders),
            min_forwards: opt_u8(j, "min_forwards")?.unwrap_or(derived.min_forwards),
        })
    }
}

fn count_lines(slots: &[Position]) -> (u8, u8, u8, u8) {
    let mut counts = (0u8, 0u8, 0u8, 0u8);
    for position in slots {
        if position.is_goalkeeper() {
            counts.0 += 1;
        } else if position.is_defender() {
            counts.1 += 1;
        } else if position.is_midfielder() {
            counts.2 += 1;
        } else {
            counts.3 += 1;
        }
    }
    counts
}

// ---------------------------------------------------------------------------
// Especificación
// ---------------------------------------------------------------------------

/// Configuración completa de un draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftSpec {
    pub pool_filter: PoolFilter,
    /// Rondas serpentina. Cada ronda da un pick por lado.
    pub rounds: u8,
    /// Formación que debe completar cada equipo.
    pub formation: DraftFormation,
    /// `true` si el humano elige primero.
    pub human_first: bool,
    /// Semilla del barajado del pool. Misma semilla => mismo draft.
    pub seed: u64,
}

impl Default for DraftSpec {
    fn default() -> Self {
        Self {
            pool_filter: PoolFilter::default(),
            rounds: DEFAULT_DRAFT_ROUNDS,
            formation: DraftFormation::default(),
            human_first: true,
            seed: DEFAULT_DRAFT_SEED,
        }
    }
}

impl DraftSpec {
    /// Picks totales del draft (`rounds * 2`).
    pub fn total_picks(&self) -> usize {
        self.rounds as usize * 2
    }

    /// Jugadores por equipo que puede llegar a elegir: `rounds`, acotado por
    /// los puestos del once.
    pub fn picks_per_side(&self) -> usize {
        (self.rounds as usize).min(self.formation.slots.len())
    }

    /// Problemas de la especificación (vacío si es válida).
    pub fn validate(&self) -> Vec<String> {
        let mut problems = self.pool_filter.validate();
        if self.rounds == 0 {
            problems.push("el draft necesita al menos una ronda".into());
        }
        problems.extend(self.formation.validate());
        problems
    }

    pub fn is_valid(&self) -> bool {
        self.validate().is_empty()
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("pool_filter".into(), self.pool_filter.to_json()),
            ("rounds".into(), Json::Num(self.rounds as f64)),
            ("formation".into(), self.formation.to_json()),
            ("human_first".into(), Json::Bool(self.human_first)),
            ("seed".into(), seed_to_json(self.seed)),
        ])
    }

    /// Lee una especificación. Los campos faltantes usan [`DraftSpec::default`].
    pub fn from_json(j: &Json) -> Result<Self, String> {
        let defaults = Self::default();
        Ok(Self {
            pool_filter: match j.get("pool_filter") {
                Some(value) => PoolFilter::from_json(value)?,
                None => defaults.pool_filter,
            },
            rounds: opt_u8(j, "rounds")?.unwrap_or(defaults.rounds),
            formation: match j.get("formation") {
                Some(value) => DraftFormation::from_json(value)?,
                None => defaults.formation,
            },
            human_first: opt_bool(j, "human_first")?.unwrap_or(defaults.human_first),
            seed: match j.get("seed") {
                Some(value) => seed_from_json(value)?,
                None => defaults.seed,
            },
        })
    }
}

impl PoolFilter {
    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            (
                "competition".into(),
                self.competition
                    .map(|id| Json::Num(id.0 as f64))
                    .unwrap_or(Json::Null),
            ),
            ("min_level".into(), Json::Num(self.min_level as f64)),
            ("max_level".into(), Json::Num(self.max_level as f64)),
            ("budget".into(), Json::Num(self.budget as f64)),
        ])
    }

    /// Lee un filtro. Los campos faltantes usan [`PoolFilter::default`].
    pub fn from_json(j: &Json) -> Result<Self, String> {
        let defaults = Self::default();
        Ok(Self {
            competition: match j.get("competition") {
                Some(Json::Null) | None => None,
                Some(value) => Some(CompetitionId(json_u32(value)?)),
            },
            min_level: opt_u8(j, "min_level")?.unwrap_or(defaults.min_level),
            max_level: opt_u8(j, "max_level")?.unwrap_or(defaults.max_level),
            budget: opt_u32(j, "budget")?.unwrap_or(defaults.budget),
        })
    }
}

// ---------------------------------------------------------------------------
// Equipo y pick
// ---------------------------------------------------------------------------

/// Pick registrado en el draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftPick {
    /// Ronda (0-based).
    pub round: u8,
    /// Número de pick en el draft (0-based).
    pub number: u16,
    /// Lado que eligió.
    pub side: DraftSide,
    /// Jugador elegido.
    pub player: PlayerId,
    /// Puesto del once que ocupa.
    pub slot: u8,
}

impl DraftPick {
    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("round".into(), Json::Num(self.round as f64)),
            ("number".into(), Json::Num(self.number as f64)),
            ("side".into(), Json::Str(self.side.name().to_string())),
            ("player".into(), Json::Num(self.player.0 as f64)),
            ("slot".into(), Json::Num(self.slot as f64)),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            round: match j.get("round") {
                Some(value) => json_u8(value)?,
                None => 0,
            },
            number: match j.get("number") {
                Some(value) => json_u16(value)?,
                None => 0,
            },
            side: match j.get("side") {
                Some(value) => DraftSide::from_name(json_str(value)?)?,
                None => DraftSide::Human,
            },
            player: PlayerId(match j.get("player") {
                Some(value) => json_u32(value)?,
                None => return Err("falta 'player' en el pick".into()),
            }),
            slot: match j.get("slot") {
                Some(value) => json_u8(value)?,
                None => return Err("falta 'slot' en el pick".into()),
            },
        })
    }
}

/// Once en construcción de un lado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftTeam {
    pub side: DraftSide,
    /// Un puesto de la formación por índice; `None` = todavía vacío.
    pub slots: Vec<Option<PlayerId>>,
    /// Gasto acumulado contra el presupuesto.
    pub spent: u32,
}

impl DraftTeam {
    pub fn new(side: DraftSide, slots: usize) -> Self {
        Self {
            side,
            slots: vec![None; slots],
            spent: 0,
        }
    }

    /// Puestos ocupados.
    pub fn filled(&self) -> usize {
        self.slots.iter().filter(|slot| slot.is_some()).count()
    }

    /// ¿Están ocupados todos los puestos?
    pub fn is_complete(&self) -> bool {
        !self.slots.is_empty() && self.slots.iter().all(Option::is_some)
    }

    /// Jugadores elegidos, en orden de puesto.
    pub fn players(&self) -> Vec<PlayerId> {
        self.slots.iter().flatten().copied().collect()
    }

    pub fn contains(&self, player: PlayerId) -> bool {
        self.slots.contains(&Some(player))
    }

    /// Puesto que ocupa `player`, si está en el once.
    pub fn slot_of(&self, player: PlayerId) -> Option<usize> {
        self.slots.iter().position(|slot| *slot == Some(player))
    }
}

// ---------------------------------------------------------------------------
// Estado del draft
// ---------------------------------------------------------------------------

/// Estado completo de un draft en curso.
///
/// Se puede guardar y retomar en cualquier momento: [`DraftState::to_json`]
/// serializa especificación, pool, picks y el parte médico del torneo
/// posterior, y [`DraftState::from_json`] reconstruye los dos equipos
/// re-aplicando los picks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftState {
    pub spec: DraftSpec,
    /// Pool del draft, en el orden barajado por la semilla.
    pub pool: Vec<DraftPlayer>,
    pub human: DraftTeam,
    pub ai: DraftTeam,
    /// Picks en orden.
    pub picks: Vec<DraftPick>,
    /// Parte médico del torneo posterior del draft: lesiones en curso de los
    /// equipos sintéticos. Se guarda con el draft para que las bajas sigan
    /// aplicándose al reanudar.
    pub injuries: InjuryBook,
}

impl DraftState {
    /// Arranca un draft desde el mundo.
    ///
    /// Arma el pool con los jugadores que pasan [`PoolFilter`], sin duplicados,
    /// lo baraja con la semilla y deja los dos onces vacíos. Falla si la
    /// especificación es inválida, si la liga no existe o si el pool no alcanza
    /// para las rondas pedidas.
    pub fn start(world: &World, spec: DraftSpec) -> Result<Self, String> {
        let problems = spec.validate();
        if !problems.is_empty() {
            return Err(format!("draft inválido: {}", problems.join("; ")));
        }
        if let Some(id) = spec.pool_filter.competition {
            if world.competition(id).is_none() {
                return Err(format!("competición {id} inexistente"));
            }
        }

        let mut seen = BTreeSet::new();
        let mut pool: Vec<DraftPlayer> = world
            .players
            .values()
            .filter(|player| spec.pool_filter.matches(world, player))
            .filter(|player| seen.insert(player.id))
            .map(DraftPlayer::from_player)
            .collect();

        let required = spec.total_picks().min(2 * DRAFT_SQUAD_SIZE);
        if pool.len() < required {
            return Err(format!(
                "el pool tiene {} jugadores y el draft necesita al menos {required}",
                pool.len()
            ));
        }
        // Si el draft alcanza para llenar los onces, el pool tiene que poder
        // cubrir cada puesto en los dos equipos y entrar en el presupuesto.
        if spec.rounds as usize >= spec.formation.slots.len() {
            for position in &spec.formation.slots {
                let eligible = pool
                    .iter()
                    .filter(|player| player.can_play(*position))
                    .count();
                if eligible < 2 {
                    return Err(format!(
                        "el pool no alcanza para el puesto {}: hacen falta 2 jugadores elegibles y hay {eligible}",
                        position.short()
                    ));
                }
            }
            let empty = DraftTeam::new(DraftSide::Human, spec.formation.slots.len());
            let refs: Vec<&DraftPlayer> = pool.iter().collect();
            let budget = if spec.pool_filter.budget == 0 {
                u32::MAX
            } else {
                spec.pool_filter.budget
            };
            if !can_complete(&empty.slots, &refs, &spec.formation, budget) {
                return Err("el pool o el presupuesto no alcanzan para completar un once".into());
            }
        }

        let mut rng = Rng::new(spec.seed);
        rng.shuffle(&mut pool);

        let slots = spec.formation.slots.len();
        Ok(Self {
            spec,
            pool,
            human: DraftTeam::new(DraftSide::Human, slots),
            ai: DraftTeam::new(DraftSide::Ai, slots),
            picks: Vec::new(),
            injuries: InjuryBook::new(),
        })
    }

    /// Entrada del pool por id.
    pub fn player(&self, id: PlayerId) -> Option<&DraftPlayer> {
        self.pool.iter().find(|player| player.id == id)
    }

    /// ¿Sigue disponible? (está en el pool y nadie lo eligió).
    pub fn is_available(&self, id: PlayerId) -> bool {
        self.player(id).is_some() && !self.picks.iter().any(|pick| pick.player == id)
    }

    /// Jugadores que todavía se pueden elegir, en orden del pool.
    pub fn available_players(&self) -> Vec<&DraftPlayer> {
        self.pool
            .iter()
            .filter(|p| self.is_available(p.id))
            .collect()
    }

    pub fn picks_made(&self) -> usize {
        self.picks.len()
    }

    pub fn total_picks(&self) -> usize {
        self.spec.total_picks()
    }

    /// Lado que elige en el pick `index` (turno serpentina), si queda alguno.
    pub fn side_for_pick(&self, index: usize) -> Option<DraftSide> {
        if index >= self.spec.total_picks() {
            return None;
        }
        let first = if self.spec.human_first {
            DraftSide::Human
        } else {
            DraftSide::Ai
        };
        let round = index / 2;
        let order = if round.is_multiple_of(2) {
            [first, first.opposite()]
        } else {
            [first.opposite(), first]
        };
        Some(order[index % 2])
    }

    /// Lado al que le toca elegir, o `None` si el draft terminó.
    pub fn current_side(&self) -> Option<DraftSide> {
        if self.is_finished() {
            None
        } else {
            self.side_for_pick(self.picks.len())
        }
    }

    /// Ronda actual (0-based).
    pub fn current_round(&self) -> u8 {
        (self.picks.len() / 2) as u8
    }

    /// El draft terminó: se jugaron todas las rondas o ambos onces están llenos.
    pub fn is_finished(&self) -> bool {
        self.picks.len() >= self.spec.total_picks()
            || (self.human.is_complete() && self.ai.is_complete())
    }

    pub fn team(&self, side: DraftSide) -> &DraftTeam {
        match side {
            DraftSide::Human => &self.human,
            DraftSide::Ai => &self.ai,
        }
    }

    /// Onces del humano y de la IA, en ese orden.
    pub fn teams(&self) -> (&DraftTeam, &DraftTeam) {
        (&self.human, &self.ai)
    }

    /// Elige un jugador para el humano.
    ///
    /// Valida el turno, la disponibilidad, el presupuesto y que quepa en algún
    /// puesto libre. Devuelve el pick registrado.
    pub fn pick(&mut self, player: PlayerId) -> Result<DraftPick, String> {
        self.record_pick(DraftSide::Human, player)
    }

    /// Hace elegir a la IA.
    ///
    /// La elección es determinista: cubre el puesto más restringido con el
    /// mejor jugador disponible, sin dejar el once incompletable.
    pub fn ai_pick(&mut self) -> Result<DraftPick, String> {
        match self.current_side() {
            Some(DraftSide::Ai) => {}
            Some(side) => return Err(format!("es turno de {}", side.label())),
            None => return Err("el draft ya terminó".into()),
        }
        let player = self.ai_choice()?;
        self.record_pick(DraftSide::Ai, player)
    }

    fn record_pick(&mut self, side: DraftSide, player: PlayerId) -> Result<DraftPick, String> {
        match self.current_side() {
            Some(turn) if turn == side => {}
            Some(turn) => return Err(format!("es turno de {}", turn.label())),
            None => return Err("el draft ya terminó".into()),
        }
        if !self.is_available(player) {
            return Err("el jugador no está disponible (no existe o ya fue elegido)".into());
        }
        let entry = self
            .player(player)
            .expect("disponible implica que está en el pool")
            .clone();
        let formation = self.spec.formation.clone();
        let budget = self.spec.pool_filter.budget;
        let team = match side {
            DraftSide::Human => &mut self.human,
            DraftSide::Ai => &mut self.ai,
        };
        if budget > 0 && team.spent.saturating_add(entry.cost) > budget {
            return Err(format!(
                "la elección de {} supera el presupuesto: {} + {} > {}",
                entry.name, team.spent, entry.cost, budget
            ));
        }
        let slot = assign_slot(team, &entry, &formation).ok_or_else(|| {
            format!(
                "{} no encaja en ningún puesto libre de la formación",
                entry.name
            )
        })?;
        team.slots[slot] = Some(player);
        team.spent += entry.cost;

        let pick = DraftPick {
            round: (self.picks.len() / 2) as u8,
            number: self.picks.len() as u16,
            side,
            player,
            slot: slot as u8,
        };
        self.picks.push(pick);
        Ok(pick)
    }

    fn remaining_budget(&self, side: DraftSide) -> u32 {
        let budget = self.spec.pool_filter.budget;
        if budget == 0 {
            u32::MAX
        } else {
            budget.saturating_sub(self.team(side).spent)
        }
    }

    fn ai_choice(&self) -> Result<PlayerId, String> {
        let available = self.available_players();
        let budget = self.remaining_budget(DraftSide::Ai);
        choose_pick(&available, &self.ai.slots, &self.spec.formation, budget)
            .map(|(_, player)| player)
    }

    /// Problemas del once de `side` (vacío si es válido).
    ///
    /// Un once válido tiene los once puestos cubiertos por jugadores distintos y
    /// elegibles para su puesto, exactamente un arquero y no se pasa del
    /// presupuesto.
    pub fn validate_squad(&self, side: DraftSide) -> Vec<String> {
        let mut problems = Vec::new();
        let team = self.team(side);
        let formation = &self.spec.formation;
        if team.slots.len() != formation.slots.len() {
            problems.push(format!(
                "el once tiene {} puestos y la formación {}",
                team.slots.len(),
                formation.slots.len()
            ));
        }
        let mut seen = BTreeSet::new();
        let mut goalkeepers = 0u32;
        for (index, slot) in team.slots.iter().enumerate() {
            let Some(player) = slot else {
                let position = formation.slots.get(index).map(|p| p.short()).unwrap_or("?");
                problems.push(format!("falta cubrir el puesto {index} ({position})"));
                continue;
            };
            if !seen.insert(*player) {
                problems.push(format!("el jugador {player} está repetido en el once"));
            }
            let Some(entry) = self.player(*player) else {
                problems.push(format!("el jugador {player} no está en el pool"));
                continue;
            };
            match formation.slots.get(index) {
                Some(position) if entry.can_play(*position) => {}
                Some(position) => problems.push(format!(
                    "{} no puede jugar de {}",
                    entry.name,
                    position.short()
                )),
                None => problems.push(format!("el puesto {index} no existe en la formación")),
            }
            if entry.primary.is_goalkeeper() {
                goalkeepers += 1;
            }
            let other = match side {
                DraftSide::Human => &self.ai,
                DraftSide::Ai => &self.human,
            };
            if other.contains(*player) {
                problems.push(format!("el jugador {player} está en los dos equipos"));
            }
        }
        if goalkeepers != 1 {
            problems.push(format!(
                "el once necesita exactamente un arquero (tiene {goalkeepers})"
            ));
        }
        let budget = self.spec.pool_filter.budget;
        if budget > 0 && team.spent > budget {
            problems.push(format!(
                "el once gastó {} y el presupuesto es {budget}",
                team.spent
            ));
        }
        problems
    }

    /// ¿Son válidos los dos onces?
    pub fn squads_are_valid(&self) -> bool {
        DraftSide::ALL
            .iter()
            .all(|side| self.validate_squad(*side).is_empty())
    }

    /// Arma la final única contra un equipo ideal generado con los mejores
    /// jugadores que quedaron en el pool.
    pub fn build_final(&self) -> Result<DraftTournament, String> {
        self.build_postseason(DraftTournamentFormat::Final)
    }

    /// Arma un mini torneo eliminatorio de 4 u 8 equipos.
    ///
    /// Participan el equipo humano, el de la IA y equipos ideales generados con
    /// lo que quedó del pool. La siembra va por fuerza (suma de medias).
    pub fn build_tournament(&self, teams: u8) -> Result<DraftTournament, String> {
        if teams != 4 && teams != 8 {
            return Err("el mini torneo es de 4 u 8 equipos".into());
        }
        self.build_postseason(DraftTournamentFormat::Mini { teams })
    }

    fn build_postseason(&self, format: DraftTournamentFormat) -> Result<DraftTournament, String> {
        if !self.is_finished() {
            return Err("el draft todavía no terminó".into());
        }
        for side in DraftSide::ALL {
            let problems = self.validate_squad(side);
            if !problems.is_empty() {
                return Err(format!(
                    "el once de {} no es válido: {}",
                    side.label(),
                    problems.join("; ")
                ));
            }
        }

        let count = format.team_count() as usize;
        let mut participants = Vec::with_capacity(count);
        participants.push(self.participant(
            0,
            DraftParticipantRole::Human,
            "Tu equipo".into(),
            self.human.players(),
        ));
        // La final única es contra un ideal; el mini torneo suma también a la IA.
        if format != DraftTournamentFormat::Final {
            participants.push(self.participant(
                1,
                DraftParticipantRole::Ai,
                "Equipo IA".into(),
                self.ai.players(),
            ));
        }

        let mut remaining = self.available_players();
        while participants.len() < count {
            let index = participants.len();
            let players = best_xi(&remaining, &self.spec.formation).map_err(|error| {
                format!("no alcanza el pool para el equipo ideal {}: {error}", index)
            })?;
            let chosen: BTreeSet<PlayerId> = players.iter().copied().collect();
            remaining.retain(|player| !chosen.contains(&player.id));
            participants.push(self.participant(
                index,
                DraftParticipantRole::Ideal,
                format!("Equipo ideal {index}"),
                players,
            ));
        }

        // Siembra por fuerza; a igual fuerza desempata el id sintético.
        let mut seeded: Vec<&DraftParticipant> = participants.iter().collect();
        seeded.sort_by(|a, b| {
            b.strength
                .cmp(&a.strength)
                .then_with(|| a.team.cmp(&b.team))
        });
        let seeded_ids: Vec<TeamId> = seeded.iter().map(|p| p.team).collect();
        let bracket = KnockoutBracket::new(&seeded_ids, 1, false, count >= 4)
            .map_err(|error| format!("no se pudo armar la llave: {error}"))?;

        Ok(DraftTournament {
            format,
            participants,
            bracket,
        })
    }

    fn participant(
        &self,
        index: usize,
        role: DraftParticipantRole,
        name: String,
        players: Vec<PlayerId>,
    ) -> DraftParticipant {
        let strength = players
            .iter()
            .filter_map(|id| self.player(*id))
            .map(|player| player.overall as u32)
            .sum();
        DraftParticipant {
            team: TeamId(TOURNAMENT_TEAM_BASE + index as u32),
            role,
            name,
            players,
            strength,
        }
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("version".into(), Json::Num(1.0)),
            ("spec".into(), self.spec.to_json()),
            (
                "pool".into(),
                Json::Arr(self.pool.iter().map(DraftPlayer::to_json).collect()),
            ),
            (
                "picks".into(),
                Json::Arr(self.picks.iter().map(DraftPick::to_json).collect()),
            ),
            ("injuries".into(), self.injuries.to_json()),
        ])
    }

    /// Recupera un draft guardado y lo deja listo para seguir.
    ///
    /// Re-aplica los picks validando turno, disponibilidad, presupuesto y
    /// puesto: un guardado corrupto o manipulado devuelve error en vez de un
    /// estado inconsistente.
    pub fn from_json(j: &Json) -> Result<Self, String> {
        if let Some(version) = j.get("version") {
            let version = json_u32(version)?;
            if version != 1 {
                return Err(format!("versión de draft desconocida: {version}"));
            }
        }
        let spec = DraftSpec::from_json(j.get("spec").ok_or("falta 'spec' en el draft guardado")?)?;
        let problems = spec.validate();
        if !problems.is_empty() {
            return Err(format!("draft guardado inválido: {}", problems.join("; ")));
        }
        let pool: Vec<DraftPlayer> =
            json_array(j.get("pool").ok_or("falta 'pool' en el draft guardado")?)?
                .iter()
                .map(DraftPlayer::from_json)
                .collect::<Result<_, _>>()?;
        let mut ids = BTreeSet::new();
        for player in &pool {
            if !ids.insert(player.id) {
                return Err(format!("jugador repetido en el pool: {}", player.id));
            }
        }
        let picks: Vec<DraftPick> = match j.get("picks") {
            Some(value) => json_array(value)?
                .iter()
                .map(DraftPick::from_json)
                .collect::<Result<_, _>>()?,
            None => Vec::new(),
        };

        let slots = spec.formation.slots.len();
        let mut state = Self {
            spec,
            pool,
            human: DraftTeam::new(DraftSide::Human, slots),
            ai: DraftTeam::new(DraftSide::Ai, slots),
            picks: Vec::new(),
            // Guardados viejos sin parte médico: libro vacío.
            injuries: match j.get("injuries") {
                Some(value) => InjuryBook::from_json(value)?,
                None => InjuryBook::new(),
            },
        };
        for pick in picks {
            state.replay_pick(pick)?;
        }
        Ok(state)
    }

    fn replay_pick(&mut self, pick: DraftPick) -> Result<(), String> {
        if pick.number as usize != self.picks.len() {
            return Err(format!(
                "pick fuera de orden: se esperaba {} y llegó {}",
                self.picks.len(),
                pick.number
            ));
        }
        if pick.round as usize != self.picks.len() / 2 {
            return Err(format!("pick {} con ronda incoherente", pick.number));
        }
        let side = self
            .current_side()
            .ok_or("el draft guardado tiene picks de más")?;
        if side != pick.side {
            return Err(format!(
                "pick {} es de {} pero el turno era de {}",
                pick.number,
                pick.side.name(),
                side.name()
            ));
        }
        if !self.is_available(pick.player) {
            return Err(format!(
                "pick {} elige un jugador no disponible: {}",
                pick.number, pick.player
            ));
        }
        let entry = self
            .player(pick.player)
            .expect("disponible implica que está en el pool")
            .clone();
        let formation = self.spec.formation.clone();
        let budget = self.spec.pool_filter.budget;
        let team = match side {
            DraftSide::Human => &mut self.human,
            DraftSide::Ai => &mut self.ai,
        };
        if budget > 0 && team.spent.saturating_add(entry.cost) > budget {
            return Err(format!("pick {} supera el presupuesto", pick.number));
        }
        let slot = pick.slot as usize;
        let position = formation
            .slots
            .get(slot)
            .copied()
            .ok_or_else(|| format!("pick {} con puesto inexistente", pick.number))?;
        if team.slots[slot].is_some() {
            return Err(format!("pick {} repite el puesto {slot}", pick.number));
        }
        if !entry.can_play(position) {
            return Err(format!(
                "pick {}: {} no puede jugar de {}",
                pick.number,
                entry.name,
                position.short()
            ));
        }
        team.slots[slot] = Some(pick.player);
        team.spent += entry.cost;
        self.picks.push(pick);
        Ok(())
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

/// Atajo de [`DraftState::start`].
pub fn start(world: &World, spec: DraftSpec) -> Result<DraftState, String> {
    DraftState::start(world, spec)
}

// ---------------------------------------------------------------------------
// Elección de jugador
// ---------------------------------------------------------------------------

/// Puesto libre donde `player` encaja mejor: primero el de su puesto principal,
/// después uno de la misma línea y al final cualquier puesto secundario.
fn assign_slot(
    team: &DraftTeam,
    player: &DraftPlayer,
    formation: &DraftFormation,
) -> Option<usize> {
    let mut candidates: Vec<(u8, usize)> = Vec::new();
    for (index, slot) in team.slots.iter().enumerate() {
        if slot.is_some() {
            continue;
        }
        let Some(position) = formation.slots.get(index).copied() else {
            continue;
        };
        if !player.can_play(position) {
            continue;
        }
        let priority = if player.primary == position {
            0
        } else if player.primary.line() == position.line() {
            1
        } else {
            2
        };
        candidates.push((priority, index));
    }
    candidates.sort_unstable();
    candidates.first().map(|(_, index)| *index)
}

/// Puntaje de un jugador para un puesto: su media, con penalización si juega
/// fuera de su puesto principal.
fn slot_score(player: &DraftPlayer, position: Position) -> i32 {
    let base = player.overall as i32;
    if player.primary == position {
        base
    } else if player.primary.line() == position.line() {
        base - 3
    } else {
        base - 8
    }
}

/// Elige el próximo jugador de un once: cubre el puesto más restringido con el
/// mejor candidato que no deje el once incompletable.
fn choose_pick(
    pool: &[&DraftPlayer],
    slots: &[Option<PlayerId>],
    formation: &DraftFormation,
    budget: u32,
) -> Result<(usize, PlayerId), String> {
    let mut options: Vec<(usize, Vec<&DraftPlayer>)> = Vec::new();
    for (index, slot) in slots.iter().enumerate() {
        if slot.is_some() {
            continue;
        }
        let position = formation
            .slots
            .get(index)
            .copied()
            .ok_or("la formación no cubre los puestos del equipo")?;
        let mut candidates: Vec<&DraftPlayer> = pool
            .iter()
            .copied()
            .filter(|player| player.can_play(position) && player.cost <= budget)
            .collect();
        if candidates.is_empty() {
            return Err(format!(
                "no hay jugadores disponibles para el puesto {}",
                position.short()
            ));
        }
        // Orden estable: a igual puntaje se respeta el orden del pool (barajado
        // por la semilla), así la elección es reproducible.
        candidates.sort_by(|a, b| {
            slot_score(b, position)
                .cmp(&slot_score(a, position))
                .then_with(|| b.overall.cmp(&a.overall))
        });
        options.push((index, candidates));
    }
    if options.is_empty() {
        return Err("el once ya está completo".into());
    }
    options.sort_by_key(|(index, candidates)| (candidates.len(), *index));

    for (slot, candidates) in &options {
        for candidate in candidates {
            let mut trial = slots.to_vec();
            trial[*slot] = Some(candidate.id);
            let rest: Vec<&DraftPlayer> = pool
                .iter()
                .copied()
                .filter(|player| player.id != candidate.id)
                .collect();
            let remaining_budget = budget.saturating_sub(candidate.cost);
            if can_complete(&trial, &rest, formation, remaining_budget) {
                return Ok((*slot, candidate.id));
            }
        }
    }
    Err("ninguna elección permite completar el once".into())
}

/// ¿Se pueden llenar los puestos vacíos de `slots` con `pool`?
///
/// Comprueba que exista un emparejamiento puesto-jugador y que el costo mínimo
/// de completarlo (asignación exacta, ver [`min_assignment_cost`]) entre en el
/// presupuesto restante.
fn can_complete(
    slots: &[Option<PlayerId>],
    pool: &[&DraftPlayer],
    formation: &DraftFormation,
    budget: u32,
) -> bool {
    let empty: Vec<usize> = slots
        .iter()
        .enumerate()
        .filter_map(|(index, slot)| if slot.is_none() { Some(index) } else { None })
        .collect();
    if empty.is_empty() {
        return true;
    }
    min_assignment_cost(&empty, pool, formation).is_some_and(|cost| cost <= budget)
}

/// Costo mínimo de asignar un jugador distinto a cada puesto de `empty` con el
/// algoritmo húngaro (filas = puestos, columnas = jugadores). `None` si no hay
/// asignación completa.
fn min_assignment_cost(
    empty: &[usize],
    pool: &[&DraftPlayer],
    formation: &DraftFormation,
) -> Option<u32> {
    let rows = empty.len();
    let columns = pool.len();
    if rows > columns {
        return None;
    }
    const INF: i64 = 1_000_000;
    // Matriz de costos: filas 0..rows, columnas 0..columns.
    let cost = |row: usize, column: usize| -> i64 {
        let position = formation.slots[empty[row]];
        if pool[column].can_play(position) {
            pool[column].cost as i64
        } else {
            INF
        }
    };

    // Húngaro rectangular (n <= m), 1-indexado como en la implementación
    // clásica de e-maxx: p[j] = fila asignada a la columna j.
    let mut u = vec![0i64; rows + 1];
    let mut v = vec![0i64; columns + 1];
    let mut p = vec![0usize; columns + 1];
    let mut way = vec![0usize; columns + 1];

    for row in 1..=rows {
        p[0] = row;
        let mut column0 = 0usize;
        let mut minv = vec![INF; columns + 1];
        let mut used = vec![false; columns + 1];
        loop {
            used[column0] = true;
            let row0 = p[column0];
            let mut delta = INF;
            let mut column1 = 0usize;
            for column in 1..=columns {
                if used[column] {
                    continue;
                }
                let current = cost(row0 - 1, column - 1) - u[row0] - v[column];
                if current < minv[column] {
                    minv[column] = current;
                    way[column] = column0;
                }
                if minv[column] < delta {
                    delta = minv[column];
                    column1 = column;
                }
            }
            if delta >= INF {
                return None;
            }
            for column in 0..=columns {
                if used[column] {
                    u[p[column]] += delta;
                    v[column] -= delta;
                } else {
                    minv[column] -= delta;
                }
            }
            column0 = column1;
            if p[column0] == 0 {
                break;
            }
        }
        loop {
            let column1 = way[column0];
            p[column0] = p[column1];
            column0 = column1;
            if column0 == 0 {
                break;
            }
        }
    }

    // v[0] acumula el costo (negativo) de la asignación.
    let total = -v[0];
    if total >= INF {
        None
    } else {
        Some(total as u32)
    }
}

/// Mejor once posible con `players` para `formation`, en orden de puesto.
fn best_xi(players: &[&DraftPlayer], formation: &DraftFormation) -> Result<Vec<PlayerId>, String> {
    let mut slots: Vec<Option<PlayerId>> = vec![None; formation.slots.len()];
    let mut pool: Vec<&DraftPlayer> = players.to_vec();
    for _ in 0..slots.len() {
        let (slot, player) = choose_pick(&pool, &slots, formation, u32::MAX)?;
        slots[slot] = Some(player);
        pool.retain(|candidate| candidate.id != player);
    }
    Ok(slots.into_iter().flatten().collect())
}

// ---------------------------------------------------------------------------
// Torneo posterior
// ---------------------------------------------------------------------------

/// Formato del torneo que se juega después del draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftTournamentFormat {
    /// Final única.
    Final,
    /// Mini torneo eliminatorio.
    Mini { teams: u8 },
}

impl DraftTournamentFormat {
    /// Equipos que participan.
    pub fn team_count(self) -> u8 {
        match self {
            DraftTournamentFormat::Final => 2,
            DraftTournamentFormat::Mini { teams } => teams,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            DraftTournamentFormat::Final => "Final",
            DraftTournamentFormat::Mini { .. } => "Mini",
        }
    }

    pub fn label(self) -> String {
        match self {
            DraftTournamentFormat::Final => "Final única".into(),
            DraftTournamentFormat::Mini { teams } => format!("Mini torneo de {teams} equipos"),
        }
    }
}

/// Origen de un participante del torneo posterior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DraftParticipantRole {
    /// Once armado por el humano.
    Human,
    /// Once armado por la IA.
    Ai,
    /// Once generado con lo que quedó del pool.
    Ideal,
}

impl DraftParticipantRole {
    pub fn name(self) -> &'static str {
        match self {
            DraftParticipantRole::Human => "Human",
            DraftParticipantRole::Ai => "Ai",
            DraftParticipantRole::Ideal => "Ideal",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DraftParticipantRole::Human => "Humano",
            DraftParticipantRole::Ai => "IA",
            DraftParticipantRole::Ideal => "Ideal",
        }
    }
}

/// Un equipo del torneo posterior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftParticipant {
    /// Id sintético para la llave (no existe en el mundo).
    pub team: TeamId,
    pub role: DraftParticipantRole,
    pub name: String,
    /// Once titular, en orden de puesto.
    pub players: Vec<PlayerId>,
    /// Suma de las medias del once.
    pub strength: u32,
}

/// Torneo armado después del draft con el [`KnockoutBracket`] existente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftTournament {
    pub format: DraftTournamentFormat,
    pub participants: Vec<DraftParticipant>,
    pub bracket: KnockoutBracket,
}

impl DraftTournament {
    pub fn participant(&self, team: TeamId) -> Option<&DraftParticipant> {
        self.participants.iter().find(|p| p.team == team)
    }

    /// Participante del humano.
    pub fn human(&self) -> Option<&DraftParticipant> {
        self.participants
            .iter()
            .find(|p| p.role == DraftParticipantRole::Human)
    }

    /// Participante de la IA.
    pub fn ai(&self) -> Option<&DraftParticipant> {
        self.participants
            .iter()
            .find(|p| p.role == DraftParticipantRole::Ai)
    }
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

fn position_to_json(position: Position) -> Json {
    // Los nombres coinciden con los del JSON de rb-data (`impl_json_enum`).
    Json::Str(format!("{position:?}"))
}

fn position_from_json(j: &Json) -> Result<Position, String> {
    let name = json_str(j)?;
    Position::ALL
        .iter()
        .copied()
        .find(|position| format!("{position:?}") == name)
        .ok_or_else(|| format!("puesto desconocido '{name}'"))
}

fn seed_to_json(seed: u64) -> Json {
    // String decimal para no perder los 64 bits (un f64 solo llega a 2^53).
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

fn opt_num(j: &Json, key: &str) -> Result<Option<f64>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .map(Some)
            .ok_or_else(|| format!("'{key}' debe ser un número")),
    }
}

fn opt_u8(j: &Json, key: &str) -> Result<Option<u8>, String> {
    match opt_num(j, key)? {
        None => Ok(None),
        Some(value) => Ok(Some(number_to_u8(value)?)),
    }
}

fn opt_u32(j: &Json, key: &str) -> Result<Option<u32>, String> {
    match opt_num(j, key)? {
        None => Ok(None),
        Some(value) => Ok(Some(number_to_u32(value)?)),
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

fn json_str(j: &Json) -> Result<&str, String> {
    j.as_str().ok_or_else(|| "se esperaba string".to_string())
}

fn json_array(j: &Json) -> Result<&[Json], String> {
    j.as_arr()
        .ok_or_else(|| "se esperaba un array JSON".to_string())
}

fn json_number(j: &Json) -> Result<f64, String> {
    j.as_f64()
        .ok_or_else(|| "se esperaba un número".to_string())
}

fn number_to_u8(value: f64) -> Result<u8, String> {
    let number = number_to_u32(value)?;
    u8::try_from(number).map_err(|_| format!("{number} no entra en un u8"))
}

fn number_to_u32(value: f64) -> Result<u32, String> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > u32::MAX as f64 {
        return Err(format!("número inválido '{value}'"));
    }
    Ok(value as u32)
}

fn json_u8(j: &Json) -> Result<u8, String> {
    number_to_u8(json_number(j)?)
}

fn json_u16(j: &Json) -> Result<u16, String> {
    let number = number_to_u32(json_number(j)?)?;
    u16::try_from(number).map_err(|_| format!("{number} no entra en un u16"))
}

fn json_u32(j: &Json) -> Result<u32, String> {
    number_to_u32(json_number(j)?)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{Attributes, CompetitionKind, Foot, Player};

    // --- helpers ---------------------------------------------------------

    fn same_line(a: Position, b: Position) -> bool {
        if a.is_goalkeeper() {
            b.is_goalkeeper()
        } else if a.is_defender() {
            b.is_defender()
        } else if a.is_midfielder() {
            b.is_midfielder()
        } else {
            b.is_forward()
        }
    }

    /// Jugador con todos los atributos en `level` y secundarias de su línea:
    /// la media ponderada en cualquier puesto de la línea da exactamente
    /// `level`.
    fn make_player(team: TeamId, index: usize, position: Position, level: u8) -> Player {
        let mut attributes = Attributes::default();
        attributes.adjust(level as i32 - 60);
        Player {
            id: PlayerId(0),
            name: format!("Jugador {index}"),
            shirt_name: format!("J{index}"),
            number: (index % 99 + 1) as u8,
            position,
            secondary_positions: Position::ALL
                .iter()
                .copied()
                .filter(|other| *other != position && same_line(position, *other))
                .collect(),
            age: 25,
            nationality: "Test".into(),
            foot: Foot::Right,
            height_cm: 180,
            weight_kg: 75,
            attributes,
            team: Some(team),
            condition: 100,
            form: 0,
        }
    }

    /// Mundo de 8 equipos con 14 jugadores cada uno (112 jugadores) en una liga.
    fn draft_world() -> World {
        let mut world = World::empty();
        let league = world.upsert_competition("Liga Draft", |competition| {
            competition.kind = CompetitionKind::League;
        });
        let positions = [
            Position::Gk,
            Position::Gk,
            Position::Cb,
            Position::Lb,
            Position::Rb,
            Position::Cmf,
            Position::Dmf,
            Position::Amf,
            Position::Lmf,
            Position::Cf,
            Position::Ss,
            Position::Lwf,
            Position::Rwf,
            Position::Cb,
        ];
        for team_index in 0..8usize {
            let team = world.create_team(format!("Draft {}", team_index + 1));
            world.add_team_to_competition(league, team).unwrap();
            for (index, position) in positions.iter().enumerate() {
                let level = 55 + ((team_index * 5 + index * 3) % 40) as u8;
                world.add_player(make_player(
                    team,
                    team_index * positions.len() + index,
                    *position,
                    level,
                ));
            }
        }
        world
    }

    fn draft_spec() -> DraftSpec {
        DraftSpec {
            seed: 2017,
            ..Default::default()
        }
    }

    fn pool_player(id: u32, position: Position, cost: u32) -> DraftPlayer {
        DraftPlayer {
            id: PlayerId(id),
            name: format!("P{id}"),
            team: None,
            overall: cost as u8,
            primary: position,
            positions: vec![position],
            cost,
        }
    }

    /// Elección determinista del humano: el que mejor (o peor) encaja en algún
    /// puesto libre, desempatando por id.
    fn human_choice(state: &DraftState, best: bool) -> PlayerId {
        let fits = |player: &DraftPlayer| {
            state.human.slots.iter().enumerate().any(|(index, slot)| {
                slot.is_none() && player.can_play(state.spec.formation.slots[index])
            })
        };
        let candidates: Vec<&DraftPlayer> = state
            .available_players()
            .into_iter()
            .filter(|player| fits(player))
            .collect();
        if best {
            candidates
                .into_iter()
                .max_by_key(|player| (player.overall, player.id))
                .expect("siempre queda alguien para el humano")
                .id
        } else {
            candidates
                .into_iter()
                .min_by_key(|player| (player.overall, player.id))
                .expect("siempre queda alguien para el humano")
                .id
        }
    }

    fn play_full_draft(state: &mut DraftState, human_best: bool) {
        let mut guard = 0;
        while !state.is_finished() {
            guard += 1;
            assert!(guard < 100, "el draft no avanza");
            match state
                .current_side()
                .expect("turno en un draft sin terminar")
            {
                DraftSide::Human => {
                    let player = human_choice(state, human_best);
                    state.pick(player).unwrap();
                }
                DraftSide::Ai => {
                    state.ai_pick().unwrap();
                }
            }
        }
    }

    // --- especificación y formación -------------------------------------

    #[test]
    fn formation_and_spec_validation() {
        assert!(DraftFormation::classic_442().is_valid());
        assert!(DraftFormation::classic_433().is_valid());
        assert_eq!(DraftFormation::classic_442().line_counts(), (1, 4, 4, 2));
        assert_eq!(DraftFormation::classic_433().line_counts(), (1, 4, 3, 3));

        let short = DraftFormation {
            slots: vec![Position::Gk; 10],
            ..DraftFormation::classic_442()
        };
        assert!(!short.is_valid(), "una formación necesita once puestos");

        let without_goalkeeper = DraftFormation::from_slots([Position::Cb; 11]);
        assert!(!without_goalkeeper.is_valid(), "falta el arquero");

        let mut spec = draft_spec();
        assert!(spec.is_valid());
        spec.rounds = 0;
        assert!(!spec.is_valid());
        spec.rounds = 11;
        spec.pool_filter.min_level = 90;
        spec.pool_filter.max_level = 10;
        assert!(!spec.is_valid());
        assert!(DraftState::start(&draft_world(), spec).is_err());
    }

    #[test]
    fn json_defaults_fill_missing_fields() {
        let spec = DraftSpec::from_json(&Json::obj()).unwrap();
        assert_eq!(spec, DraftSpec::default());
        assert_eq!(spec.rounds, DEFAULT_DRAFT_ROUNDS);
        assert_eq!(spec.seed, DEFAULT_DRAFT_SEED);

        let formation = DraftFormation::from_json(&Json::obj()).unwrap();
        assert_eq!(formation, DraftFormation::classic_442());
    }

    #[test]
    fn assignment_solver_is_exact() {
        let formation = DraftFormation::from_slots([Position::Cf, Position::Cmf]);
        // p1 puede jugar de Cf y de Cmf; p2 solo de Cf.
        let mut p1 = pool_player(1, Position::Cf, 10);
        p1.positions.push(Position::Cmf);
        let p2 = pool_player(2, Position::Cf, 20);
        let pool = [&p1, &p2];
        let empty = [0usize, 1];
        // Una asignación golosa barata se quedaría sin jugador para el segundo
        // puesto; el óptimo es p2 de Cf (20) + p1 de Cmf (10).
        assert_eq!(min_assignment_cost(&empty, &pool, &formation), Some(30));

        // Sin jugador elegible para el puesto de medio no hay asignación.
        let formation = DraftFormation::from_slots([Position::Cmf, Position::Cmf]);
        assert_eq!(min_assignment_cost(&empty, &pool, &formation), None);
        // Menos columnas que filas tampoco.
        let formation = DraftFormation::from_slots([Position::Cf, Position::Cf, Position::Cf]);
        let empty = [0usize, 1, 2];
        assert_eq!(min_assignment_cost(&empty, &pool, &formation), None);
    }

    // --- armado del pool -------------------------------------------------

    #[test]
    fn start_builds_unique_filtered_pool() {
        let world = draft_world();
        let state = DraftState::start(&world, draft_spec()).unwrap();
        let ids: Vec<PlayerId> = state.pool.iter().map(|player| player.id).collect();
        let unique: BTreeSet<PlayerId> = ids.iter().copied().collect();
        assert_eq!(ids.len(), unique.len(), "el pool no tiene duplicados");
        assert_eq!(ids.len(), world.players.len());
        assert_eq!(state.available_players().len(), state.pool.len());
        assert!(state.picks.is_empty());
        assert_eq!(state.current_side(), Some(DraftSide::Human));

        // Filtro por liga y nivel.
        let league = world.competitions.keys().next().copied().unwrap();
        let spec = DraftSpec {
            pool_filter: PoolFilter {
                competition: Some(league),
                min_level: 70,
                max_level: 85,
                budget: 0,
            },
            ..draft_spec()
        };
        let state = DraftState::start(&world, spec).unwrap();
        assert!(!state.pool.is_empty());
        assert!(state.pool.len() < world.players.len());
        for player in &state.pool {
            assert!((70..=85).contains(&player.overall), "{}", player.overall);
            let team = player.team.unwrap();
            assert!(world.competition(league).unwrap().teams.contains(&team));
        }

        // Una liga inexistente se rechaza.
        let spec = DraftSpec {
            pool_filter: PoolFilter {
                competition: Some(CompetitionId(9999)),
                ..Default::default()
            },
            ..draft_spec()
        };
        assert!(DraftState::start(&world, spec).is_err());
    }

    #[test]
    fn short_draft_only_needs_its_rounds() {
        let mut world = World::empty();
        let team = world.create_team("Corto");
        for (index, position) in [Position::Gk, Position::Cf, Position::Cmf]
            .into_iter()
            .enumerate()
        {
            world.add_player(make_player(team, index, position, 60 + index as u8));
        }
        let state = DraftState::start(
            &world,
            DraftSpec {
                rounds: 1,
                ..draft_spec()
            },
        )
        .unwrap();
        assert_eq!(state.pool.len(), 3);
        assert_eq!(state.side_for_pick(0), Some(DraftSide::Human));
        assert_eq!(state.side_for_pick(1), Some(DraftSide::Ai));
        assert_eq!(state.side_for_pick(2), None);
    }

    // --- turnos ----------------------------------------------------------

    #[test]
    fn turn_order_is_snake() {
        let world = draft_world();
        let spec = DraftSpec {
            rounds: 2,
            ..draft_spec()
        };
        let state = DraftState::start(&world, spec).unwrap();
        let sides: Vec<DraftSide> = (0..4)
            .filter_map(|index| state.side_for_pick(index))
            .collect();
        assert_eq!(
            sides,
            vec![
                DraftSide::Human,
                DraftSide::Ai,
                DraftSide::Ai,
                DraftSide::Human
            ]
        );
        assert_eq!(state.side_for_pick(4), None);

        let spec = DraftSpec {
            rounds: 2,
            human_first: false,
            ..draft_spec()
        };
        let state = DraftState::start(&world, spec).unwrap();
        let sides: Vec<DraftSide> = (0..4)
            .filter_map(|index| state.side_for_pick(index))
            .collect();
        assert_eq!(
            sides,
            vec![
                DraftSide::Ai,
                DraftSide::Human,
                DraftSide::Human,
                DraftSide::Ai
            ]
        );
    }

    #[test]
    fn picks_validate_turn_and_availability() {
        let world = draft_world();
        let mut state = DraftState::start(&world, draft_spec()).unwrap();
        let first = state.available_players()[0].id;

        assert!(state.ai_pick().is_err(), "es turno del humano");
        let pick = state.pick(first).unwrap();
        assert_eq!(pick.number, 0);
        assert_eq!(pick.side, DraftSide::Human);
        assert!(!state.is_available(first));
        assert!(state.pick(first).is_err(), "no se puede repetir");
        assert!(state.pick(PlayerId(999_999)).is_err(), "no existe");
        assert!(
            state.pick(state.available_players()[0].id).is_err(),
            "ahora elige la IA"
        );
        let ai_pick = state.ai_pick().unwrap();
        assert_eq!(ai_pick.number, 1);
        assert_eq!(ai_pick.side, DraftSide::Ai);
    }

    #[test]
    fn pick_rejects_player_without_a_slot() {
        let world = draft_world();
        let formation = DraftFormation {
            slots: [vec![Position::Gk], vec![Position::Cb; 10]].concat(),
            min_goalkeepers: 1,
            min_defenders: 10,
            min_midfielders: 0,
            min_forwards: 0,
        };
        assert!(formation.is_valid());
        let mut state = DraftState::start(
            &world,
            DraftSpec {
                formation,
                ..draft_spec()
            },
        )
        .unwrap();

        let forward = state
            .available_players()
            .into_iter()
            .find(|player| player.primary.is_forward())
            .unwrap()
            .id;
        assert!(state.pick(forward).is_err(), "no hay puesto de delantero");

        let defender = state
            .available_players()
            .into_iter()
            .find(|player| player.primary.is_defender())
            .unwrap()
            .id;
        assert!(state.pick(defender).is_ok());
    }

    // --- draft completo --------------------------------------------------

    #[test]
    fn full_draft_has_no_duplicates_and_valid_xi() {
        let world = draft_world();
        let mut state = DraftState::start(&world, draft_spec()).unwrap();
        play_full_draft(&mut state, false);

        assert!(state.is_finished());
        assert_eq!(state.picks.len(), 22);
        let picked: BTreeSet<PlayerId> = state.picks.iter().map(|pick| pick.player).collect();
        assert_eq!(
            picked.len(),
            state.picks.len(),
            "nadie fue elegido dos veces"
        );

        let (human, ai) = state.teams();
        assert_eq!(human.players().len(), 11);
        assert_eq!(ai.players().len(), 11);
        assert!(
            state.validate_squad(DraftSide::Human).is_empty(),
            "{:?}",
            state.validate_squad(DraftSide::Human)
        );
        assert!(
            state.validate_squad(DraftSide::Ai).is_empty(),
            "{:?}",
            state.validate_squad(DraftSide::Ai)
        );
        assert!(state.squads_are_valid());

        for side in DraftSide::ALL {
            let goalkeepers = state
                .team(side)
                .players()
                .iter()
                .filter(|id| state.player(**id).unwrap().primary.is_goalkeeper())
                .count();
            assert_eq!(goalkeepers, 1, "un arquero por once ({})", side.name());
        }
    }

    #[test]
    fn ai_completes_valid_xi_even_if_human_takes_stars() {
        let world = draft_world();
        let mut state = DraftState::start(&world, draft_spec()).unwrap();
        play_full_draft(&mut state, true);
        assert!(state.is_finished());
        assert!(
            state.validate_squad(DraftSide::Ai).is_empty(),
            "{:?}",
            state.validate_squad(DraftSide::Ai)
        );
        assert!(state.ai.is_complete());
    }

    #[test]
    fn same_seed_same_draft() {
        let world = draft_world();
        let mut a = DraftState::start(&world, draft_spec()).unwrap();
        let mut b = DraftState::start(&world, draft_spec()).unwrap();
        for _ in 0..6 {
            match a.current_side().unwrap() {
                DraftSide::Human => {
                    let player = human_choice(&a, false);
                    a.pick(player).unwrap();
                    b.pick(player).unwrap();
                }
                DraftSide::Ai => {
                    a.ai_pick().unwrap();
                    b.ai_pick().unwrap();
                }
            }
            assert_eq!(a, b, "misma semilla y mismas elecciones => mismo draft");
        }

        // Otra semilla baraja el pool distinto.
        let c = DraftState::start(
            &world,
            DraftSpec {
                seed: 7,
                ..draft_spec()
            },
        )
        .unwrap();
        let order_a: Vec<PlayerId> = a.pool.iter().map(|player| player.id).collect();
        let order_c: Vec<PlayerId> = c.pool.iter().map(|player| player.id).collect();
        assert_ne!(order_a, order_c);
    }

    // --- presupuesto -----------------------------------------------------

    #[test]
    fn ai_respects_budget_and_completes_xi() {
        let world = draft_world();
        let budget = 900;
        let mut state = DraftState::start(
            &world,
            DraftSpec {
                pool_filter: PoolFilter {
                    budget,
                    ..Default::default()
                },
                ..draft_spec()
            },
        )
        .unwrap();
        play_full_draft(&mut state, false);
        assert!(state.is_finished());
        assert!(state.human.spent <= budget);
        assert!(state.ai.spent <= budget, "la IA gastó {}", state.ai.spent);
        assert!(state.validate_squad(DraftSide::Ai).is_empty());
    }

    #[test]
    fn budget_caps_both_teams() {
        let world = draft_world();
        let budget = 650;
        let mut state = DraftState::start(
            &world,
            DraftSpec {
                pool_filter: PoolFilter {
                    budget,
                    ..Default::default()
                },
                ..draft_spec()
            },
        )
        .unwrap();
        let mut budget_error = false;
        let mut guard = 0;
        while !state.is_finished() && !budget_error {
            guard += 1;
            assert!(guard < 200, "el draft no avanza");
            match state.current_side().unwrap() {
                DraftSide::Human => {
                    let remaining = budget - state.human.spent;
                    let choice = state
                        .available_players()
                        .into_iter()
                        .filter(|player| player.cost <= remaining)
                        .max_by_key(|player| (player.overall, player.id))
                        .map(|player| player.id);
                    match choice {
                        Some(player) => {
                            state.pick(player).unwrap();
                        }
                        None => {
                            let player = state.available_players()[0].id;
                            assert!(state.pick(player).is_err());
                            budget_error = true;
                        }
                    }
                }
                DraftSide::Ai => match state.ai_pick() {
                    Ok(_) => {}
                    Err(error) => {
                        assert!(
                            error.contains("presupuesto") || error.contains("completar"),
                            "{error}"
                        );
                        budget_error = true;
                    }
                },
            }
            assert!(state.human.spent <= budget);
            assert!(state.ai.spent <= budget);
        }
        assert!(
            budget_error,
            "con {budget} de presupuesto debe frenar en algún momento"
        );
    }

    // --- torneo posterior ------------------------------------------------

    #[test]
    fn tournament_is_built_from_draft() {
        let world = draft_world();
        let mut state = DraftState::start(&world, draft_spec()).unwrap();
        assert!(state.build_tournament(4).is_err(), "todavía no terminó");
        play_full_draft(&mut state, false);

        let tournament = state.build_tournament(4).unwrap();
        assert_eq!(tournament.format, DraftTournamentFormat::Mini { teams: 4 });
        assert_eq!(tournament.participants.len(), 4);
        let ids: BTreeSet<TeamId> = tournament.participants.iter().map(|p| p.team).collect();
        assert_eq!(ids.len(), 4);
        assert!(ids.iter().all(|team| team.0 >= TOURNAMENT_TEAM_BASE));
        assert_eq!(tournament.bracket.rounds[0].ties.len(), 2);
        for tie in &tournament.bracket.rounds[0].ties {
            assert!(ids.contains(&tie.team_a.unwrap()));
            assert!(ids.contains(&tie.team_b.unwrap()));
        }
        // Siembra por fuerza: el más fuerte abre la llave como local.
        let strongest = tournament
            .participants
            .iter()
            .min_by(|a, b| {
                b.strength
                    .cmp(&a.strength)
                    .then_with(|| a.team.cmp(&b.team))
            })
            .unwrap();
        assert_eq!(
            tournament.bracket.rounds[0].ties[0].team_a,
            Some(strongest.team)
        );
        assert!(tournament.human().is_some());
        assert!(tournament.ai().is_some());
        // Es determinista.
        assert_eq!(tournament, state.build_tournament(4).unwrap());

        let eight = state.build_tournament(8).unwrap();
        assert_eq!(eight.participants.len(), 8);
        assert_eq!(eight.bracket.rounds[0].ties.len(), 4);
        assert!(state.build_tournament(5).is_err());

        // Final única contra un equipo ideal sacado del pool restante.
        let final_match = state.build_final().unwrap();
        assert_eq!(final_match.format, DraftTournamentFormat::Final);
        assert_eq!(final_match.participants.len(), 2);
        assert_eq!(final_match.bracket.rounds[0].ties.len(), 1);
        let drafted: BTreeSet<PlayerId> = state.picks.iter().map(|pick| pick.player).collect();
        let ideal = final_match
            .participants
            .iter()
            .find(|p| p.role == DraftParticipantRole::Ideal)
            .unwrap();
        assert_eq!(ideal.players.len(), 11);
        assert!(ideal.players.iter().all(|player| !drafted.contains(player)));
    }

    // --- JSON ------------------------------------------------------------

    #[test]
    fn json_roundtrip_resumes_draft() {
        let world = draft_world();
        let mut state = DraftState::start(&world, draft_spec()).unwrap();
        for _ in 0..5 {
            match state.current_side().unwrap() {
                DraftSide::Human => {
                    let player = human_choice(&state, false);
                    state.pick(player).unwrap();
                }
                DraftSide::Ai => {
                    state.ai_pick().unwrap();
                }
            }
        }
        // El parte médico del torneo posterior viaja con el draft guardado.
        state.injuries.register(
            TeamId(TOURNAMENT_TEAM_BASE),
            state.human.players()[0],
            rb_data::Injury {
                kind: rb_data::InjuryKind::Muscle,
                matches_out: 4,
            },
        );

        let text = state.to_json().to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let mut back = DraftState::from_json(&parsed).unwrap();
        assert_eq!(state, back);
        assert_eq!(
            back.injuries
                .injury(TeamId(TOURNAMENT_TEAM_BASE), state.human.players()[0])
                .map(|injury| injury.matches_out),
            Some(4)
        );

        // Los dos retoman y terminan igual.
        while !state.is_finished() {
            match state.current_side().unwrap() {
                DraftSide::Human => {
                    let player = human_choice(&state, false);
                    state.pick(player).unwrap();
                    back.pick(player).unwrap();
                }
                DraftSide::Ai => {
                    state.ai_pick().unwrap();
                    back.ai_pick().unwrap();
                }
            }
            assert_eq!(state, back);
        }
        assert!(state.squads_are_valid());
    }

    #[test]
    fn old_saved_json_without_injuries_loads_empty() {
        let world = draft_world();
        let state = DraftState::start(&world, draft_spec()).unwrap();
        let mut old = state.to_json();
        if let Json::Obj(fields) = &mut old {
            fields.retain(|(key, _)| key != "injuries");
        }
        let back = DraftState::from_json(&old).unwrap();
        assert!(back.injuries.is_empty());
        assert_eq!(back.spec, state.spec);
        assert_eq!(back.pool, state.pool);
    }

    #[test]
    fn json_keeps_full_seed_and_rejects_corruption() {
        let world = draft_world();
        let mut state = DraftState::start(
            &world,
            DraftSpec {
                seed: u64::MAX,
                ..draft_spec()
            },
        )
        .unwrap();
        let json = state.to_json();
        assert!(
            matches!(json.get("spec").unwrap().get("seed"), Some(Json::Str(_))),
            "la semilla se guarda como string decimal"
        );
        let back = DraftState::from_json(&rb_core::json::parse(&json.to_string_pretty()).unwrap())
            .unwrap();
        assert_eq!(back.spec.seed, u64::MAX);
        assert_eq!(back.pool, state.pool);

        let player = human_choice(&state, false);
        state.pick(player).unwrap();

        // Pick con el lado cambiado.
        let mut corrupt = state.to_json();
        if let Some(Json::Arr(picks)) = corrupt.get_mut("picks") {
            if let Some(Json::Obj(fields)) = picks.first_mut() {
                for (key, value) in fields.iter_mut() {
                    if key == "side" {
                        *value = Json::Str("Ai".into());
                    }
                }
            }
        }
        assert!(DraftState::from_json(&corrupt).is_err());

        // Pick duplicado.
        let mut duplicated = state.to_json();
        if let Some(Json::Arr(picks)) = duplicated.get_mut("picks") {
            let first = picks[0].clone();
            picks.push(first);
        }
        assert!(DraftState::from_json(&duplicated).is_err());

        // Pool con un jugador repetido.
        let mut repeated = state.to_json();
        if let Some(Json::Arr(pool)) = repeated.get_mut("pool") {
            let first = pool[0].clone();
            pool.push(first);
        }
        assert!(DraftState::from_json(&repeated).is_err());
    }
}
