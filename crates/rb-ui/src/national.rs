//! Convocatoria de selecciones (estilo PES) y partidos internacionales.
//!
//! La selección nunca es dueña del jugador: `Player.team` sigue siendo el club
//! (o `None` si está libre) y la convocatoria vive en
//! [`World::international`](rb_data::World::international). Este módulo arma
//! convocatorias balanceadas por línea, completa las de la IA sin pisar la del
//! usuario, poda alineaciones al quitar convocados y produce las líneas de las
//! pantallas de convocatoria.
//!
//! Todo es determinista: los candidatos se ordenan por overall descendente y
//! desempatan por id, y las estructuras son `BTreeMap`/`Vec` ordenados.

use rb_comp::{InternationalWindow, SeasonMatch};
use rb_core::json::Json;
use rb_core::time::GameDate;
use rb_data::international::{
    is_national_team, national_country, national_teams, player_eligible, NationalSquad, MAX_CALLUP,
};
use rb_data::{CompetitionId, PlayerId, Position, TeamId, World};

use crate::career::{Career, CareerTrophy};
use crate::lineup::{formation_of, LineupBook};
use crate::text;

// ---------------------------------------------------------------------------
// Líneas y cupos
// ---------------------------------------------------------------------------

/// Línea de la cancha a la que pertenece un convocado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CallupLine {
    Goalkeepers,
    Defenders,
    Midfielders,
    Forwards,
}

impl CallupLine {
    /// Orden fijo de presentación (portería a delantera).
    pub const ALL: [CallupLine; 4] = [
        CallupLine::Goalkeepers,
        CallupLine::Defenders,
        CallupLine::Midfielders,
        CallupLine::Forwards,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CallupLine::Goalkeepers => "Arqueros",
            CallupLine::Defenders => "Defensores",
            CallupLine::Midfielders => "Mediocampistas",
            CallupLine::Forwards => "Delanteros",
        }
    }

    pub fn of(position: Position) -> Self {
        if position.is_goalkeeper() {
            CallupLine::Goalkeepers
        } else if position.is_defender() {
            CallupLine::Defenders
        } else if position.is_midfielder() {
            CallupLine::Midfielders
        } else {
            CallupLine::Forwards
        }
    }
}

/// Forma objetivo de una convocatoria de 23: 3 arqueros, 7 defensores,
/// 8 mediocampistas y 5 delanteros (11 titulares + 12 de banco).
pub const CALLUP_SHAPE: [(CallupLine, usize); 4] = [
    (CallupLine::Goalkeepers, 3),
    (CallupLine::Defenders, 7),
    (CallupLine::Midfielders, 8),
    (CallupLine::Forwards, 5),
];

/// Reparte `limit` convocados entre las cuatro líneas con la forma de 23 y
/// el método del mayor resto (determinista, suma exactamente `limit`).
pub fn line_quotas(limit: usize) -> [usize; 4] {
    let limit = limit.min(MAX_CALLUP);
    let total: usize = CALLUP_SHAPE.iter().map(|(_, quota)| quota).sum();
    let mut quotas = [0usize; 4];
    if limit == 0 {
        return quotas;
    }
    let mut remainders: Vec<(usize, usize)> = Vec::with_capacity(4);
    let mut assigned = 0usize;
    for (index, (_, base)) in CALLUP_SHAPE.iter().enumerate() {
        let exact = base * limit;
        quotas[index] = exact / total;
        remainders.push((exact % total, index));
        assigned += quotas[index];
    }
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, index) in remainders {
        if assigned >= limit {
            break;
        }
        quotas[index] += 1;
        assigned += 1;
    }
    quotas
}

// ---------------------------------------------------------------------------
// Consultas de jugadores
// ---------------------------------------------------------------------------

/// Línea de un jugador (portería si no existe: nunca se pierde un id).
pub fn player_line(world: &World, player: PlayerId) -> CallupLine {
    world
        .player(player)
        .map(|footballer| CallupLine::of(footballer.position))
        .unwrap_or(CallupLine::Goalkeepers)
}

/// Todos los jugadores elegibles para `selection`, tengan club, jueguen copas
/// o estén libres. Ordenados por overall descendente y desempate por id.
pub fn eligible_players(world: &World, selection: TeamId) -> Vec<PlayerId> {
    let mut pool: Vec<(u8, PlayerId)> = world
        .players
        .values()
        .filter(|player| player_eligible(world, selection, player.id))
        .map(|player| (player.overall(), player.id))
        .collect();
    pool.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    pool.into_iter().map(|(_, id)| id).collect()
}

/// Elegibles que todavía no están convocados.
pub fn available_players(world: &World, selection: TeamId) -> Vec<PlayerId> {
    let called = world
        .national_squad(selection)
        .map(|squad| squad.players.clone())
        .unwrap_or_default();
    eligible_players(world, selection)
        .into_iter()
        .filter(|id| !called.contains(id))
        .collect()
}

/// La mejor convocatoria posible: cupos por línea y después los mejores que
/// sobren hasta el tope configurado. Determinista.
pub fn best_callup(world: &World, selection: TeamId) -> Vec<PlayerId> {
    let limit = (world.international.config.callup_size as usize).clamp(1, MAX_CALLUP);
    let pool = eligible_players(world, selection);
    let quotas = line_quotas(limit);
    let mut chosen: Vec<PlayerId> = Vec::with_capacity(limit);
    for (index, line) in CallupLine::ALL.iter().enumerate() {
        let quota = quotas[index];
        if quota == 0 {
            continue;
        }
        let mut in_line = 0;
        for id in pool
            .iter()
            .copied()
            .filter(|id| player_line(world, *id) == *line)
        {
            if chosen.len() >= limit || in_line >= quota {
                break;
            }
            if !chosen.contains(&id) {
                chosen.push(id);
                in_line += 1;
            }
        }
    }
    for id in pool {
        if chosen.len() >= limit {
            break;
        }
        if !chosen.contains(&id) {
            chosen.push(id);
        }
    }
    chosen.sort();
    chosen
}

/// Capitán sugerido: el convocado con mejor overall (desempate por id).
pub fn suggested_captain(world: &World, players: &[PlayerId]) -> Option<PlayerId> {
    players.iter().copied().max_by(|a, b| {
        let overall = |id: PlayerId| world.player(id).map(|p| p.overall()).unwrap_or(0);
        overall(*a).cmp(&overall(*b)).then(b.cmp(a))
    })
}

// ---------------------------------------------------------------------------
// Convocatorias
// ---------------------------------------------------------------------------

/// Convocatoria agrupada por línea, para las pantallas.
///
/// Incluye sólo las líneas con convocados y ordena por overall dentro de cada
/// una (desempate por id).
pub fn grouped_callup(world: &World, selection: TeamId) -> Vec<(CallupLine, Vec<PlayerId>)> {
    let Some(squad) = world.national_squad(selection) else {
        return Vec::new();
    };
    let mut groups: Vec<(CallupLine, Vec<PlayerId>)> = Vec::new();
    for line in CallupLine::ALL {
        let mut players: Vec<PlayerId> = squad
            .players
            .iter()
            .copied()
            .filter(|id| player_line(world, *id) == line)
            .collect();
        players.sort_by(|a, b| {
            let overall = |id: PlayerId| world.player(id).map(|p| p.overall()).unwrap_or(0);
            overall(*b).cmp(&overall(*a)).then(a.cmp(b))
        });
        if !players.is_empty() {
            groups.push((line, players));
        }
    }
    groups
}

/// Crea la convocatoria de una selección si todavía no tiene una.
///
/// No toca convocatorias existentes: es la regla que protege la lista armada
/// por el usuario. Devuelve cuántos convocados quedaron.
pub fn ensure_callup(world: &mut World, selection: TeamId) -> Result<usize, String> {
    if !is_national_team(world, selection) {
        return Err(format!("{selection} no es una selección nacional"));
    }
    if world
        .national_squad(selection)
        .map(|squad| !squad.is_empty())
        .unwrap_or(false)
    {
        return Ok(world
            .national_squad(selection)
            .map(|squad| squad.len())
            .unwrap_or(0));
    }
    let players = best_callup(world, selection);
    if players.is_empty() {
        return Ok(0);
    }
    let captain = suggested_captain(world, &players);
    let season = world.meta.season;
    world.international.squads.insert(
        selection,
        NationalSquad {
            players,
            captain,
            updated_season: season,
            confirmed: false,
        },
    );
    Ok(world
        .national_squad(selection)
        .map(|squad| squad.len())
        .unwrap_or(0))
}

/// Completa las convocatorias de todas las selecciones que no tengan una.
///
/// Es determinista (recorre las selecciones ordenadas por confederación,
/// país e id) y **no pisa** convocatorias existentes: la del usuario queda
/// intacta. Devuelve cuántas selecciones recibieron convocatoria.
pub fn ensure_ai_callups(world: &mut World) -> usize {
    let selections: Vec<TeamId> = national_teams(world)
        .into_iter()
        .map(|national| national.team)
        .collect();
    let mut created = 0;
    for selection in selections {
        let empty = world
            .national_squad(selection)
            .map(|squad| squad.is_empty())
            .unwrap_or(true);
        if empty && ensure_callup(world, selection).unwrap_or(0) > 0 {
            created += 1;
        }
    }
    created
}

/// Auto-convocatoria del usuario: reemplaza la lista por la mejor balanceada.
///
/// Conserva el capitán si sigue convocado. Devuelve cuántos quedaron.
pub fn auto_callup(world: &mut World, selection: TeamId) -> Result<usize, String> {
    if !is_national_team(world, selection) {
        return Err(format!("{selection} no es una selección nacional"));
    }
    let players = best_callup(world, selection);
    if players.is_empty() {
        return Err("no hay jugadores elegibles para esa selección".into());
    }
    let previous_captain = world
        .national_squad(selection)
        .and_then(|squad| squad.captain);
    let captain = previous_captain
        .filter(|id| players.contains(id))
        .or_else(|| suggested_captain(world, &players));
    let season = world.meta.season;
    let squad = world.international.squads.entry(selection).or_default();
    squad.players = players;
    squad.captain = captain;
    squad.updated_season = season;
    squad.confirmed = false;
    Ok(squad.players.len())
}

/// Marca la convocatoria como confirmada (la lista se puede usar igual sin
/// estarlo, pero la confirmación es la firma del usuario).
pub fn confirm_callup(world: &mut World, selection: TeamId) -> Result<String, String> {
    let (empty, ready, len) = match world.national_squad(selection) {
        None => return Err(format!("{selection} no tiene convocatoria")),
        Some(squad) => (squad.is_empty(), squad.is_ready(world), squad.len()),
    };
    if empty {
        return Err("la convocatoria está vacía".into());
    }
    if !ready {
        return Err("la convocatoria tiene jugadores inexistentes o repetidos".into());
    }
    let limit = (world.international.config.callup_size as usize).clamp(1, MAX_CALLUP);
    if len > limit {
        return Err(format!(
            "la convocatoria tiene {len} jugadores (configurado {limit})"
        ));
    }
    let season = world.meta.season;
    if let Some(squad) = world.international.squads.get_mut(&selection) {
        squad.confirmed = true;
        squad.updated_season = season;
    }
    Ok(format!("convocatoria de {len} confirmada"))
}

/// Quita a un convocado y poda la alineación de la selección.
pub fn remove_callup(
    world: &mut World,
    lineups: &mut LineupBook,
    selection: TeamId,
    player: PlayerId,
) -> Result<String, String> {
    let name = world
        .player(player)
        .map(|footballer| footballer.name.clone())
        .unwrap_or_else(|| format!("#{}", player.0));
    world.remove_callup(selection, player)?;
    prune_lineup(lineups, world, selection);
    Ok(format!("{name} quitado de la convocatoria"))
}

/// Poda la alineación guardada de `selection` para que sólo tenga convocados.
///
/// Si la convocatoria quedó vacía se borra la alineación (no se rellena con el
/// plantel legacy de la selección, que ya no representa al equipo).
pub fn prune_lineup(lineups: &mut LineupBook, world: &World, selection: TeamId) {
    let Some(mut lineup) = lineups.get(selection).cloned() else {
        return;
    };
    let called: Vec<PlayerId> = world
        .national_squad(selection)
        .map(|squad| squad.players.clone())
        .unwrap_or_default();
    if called.is_empty() {
        lineups.remove(selection);
        return;
    }
    lineup.starters.retain(|id| called.contains(id));
    lineup.bench.retain(|id| called.contains(id));
    if lineup
        .captain
        .is_some_and(|id| !lineup.starters.contains(&id))
    {
        lineup.captain = None;
    }
    let formation = formation_of(world, selection);
    lineup.fix(world, selection, &formation);
    lineups.set(selection, lineup);
}

/// Poda la alineación de todas las selecciones del mundo (retiros, borrados).
pub fn prune_world_lineups(lineups: &mut LineupBook, world: &World) {
    for national in national_teams(world) {
        prune_lineup(lineups, world, national.team);
    }
}

// ---------------------------------------------------------------------------
// Textos de las pantallas
// ---------------------------------------------------------------------------

/// Etiqueta de un jugador convocado: `Nombre · POS (overall) · Club`.
pub fn player_label(world: &World, player: PlayerId) -> String {
    let Some(footballer) = world.player(player) else {
        return format!("Jugador #{}", player.0);
    };
    let club = footballer
        .team
        .map(|team| text::team_name(world, team))
        .unwrap_or_else(|| "Libre".into());
    format!(
        "{} · {} ({}) · {}",
        footballer.name,
        footballer.position.short(),
        footballer.overall(),
        club
    )
}

/// Etiqueta corta para el selector: club, competición, puesto, overall y
/// nacionalidad.
pub fn picker_label(world: &World, player: PlayerId) -> String {
    let Some(footballer) = world.player(player) else {
        return format!("Jugador #{}", player.0);
    };
    let (club, competition) = match footballer.team.and_then(|team| world.team(team)) {
        Some(team) => {
            let competition = world
                .competitions
                .values()
                .find(|competition| competition.teams.contains(&team.id))
                .map(|competition| competition.name.clone())
                .unwrap_or_else(|| team.country.clone());
            (team.name.clone(), competition)
        }
        None => ("Libre".into(), "Sin club".into()),
    };
    format!(
        "{} ({}) · {} · {} ({}) · {}",
        club,
        competition,
        footballer.name,
        footballer.position.short(),
        footballer.overall(),
        footballer.nationality
    )
}

/// Líneas de la convocatoria agrupada, con nombres y clubes.
pub fn callup_lines(world: &World, selection: TeamId) -> Vec<String> {
    let Some(squad) = world.national_squad(selection) else {
        return vec!["Convocatoria: vacía (armala con Auto-convocar o Convocar jugador).".into()];
    };
    let limit = (world.international.config.callup_size as usize).clamp(1, MAX_CALLUP);
    let captain = squad.captain;
    let mut lines = vec![format!(
        "Convocatoria: {}/{} · {}{}",
        squad.len(),
        limit,
        if squad.confirmed {
            "confirmada"
        } else {
            "sin confirmar"
        },
        captain
            .and_then(|id| world.player(id))
            .map(|player| format!(" · capitán {}", player.name))
            .unwrap_or_default()
    )];
    if squad.is_empty() {
        lines.push("Sin convocados todavía.".into());
        return lines;
    }
    for (line, players) in grouped_callup(world, selection) {
        lines.push(format!("{} ({}):", line.label(), players.len()));
        for id in players {
            let marker = if captain == Some(id) { " (C)" } else { "" };
            lines.push(format!("  · {}{}", player_label(world, id), marker));
        }
    }
    lines
}

/// Líneas del pool de elegibles (todos los clubes, copas y libres).
pub fn eligible_lines(world: &World, selection: TeamId, limit: usize) -> Vec<String> {
    let pool = eligible_players(world, selection);
    if pool.is_empty() {
        return vec!["Elegibles: ninguno (no hay jugadores de esa nacionalidad).".into()];
    }
    let free_agents = pool
        .iter()
        .filter(|id| {
            world
                .player(**id)
                .map(|player| player.team.is_none())
                .unwrap_or(false)
        })
        .count();
    let clubs = pool.len() - free_agents;
    let mut lines = vec![format!(
        "Elegibles: {} · {} en clubes · {} libres",
        pool.len(),
        clubs,
        free_agents
    )];
    for id in pool.iter().take(limit) {
        lines.push(format!("  · {}", player_label(world, *id)));
    }
    if pool.len() > limit {
        lines.push(format!("  … y {} más", pool.len() - limit));
    }
    lines
}

// ---------------------------------------------------------------------------
// Partidos de selección en carrera
// ---------------------------------------------------------------------------

/// Ventanas internacionales de una temporada de carrera.
///
/// Aproximan el calendario FIFA con cinco ventanas repartidas entre septiembre
/// y junio (la temporada arranca en julio). `Season` las usa para sacar los
/// partidos de clubes de esos días y programar ahí los de selecciones, así un
/// convocado no juega dos partidos el mismo día.
pub fn international_windows(season: i32) -> Vec<InternationalWindow> {
    [
        (season, 9, 1),
        (season, 10, 5),
        (season, 11, 9),
        (season + 1, 3, 15),
        (season + 1, 6, 1),
    ]
    .into_iter()
    .map(|(year, month, day)| InternationalWindow::new(GameDate::new(year, month, day), 7))
    .collect()
}

/// Resultado jugado fuera de la carrera (ventana) para un partido concreto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InjectedResult {
    /// Equipo del usuario que jugó el partido.
    pub team: TeamId,
    pub competition: CompetitionId,
    pub index: usize,
    pub result: rb_comp::MatchResult,
}

/// Historial de la selección dirigida, agregado por temporada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NationalRecord {
    pub season: i32,
    pub matches: u32,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    pub goals_for: u32,
    pub goals_against: u32,
}

impl NationalRecord {
    pub fn points(&self) -> u32 {
        self.wins * 3 + self.draws
    }

    pub fn label(&self) -> String {
        format!(
            "{}: {} PJ · {}G {}E {}P · {}-{} · {} pts",
            self.season,
            self.matches,
            self.wins,
            self.draws,
            self.losses,
            self.goals_for,
            self.goals_against,
            self.points()
        )
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("season".into(), Json::Num(self.season as f64)),
            ("matches".into(), Json::Num(self.matches as f64)),
            ("wins".into(), Json::Num(self.wins as f64)),
            ("draws".into(), Json::Num(self.draws as f64)),
            ("losses".into(), Json::Num(self.losses as f64)),
            ("goals_for".into(), Json::Num(self.goals_for as f64)),
            ("goals_against".into(), Json::Num(self.goals_against as f64)),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let number =
            |key: &str| -> u32 { j.get(key).and_then(Json::as_f64).unwrap_or(0.0).max(0.0) as u32 };
        Ok(Self {
            season: j.get("season").and_then(Json::as_f64).unwrap_or(0.0) as i32,
            matches: number("matches"),
            wins: number("wins"),
            draws: number("draws"),
            losses: number("losses"),
            goals_for: number("goals_for"),
            goals_against: number("goals_against"),
        })
    }
}

impl Career {
    /// Próximo partido de la selección dirigida, con competición e índice.
    pub fn next_national_fixture(&self) -> Option<(CompetitionId, usize, SeasonMatch)> {
        self.national_team.and_then(|team| self.fixture_for(team))
    }

    /// Próximo partido a jugar en la ventana: el de la selección si toca en la
    /// fecha en curso; si no, el del club. Devuelve también el equipo del
    /// usuario que juega.
    pub fn next_window_fixture(&self) -> Option<(TeamId, CompetitionId, usize, SeasonMatch)> {
        let date = self.next_date()?;
        if let Some((competition, index, scheduled)) = self.next_match_fixture() {
            if scheduled.date == date {
                return Some((self.team, competition, index, scheduled));
            }
        }
        let national = self.national_team?;
        let (competition, index, scheduled) = self.next_national_fixture()?;
        if scheduled.date == date {
            Some((national, competition, index, scheduled))
        } else {
            None
        }
    }

    /// Registra un partido de la selección en el historial agregado.
    pub fn register_national_match(
        &mut self,
        home: TeamId,
        away: TeamId,
        result: rb_comp::MatchResult,
    ) {
        let Some(national) = self.national_team else {
            return;
        };
        if home != national && away != national {
            return;
        }
        let (goals_for, goals_against) = if home == national {
            (result.home_goals, result.away_goals)
        } else {
            (result.away_goals, result.home_goals)
        };
        let season = self.season;
        let record = match self
            .national_records
            .iter_mut()
            .find(|record| record.season == season)
        {
            Some(record) => record,
            None => {
                self.national_records.push(NationalRecord {
                    season,
                    ..NationalRecord::default()
                });
                self.national_records.sort_by_key(|record| record.season);
                self.national_records.last_mut().expect("recién agregado")
            }
        };
        record.matches += 1;
        record.goals_for += goals_for as u32;
        record.goals_against += goals_against as u32;
        match goals_for.cmp(&goals_against) {
            std::cmp::Ordering::Greater => record.wins += 1,
            std::cmp::Ordering::Equal => record.draws += 1,
            std::cmp::Ordering::Less => record.losses += 1,
        }
    }

    /// Títulos de selección: campeón de una competición internacional en la
    /// temporada que está cerrando. Se llama antes de reiniciar la temporada.
    pub fn register_national_trophies(&mut self, world: &World, report: &rb_comp::SeasonReport) {
        let Some(national) = self.national_team else {
            return;
        };
        for champion in &report.champions {
            if champion.team != national {
                continue;
            }
            let Some(competition) = world.competition(champion.competition) else {
                continue;
            };
            if !rb_data::international::is_international_competition(competition) {
                continue;
            }
            if self.national_trophies.iter().any(|trophy| {
                trophy.season == self.season && trophy.competition == champion.competition
            }) {
                continue;
            }
            self.national_trophies.push(CareerTrophy {
                season: self.season,
                competition: champion.competition,
                name: competition.name.clone(),
            });
        }
    }

    /// Resumen de la selección para la semana de carrera: récord, títulos y
    /// próximo partido.
    pub fn national_summary_lines(&self, world: &World) -> Vec<String> {
        let Some(national) = self.national_team else {
            return vec!["Selección: no dirigís ninguna.".into()];
        };
        let name = text::team_name(world, national);
        let country = national_country(world, national)
            .map(|country| format!(" · {}", country.confederation.code()))
            .unwrap_or_default();
        let mut lines = vec![format!("Selección: {name}{country}")];
        if let Some((competition, _, scheduled)) = self.next_national_fixture() {
            let competition_name = world
                .competition(competition)
                .map(|competition| competition.name.clone())
                .unwrap_or_else(|| format!("Competición #{}", competition.0));
            let rival = if scheduled.home == national {
                scheduled.away
            } else {
                scheduled.home
            };
            lines.push(format!(
                "Próximo partido: {} · {} vs {} · {}",
                competition_name,
                scheduled.date,
                text::team_name(world, rival),
                if scheduled.home == national {
                    "local"
                } else {
                    "visitante"
                }
            ));
        }
        let record = self
            .national_records
            .iter()
            .find(|record| record.season == self.season);
        lines.push(match record {
            Some(record) => format!("Temporada actual · {}", record.label()),
            None => "Temporada actual: sin partidos jugados.".into(),
        });
        if !self.national_trophies.is_empty() {
            lines.push(format!(
                "Títulos de selección ({}): {}",
                self.national_trophies.len(),
                self.national_trophies
                    .iter()
                    .map(|trophy| format!("{} {}", trophy.name, trophy.season))
                    .collect::<Vec<_>>()
                    .join(" · ")
            ));
        }
        lines
    }
}

/// Líneas completas de la pantalla de convocatoria.
pub fn hub_lines(world: &World, career: &Career, lineups: &LineupBook) -> Vec<String> {
    let Some(national) = career.national_team else {
        return vec!["No dirigís ninguna selección todavía.".into()];
    };
    let mut lines = Vec::new();
    lines.extend(career.national_summary_lines(world));
    lines.push(String::new());
    lines.extend(callup_lines(world, national));
    lines.push(String::new());
    lines.push("Pool de elegibles".into());
    lines.extend(eligible_lines(world, national, 8));
    lines.push(String::new());
    lines.push(format!(
        "Alineación: {}",
        lineups.get_or_auto(world, national).summary(world)
    ));
    lines
}

/// Líneas con los partidos internacionales de la fecha en curso de una
/// carrera (ventana jugable).
pub fn window_lines(world: &World, career: &Career) -> Vec<String> {
    let Some((team, competition, _, scheduled)) = career.next_window_fixture() else {
        return Vec::new();
    };
    let competition_name = world
        .competition(competition)
        .map(|competition| competition.name.clone())
        .unwrap_or_default();
    vec![format!(
        "Ventana internacional · {} · {} vs {} · dirigís {}",
        competition_name,
        text::team_name(world, scheduled.home),
        text::team_name(world, scheduled.away),
        text::team_name(world, team)
    )]
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::international::national_teams;

    fn sample() -> (World, TeamId) {
        let world = World::sample();
        let selection = national_teams(&world)
            .into_iter()
            .find(|national| national.country.name == "Argentina")
            .or_else(|| national_teams(&world).into_iter().next())
            .expect("el mundo de ejemplo tiene selecciones")
            .team;
        (world, selection)
    }

    #[test]
    fn callup_shape_adds_up_and_scales() {
        assert_eq!(line_quotas(23), [3, 7, 8, 5]);
        assert_eq!(line_quotas(23).iter().sum::<usize>(), 23);
        for limit in 1..=MAX_CALLUP {
            assert_eq!(
                line_quotas(limit).iter().sum::<usize>(),
                limit,
                "el reparto por línea suma el tope en {limit}"
            );
        }
    }

    #[test]
    fn best_callup_is_balanced_deterministic_and_eligible() {
        let (mut world, selection) = sample();
        world.international.config.callup_size = 23;
        let first = best_callup(&world, selection);
        let second = best_callup(&world, selection);
        assert_eq!(first, second, "determinista");
        assert!(first.len() <= 23);
        assert!(first
            .iter()
            .all(|id| player_eligible(&world, selection, *id)));
        let mut unique = first.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), first.len(), "sin duplicados");
        let lines: std::collections::BTreeSet<CallupLine> =
            first.iter().map(|id| player_line(&world, *id)).collect();
        assert!(lines.contains(&CallupLine::Goalkeepers), "al menos un GK");
        assert!(lines.len() >= 2, "la convocatoria cubre varias líneas");
    }

    #[test]
    fn ensure_ai_callups_does_not_overwrite_the_user_squad() {
        let (mut world, selection) = sample();
        // El usuario arma una convocatoria con un solo jugador elegible.
        let player = eligible_players(&world, selection)[0];
        world.call_up(selection, player).unwrap();
        let user_squad = world.national_squad(selection).cloned().unwrap();

        let created = ensure_ai_callups(&mut world);
        assert!(created > 0, "completa las selecciones vacías");
        assert_eq!(
            world.national_squad(selection),
            Some(&user_squad),
            "la convocatoria del usuario no se pisa"
        );
        // Cada convocatoria nueva es válida y determinista.
        for national in national_teams(&world) {
            let squad = world.national_squad(national.team).expect("convocatoria");
            assert!(squad.is_ready(&world), "convocatoria válida");
            assert!(squad.players.len() <= MAX_CALLUP);
        }
        let again = ensure_ai_callups(&mut world);
        assert_eq!(again, 0, "idempotente");
    }

    #[test]
    fn auto_callup_replaces_and_prune_keeps_the_lineup_consistent() {
        let (mut world, selection) = sample();
        let mut lineups = LineupBook::new();
        let count = auto_callup(&mut world, selection).unwrap();
        assert!(count > 0);
        assert!(count <= world.international.config.callup_size as usize);
        let called = world.national_squad(selection).unwrap().players.clone();
        lineups.auto(&world, selection);
        let before = lineups.get(selection).cloned().unwrap();
        assert!(before.starters.iter().all(|id| called.contains(id)));

        // Quitar un convocado poda titulares y banco.
        let removed = called[0];
        remove_callup(&mut world, &mut lineups, selection, removed).unwrap();
        let remaining = world.national_squad(selection).unwrap().players.clone();
        let after = lineups.get(selection).unwrap();
        assert!(!after.starters.contains(&removed));
        assert!(!after.bench.contains(&removed));
        assert!(after.starters.iter().all(|id| remaining.contains(id)));
        assert!(after.bench.iter().all(|id| remaining.contains(id)));

        // Sin convocados la alineación se borra.
        for player in remaining {
            remove_callup(&mut world, &mut lineups, selection, player).unwrap();
        }
        assert!(lineups.get(selection).is_none());
    }

    #[test]
    fn confirm_requires_a_valid_callup() {
        let (mut world, selection) = sample();
        assert!(confirm_callup(&mut world, selection).is_err());
        auto_callup(&mut world, selection).unwrap();
        assert!(confirm_callup(&mut world, selection)
            .unwrap()
            .contains("confirmada"));
        assert!(world.national_squad(selection).unwrap().confirmed);
    }
}
