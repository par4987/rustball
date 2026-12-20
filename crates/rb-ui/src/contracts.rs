//! Contratos, salarios, lesiones y sanciones de los modos carrera.
//!
//! Estas estructuras viven en `rb-ui` (no en `rb-data`) a propósito: el modelo
//! del mundo guarda planteles y presupuesto, pero el contrato de un jugador es
//! estado de la carrera. Así el editor del mundo no se contamina con años
//! restantes ni sueldos.
//!
//! Convenciones:
//!
//! - Un [`Contract`] guarda años restantes (1..=[`CONTRACT_MAX_YEARS`]) y sueldo
//!   por temporada. El sueldo se descuenta del presupuesto al cerrar la
//!   temporada (en la carrera de técnico).
//! - [`SquadStatus`] acumula amarillas, sanciones y lesiones. Las lesiones de
//!   largo plazo son las de 3+ partidos.
//! - Todo se puede serializar a JSON legible para guardar la carrera.

use std::collections::BTreeMap;

use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_data::{Player, PlayerId, TeamId};

/// Años máximos de un contrato.
pub const CONTRACT_MAX_YEARS: u8 = 5;
/// Amarillas que disparan una fecha de sanción.
pub const YELLOW_SUSPENSION_THRESHOLD: u8 = 5;
/// Partidos de sanción por roja directa si las reglas no dicen otra cosa.
pub const DEFAULT_RED_SUSPENSION: u8 = 1;
/// Partidos mínimos de una lesión de largo plazo.
pub const LONG_TERM_INJURY: u8 = 3;

// ---------------------------------------------------------------------------
// Contratos
// ---------------------------------------------------------------------------

/// Contrato de un jugador con el club de la carrera.
///
/// Además de duración y sueldo guarda las cláusulas que negocian jugador y
/// club: la cláusula de rescisión (una oferta que la iguale obliga a vender) y
/// las primas por partido, gol y victoria (se muestran y se usan en la
/// negociación; el cierre económico de la temporada solo descuenta el sueldo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contract {
    pub years: u8,
    pub wage: u32,
    /// Cláusula de rescisión: 0 = sin cláusula.
    pub release_clause: u32,
    /// Prima por partido jugado.
    pub appearance_bonus: u32,
    /// Prima por gol.
    pub goal_bonus: u32,
    /// Prima por victoria.
    pub win_bonus: u32,
}

impl Contract {
    pub fn new(years: u8, wage: u32) -> Self {
        Self {
            years: years.clamp(1, CONTRACT_MAX_YEARS),
            wage: wage.max(1),
            release_clause: 0,
            appearance_bonus: 0,
            goal_bonus: 0,
            win_bonus: 0,
        }
    }

    /// Contrato con cláusula de rescisión.
    pub fn with_clause(mut self, clause: u32) -> Self {
        self.release_clause = clause;
        self
    }

    /// Contrato con primas por partido, gol y victoria.
    pub fn with_bonuses(mut self, appearance: u32, goal: u32, win: u32) -> Self {
        self.appearance_bonus = appearance;
        self.goal_bonus = goal;
        self.win_bonus = win;
        self
    }

    /// ¿Vence al final de la temporada?
    pub fn is_expiring(&self) -> bool {
        self.years <= 1
    }

    /// ¿Una oferta de `fee` activa la cláusula de rescisión?
    pub fn clause_triggered(&self, fee: u32) -> bool {
        self.release_clause > 0 && fee >= self.release_clause
    }

    /// Suma informativa de las primas anuales máximas del contrato.
    pub fn bonus_total(&self) -> u32 {
        self.appearance_bonus
            .saturating_mul(38)
            .saturating_add(self.goal_bonus.saturating_mul(10))
            .saturating_add(self.win_bonus.saturating_mul(19))
    }

    pub fn label(&self) -> String {
        let mut label = format!(
            "{} año{} restante{} · sueldo {}",
            self.years,
            if self.years == 1 { "" } else { "s" },
            if self.years == 1 { "" } else { "s" },
            self.wage
        );
        if self.release_clause > 0 {
            label.push_str(&format!(" · cláusula {}", self.release_clause));
        }
        if self.appearance_bonus + self.goal_bonus + self.win_bonus > 0 {
            label.push_str(&format!(
                " · primas {}/{}/{}",
                self.appearance_bonus, self.goal_bonus, self.win_bonus
            ));
        }
        label
    }

    fn to_json(self) -> Json {
        Json::Obj(vec![
            ("years".into(), Json::Num(self.years as f64)),
            ("wage".into(), Json::Num(self.wage as f64)),
            (
                "release_clause".into(),
                Json::Num(self.release_clause as f64),
            ),
            (
                "appearance_bonus".into(),
                Json::Num(self.appearance_bonus as f64),
            ),
            ("goal_bonus".into(), Json::Num(self.goal_bonus as f64)),
            ("win_bonus".into(), Json::Num(self.win_bonus as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            years: ju8_of(j, "years")?.clamp(1, CONTRACT_MAX_YEARS),
            wage: ju32_of(j, "wage")?.max(1),
            release_clause: ju32_opt(j, "release_clause"),
            appearance_bonus: ju32_opt(j, "appearance_bonus"),
            goal_bonus: ju32_opt(j, "goal_bonus"),
            win_bonus: ju32_opt(j, "win_bonus"),
        })
    }
}

/// Libro de contratos del plantel.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContractBook {
    entries: BTreeMap<PlayerId, Contract>,
}

impl ContractBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, player: PlayerId) -> Option<Contract> {
        self.entries.get(&player).copied()
    }

    pub fn set(&mut self, player: PlayerId, contract: Contract) {
        self.entries.insert(player, contract);
    }

    pub fn remove(&mut self, player: PlayerId) -> Option<Contract> {
        self.entries.remove(&player)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (PlayerId, Contract)> + '_ {
        self.entries
            .iter()
            .map(|(player, contract)| (*player, *contract))
    }

    /// Sueldo total del plantel por temporada.
    pub fn wage_bill(&self) -> u32 {
        self.entries.values().map(|contract| contract.wage).sum()
    }

    /// Años restantes del jugador (0 si no tiene contrato registrado).
    pub fn years_left(&self, player: PlayerId) -> u8 {
        self.get(player).map(|contract| contract.years).unwrap_or(0)
    }

    /// Pasa una temporada: baja un año a todos y devuelve los que quedaron
    /// libres (los que hay que renovar o dejar ir).
    pub fn tick_season(&mut self) -> Vec<PlayerId> {
        let mut expired = Vec::new();
        for (player, contract) in self.entries.iter_mut() {
            contract.years = contract.years.saturating_sub(1);
            if contract.years == 0 {
                expired.push(*player);
            }
        }
        for player in &expired {
            self.entries.remove(player);
        }
        expired
    }

    /// Solo los contratos de jugadores que siguen en el plantel.
    pub fn retain_players(&mut self, squad: &[PlayerId]) {
        self.entries.retain(|player, _| squad.contains(player));
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(
            self.entries
                .iter()
                .map(|(player, contract)| (player.0.to_string(), contract.to_json()))
                .collect(),
        )
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let Json::Obj(fields) = j else {
            return Err("los contratos no son un objeto".into());
        };
        let mut book = Self::new();
        for (key, value) in fields {
            let player: u32 = key
                .parse()
                .map_err(|_| format!("id de jugador inválido en contratos: {key}"))?;
            book.set(PlayerId(player), Contract::from_json(value)?);
        }
        Ok(book)
    }
}

/// Sueldo base de un jugador según nivel y edad (sin azar).
pub fn player_wage(player: &Player) -> u32 {
    let overall = player.overall() as u32;
    let age_factor: u32 = match player.age {
        0..=21 => 80,
        22..=27 => 100,
        28..=31 => 115,
        _ => 90,
    };
    ((overall * overall / 10) * age_factor / 100).max(30)
}

/// Sueldo propuesto al renovar: sube con los años firmados y con el nivel.
pub fn renewal_wage(player: &Player, years: u8) -> u32 {
    let years = years.clamp(1, CONTRACT_MAX_YEARS) as u32;
    player_wage(player).saturating_mul(100 + years * 4) / 100
}

// ---------------------------------------------------------------------------
// Lesiones
// ---------------------------------------------------------------------------

/// Tipo de lesión. El orden es de menor a mayor gravedad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum InjuryKind {
    #[default]
    Knock,
    Muscle,
    Ligament,
    Fracture,
}

impl InjuryKind {
    pub fn label(self) -> &'static str {
        match self {
            InjuryKind::Knock => "golpe",
            InjuryKind::Muscle => "desgarro",
            InjuryKind::Ligament => "ligamentos",
            InjuryKind::Fracture => "fractura",
        }
    }

    /// Partidos de baja típicos (mínimo, máximo) de este tipo de lesión.
    pub fn matches_out_range(self) -> (u8, u8) {
        match self {
            InjuryKind::Knock => (1, 2),
            InjuryKind::Muscle => (2, 4),
            InjuryKind::Ligament => (4, 8),
            InjuryKind::Fracture => (8, 14),
        }
    }
}

/// Lesión con partidos estimados de recuperación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Injury {
    pub kind: InjuryKind,
    pub matches_out: u8,
}

impl Injury {
    /// ¿Es de largo plazo? (3 partidos o más)
    pub fn is_long_term(&self) -> bool {
        self.matches_out >= LONG_TERM_INJURY
    }

    pub fn label(&self) -> String {
        format!(
            "{} · {} partido{}{}",
            self.kind.label(),
            self.matches_out,
            if self.matches_out == 1 { "" } else { "s" },
            if self.is_long_term() {
                " (largo plazo)"
            } else {
                ""
            }
        )
    }

    /// Lesión determinista: la mayoría son leves y las graves son raras.
    pub fn roll(rng: &mut Rng, risk: f32) -> Option<Self> {
        if !rng.chance(risk.clamp(0.0, 1.0)) {
            return None;
        }
        let roll = rng.next_f32();
        let kind = if roll < 0.55 {
            InjuryKind::Knock
        } else if roll < 0.85 {
            InjuryKind::Muscle
        } else if roll < 0.96 {
            InjuryKind::Ligament
        } else {
            InjuryKind::Fracture
        };
        let (min, max) = kind.matches_out_range();
        Some(Self {
            kind,
            matches_out: rng.range_u32(min as u32, max as u32) as u8,
        })
    }

    /// Lesión del parte médico a partir de una lesión del partido.
    ///
    /// Determinista, sin azar: una grave cuesta varios partidos y una leve uno.
    /// El tipo clínico acompaña la gravedad y la baja es el mínimo del rango de
    /// ese tipo, que es lo mismo que ya usa la carrera al sortear lesiones.
    pub fn from_match_injury(severe: bool) -> Self {
        let kind = if severe {
            InjuryKind::Ligament
        } else {
            InjuryKind::Knock
        };
        let (matches_out, _) = kind.matches_out_range();
        Self { kind, matches_out }
    }

    pub fn to_json(self) -> Json {
        Json::Obj(vec![
            ("kind".into(), Json::Str(self.kind.label().into())),
            ("matches_out".into(), Json::Num(self.matches_out as f64)),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let raw = jstr_of(j, "kind")?;
        let kind = [
            InjuryKind::Knock,
            InjuryKind::Muscle,
            InjuryKind::Ligament,
            InjuryKind::Fracture,
        ]
        .into_iter()
        .find(|kind| kind.label() == raw)
        .ok_or_else(|| format!("lesión desconocida '{raw}'"))?;
        Ok(Self {
            kind,
            matches_out: ju8_of(j, "matches_out")?,
        })
    }
}

// ---------------------------------------------------------------------------
// Disponibilidad del plantel
// ---------------------------------------------------------------------------

/// Estado de disponibilidad del plantel: lesiones, sanciones y amarillas.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SquadStatus {
    pub injuries: BTreeMap<PlayerId, Injury>,
    pub suspensions: BTreeMap<PlayerId, u8>,
    pub yellows: BTreeMap<PlayerId, u8>,
}

impl SquadStatus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn injury(&self, player: PlayerId) -> Option<Injury> {
        self.injuries.get(&player).copied()
    }

    pub fn suspension(&self, player: PlayerId) -> Option<u8> {
        self.suspensions
            .get(&player)
            .copied()
            .filter(|left| *left > 0)
    }

    pub fn is_available(&self, player: PlayerId) -> bool {
        self.injury(player).is_none() && self.suspension(player).is_none()
    }

    /// Jugadores del plantel que pueden jugar.
    pub fn available_count(&self, squad: &[PlayerId]) -> usize {
        squad
            .iter()
            .filter(|player| self.is_available(**player))
            .count()
    }

    /// Jugadores no disponibles, con su motivo.
    pub fn unavailable(&self, squad: &[PlayerId]) -> Vec<(PlayerId, String)> {
        let mut out = Vec::new();
        for player in squad {
            if let Some(injury) = self.injury(*player) {
                out.push((*player, format!("lesión: {}", injury.label())));
            } else if let Some(left) = self.suspension(*player) {
                out.push((*player, format!("sanción: {left} partido(s)")));
            }
        }
        out
    }

    /// Suma una amarilla. Devuelve la sanción si llegó al umbral.
    pub fn book_yellow(&mut self, player: PlayerId) -> Option<u8> {
        let count = self.yellows.entry(player).or_insert(0);
        *count += 1;
        if *count >= YELLOW_SUSPENSION_THRESHOLD {
            *count = 0;
            self.suspend(player, 1);
            Some(1)
        } else {
            None
        }
    }

    /// Aplica una sanción (roja o acumulación) y devuelve los partidos.
    pub fn book_red(&mut self, player: PlayerId, matches: u8) -> u8 {
        let matches = matches.max(1);
        self.yellows.insert(player, 0);
        self.suspend(player, matches);
        matches
    }

    fn suspend(&mut self, player: PlayerId, matches: u8) {
        let left = self.suspensions.entry(player).or_insert(0);
        *left = (*left).max(matches);
    }

    /// Pasa un partido: descuenta sanciones y recuperaciones.
    pub fn tick_match(&mut self) {
        for left in self.suspensions.values_mut() {
            *left = left.saturating_sub(1);
        }
        self.suspensions.retain(|_, left| *left > 0);
        for injury in self.injuries.values_mut() {
            injury.matches_out = injury.matches_out.saturating_sub(1);
        }
        self.injuries.retain(|_, injury| injury.matches_out > 0);
    }

    /// Fin de temporada: se curan las lesiones y se limpian las sanciones.
    pub fn clear_season(&mut self) {
        self.injuries.clear();
        self.suspensions.clear();
        self.yellows.clear();
    }

    /// Solo jugadores que siguen en el plantel.
    pub fn retain_players(&mut self, squad: &[PlayerId]) {
        self.injuries.retain(|player, _| squad.contains(player));
        self.suspensions.retain(|player, _| squad.contains(player));
        self.yellows.retain(|player, _| squad.contains(player));
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            (
                "injuries".into(),
                map_to_json(&self.injuries, |injury| injury.to_json()),
            ),
            (
                "suspensions".into(),
                Json::Obj(
                    self.suspensions
                        .iter()
                        .map(|(player, left)| (player.0.to_string(), Json::Num(*left as f64)))
                        .collect(),
                ),
            ),
            (
                "yellows".into(),
                Json::Obj(
                    self.yellows
                        .iter()
                        .map(|(player, count)| (player.0.to_string(), Json::Num(*count as f64)))
                        .collect(),
                ),
            ),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let mut status = Self::new();
        if let Some(entries) = j.get("injuries").and_then(|value| value.as_obj()) {
            for (key, value) in entries {
                let player: u32 = key.parse().map_err(|_| format!("id inválido: {key}"))?;
                status
                    .injuries
                    .insert(PlayerId(player), Injury::from_json(value)?);
            }
        }
        if let Some(entries) = j.get("suspensions").and_then(|value| value.as_obj()) {
            for (key, value) in entries {
                let player: u32 = key.parse().map_err(|_| format!("id inválido: {key}"))?;
                status
                    .suspensions
                    .insert(PlayerId(player), value.as_f64().unwrap_or(0.0) as u8);
            }
        }
        if let Some(entries) = j.get("yellows").and_then(|value| value.as_obj()) {
            for (key, value) in entries {
                let player: u32 = key.parse().map_err(|_| format!("id inválido: {key}"))?;
                status
                    .yellows
                    .insert(PlayerId(player), value.as_f64().unwrap_or(0.0) as u8);
            }
        }
        Ok(status)
    }
}

/// Castigo en goles por no tener 11 jugadores disponibles.
///
/// Decisión: cada dos jugadores faltantes quitan un gol (máximo 3). Con 11 o
/// más disponibles no hay castigo. Se aplica al marcador simulado del equipo de
/// la carrera, porque `quick_simulate` juega con el plantel completo.
pub fn availability_penalty(available: usize) -> u8 {
    let missing = 11usize.saturating_sub(available);
    ((missing / 2) as u8).min(3)
}

/// Libro de lesiones en memoria de los torneos y competiciones multi-partido.
///
/// Es el parte médico de un torneo: guarda por equipo la lesión en curso de
/// cada jugador (el mismo [`Injury`] que la carrera) y sobrevive entre los
/// partidos del mismo torneo. Se vacía al iniciar o terminar el torneo.
///
/// No se persiste: si el torneo se guarda y se retoma, el libro vuelve vacío
/// (limitación conocida; los guardados no cambian en esta pasada).
///
/// Ciclo por partido (siempre en este orden):
///
/// 1. antes: [`InjuryBook::unavailable_for`] da los jugadores que no pueden
///    jugar y se excluyen de la alineación;
/// 2. después: [`InjuryBook::record_match`] descuenta un partido a las bajas
///    vigentes de los equipos que jugaron y registra las lesiones nuevas, que
///    así no se descuentan en el partido en que ocurrieron.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InjuryBook {
    teams: BTreeMap<TeamId, BTreeMap<PlayerId, Injury>>,
}

/// Mapa vacío compartido por [`InjuryBook::injuries`] para un equipo sin bajas.
static NO_INJURIES: BTreeMap<PlayerId, Injury> = BTreeMap::new();

impl InjuryBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Vacía el libro: al iniciar o terminar un torneo o competición.
    pub fn clear(&mut self) {
        self.teams.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.teams.values().all(BTreeMap::is_empty)
    }

    /// Lesiones vigentes de un equipo, por jugador.
    pub fn injuries(&self, team: TeamId) -> &BTreeMap<PlayerId, Injury> {
        self.teams.get(&team).unwrap_or(&NO_INJURIES)
    }

    /// Lesión vigente de un jugador, si la tiene.
    pub fn injury(&self, team: TeamId, player: PlayerId) -> Option<Injury> {
        self.teams
            .get(&team)
            .and_then(|squad| squad.get(&player))
            .copied()
    }

    /// Jugadores del equipo que no pueden jugar el próximo partido.
    pub fn unavailable(&self, team: TeamId) -> Vec<PlayerId> {
        self.injuries(team)
            .iter()
            .filter(|(_, injury)| injury.matches_out > 0)
            .map(|(player, _)| *player)
            .collect()
    }

    /// Jugadores de varios equipos que no pueden jugar, sin repetir.
    pub fn unavailable_for(&self, teams: &[TeamId]) -> Vec<PlayerId> {
        let mut out: Vec<PlayerId> = Vec::new();
        for team in teams {
            for player in self.unavailable(*team) {
                if !out.contains(&player) {
                    out.push(player);
                }
            }
        }
        out
    }

    /// Suma una lesión conservando lo peor de cada eje: si el jugador ya tenía
    /// una, se queda con la mayor cantidad de partidos y el tipo más grave.
    pub fn register(&mut self, team: TeamId, player: PlayerId, injury: Injury) {
        if injury.matches_out == 0 {
            return;
        }
        let squad = self.teams.entry(team).or_default();
        squad
            .entry(player)
            .and_modify(|current| {
                current.matches_out = current.matches_out.max(injury.matches_out);
                current.kind = current.kind.max(injury.kind);
            })
            .or_insert(injury);
    }

    /// Descuenta un partido a las bajas de un equipo (el equipo jugó) y da de
    /// alta a las que se recuperaron. Un equipo sin bajas no deja rastro.
    pub fn tick(&mut self, team: TeamId) {
        let Some(squad) = self.teams.get_mut(&team) else {
            return;
        };
        for injury in squad.values_mut() {
            injury.matches_out = injury.matches_out.saturating_sub(1);
        }
        squad.retain(|_, injury| injury.matches_out > 0);
        if squad.is_empty() {
            self.teams.remove(&team);
        }
    }

    /// Cierra un partido: descuenta las bajas vigentes de los equipos que lo
    /// jugaron y después registra las lesiones nuevas que reportó el motor.
    ///
    /// `teams` son los equipos cuyo parte médico se sigue (los humanos del
    /// torneo); las lesiones de otros equipos se descartan.
    pub fn record_match(&mut self, teams: &[TeamId], injuries: &[rb_sim::MatchInjury]) {
        for team in teams {
            self.tick(*team);
        }
        for injury in injuries {
            if teams.contains(&injury.team) {
                self.register(
                    injury.team,
                    injury.player,
                    Injury::from_match_injury(injury.severe),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

fn jstr_of(j: &Json, key: &str) -> Result<String, String> {
    j.get(key)
        .and_then(|value| value.as_str())
        .map(|value| value.to_string())
        .ok_or_else(|| format!("'{key}' no es texto"))
}

fn ju8_of(j: &Json, key: &str) -> Result<u8, String> {
    Ok(ju32_of(j, key)? as u8)
}

fn ju32_of(j: &Json, key: &str) -> Result<u32, String> {
    j.get(key)
        .and_then(|value| value.as_f64())
        .map(|value| value as u32)
        .ok_or_else(|| format!("'{key}' no es número"))
}

/// Número opcional: los campos nuevos toleran guardados viejos sin ellos.
fn ju32_opt(j: &Json, key: &str) -> u32 {
    j.get(key).and_then(|value| value.as_f64()).unwrap_or(0.0) as u32
}

fn map_to_json<T>(map: &BTreeMap<PlayerId, T>, value: impl Fn(&T) -> Json) -> Json {
    Json::Obj(
        map.iter()
            .map(|(player, item)| (player.0.to_string(), value(item)))
            .collect(),
    )
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::World;

    fn sample_player() -> Player {
        World::sample().players.values().next().unwrap().clone()
    }

    #[test]
    fn contract_book_tracks_wages_and_expirations() {
        let mut book = ContractBook::new();
        assert!(book.is_empty());
        book.set(PlayerId(1), Contract::new(2, 100));
        book.set(PlayerId(2), Contract::new(1, 250));
        assert_eq!(book.wage_bill(), 350);
        assert_eq!(book.years_left(PlayerId(1)), 2);
        assert!(book.get(PlayerId(2)).unwrap().is_expiring());

        let expired = book.tick_season();
        assert_eq!(expired, vec![PlayerId(2)]);
        assert_eq!(book.len(), 1);
        assert_eq!(book.years_left(PlayerId(1)), 1);
        assert_eq!(book.tick_season(), vec![PlayerId(1)]);
        assert!(book.is_empty());
    }

    #[test]
    fn contracts_json_roundtrip() {
        let mut book = ContractBook::new();
        book.set(PlayerId(7), Contract::new(3, 420));
        let parsed = rb_core::json::parse(&book.to_json().to_string_compact()).unwrap();
        assert_eq!(ContractBook::from_json(&parsed).unwrap(), book);
        assert!(ContractBook::from_json(&Json::Null).is_err());
    }

    #[test]
    fn wages_rise_with_overall_and_renewal_years() {
        let player = sample_player();
        assert!(player_wage(&player) >= 30);
        assert!(renewal_wage(&player, 5) > renewal_wage(&player, 1));
        assert_eq!(Contract::new(0, 0).years, 1);
        assert_eq!(Contract::new(9, 0).wage, 1);
    }

    #[test]
    fn contract_clauses_and_bonuses_survive_json() {
        let contract = Contract::new(3, 400)
            .with_clause(2_500)
            .with_bonuses(10, 20, 30);
        assert!(!contract.clause_triggered(2_499));
        assert!(contract.clause_triggered(2_500));
        assert!(contract.bonus_total() > 0);
        assert!(contract.label().contains("cláusula"));
        let parsed = rb_core::json::parse(&contract.to_json().to_string_compact()).unwrap();
        assert_eq!(Contract::from_json(&parsed).unwrap(), contract);
        // Un guardado viejo (solo años y sueldo) se lee sin cláusulas.
        let old = rb_core::json::parse("{\"years\":2,\"wage\":90}").unwrap();
        let migrated = Contract::from_json(&old).unwrap();
        assert_eq!(migrated.release_clause, 0);
        assert_eq!(migrated.bonus_total(), 0);
    }

    #[test]
    fn yellow_accumulation_and_red_trigger_suspensions() {
        let mut status = SquadStatus::new();
        let player = PlayerId(1);
        for _ in 0..YELLOW_SUSPENSION_THRESHOLD - 1 {
            assert_eq!(status.book_yellow(player), None);
        }
        assert_eq!(status.book_yellow(player), Some(1));
        assert_eq!(status.suspension(player), Some(1));
        assert!(!status.is_available(player));

        status.tick_match();
        assert!(status.is_available(player));

        assert_eq!(status.book_red(player, 2), 2);
        assert_eq!(status.suspension(player), Some(2));
        status.tick_match();
        assert_eq!(status.suspension(player), Some(1));
        status.tick_match();
        assert!(status.is_available(player));
    }

    #[test]
    fn injuries_heal_and_long_term_ones_are_flagged() {
        let mut rng = Rng::new(7);
        let mut long_term = 0;
        let mut total = 0;
        for _ in 0..500 {
            if let Some(injury) = Injury::roll(&mut rng, 0.5) {
                total += 1;
                if injury.is_long_term() {
                    long_term += 1;
                }
                assert!(injury.matches_out >= 1);
                assert!(!injury.label().is_empty());
            }
        }
        assert!(total > 0);
        assert!(long_term > 0);
        assert!(long_term < total, "las lesiones largas deben ser minoría");

        let mut status = SquadStatus::new();
        status.injuries.insert(
            PlayerId(3),
            Injury {
                kind: InjuryKind::Fracture,
                matches_out: 2,
            },
        );
        assert!(!status.is_available(PlayerId(3)));
        status.tick_match();
        status.tick_match();
        assert!(status.is_available(PlayerId(3)));
    }

    #[test]
    fn match_injuries_map_to_a_deterministic_injury() {
        // Determinista y sin azar: mismo pedido, mismo resultado.
        assert_eq!(Injury::from_match_injury(false), Injury::from_match_injury(false));
        let mild = Injury::from_match_injury(false);
        let severe = Injury::from_match_injury(true);
        assert_eq!(mild.kind, InjuryKind::Knock);
        assert_eq!(mild.matches_out, 1);
        assert_eq!(severe.kind, InjuryKind::Ligament);
        assert!(
            severe.matches_out > mild.matches_out,
            "una grave cuesta más que una leve"
        );
        // El rango de cada tipo es el mismo que usa el sorteo.
        assert_eq!(
            InjuryKind::Ligament.matches_out_range(),
            (severe.matches_out, 8)
        );
    }

    #[test]
    fn availability_penalty_grows_when_squad_is_short() {
        assert_eq!(availability_penalty(11), 0);
        assert_eq!(availability_penalty(20), 0);
        assert_eq!(availability_penalty(10), 0);
        assert_eq!(availability_penalty(9), 1);
        assert_eq!(availability_penalty(5), 3);
        assert_eq!(availability_penalty(0), 3);
    }

    #[test]
    fn status_json_roundtrip_and_clear() {
        let mut status = SquadStatus::new();
        status.injuries.insert(
            PlayerId(1),
            Injury {
                kind: InjuryKind::Muscle,
                matches_out: 4,
            },
        );
        status.suspensions.insert(PlayerId(2), 2);
        status.yellows.insert(PlayerId(2), 3);
        let parsed = rb_core::json::parse(&status.to_json().to_string_compact()).unwrap();
        assert_eq!(SquadStatus::from_json(&parsed).unwrap(), status);
        let mut cleared = status.clone();
        cleared.clear_season();
        assert!(cleared.injuries.is_empty());
        assert!(cleared.suspensions.is_empty());
        assert!(cleared.yellows.is_empty());
    }

    #[test]
    fn injury_book_registers_and_lists_unavailable_players() {
        let mut book = InjuryBook::new();
        assert!(book.is_empty());
        assert!(book.unavailable(TeamId(1)).is_empty());
        let light = Injury {
            kind: InjuryKind::Knock,
            matches_out: 1,
        };
        let long = Injury {
            kind: InjuryKind::Ligament,
            matches_out: 5,
        };
        book.register(TeamId(1), PlayerId(7), light);
        book.register(TeamId(1), PlayerId(9), long);
        book.register(TeamId(2), PlayerId(3), light);
        assert!(!book.is_empty());
        assert_eq!(book.injury(TeamId(1), PlayerId(7)), Some(light));
        assert_eq!(book.unavailable(TeamId(1)), vec![PlayerId(7), PlayerId(9)]);
        assert_eq!(
            book.unavailable_for(&[TeamId(1), TeamId(2)]),
            vec![PlayerId(7), PlayerId(9), PlayerId(3)]
        );
        // Una lesión menor no acorta la que ya está en curso y viceversa.
        book.register(TeamId(1), PlayerId(9), light);
        assert_eq!(book.injury(TeamId(1), PlayerId(9)), Some(long));
        book.register(
            TeamId(1),
            PlayerId(7),
            Injury {
                kind: InjuryKind::Fracture,
                matches_out: 1,
            },
        );
        assert_eq!(
            book.injury(TeamId(1), PlayerId(7)).map(|injury| injury.kind),
            Some(InjuryKind::Fracture),
            "se conserva el tipo más grave"
        );
        // Un alta anticipada quita al jugador cuando cumple la baja.
        book.tick(TeamId(1));
        assert_eq!(book.unavailable(TeamId(1)), vec![PlayerId(9)]);
        assert!(book.injuries(TeamId(1)).contains_key(&PlayerId(9)));
    }

    #[test]
    fn injury_book_ticks_only_the_teams_that_played() {
        let mut book = InjuryBook::new();
        let injury = Injury {
            kind: InjuryKind::Muscle,
            matches_out: 2,
        };
        book.register(TeamId(1), PlayerId(7), injury);
        book.register(TeamId(2), PlayerId(8), injury);
        // Sólo jugó el equipo 1: el 2 conserva su baja intacta.
        book.tick(TeamId(1));
        assert_eq!(book.injury(TeamId(1), PlayerId(7)).unwrap().matches_out, 1);
        assert_eq!(book.injury(TeamId(2), PlayerId(8)).unwrap().matches_out, 2);
        book.tick(TeamId(1));
        assert_eq!(book.injury(TeamId(1), PlayerId(7)), None);
        assert!(book.injuries(TeamId(1)).is_empty());
        // Descontar a un equipo sin bajas no deja entradas vacías.
        book.tick(TeamId(3));
        assert_eq!(book.injuries(TeamId(3)).len(), 0);
    }

    #[test]
    fn injury_book_clears_between_tournaments() {
        let mut book = InjuryBook::new();
        book.register(
            TeamId(1),
            PlayerId(7),
            Injury {
                kind: InjuryKind::Knock,
                matches_out: 2,
            },
        );
        assert!(!book.is_empty());
        book.clear();
        assert!(book.is_empty());
        assert!(book.unavailable(TeamId(1)).is_empty());
    }

    #[test]
    fn injury_book_records_a_match_without_double_counting() {
        let team = TeamId(1);
        let rival = TeamId(2);
        let mut book = InjuryBook::new();
        book.register(
            team,
            PlayerId(1),
            Injury {
                kind: InjuryKind::Muscle,
                matches_out: 2,
            },
        );
        // El partido reporta una lesión grave nueva del mismo equipo y una del
        // rival (que no se sigue): la vigente baja a 1 y la nueva queda entera.
        let injuries = [
            rb_sim::MatchInjury {
                team,
                player: PlayerId(2),
                severe: true,
                minute: 30.0,
            },
            rb_sim::MatchInjury {
                team: rival,
                player: PlayerId(3),
                severe: false,
                minute: 40.0,
            },
        ];
        book.record_match(&[team], &injuries);
        assert_eq!(book.injury(team, PlayerId(1)).unwrap().matches_out, 1);
        let fresh = book.injury(team, PlayerId(2)).unwrap();
        assert_eq!(fresh.matches_out, Injury::from_match_injury(true).matches_out);
        assert_eq!(book.injury(rival, PlayerId(3)), None);
        // Disponible para el partido siguiente: sólo el de la baja en curso.
        assert_eq!(book.unavailable(team), vec![PlayerId(1), PlayerId(2)]);
        // Segundo partido: la vieja se cura y la nueva baja uno (no dos).
        book.record_match(&[team], &[]);
        assert_eq!(book.injury(team, PlayerId(1)), None);
        assert_eq!(
            book.injury(team, PlayerId(2)).unwrap().matches_out,
            fresh.matches_out - 1
        );
    }
}
