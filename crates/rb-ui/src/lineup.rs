//! Alineaciones: once titular, banco, capitán y automatización por overall.
//!
//! El modelo de `rb-data` no guarda la alineación dentro del equipo (es un dato
//! de sesión: cambia antes de cada partido y no forma parte del mundo), así que
//! este módulo define [`Lineup`] y [`LineupBook`] como estado propio de la UI.
//! El orden de `starters` es el orden de los puestos de la formación: el
//! índice `i` es el jugador asignado al slot `i` de [`rb_data::Formation`].
//!
//! El motor de partido (`rb-sim`) arma el once automáticamente, así que
//! `rb-app` aplica esta alineación sobre el equipo ya construido antes del
//! primer paso del partido.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rb_core::json::Json;
use rb_data::{Formation, PlayerId, TeamId, World};

/// Encaje de un jugador en un puesto de la formación.
///
/// Es el overall calculado para ese puesto más los bonuses de posición: la
/// posición natural suma más que una secundaria (posiciones múltiples) y el
/// arquero en el arco pesa aparte. Se usa en el armado automático, en la
/// reparación de la alineación y en la reasignación a una formación nueva.
pub fn position_fit(player: &rb_data::Player, slot: rb_data::Position) -> i32 {
    let mut score = player.overall_at(slot) as i32;
    if player.position == slot {
        score += 6;
    } else if player.secondary_positions.contains(&slot) {
        // Puesto alternativo: no es su posición natural pero lo juega.
        score += 3;
    }
    if slot.is_goalkeeper() {
        if player.position.is_goalkeeper() {
            score += 25;
        } else if player
            .secondary_positions
            .iter()
            .any(|position| position.is_goalkeeper())
        {
            score += 12;
        }
    }
    score
}

/// Posiciones de un jugador para mostrar: la natural y después las
/// secundarias, separadas por `/` (`CMF/AMF/DMF`).
pub fn positions_label(player: &rb_data::Player) -> String {
    let mut out = player.position.short().to_string();
    for position in &player.secondary_positions {
        if *position != player.position {
            out.push('/');
            out.push_str(position.short());
        }
    }
    out
}

/// Cantidad de titulares de un once.
pub const STARTERS: usize = 11;
/// Archivo donde se guardan las alineaciones dentro del directorio de partidas.
pub const LINEUP_FILE: &str = "book.json";
/// Subdirectorio de alineaciones (separado de los slots de partida).
pub const LINEUP_SUBDIR: &str = "lineups";

/// Once titular + banco + capitán de un equipo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Lineup {
    /// Once titular en orden de puesto (índice = slot de la formación).
    pub starters: Vec<PlayerId>,
    /// Suplentes y reservas, en orden de preferencia.
    pub bench: Vec<PlayerId>,
    /// Capitán; siempre uno de los titulares.
    pub captain: Option<PlayerId>,
}

impl Lineup {
    /// Alineación automática: mejor encaje por puesto (igual criterio que el
    /// motor) y banco ordenado por overall descendente.
    pub fn auto(world: &World, team: TeamId, formation: &Formation) -> Self {
        let mut squad = squad_players(world, team);
        squad.sort_by(|a, b| {
            world
                .player(*a)
                .map(|p| p.overall())
                .unwrap_or(0)
                .cmp(&world.player(*b).map(|p| p.overall()).unwrap_or(0))
                .reverse()
                .then(a.cmp(b))
        });

        let mut used = vec![false; squad.len()];
        let mut starters: Vec<PlayerId> = Vec::with_capacity(STARTERS);
        for slot in formation.slots.iter().take(STARTERS) {
            let mut best: Option<(usize, i32)> = None;
            for (index, id) in squad.iter().enumerate() {
                if used[index] {
                    continue;
                }
                let Some(player) = world.player(*id) else {
                    continue;
                };
                let score = position_fit(player, slot.position);
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((index, score));
                }
            }
            if let Some((index, _)) = best {
                used[index] = true;
                starters.push(squad[index]);
            }
        }

        // Garantizar un arquero: si no entró ninguno, entra el mejor disponible.
        if !starters.iter().any(|id| is_goalkeeper(world, *id)) {
            if let Some((index, _)) = squad
                .iter()
                .enumerate()
                .find(|(index, id)| !used[*index] && is_goalkeeper(world, **id))
            {
                used[index] = true;
                if starters.len() >= STARTERS {
                    if let Some(replaced) = starters.pop() {
                        if let Some(pos) = squad.iter().position(|id| *id == replaced) {
                            used[pos] = false;
                        }
                    }
                }
                starters.push(squad[index]);
            }
        }

        let mut bench: Vec<PlayerId> = squad
            .iter()
            .enumerate()
            .filter(|(index, _)| !used[*index])
            .map(|(_, id)| *id)
            .collect();
        bench.sort_by_key(|id| std::cmp::Reverse(world.player(*id).map(|p| p.overall()).unwrap_or(0)));

        let captain = starters
            .iter()
            .copied()
            .max_by_key(|id| world.player(*id).map(|p| p.overall()).unwrap_or(0));

        let mut lineup = Self {
            starters,
            bench,
            captain,
        };
        lineup.fix(world, team, formation);
        lineup
    }

    /// Deja la alineación consistente con el equipo y la formación actuales:
    /// once único y completo, arquero presente, capitán titular y banco sin
    /// repetidos ni jugadores de otro equipo.
    pub fn fix(&mut self, world: &World, team: TeamId, formation: &Formation) {
        self.fix_with(world, team, formation, &[]);
    }

    /// Como [`Lineup::fix`], pero nunca elige a los jugadores de `unavailable`
    /// (lesionados o sancionados): los saca del once y del banco y repone con el
    /// resto del plantel.
    pub fn fix_with(
        &mut self,
        world: &World,
        team: TeamId,
        formation: &Formation,
        unavailable: &[PlayerId],
    ) {
        let squad: Vec<PlayerId> = squad_players(world, team)
            .into_iter()
            .filter(|id| !unavailable.contains(id))
            .collect();
        let in_squad = |id: PlayerId| squad.contains(&id);

        let mut starters: Vec<PlayerId> = Vec::with_capacity(STARTERS);
        for id in self.starters.iter().copied() {
            if in_squad(id) && !starters.contains(&id) && starters.len() < STARTERS {
                starters.push(id);
            }
        }
        // Completar por encaje con los slots libres.
        while starters.len() < STARTERS {
            let slot_index = starters.len();
            let slot = formation
                .slots
                .get(slot_index)
                .or_else(|| formation.slots.last());
            let mut best: Option<(PlayerId, i32)> = None;
            for id in squad.iter().copied() {
                if starters.contains(&id) {
                    continue;
                }
                let Some(player) = world.player(id) else {
                    continue;
                };
                let mut score = player.overall() as i32;
                if let Some(slot) = slot {
                    score = position_fit(player, slot.position);
                }
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((id, score));
                }
            }
            match best {
                Some((id, _)) => starters.push(id),
                None => break,
            }
        }
        // Arquero de emergencia: si no hay ninguno, intercambiar con el mejor
        // arquero del banco o del plantel.
        if !starters.iter().any(|id| is_goalkeeper(world, *id)) {
            if let Some(gk) = squad.iter().copied().find(|id| is_goalkeeper(world, *id)) {
                if !starters.contains(&gk) {
                    if starters.len() >= STARTERS {
                        starters.pop();
                    }
                    starters.push(gk);
                }
            }
        }
        // Si el capitán no quedó titular, asignarlo al mejor del once.
        let captain = match self.captain {
            Some(id) if starters.contains(&id) => Some(id),
            _ => starters
                .iter()
                .copied()
                .max_by_key(|id| world.player(*id).map(|p| p.overall()).unwrap_or(0)),
        };

        // Banco: primero los elegidos, después el resto del plantel por overall.
        let mut bench: Vec<PlayerId> = Vec::new();
        for id in self.bench.iter().copied() {
            if in_squad(id) && !starters.contains(&id) && !bench.contains(&id) {
                bench.push(id);
            }
        }
        let mut rest: Vec<PlayerId> = squad
            .into_iter()
            .filter(|id| !starters.contains(id) && !bench.contains(id))
            .collect();
        rest.sort_by_key(|id| std::cmp::Reverse(world.player(*id).map(|p| p.overall()).unwrap_or(0)));
        bench.extend(rest);

        self.starters = starters;
        self.bench = bench;
        self.captain = captain;
    }

    /// ¿Está completa (once jugadores distintos)?
    pub fn is_complete(&self) -> bool {
        self.starters.len() == STARTERS
            && self.starters.iter().collect::<std::collections::BTreeSet<_>>().len() == STARTERS
    }

    /// Intercambia dos jugadores: titular↔banco, titular↔titular o banco↔banco.
    /// Devuelve `false` si alguno no pertenece a la alineación.
    pub fn swap(&mut self, a: PlayerId, b: PlayerId) -> bool {
        if a == b {
            return false;
        }
        let a_starter = self.starters.iter().position(|id| *id == a);
        let b_starter = self.starters.iter().position(|id| *id == b);
        let a_bench = self.bench.iter().position(|id| *id == a);
        let b_bench = self.bench.iter().position(|id| *id == b);
        match (a_starter, b_starter, a_bench, b_bench) {
            (Some(ia), Some(ib), _, _) => {
                self.starters.swap(ia, ib);
                true
            }
            (Some(ia), None, None, Some(ib)) => {
                self.starters[ia] = b;
                self.bench[ib] = a;
                if self.captain == Some(a) {
                    self.captain = Some(b);
                }
                true
            }
            (None, Some(ib), Some(ia), None) => {
                self.starters[ib] = a;
                self.bench[ia] = b;
                if self.captain == Some(b) {
                    self.captain = Some(a);
                }
                true
            }
            (None, None, Some(ia), Some(ib)) => {
                self.bench.swap(ia, ib);
                true
            }
            _ => false,
        }
    }

    /// Designa capitán (solo si es titular).
    pub fn set_captain(&mut self, player: PlayerId) -> bool {
        if self.starters.contains(&player) {
            self.captain = Some(player);
            true
        } else {
            false
        }
    }

    /// Reasigna los titulares a los puestos de `formation` conservando el once
    /// (mejor encaje para cada slot entre los ya elegidos).
    pub fn reassign_to_formation(&mut self, world: &World, formation: &Formation) {
        let mut remaining: Vec<PlayerId> = self.starters.clone();
        let mut ordered: Vec<PlayerId> = Vec::with_capacity(remaining.len());
        for slot in formation.slots.iter().take(STARTERS) {
            if remaining.is_empty() {
                break;
            }
            let mut best: Option<(usize, i32)> = None;
            for (index, id) in remaining.iter().enumerate() {
                let Some(player) = world.player(*id) else {
                    continue;
                };
                let score = position_fit(player, slot.position);
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((index, score));
                }
            }
            let index = best.map(|(index, _)| index).unwrap_or(0);
            ordered.push(remaining.remove(index));
        }
        ordered.extend(remaining);
        self.starters = ordered;
    }

    /// Promedio de overall del once titular.
    pub fn overall(&self, world: &World) -> u8 {
        average_overall(world, &self.starters)
    }

    /// Promedio de overall del banco.
    pub fn bench_overall(&self, world: &World) -> u8 {
        average_overall(world, &self.bench)
    }

    /// Resumen corto para menús: `XI 78 · cap 9 Pérez`.
    pub fn summary(&self, world: &World) -> String {
        let captain = self
            .captain
            .and_then(|id| world.player(id))
            .map(|p| format!("{} {}", p.number, p.shirt_name))
            .unwrap_or_else(|| "sin capitán".into());
        format!(
            "XI {} · cap {} · {} titulares",
            self.overall(world),
            captain,
            self.starters.len()
        )
    }

    pub fn to_json(&self) -> Json {
        let mut object = Json::obj();
        object.set("captain", id_json(self.captain));
        object.set(
            "starters",
            Json::Arr(self.starters.iter().map(|id| Json::Num(id.0 as f64)).collect()),
        );
        object.set(
            "bench",
            Json::Arr(self.bench.iter().map(|id| Json::Num(id.0 as f64)).collect()),
        );
        object
    }

    pub fn from_json(value: &Json) -> Option<Self> {
        let ids = |key: &str| -> Vec<PlayerId> {
            value
                .get(key)
                .and_then(Json::as_arr)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_f64())
                        .map(|n| PlayerId(n as u32))
                        .collect()
                })
                .unwrap_or_default()
        };
        let captain = value
            .get("captain")
            .and_then(|item| item.as_f64())
            .map(|n| PlayerId(n as u32));
        Some(Self {
            starters: ids("starters"),
            bench: ids("bench"),
            captain,
        })
    }
}

/// Alineaciones por equipo, con persistencia propia en `lineups.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineupBook {
    teams: BTreeMap<TeamId, Lineup>,
}

impl LineupBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, team: TeamId) -> Option<&Lineup> {
        self.teams.get(&team)
    }

    /// Alineación guardada o, si no hay, una automática (sin modificar el libro).
    pub fn get_or_auto(&self, world: &World, team: TeamId) -> Lineup {
        match self.get(team) {
            Some(lineup) => lineup.clone(),
            None => Lineup::auto(world, team, &formation_of(world, team)),
        }
    }

    pub fn set(&mut self, team: TeamId, lineup: Lineup) {
        self.teams.insert(team, lineup);
    }

    /// Recalcula la alineación automática de un equipo y la guarda.
    pub fn auto(&mut self, world: &World, team: TeamId) -> &Lineup {
        let lineup = Lineup::auto(world, team, &formation_of(world, team));
        self.teams.insert(team, lineup);
        self.teams.get(&team).expect("recién insertado")
    }

    pub fn remove(&mut self, team: TeamId) -> Option<Lineup> {
        self.teams.remove(&team)
    }

    pub fn len(&self) -> usize {
        self.teams.len()
    }

    pub fn is_empty(&self) -> bool {
        self.teams.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (TeamId, &Lineup)> {
        self.teams.iter().map(|(team, lineup)| (*team, lineup))
    }

    pub fn to_json(&self) -> Json {
        let mut object = Json::obj();
        object.set("version", Json::Num(1.0));
        let teams = self
            .teams
            .iter()
            .map(|(team, lineup)| {
                let mut entry = lineup.to_json();
                entry.set("team", Json::Num(team.0 as f64));
                entry
            })
            .collect();
        object.set("teams", Json::Arr(teams));
        object
    }

    pub fn from_json(value: &Json) -> Self {
        let mut book = Self::new();
        if let Some(entries) = value.get("teams").and_then(Json::as_arr) {
            for entry in entries {
                let Some(team) = entry.get("team").and_then(|item| item.as_f64()) else {
                    continue;
                };
                if let Some(lineup) = Lineup::from_json(entry) {
                    book.teams.insert(TeamId(team as u32), lineup);
                }
            }
        }
        book
    }

    /// Ruta del archivo dentro del directorio de partidas.
    pub fn path(dir: &Path) -> PathBuf {
        dir.join(LINEUP_SUBDIR).join(LINEUP_FILE)
    }

    /// Guarda el libro en `dir/lineups/book.json`. Un libro vacío borra el archivo.
    pub fn save(&self, dir: &Path) -> Result<PathBuf, String> {
        let path = Self::path(dir);
        if self.is_empty() {
            let _ = std::fs::remove_file(&path);
            return Ok(path);
        }
        let parent = path.parent().unwrap_or(dir);
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
        std::fs::write(&path, self.to_json().to_string_pretty())
            .map_err(|e| format!("no se pudo guardar {}: {e}", path.display()))?;
        Ok(path)
    }

    /// Carga `dir/lineups/book.json`; si no existe devuelve un libro vacío.
    pub fn load(dir: &Path) -> Self {
        let path = Self::path(dir);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::new();
        };
        match rb_core::json::parse(&text) {
            Ok(value) => Self::from_json(&value),
            Err(_) => Self::new(),
        }
    }
}

/// Formación del equipo (preset 4-3-3 si el dato viene incompleto).
pub fn formation_of(world: &World, team: TeamId) -> Formation {
    world
        .team(team)
        .map(|team| team.tactics.formation.clone())
        .filter(|formation| formation.slots.len() >= STARTERS)
        .unwrap_or_else(|| Formation::preset("4-3-3").expect("preset válido"))
}

/// Jugadores del plantel del equipo.
///
/// Usa [`World::match_squad`]: para un club es su plantel y para una selección
/// es la convocatoria válida (los convocados pueden jugar en clubes distintos o
/// estar libres).
pub fn squad_players(world: &World, team: TeamId) -> Vec<PlayerId> {
    world.match_squad(team)
}

/// Jugador del plantel por dorsal (o el primero si no hay match).
pub fn player_by_number(world: &World, team: TeamId, number: u32) -> Option<PlayerId> {
    world
        .match_squad(team)
        .into_iter()
        .find(|id| {
            world
                .player(*id)
                .map(|player| player.number as u32 == number)
                .unwrap_or(false)
        })
}

fn is_goalkeeper(world: &World, id: PlayerId) -> bool {
    world
        .player(id)
        .map(|player| player.position.is_goalkeeper())
        .unwrap_or(false)
}

fn average_overall(world: &World, ids: &[PlayerId]) -> u8 {
    if ids.is_empty() {
        return 0;
    }
    let total: u32 = ids
        .iter()
        .filter_map(|id| world.player(*id))
        .map(|player| player.overall() as u32)
        .sum();
    let count = ids.iter().filter(|id| world.player(**id).is_some()).count().max(1);
    (total / count as u32) as u8
}

fn id_json(id: Option<PlayerId>) -> Json {
    id.map(|id| Json::Num(id.0 as f64)).unwrap_or(Json::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (World, TeamId) {
        let world = World::sample();
        let team = world
            .teams
            .values()
            .max_by_key(|team| team.squad.len())
            .expect("hay equipos")
            .id;
        (world, team)
    }

    #[test]
    fn auto_lineup_is_complete_with_goalkeeper_and_captain() {
        let (world, team) = sample();
        let formation = formation_of(&world, team);
        let lineup = Lineup::auto(&world, team, &formation);
        assert!(lineup.is_complete());
        assert_eq!(lineup.starters.len(), STARTERS);
        assert!(lineup
            .starters
            .iter()
            .any(|id| is_goalkeeper(&world, *id)));
        let captain = lineup.captain.expect("capitán");
        assert!(lineup.starters.contains(&captain));
        // Sin repetidos entre once y banco.
        for id in &lineup.starters {
            assert!(!lineup.bench.contains(id));
        }
        assert!(lineup.overall(&world) > 0);
    }

    #[test]
    fn fix_with_never_picks_unavailable_players() {
        let (world, team) = sample();
        let formation = formation_of(&world, team);
        let mut lineup = Lineup::auto(&world, team, &formation);
        let excluded = [lineup.starters[0], lineup.starters[3], lineup.bench[0]];
        lineup.fix_with(&world, team, &formation, &excluded);
        assert!(lineup.is_complete(), "el once se completa con el resto");
        for id in &excluded {
            assert!(!lineup.starters.contains(id), "titular no disponible");
            assert!(!lineup.bench.contains(id), "suplente no disponible");
        }
        assert!(lineup.starters.iter().any(|id| is_goalkeeper(&world, *id)));
    }

    #[test]
    fn secondary_positions_count_as_a_fit_and_are_labelled() {
        let (world, team) = sample();
        let id = world.team(team).unwrap().squad[0];
        let mut player = world.player(id).unwrap().clone();
        player.position = rb_data::Position::Cmf;
        player.secondary_positions = vec![rb_data::Position::Amf, rb_data::Position::Dmf];
        assert_eq!(positions_label(&player), "CMF/AMF/DMF");
        let natural = position_fit(&player, rb_data::Position::Cmf);
        let secondary = position_fit(&player, rb_data::Position::Amf);
        let foreign = position_fit(&player, rb_data::Position::Cf);
        assert!(natural > secondary, "{natural} vs {secondary}");
        assert!(secondary > foreign, "{secondary} vs {foreign}");
        // El arquero en el arco sigue pesando más que cualquier jugador de campo.
        let mut keeper = player.clone();
        keeper.position = rb_data::Position::Gk;
        keeper.secondary_positions.clear();
        assert!(
            position_fit(&keeper, rb_data::Position::Gk)
                > position_fit(&player, rb_data::Position::Gk)
        );
    }

    #[test]
    fn swap_moves_players_between_eleven_and_bench() {
        let (world, team) = sample();
        let mut lineup = Lineup::auto(&world, team, &formation_of(&world, team));
        let starter = lineup.starters[3];
        let sub = lineup.bench[0];
        assert!(lineup.swap(starter, sub));
        assert!(lineup.starters.contains(&sub));
        assert!(lineup.bench.contains(&starter));
        assert_eq!(lineup.starters.len(), STARTERS);
        // Dos titulares intercambian puesto.
        let (a, b) = (lineup.starters[0], lineup.starters[1]);
        assert!(lineup.swap(a, b));
        assert_eq!(lineup.starters[0], b);
        assert_eq!(lineup.starters[1], a);
        assert!(!lineup.swap(a, PlayerId(999_999)));
    }

    #[test]
    fn captain_only_among_starters() {
        let (world, team) = sample();
        let mut lineup = Lineup::auto(&world, team, &formation_of(&world, team));
        let sub = lineup.bench[0];
        assert!(!lineup.set_captain(sub));
        let starter = lineup.starters[0];
        assert!(lineup.set_captain(starter));
        assert_eq!(lineup.captain, Some(starter));
        // Si el capitán baja al banco, el capitán se reasigna a un titular.
        let other = lineup.bench[0];
        lineup.swap(starter, other);
        assert_ne!(lineup.captain, Some(starter));
        assert!(lineup.captain.map(|c| lineup.starters.contains(&c)).unwrap());
    }

    #[test]
    fn fix_repairs_short_and_duplicated_lineups() {
        let (world, team) = sample();
        let formation = formation_of(&world, team);
        let squad = squad_players(&world, team);
        let mut lineup = Lineup {
            starters: vec![squad[0], squad[0], squad[1]],
            bench: vec![squad[0], PlayerId(999_999)],
            captain: Some(PlayerId(999_999)),
        };
        lineup.fix(&world, team, &formation);
        assert!(lineup.is_complete());
        assert!(lineup.captain.map(|c| lineup.starters.contains(&c)).unwrap());
        assert!(lineup.bench.iter().all(|id| world.player(*id).is_some()));
        assert!(lineup.bench.iter().all(|id| !lineup.starters.contains(id)));
    }

    #[test]
    fn reassign_keeps_the_eleven_and_favours_slot_fit() {
        let (world, team) = sample();
        let formation = formation_of(&world, team);
        let mut lineup = Lineup::auto(&world, team, &formation);
        let before = lineup.starters.clone();
        let other = Formation::preset("3-5-2").unwrap();
        lineup.reassign_to_formation(&world, &other);
        assert_eq!(lineup.starters.len(), before.len());
        let mut sorted = lineup.starters.clone();
        sorted.sort_by_key(|id| id.0);
        let mut expected = before.clone();
        expected.sort_by_key(|id| id.0);
        assert_eq!(sorted, expected);
        assert!(lineup
            .starters
            .iter()
            .any(|id| is_goalkeeper(&world, *id)));
    }

    #[test]
    fn book_roundtrips_and_autos() {
        let (world, team) = sample();
        let mut book = LineupBook::new();
        assert!(book.get(team).is_none());
        let auto = book.get_or_auto(&world, team);
        assert!(auto.is_complete());
        book.set(team, auto.clone());
        assert_eq!(book.get(team), Some(&auto));
        book.auto(&world, team);
        assert!(book.len() == 1);

        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball-lineup-{}-{}",
            std::process::id(),
            book.len() as u64 * 7 + team.0 as u64
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = book.save(&dir).unwrap();
        assert!(path.exists());
        let loaded = LineupBook::load(&dir);
        assert_eq!(loaded, book);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn player_lookup_by_shirt_number() {
        let (world, team) = sample();
        let players = world.players_of(team);
        let first = players[0];
        assert_eq!(
            player_by_number(&world, team, first.number as u32),
            Some(first.id)
        );
        assert_eq!(player_by_number(&world, team, 250), None);
    }
}
