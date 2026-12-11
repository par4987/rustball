//! Base de datos completa del juego y operaciones de edición.

use std::collections::BTreeMap;
use std::path::Path;

use rb_core::json::Json;

use crate::jsonable::{field, as_array, Jsonable};
use crate::model::*;

pub const WORLD_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq)]
pub struct WorldMeta {
    pub name: String,
    pub version: u32,
    pub season: i32,
    pub created: String,
}

crate::impl_json_struct!(WorldMeta {
    name,
    version,
    season,
    created,
});

impl Default for WorldMeta {
    fn default() -> Self {
        Self {
            name: "Rustball".into(),
            version: WORLD_VERSION,
            season: 2026,
            created: "2026-01-01".into(),
        }
    }
}

/// Contenedor de todo el universo del juego: equipos, jugadores, competiciones
/// y ajustes. Es lo que se guarda y lo que edita el editor.
#[derive(Debug, Clone)]
pub struct World {
    pub meta: WorldMeta,
    pub settings: GameSettings,
    pub physics: PhysicsSettings,
    pub teams: BTreeMap<TeamId, Team>,
    pub players: BTreeMap<PlayerId, Player>,
    pub competitions: BTreeMap<CompetitionId, Competition>,
    pub next_team_id: u32,
    pub next_player_id: u32,
    pub next_competition_id: u32,
}

impl Default for World {
    fn default() -> Self {
        Self::empty()
    }
}

impl World {
    pub fn empty() -> Self {
        Self {
            meta: WorldMeta::default(),
            settings: GameSettings::default(),
            physics: PhysicsSettings::default(),
            teams: BTreeMap::new(),
            players: BTreeMap::new(),
            competitions: BTreeMap::new(),
            next_team_id: 1,
            next_player_id: 1,
            next_competition_id: 1,
        }
    }

    pub fn sample() -> Self {
        crate::sample::build_sample_world()
    }

    pub fn team(&self, id: TeamId) -> Option<&Team> {
        self.teams.get(&id)
    }

    pub fn team_mut(&mut self, id: TeamId) -> Option<&mut Team> {
        self.teams.get_mut(&id)
    }

    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        self.players.get(&id)
    }

    pub fn player_mut(&mut self, id: PlayerId) -> Option<&mut Player> {
        self.players.get_mut(&id)
    }

    pub fn competition(&self, id: CompetitionId) -> Option<&Competition> {
        self.competitions.get(&id)
    }

    pub fn competition_mut(&mut self, id: CompetitionId) -> Option<&mut Competition> {
        self.competitions.get_mut(&id)
    }

    pub fn players_of(&self, team: TeamId) -> Vec<&Player> {
        let mut out: Vec<&Player> = self
            .players
            .values()
            .filter(|p| p.team == Some(team))
            .collect();
        out.sort_by_key(|p| p.number);
        out
    }

    pub fn teams_of(&self, competition: CompetitionId) -> Vec<&Team> {
        self.competition(competition)
            .map(|c| c.teams.iter().filter_map(|id| self.team(*id)).collect())
            .unwrap_or_default()
    }

    // ---------------------------------------------------------------------
    // Alta / baja / edición
    // ---------------------------------------------------------------------

    pub fn alloc_team_id(&mut self) -> TeamId {
        let id = TeamId(self.next_team_id);
        self.next_team_id += 1;
        id
    }

    pub fn alloc_player_id(&mut self) -> PlayerId {
        let id = PlayerId(self.next_player_id);
        self.next_player_id += 1;
        id
    }

    pub fn alloc_competition_id(&mut self) -> CompetitionId {
        let id = CompetitionId(self.next_competition_id);
        self.next_competition_id += 1;
        id
    }

    pub fn add_team(&mut self, mut team: Team) -> TeamId {
        if team.id.0 == 0 || self.teams.contains_key(&team.id) {
            team.id = self.alloc_team_id();
        }
        let id = team.id;
        self.next_team_id = self.next_team_id.max(id.0 + 1);
        self.teams.insert(id, team);
        id
    }

    pub fn create_team(&mut self, name: impl Into<String>) -> TeamId {
        let id = self.alloc_team_id();
        let mut team = Team::empty(id);
        team.name = name.into();
        team.short_name = team.name.chars().take(8).collect();
        self.teams.insert(id, team);
        id
    }

    /// Borra un equipo y libera a sus jugadores, sacándolo de las competiciones.
    pub fn remove_team(&mut self, id: TeamId) -> Option<Team> {
        for player in self.players.values_mut() {
            if player.team == Some(id) {
                player.team = None;
            }
        }
        for competition in self.competitions.values_mut() {
            competition.teams.retain(|t| *t != id);
        }
        self.teams.remove(&id)
    }

    pub fn add_player(&mut self, mut player: Player) -> PlayerId {
        if player.id.0 == 0 || self.players.contains_key(&player.id) {
            player.id = self.alloc_player_id();
        }
        let id = player.id;
        self.next_player_id = self.next_player_id.max(id.0 + 1);
        if let Some(team_id) = player.team {
            if let Some(team) = self.teams.get_mut(&team_id) {
                if !team.squad.contains(&id) {
                    team.squad.push(id);
                }
            } else {
                player.team = None;
            }
        }
        self.players.insert(id, player);
        id
    }

    pub fn remove_player(&mut self, id: PlayerId) -> Option<Player> {
        if let Some(player) = self.players.remove(&id) {
            if let Some(team_id) = player.team {
                if let Some(team) = self.teams.get_mut(&team_id) {
                    team.squad.retain(|p| *p != id);
                }
            }
            Some(player)
        } else {
            None
        }
    }

    /// Transfiere un jugador (o lo deja libre con `to = None`).
    pub fn transfer_player(&mut self, player: PlayerId, to: Option<TeamId>) -> Result<(), String> {
        let from = self
            .players
            .get(&player)
            .ok_or("jugador inexistente")?
            .team;
        if let Some(team) = from {
            if let Some(t) = self.teams.get_mut(&team) {
                t.squad.retain(|p| *p != player);
            }
        }
        if let Some(team) = to {
            let t = self.teams.get_mut(&team).ok_or("equipo destino inexistente")?;
            if !t.squad.contains(&player) {
                t.squad.push(player);
            }
        }
        if let Some(p) = self.players.get_mut(&player) {
            p.team = to;
        }
        Ok(())
    }

    pub fn add_competition(&mut self, mut competition: Competition) -> CompetitionId {
        if competition.id.0 == 0 || self.competitions.contains_key(&competition.id) {
            competition.id = self.alloc_competition_id();
        }
        let id = competition.id;
        self.next_competition_id = self.next_competition_id.max(id.0 + 1);
        self.competitions.insert(id, competition);
        id
    }

    pub fn remove_competition(&mut self, id: CompetitionId) -> Option<Competition> {
        self.competitions.remove(&id)
    }

    /// Busca una competición por nombre exacto.
    ///
    /// `BTreeMap` itera por id, así que ante nombres duplicados gana siempre la
    /// de menor id: el resultado es determinista.
    pub fn competition_by_name(&self, name: &str) -> Option<CompetitionId> {
        self.competitions
            .values()
            .find(|competition| competition.name == name)
            .map(|competition| competition.id)
    }

    /// Crea la competición si no existe, o actualiza la existente conservando su id.
    ///
    /// Es la base de la idempotencia de los generadores de contenido (pirámide,
    /// torneos internacionales, presets): correr dos veces el mismo generador no
    /// duplica competiciones ni cambia ids.
    pub fn upsert_competition(
        &mut self,
        name: &str,
        configure: impl FnOnce(&mut Competition),
    ) -> CompetitionId {
        match self.competition_by_name(name) {
            Some(id) => {
                let competition = self
                    .competitions
                    .get_mut(&id)
                    .expect("la competición encontrada por nombre existe");
                competition.name = name.to_string();
                configure(competition);
                id
            }
            None => {
                let id = self.alloc_competition_id();
                let mut competition = Competition::empty(id);
                competition.name = name.to_string();
                configure(&mut competition);
                self.add_competition(competition);
                id
            }
        }
    }

    /// Cambia la cantidad máxima de sustituciones de una competición.
    pub fn set_substitutions(&mut self, id: CompetitionId, substitutions: u8) -> Result<(), String> {
        let competition = self
            .competitions
            .get_mut(&id)
            .ok_or("competición inexistente")?;
        if substitutions > 12 {
            return Err("máximo razonable: 12 sustituciones".into());
        }
        competition.rules.substitutions = substitutions;
        Ok(())
    }

    pub fn set_bench_size(&mut self, id: CompetitionId, bench: u8) -> Result<(), String> {
        let competition = self
            .competitions
            .get_mut(&id)
            .ok_or("competición inexistente")?;
        if bench > 20 {
            return Err("máximo razonable: 20 jugadores en el banco".into());
        }
        competition.rules.bench_size = bench;
        Ok(())
    }

    pub fn add_team_to_competition(
        &mut self,
        competition: CompetitionId,
        team: TeamId,
    ) -> Result<(), String> {
        if !self.teams.contains_key(&team) {
            return Err("equipo inexistente".into());
        }
        let c = self
            .competitions
            .get_mut(&competition)
            .ok_or("competición inexistente")?;
        if !c.teams.contains(&team) {
            c.teams.push(team);
        }
        Ok(())
    }

    pub fn remove_team_from_competition(
        &mut self,
        competition: CompetitionId,
        team: TeamId,
    ) -> Result<(), String> {
        let c = self
            .competitions
            .get_mut(&competition)
            .ok_or("competición inexistente")?;
        c.teams.retain(|t| *t != team);
        Ok(())
    }

    /// Recalcula contadores después de cargar datos externos.
    pub fn recompute_next_ids(&mut self) {
        self.next_team_id = self
            .teams
            .keys()
            .map(|id| id.0 + 1)
            .max()
            .unwrap_or(1);
        self.next_player_id = self
            .players
            .keys()
            .map(|id| id.0 + 1)
            .max()
            .unwrap_or(1);
        self.next_competition_id = self
            .competitions
            .keys()
            .map(|id| id.0 + 1)
            .max()
            .unwrap_or(1);
    }

    /// Devuelve una lista de problemas de integridad (vacía = todo ok).
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();

        for (id, team) in &self.teams {
            if team.id != *id {
                problems.push(format!("equipo {id}: id interno {} no coincide", team.id));
            }
            for player in &team.squad {
                match self.players.get(player) {
                    None => problems.push(format!("equipo {id}: jugador {player} inexistente")),
                    Some(p) if p.team != Some(*id) => {
                        problems.push(format!(
                            "equipo {id}: jugador {player} figura en plantel pero pertenece a {:?}",
                            p.team
                        ))
                    }
                    _ => {}
                }
            }
        }

        for (id, player) in &self.players {
            if let Some(team) = player.team {
                match self.teams.get(&team) {
                    None => problems.push(format!("jugador {id}: equipo {team} inexistente")),
                    Some(t) if !t.squad.contains(id) => {
                        problems.push(format!("jugador {id}: no figura en el plantel de {team}"))
                    }
                    _ => {}
                }
            }
        }

        for (id, competition) in &self.competitions {
            if competition.teams.is_empty() {
                problems.push(format!("competición {id}: sin equipos"));
            }
            let mut seen = std::collections::BTreeSet::new();
            for team in &competition.teams {
                if !self.teams.contains_key(team) {
                    problems.push(format!("competición {id}: equipo {team} inexistente"));
                }
                if !seen.insert(*team) {
                    problems.push(format!("competición {id}: equipo {team} duplicado"));
                }
            }
            if competition.rules.substitutions > competition.rules.bench_size {
                problems.push(format!(
                    "competición {id}: {} sustituciones con solo {} en el banco",
                    competition.rules.substitutions, competition.rules.bench_size
                ));
            }
        }

        problems
    }

    // ---------------------------------------------------------------------
    // Persistencia
    // ---------------------------------------------------------------------

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("meta".into(), self.meta.to_json()),
            ("settings".into(), self.settings.to_json()),
            ("physics".into(), self.physics.to_json()),
            (
                "teams".into(),
                Json::Arr(self.teams.values().map(Jsonable::to_json).collect()),
            ),
            (
                "players".into(),
                Json::Arr(self.players.values().map(Jsonable::to_json).collect()),
            ),
            (
                "competitions".into(),
                Json::Arr(self.competitions.values().map(Jsonable::to_json).collect()),
            ),
            ("next_team_id".into(), Json::Num(self.next_team_id as f64)),
            (
                "next_player_id".into(),
                Json::Num(self.next_player_id as f64),
            ),
            (
                "next_competition_id".into(),
                Json::Num(self.next_competition_id as f64),
            ),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let meta = WorldMeta::from_json(field(j, "meta")?)?;
        let settings = GameSettings::from_json(field(j, "settings")?)?;
        let physics = if j.get("physics").is_some() {
            PhysicsSettings::from_json(field(j, "physics")?)?
        } else {
            PhysicsSettings::default()
        };

        let teams: Vec<Team> = Jsonable::from_json(field(j, "teams")?)?;
        let players: Vec<Player> = Jsonable::from_json(field(j, "players")?)?;
        let competitions: Vec<Competition> = Jsonable::from_json(field(j, "competitions")?)?;

        let mut world = World {
            meta,
            settings,
            physics,
            teams: teams.into_iter().map(|t| (t.id, t)).collect(),
            players: players.into_iter().map(|p| (p.id, p)).collect(),
            competitions: competitions.into_iter().map(|c| (c.id, c)).collect(),
            next_team_id: 1,
            next_player_id: 1,
            next_competition_id: 1,
        };
        if let Some(Json::Num(n)) = j.get("next_team_id") {
            world.next_team_id = *n as u32;
        }
        if let Some(Json::Num(n)) = j.get("next_player_id") {
            world.next_player_id = *n as u32;
        }
        if let Some(Json::Num(n)) = j.get("next_competition_id") {
            world.next_competition_id = *n as u32;
        }
        world.recompute_next_ids();
        Ok(world)
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), String> {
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

    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
        let json = rb_core::json::parse(&text)
            .map_err(|e| format!("JSON inválido en {}: {e}", path.display()))?;
        Self::from_json(&json)
    }
}

impl Jsonable for World {
    fn to_json(&self) -> Json {
        World::to_json(self)
    }
    fn from_json(j: &Json) -> Result<Self, String> {
        World::from_json(j)
    }
}

/// Lista de equipos de un array JSON (helper para importadores).
pub fn teams_from_json(j: &Json) -> Result<Vec<Team>, String> {
    let arr = as_array(j)?;
    arr.iter().map(Team::from_json).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_world_roundtrip() {
        let world = World::empty();
        let json = world.to_json();
        let back = World::from_json(&json).unwrap();
        assert_eq!(back.meta, world.meta);
        assert!(back.teams.is_empty());
    }

    #[test]
    fn sample_world_valid() {
        let world = World::sample();
        let problems = world.validate();
        assert!(problems.is_empty(), "{problems:?}");
        assert!(!world.teams.is_empty());
        assert!(!world.players.is_empty());
        assert!(!world.competitions.is_empty());
    }

    #[test]
    fn sample_world_roundtrip() {
        let world = World::sample();
        let json = world.to_json();
        let text = json.to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let back = World::from_json(&parsed).unwrap();
        assert_eq!(back.teams.len(), world.teams.len());
        assert_eq!(back.players.len(), world.players.len());
        assert_eq!(back.competitions.len(), world.competitions.len());
        assert_eq!(back.next_player_id, world.next_player_id);
    }

    #[test]
    fn substitutions_are_per_competition() {
        let mut world = World::sample();
        let ids: Vec<CompetitionId> = world.competitions.keys().copied().collect();
        assert!(ids.len() >= 2);
        world.set_substitutions(ids[0], 5).unwrap();
        world.set_substitutions(ids[1], 2).unwrap();
        assert_eq!(world.competition(ids[0]).unwrap().rules.substitutions, 5);
        assert_eq!(world.competition(ids[1]).unwrap().rules.substitutions, 2);
    }

    #[test]
    fn transfer_updates_squad() {
        let mut world = World::sample();
        let team_a = *world.teams.keys().next().unwrap();
        let team_b = *world.teams.keys().nth(1).unwrap();
        let player = world.players_of(team_a)[0].id;
        world.transfer_player(player, Some(team_b)).unwrap();
        assert_eq!(world.player(player).unwrap().team, Some(team_b));
        assert!(world.team(team_b).unwrap().squad.contains(&player));
        assert!(!world.team(team_a).unwrap().squad.contains(&player));
        assert!(world.validate().is_empty());
    }

    #[test]
    fn upsert_competition_keeps_identity() {
        let mut world = World::empty();
        let id = world.upsert_competition("Liga de Prueba", |competition| {
            competition.kind = CompetitionKind::League;
            competition.reputation = 40;
        });
        let again = world.upsert_competition("Liga de Prueba", |competition| {
            competition.reputation = 77;
        });
        assert_eq!(id, again);
        assert_eq!(world.competitions.len(), 1);
        let competition = world.competition(id).unwrap();
        assert_eq!(competition.kind, CompetitionKind::League);
        assert_eq!(competition.reputation, 77);
        assert_eq!(world.next_competition_id, id.0 + 1);
    }

    #[test]
    fn competition_by_name_is_deterministic_with_duplicates() {
        let mut world = World::empty();
        let first = world.alloc_competition_id();
        let mut competition = Competition::empty(first);
        competition.name = "Repetida".into();
        world.add_competition(competition);
        let second = world.alloc_competition_id();
        let mut competition = Competition::empty(second);
        competition.name = "Repetida".into();
        world.add_competition(competition);

        assert_eq!(world.competition_by_name("Repetida"), Some(first));
        assert_eq!(world.competition_by_name("Otra"), None);
    }

    #[test]
    fn remove_team_cleans_up() {
        let mut world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        world.remove_team(team);
        assert!(world.team(team).is_none());
        assert!(world.players.values().all(|p| p.team != Some(team)));
        assert!(world.competitions.values().all(|c| !c.teams.contains(&team)));
    }
}
