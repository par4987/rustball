//! Modos conectados desde el hub: fútbol reducido, draft, escalera y torneo
//! local.
//!
//! Cada modo guarda su estado de juego en una estructura propia dentro de
//! [`AppState`](crate::AppState); este módulo aporta la lógica (arrancar, jugar,
//! cerrar temporada, persistir) y las líneas que muestran las pantallas. Las
//! pantallas y sus menús viven en [`crate::screen`].
//!
//! Todos los modos se pueden guardar y recuperar en disco dentro del
//! directorio de partidas: `draft.json`, `ladder.json` y `local.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rb_comp::draft::{
    DraftFormation, DraftParticipant, DraftSpec, DraftState, DraftTournament,
};
use rb_comp::ladder::{LadderResult, LadderSeasonRecord, LadderSpec, LadderState};
use rb_comp::local::{
    HumanEntry, LocalTournamentFormat, LocalTournamentSpec, LocalTournamentState, MAX_HUMANS,
    MIN_HUMANS,
};
use rb_comp::{KnockoutBracket, MatchPhase, MatchResult};
use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_data::{CompetitionId, PlayerId, Position, TeamId, World};

use crate::contracts::{Injury, InjuryBook, InjuryBookMatchExt};
use crate::match_mode::{
    shootout, simulate_match, simulate_match_with_unavailable, team_strength,
};

// ---------------------------------------------------------------------------
// Nombres de archivo y utilidades
// ---------------------------------------------------------------------------

/// Archivo del draft en curso.
pub const DRAFT_FILE: &str = "draft.json";
/// Archivo de la escalera.
pub const LADDER_FILE: &str = "ladder.json";
/// Archivo del torneo local.
pub const LOCAL_FILE: &str = "local.json";

/// Ruta de un archivo de modo dentro del directorio de partidas.
fn mode_path(dir: &Path, file: &str) -> PathBuf {
    dir.join(file)
}

/// ¿Existe el guardado de `file` en `dir`?
fn save_exists(dir: &Path, file: &str) -> bool {
    mode_path(dir, file).is_file()
}

/// Escribe `json` como archivo JSON legible.
fn write_json(path: &Path, json: &Json) -> Result<PathBuf, String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
        }
    }
    std::fs::write(path, json.to_string_pretty())
        .map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

/// Lee y parsea un archivo JSON.
fn read_json(path: &Path) -> Result<Json, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
    rb_core::json::parse(&text).map_err(|e| format!("JSON inválido en {}: {e}", path.display()))
}

/// Nombre corto de un equipo para las listas.
fn team_name(world: &World, team: TeamId) -> String {
    crate::text::team_name(world, team)
}

/// Cantidad de equipos del mundo (los modos necesitan al menos dos).
fn world_has_teams(world: &World) -> bool {
    world.teams.len() >= 2
}

// ---------------------------------------------------------------------------
// Draft
// ---------------------------------------------------------------------------

/// Jugadores que muestra el tablero en la lista corta.
pub const DRAFT_SHORTLIST: usize = 16;
/// Opciones de presupuesto que rota la configuración (0 = sin tope).
pub const DRAFT_BUDGET_STEPS: [u32; 6] = [0, 300, 500, 700, 900, 1200];

/// Estado del modo draft: configuración, tablero en curso y torneo posterior.
#[derive(Debug, Clone)]
pub struct DraftMode {
    /// Configuración elegida en la pantalla de setup.
    pub spec: DraftSpec,
    /// Draft en curso (o terminado), si se arrancó.
    pub state: Option<DraftState>,
    /// Torneo posterior armado al cerrar el draft.
    pub tournament: Option<DraftTournament>,
    /// Filtro de puesto del tablero (`None` = todos).
    pub position_filter: Option<Position>,
    /// Lista corta cacheada del tablero, en orden de preferencia.
    pub shortlist: Vec<PlayerId>,
    /// Resumen del último pick (humano e IA).
    pub last_pick: Option<String>,
}

impl Default for DraftMode {
    fn default() -> Self {
        Self::new()
    }
}

impl DraftMode {
    pub fn new() -> Self {
        Self {
            spec: DraftSpec::default(),
            state: None,
            tournament: None,
            position_filter: None,
            shortlist: Vec::new(),
            last_pick: None,
        }
    }

    /// Ajusta la configuración al mundo: la liga de origen arranca en la
    /// primera competición para que el pool sea manejable.
    pub fn sync_world(&mut self, world: &World) {
        if self.spec.pool_filter.competition.is_none() {
            self.spec.pool_filter.competition = first_competition(world);
        }
    }

    /// Competiciones que rota el filtro de pool, en orden de id.
    fn pool_competitions(world: &World) -> Vec<CompetitionId> {
        let mut ids: Vec<CompetitionId> = world.competitions.keys().copied().collect();
        ids.sort();
        ids
    }

    /// Rota la liga de origen del pool: `dirección` 1 avanza, -1 retrocede.
    /// `None` (todo el mundo) queda entre la primera y la última.
    pub fn cycle_competition(&mut self, world: &World, direction: isize) {
        let ids = Self::pool_competitions(world);
        if ids.is_empty() {
            self.spec.pool_filter.competition = None;
            return;
        }
        let current = self
            .spec
            .pool_filter
            .competition
            .and_then(|current| ids.iter().position(|id| *id == current));
        let next = match current {
            Some(index) => {
                let target = index as isize + direction;
                if target < 0 || target >= ids.len() as isize {
                    None
                } else {
                    Some(ids[target as usize])
                }
            }
            None => Some(if direction >= 0 { ids[0] } else { ids[ids.len() - 1] }),
        };
        self.spec.pool_filter.competition = next;
    }

    /// Etiqueta de la liga de origen.
    pub fn competition_label(&self, world: &World) -> String {
        match self.spec.pool_filter.competition {
            Some(id) => world
                .competition(id)
                .map(|competition| competition.name.clone())
                .unwrap_or_else(|| format!("competición #{id}")),
            None => "todo el mundo".into(),
        }
    }

    /// Jugadores del pool con el filtro actual, sin contar los ya elegidos.
    pub fn available(&self) -> usize {
        self.state
            .as_ref()
            .map(|state| state.available_players().len())
            .unwrap_or(0)
    }

    /// Recalcula la lista corta del tablero: los mejores disponibles para cada
    /// puesto libre (dos por puesto, para que ningún puesto quede sin opción),
    /// filtrados por puesto y completados con los mejores por media.
    pub fn refresh_shortlist(&mut self) {
        let Some(state) = &self.state else {
            self.shortlist.clear();
            return;
        };
        let formation = &state.spec.formation;
        let free: Vec<Position> = state
            .human
            .slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                if slot.is_none() {
                    formation.slots.get(index).copied()
                } else {
                    None
                }
            })
            .collect();
        let mut available: Vec<_> = state
            .available_players()
            .into_iter()
            .filter(|player| {
                self.position_filter
                    .map(|wanted| player.positions.contains(&wanted) || player.primary == wanted)
                    .unwrap_or(true)
            })
            .collect();
        available.sort_by(|a, b| b.overall.cmp(&a.overall).then(a.id.cmp(&b.id)));
        let mut chosen: Vec<PlayerId> = Vec::new();
        for slot in &free {
            let mut best: Vec<&rb_comp::draft::DraftPlayer> = available
                .iter()
                .copied()
                .filter(|player| player.can_play(*slot))
                .collect();
            best.sort_by(|a, b| b.overall.cmp(&a.overall).then(a.id.cmp(&b.id)));
            for player in best.into_iter().take(2) {
                if !chosen.contains(&player.id) {
                    chosen.push(player.id);
                }
            }
        }
        for player in &available {
            if chosen.len() >= DRAFT_SHORTLIST {
                break;
            }
            if !chosen.contains(&player.id) {
                chosen.push(player.id);
            }
        }
        chosen.truncate(DRAFT_SHORTLIST);
        self.shortlist = chosen;
    }

    /// Rota el filtro de puesto del tablero: todos → GK → DEF → MED → DEL.
    pub fn cycle_position_filter(&mut self) {
        self.position_filter = match self.position_filter {
            None => Some(Position::Gk),
            Some(Position::Gk) => Some(Position::Cb),
            Some(position) if position.is_defender() => Some(Position::Cmf),
            Some(position) if position.is_midfielder() => Some(Position::Cf),
            Some(_) => None,
        };
        self.refresh_shortlist();
    }

    /// Etiqueta del filtro de puesto.
    pub fn position_filter_label(&self) -> &'static str {
        match self.position_filter {
            None => "todos",
            Some(position) if position.is_goalkeeper() => "arqueros",
            Some(position) if position.is_defender() => "defensores",
            Some(position) if position.is_midfielder() => "medios",
            Some(_) => "delanteros",
        }
    }

    /// Arranca el draft con la configuración elegida y resuelve los picks de
    /// la IA hasta que le toca al humano.
    pub fn start(&mut self, world: &World, seed: u64) -> Result<String, String> {
        if !world_has_teams(world) {
            return Err("el mundo necesita al menos dos equipos".into());
        }
        // Sin liga de origen el pool es el mundo entero: con mundos grandes la
        // IA del draft no termina en tiempo razonable.
        if self.spec.pool_filter.competition.is_none() && world.players.len() > 4_000 {
            return Err(
                "elegí una liga de origen: con todo el mundo el pool es demasiado grande".into(),
            );
        }
        self.spec.seed = seed;
        let mut state = DraftState::start(world, self.spec.clone())?;
        let ai = resolve_ai_picks(&mut state)?;
        let message = format!(
            "draft iniciado: {} jugadores en el pool · {} pick(s) de la IA",
            state.pool.len(),
            ai.len()
        );
        self.state = Some(state);
        self.tournament = None;
        self.last_pick = None;
        self.refresh_shortlist();
        Ok(message)
    }

    /// Elige un jugador para el humano y deja que la IA responda.
    pub fn pick(&mut self, player: PlayerId) -> Result<String, String> {
        let state = self.state.as_mut().ok_or("no hay draft en curso")?;
        let pick = state.pick(player)?;
        let name = state
            .player(pick.player)
            .map(|player| player.name.clone())
            .unwrap_or_else(|| format!("#{}", pick.player.0));
        let mut message = format!(
            "elegiste a {name} ({}, media {})",
            state.spec.formation.slots[pick.slot as usize].short(),
            state.player(pick.player).map(|p| p.overall).unwrap_or(0)
        );
        let ai = resolve_ai_picks(state)?;
        for pick in &ai {
            let name = state
                .player(pick.player)
                .map(|player| player.name.clone())
                .unwrap_or_else(|| format!("#{}", pick.player.0));
            message.push_str(&format!(" · IA: {name}"));
        }
        if state.is_finished() {
            message.push_str(" · draft terminado");
        }
        self.last_pick = Some(message.clone());
        self.refresh_shortlist();
        Ok(message)
    }

    /// Elige el mejor candidato de la lista corta que se pueda fichar.
    pub fn pick_best(&mut self) -> Result<String, String> {
        let Some(state) = &self.state else {
            return Err("no hay draft en curso".into());
        };
        let mut chosen = None;
        for id in &self.shortlist {
            let mut probe = state.clone();
            if probe.pick(*id).is_ok() {
                chosen = Some(*id);
                break;
            }
        }
        match chosen {
            Some(id) => self.pick(id),
            None => Err("no hay candidato que encaje en el once".into()),
        }
    }

    /// ¿El tablero está completo y se puede armar el torneo posterior?
    pub fn is_finished(&self) -> bool {
        self.state.as_ref().map(|state| state.is_finished()).unwrap_or(false)
    }

    /// Arma el torneo posterior: 2 = final única, 4 u 8 = mini torneo.
    pub fn build_tournament(&mut self, teams: u8) -> Result<String, String> {
        let state = self.state.as_mut().ok_or("no hay draft en curso")?;
        let tournament = match teams {
            2 => state.build_final()?,
            4 | 8 => state.build_tournament(teams)?,
            other => return Err(format!("torneo de {other} equipos no soportado")),
        };
        // Torneo nuevo: el parte médico arranca vacío (los ids sintéticos se
        // reutilizan entre torneos y las bajas viejas no aplican).
        state.injuries.clear();
        let label = tournament.format.label();
        self.tournament = Some(tournament);
        Ok(format!("torneo armado: {label}"))
    }

    /// Juega la ronda actual del torneo posterior (todas sus series).
    pub fn play_tournament_round(&mut self, seed: u64) -> Result<String, String> {
        let state = self.state.as_mut().ok_or("no hay draft en curso")?;
        let tournament = self.tournament.as_mut().ok_or("no hay torneo en curso")?;
        let round = tournament.bracket.current_round();
        let ties = tournament
            .bracket
            .rounds
            .get(round)
            .map(|round| round.ties.len())
            .unwrap_or(0);
        let human_team = tournament.human().map(|participant| participant.team);
        // Media de cada jugador del pool: con ella se recalcula la fuerza del
        // once humano cuando tiene bajas.
        let overalls: BTreeMap<PlayerId, u8> = state
            .pool
            .iter()
            .map(|player| (player.id, player.overall))
            .collect();
        let mut played = 0;
        for tie in 0..ties {
            if play_bracket_tie(
                &mut tournament.bracket,
                &tournament.participants,
                &mut state.injuries,
                human_team,
                &overalls,
                round,
                tie,
                seed,
            )? {
                played += 1;
            }
        }
        let mut message = format!("{} serie(s) jugadas en la ronda {}", played, round + 1);
        if tournament.bracket.is_complete() {
            let champion = tournament
                .bracket
                .champion()
                .and_then(|team| tournament.participant(team))
                .map(|participant| participant.name.clone())
                .unwrap_or_else(|| "sin campeón".into());
            message.push_str(&format!(" · campeón: {champion}"));
        }
        Ok(message)
    }

    /// Juega el torneo posterior completo.
    pub fn simulate_tournament(&mut self, seed: u64) -> Result<String, String> {
        if self.tournament.is_none() {
            return Err("no hay torneo en curso".into());
        }
        let mut guard = 0;
        loop {
            guard += 1;
            if guard > 32 {
                return Err("el torneo no termina".into());
            }
            let complete = self
                .tournament
                .as_ref()
                .map(|tournament| tournament.bracket.is_complete())
                .unwrap_or(true);
            if complete {
                break;
            }
            self.play_tournament_round(seed.wrapping_add(guard as u64))?;
        }
        let tournament = self.tournament.as_ref().expect("torneo en curso");
        let champion = tournament
            .bracket
            .champion()
            .and_then(|team| tournament.participant(team))
            .map(|participant| participant.name.clone())
            .unwrap_or_else(|| "sin campeón".into());
        Ok(format!("torneo terminado · campeón: {champion}"))
    }

    /// Rota la formación del draft entre 4-4-2 y 4-3-3.
    pub fn cycle_formation(&mut self) {
        self.spec.formation = if self.spec.formation.slots == DraftFormation::classic_442().slots {
            DraftFormation::classic_433()
        } else {
            DraftFormation::classic_442()
        };
    }

    /// Rota el presupuesto de la lista de pasos.
    pub fn cycle_budget(&mut self) {
        let index = DRAFT_BUDGET_STEPS
            .iter()
            .position(|step| *step == self.spec.pool_filter.budget)
            .unwrap_or(0);
        self.spec.pool_filter.budget = DRAFT_BUDGET_STEPS[(index + 1) % DRAFT_BUDGET_STEPS.len()];
    }

    /// Rota el nivel del pool (mínimo y máximo juntos para no invertirlos).
    pub fn cycle_level(&mut self, min: bool, direction: isize) {
        let filter = &mut self.spec.pool_filter;
        if min {
            filter.min_level = (filter.min_level as isize + direction).clamp(1, 99) as u8;
            filter.max_level = filter.max_level.max(filter.min_level);
        } else {
            filter.max_level = (filter.max_level as isize + direction).clamp(1, 99) as u8;
            filter.min_level = filter.min_level.min(filter.max_level);
        }
    }

    /// Guarda el draft en `dir/draft.json`.
    pub fn save(&self, dir: &Path) -> Result<PathBuf, String> {
        let state = self.state.as_ref().ok_or("no hay draft para guardar")?;
        let path = mode_path(dir, DRAFT_FILE);
        state.save(&path)?;
        Ok(path)
    }

    /// ¿Hay un draft guardado en `dir`?
    pub fn has_save(dir: &Path) -> bool {
        save_exists(dir, DRAFT_FILE)
    }

    /// Recupera el draft guardado y lo deja listo para seguir.
    pub fn load(&mut self, dir: &Path) -> Result<String, String> {
        let path = mode_path(dir, DRAFT_FILE);
        let state = DraftState::load(&path)?;
        let message = format!(
            "draft recuperado: ronda {} · {} picks",
            state.current_round() + 1,
            state.picks_made()
        );
        self.spec = state.spec.clone();
        self.state = Some(state);
        self.tournament = None;
        self.last_pick = None;
        self.refresh_shortlist();
        Ok(message)
    }

    // -- líneas de las pantallas -------------------------------------------

    /// Líneas de la configuración del draft.
    pub fn setup_lines(&self, world: &World, save_dir: &Path) -> Vec<String> {
        let spec = &self.spec;
        let mut lines = vec![
            format!(
                "Liga de origen: {} · nivel {}..{} · presupuesto {}",
                self.competition_label(world),
                spec.pool_filter.min_level,
                spec.pool_filter.max_level,
                if spec.pool_filter.budget == 0 {
                    "sin tope".to_string()
                } else {
                    spec.pool_filter.budget.to_string()
                }
            ),
            format!(
                "{} ronda(s) · {} picks · formación {} ({} defensores, {} medios, {} delanteros)",
                spec.rounds,
                spec.total_picks(),
                spec.formation.slots.len(),
                spec.formation.line_counts().1,
                spec.formation.line_counts().2,
                spec.formation.line_counts().3
            ),
            format!(
                "Primer pick: {} · semilla {}",
                if spec.human_first { "humano" } else { "IA" },
                spec.seed
            ),
            {
                let problems = spec.validate();
                if problems.is_empty() {
                    "Validación: listo para arrancar.".into()
                } else {
                    format!("⚠ {}", problems.join("; "))
                }
            },
        ];
        if let Some(state) = &self.state {
            lines.push(format!(
                "Draft en curso: ronda {} · {} picks · {} disponibles",
                state.current_round() + 1,
                state.picks_made(),
                state.available_players().len()
            ));
        }
        if Self::has_save(save_dir) {
            lines.push("Hay un draft guardado en disco: se puede reanudar.".into());
        }
        lines
    }

    /// Líneas del tablero de elección.
    pub fn board_lines(&self) -> Vec<String> {
        let Some(state) = &self.state else {
            return vec!["No hay draft en curso: arrancá uno desde la configuración.".into()];
        };
        let mut lines = vec![
            format!(
                "Ronda {}/{} · pick {}/{} · turno: {}",
                state.current_round() + 1,
                state.spec.rounds,
                state.picks_made() + 1,
                state.total_picks(),
                state
                    .current_side()
                    .map(|side| side.label())
                    .unwrap_or("terminado")
            ),
            format!(
                "Pool: {} disponibles de {} · filtro {}",
                state.available_players().len(),
                state.pool.len(),
                self.position_filter_label()
            ),
            format!(
                "Tu once: {} · media {} · gastado {}{}",
                state.human.filled(),
                squad_average(state, state.human.slots.iter().flatten().copied()),
                state.human.spent,
                match state.spec.pool_filter.budget {
                    0 => String::new(),
                    budget => format!("/{budget}"),
                }
            ),
            format!(
                "IA: {} · media {} · gastado {}",
                state.ai.filled(),
                squad_average(state, state.ai.slots.iter().flatten().copied()),
                state.ai.spent
            ),
        ];
        if let Some(message) = &self.last_pick {
            lines.push(message.clone());
        }
        if state.is_finished() {
            for side in [rb_comp::draft::DraftSide::Human, rb_comp::draft::DraftSide::Ai] {
                let problems = state.validate_squad(side);
                if !problems.is_empty() {
                    lines.push(format!("⚠ {}: {}", side.label(), problems.join("; ")));
                }
            }
        }
        lines
    }

    /// Líneas del torneo posterior.
    pub fn tournament_lines(&self) -> Vec<String> {
        let Some(tournament) = &self.tournament else {
            return vec!["No hay torneo armado.".into()];
        };
        let mut lines = vec![format!("Formato: {}", tournament.format.label())];
        for participant in &tournament.participants {
            lines.push(format!(
                "· {} ({}) · fuerza {}",
                participant.name,
                participant.role.label(),
                participant.strength
            ));
        }
        lines.push(String::new());
        lines.extend(bracket_lines(&tournament.bracket, |team| {
            tournament
                .participant(team)
                .map(|participant| participant.name.clone())
                .unwrap_or_else(|| format!("Equipo {}", team.0))
        }));
        if let Some(champion) = tournament.bracket.champion() {
            let name = tournament
                .participant(champion)
                .map(|participant| participant.name.clone())
                .unwrap_or_else(|| format!("Equipo {}", champion.0));
            lines.push(format!("Campeón: {name}"));
        }
        lines
    }
}

/// Resuelve los picks de la IA hasta el próximo turno humano.
fn resolve_ai_picks(state: &mut DraftState) -> Result<Vec<rb_comp::draft::DraftPick>, String> {
    let mut picks = Vec::new();
    let mut guard = 0;
    while state.current_side() == Some(rb_comp::draft::DraftSide::Ai) {
        guard += 1;
        if guard > 64 {
            return Err("la IA no deja de elegir".into());
        }
        picks.push(state.ai_pick()?);
    }
    Ok(picks)
}

/// Media del once a partir de los ids elegidos.
fn squad_average(state: &DraftState, ids: impl Iterator<Item = PlayerId>) -> u32 {
    let mut total = 0u32;
    let mut count = 0u32;
    for id in ids {
        if let Some(player) = state.player(id) {
            total += player.overall as u32;
            count += 1;
        }
    }
    total.checked_div(count).unwrap_or(0)
}

/// Primera competición del mundo por id (liga de origen por defecto).
fn first_competition(world: &World) -> Option<CompetitionId> {
    world.competitions.keys().copied().min()
}

/// Juega la serie `tie` de la ronda `round` de una llave con un modelo por
/// fuerza de plantel y semilla. Devuelve `true` si jugó algún partido.
///
/// El torneo posterior del draft no juega con el motor de partidos: resuelve
/// cada cruce por la fuerza del once. El parte médico se aplica igual, adaptado:
///
/// - antes del partido, los lesionados del equipo humano no suman a su fuerza;
/// - después, se descuenta el partido a sus bajas vigentes y se sortea una
///   lesión nueva de forma determinista (misma semilla, mismo resultado), que es
///   el parte que el motor no puede dar acá.
#[allow(clippy::too_many_arguments)]
fn play_bracket_tie(
    bracket: &mut KnockoutBracket,
    participants: &[DraftParticipant],
    book: &mut InjuryBook,
    human_team: Option<TeamId>,
    overalls: &BTreeMap<PlayerId, u8>,
    round: usize,
    tie: usize,
    seed: u64,
) -> Result<bool, String> {
    let (team_a, team_b, expected, played, winner) = {
        let t = bracket
            .rounds
            .get(round)
            .and_then(|round| round.ties.get(tie))
            .ok_or("serie inexistente")?;
        (t.team_a, t.team_b, t.expected_legs, t.legs.len(), t.winner)
    };
    if winner.is_some() || played >= expected as usize {
        return Ok(false);
    }
    let (Some(team_a), Some(team_b)) = (team_a, team_b) else {
        return Err("serie sin ambos equipos".into());
    };
    // Si el humano juega esta serie se sigue su parte médico.
    let tracked = human_team.filter(|team| *team == team_a || *team == team_b);
    let unavailable = tracked
        .map(|team| book.unavailable(team))
        .unwrap_or_default();
    let strength = |team: TeamId| -> u32 {
        let Some(participant) = participants
            .iter()
            .find(|participant| participant.team == team)
        else {
            return 0;
        };
        if Some(team) == tracked && !unavailable.is_empty() {
            participant
                .players
                .iter()
                .filter(|id| !unavailable.contains(id))
                .filter_map(|id| overalls.get(id))
                .map(|overall| *overall as u32)
                .sum()
        } else {
            participant.strength
        }
    };
    let (home, away) = if played % 2 == 0 {
        (team_a, team_b)
    } else {
        (team_b, team_a)
    };
    let result = strength_result(
        seed.wrapping_add((round as u64) * 101 + tie as u64),
        home,
        strength(home),
        away,
        strength(away),
    );
    let result = if played + 1 == expected as usize && result.winner(home, away).is_none() {
        let (hp, ap) = shootout(seed.wrapping_add(7), home, away);
        result.with_penalties(hp, ap)
    } else {
        result
    };
    bracket.record_leg(round, tie, result)?;
    if let Some(team) = tracked {
        // Primero descuenta el partido jugado y después registra la lesión
        // nueva: así no se descuenta en el mismo partido en que ocurrió.
        book.tick(team);
        register_postseason_injury(book, participants, overalls, team, seed, round, tie, played);
    }
    Ok(true)
}

/// Registra una lesión nueva del equipo humano en una serie del torneo
/// posterior, sorteada de forma determinista a partir de la semilla de la serie.
// Los ocho parámetros describen una sola serie; agruparlos en un struct
// artificial los escondería sin ganar claridad.
#[allow(clippy::too_many_arguments)]
fn register_postseason_injury(
    book: &mut InjuryBook,
    participants: &[DraftParticipant],
    overalls: &BTreeMap<PlayerId, u8>,
    team: TeamId,
    seed: u64,
    round: usize,
    tie: usize,
    leg: usize,
) {
    let Some(participant) = participants
        .iter()
        .find(|participant| participant.team == team)
    else {
        return;
    };
    let healthy: Vec<PlayerId> = participant
        .players
        .iter()
        .filter(|id| overalls.contains_key(id) && book.injury(team, **id).is_none())
        .copied()
        .collect();
    if healthy.is_empty() {
        return;
    }
    let mut rng = Rng::from_parts(
        seed.wrapping_add((round as u64) * 101 + tie as u64),
        leg as u64 + 1,
    );
    if let Some(injury) = Injury::roll(&mut rng, 0.20) {
        if let Some(player) = rng.pick(&healthy) {
            book.register(team, *player, injury);
        }
    }
}

/// Marcador determinista a partir de la fuerza de cada equipo.
fn strength_result(
    seed: u64,
    home: TeamId,
    home_strength: u32,
    away: TeamId,
    away_strength: u32,
) -> MatchResult {
    let mut rng = Rng::from_parts(seed, home.0 as u64 ^ ((away.0 as u64) << 32));
    let diff = home_strength as f32 - away_strength as f32;
    // La fuerza suma las medias de once jugadores: la diferencia se lleva a
    // goles esperados de un partido parejo.
    let home_lambda = (1.35 + diff / 180.0).clamp(0.2, 4.5);
    let away_lambda = (1.15 - diff / 180.0).clamp(0.2, 4.5);
    let home_goals = poisson(&mut rng, home_lambda);
    let away_goals = poisson(&mut rng, away_lambda);
    MatchResult::new(home_goals, away_goals)
}

/// Muestreo de Poisson por transformada inversa (Knuth).
fn poisson(rng: &mut Rng, lambda: f32) -> u8 {
    let limit = (-lambda).exp();
    let mut k: u8 = 0;
    let mut product = 1.0f32;
    loop {
        product *= rng.next_f32().max(f32::MIN_POSITIVE);
        if product <= limit || k >= 9 {
            break;
        }
        k += 1;
    }
    k
}

/// Líneas de una llave eliminatoria con los nombres ya resueltos.
pub fn bracket_lines<F>(bracket: &KnockoutBracket, name: F) -> Vec<String>
where
    F: Fn(TeamId) -> String,
{
    let mut lines = Vec::new();
    for round in &bracket.rounds {
        lines.push(format!("{}:", round.name));
        for tie in &round.ties {
            let a = tie.team_a.map(&name).unwrap_or_else(|| "?".into());
            let b = tie.team_b.map(&name).unwrap_or_else(|| "?".into());
            let score = if tie.legs.is_empty() {
                "-".to_string()
            } else {
                let (ga, gb) = tie.aggregate();
                format!("{ga}-{gb}")
            };
            let winner = match tie.winner {
                Some(winner) if tie.team_a == Some(winner) => format!(" · gana {a}"),
                Some(winner) if tie.team_b == Some(winner) => format!(" · gana {b}"),
                _ => String::new(),
            };
            lines.push(format!("  {a} {score} {b}{winner}"));
        }
    }
    lines
}

// ---------------------------------------------------------------------------
// Escalera
// ---------------------------------------------------------------------------

/// Estado del modo escalera.
#[derive(Debug, Clone)]
pub struct LadderMode {
    /// Escalera en curso (división, temporada, historial).
    pub state: Option<LadderState>,
    /// Equipo del jugador en la escalera.
    pub team: Option<TeamId>,
    /// Resumen del último partido jugado.
    pub last: Option<String>,
}

impl Default for LadderMode {
    fn default() -> Self {
        Self::new()
    }
}

impl LadderMode {
    pub fn new() -> Self {
        Self {
            state: None,
            team: None,
            last: None,
        }
    }

    /// Arranca una escalera nueva en la última división con el equipo dado.
    pub fn start(&mut self, world: &World, team: Option<TeamId>, seed: u64) -> Result<String, String> {
        if !world_has_teams(world) {
            return Err("el mundo necesita al menos dos equipos".into());
        }
        let team = team
            .filter(|team| world.team(*team).is_some())
            .or_else(|| world.teams.keys().next().copied())
            .ok_or("no hay equipos en el mundo")?;
        let state = LadderState::new(LadderSpec::default(), seed)?;
        let message = format!(
            "escalera iniciada en la división {} · {} partidos por temporada",
            state.division,
            state.match_count()
        );
        self.team = Some(team);
        self.state = Some(state);
        self.last = None;
        Ok(message)
    }

    /// Equipo del jugador (o el primero del mundo si no se eligió).
    pub fn team(&self, world: &World) -> Option<TeamId> {
        self.team
            .filter(|team| world.team(*team).is_some())
            .or_else(|| world.teams.keys().next().copied())
    }

    /// Rival del próximo partido: un equipo del mundo con la fuerza que pide
    /// la dificultad del calendario. Determinista por semilla del partido.
    pub fn rival(&self, world: &World) -> Option<TeamId> {
        let state = self.state.as_ref()?;
        let next = state.next_match()?;
        let own = self.team(world);
        let target = 42 + rb_comp::ladder::difficulty_level(next.rival_difficulty) as i32 * 8;
        let mut candidates: Vec<TeamId> = world
            .teams
            .keys()
            .copied()
            .filter(|team| Some(*team) != own)
            .collect();
        candidates.sort_by_key(|team| {
            (
                (team_strength(world, *team) as i32 - target).abs(),
                team.0,
            )
        });
        candidates.first().copied()
    }

    /// Juega el próximo partido del calendario con el motor de partidos.
    ///
    /// Antes de jugar, los lesionados del parte médico de la escalera
    /// ([`LadderState::injuries`]) quedan fuera de la alineación; después se
    /// descuenta el partido a las bajas vigentes y se registran las lesiones
    /// nuevas. El libro se guarda con la escalera, así sobrevive a reanudar.
    pub fn play_next(&mut self, world: &World) -> Result<String, String> {
        let next = self
            .state
            .as_ref()
            .ok_or("no hay escalera en curso")?
            .next_match()
            .ok_or("la temporada ya tiene todos los partidos jugados")?;
        let home = self.team(world).ok_or("no hay equipo para jugar")?;
        let away = self
            .rival(world)
            .ok_or("no hay rival disponible en el mundo")?;
        let rules = rb_data::CompetitionRules::standard();
        let unavailable = self
            .state
            .as_ref()
            .map(|state| state.injuries.unavailable(home))
            .unwrap_or_default();
        let (report, injuries) =
            simulate_match_with_unavailable(world, home, away, &rules, next.seed, &unavailable);
        let result = if report.home_goals > report.away_goals {
            LadderResult::Win
        } else if report.home_goals < report.away_goals {
            LadderResult::Loss
        } else {
            LadderResult::Draw
        };
        let index = next.index;
        let state = self.state.as_mut().ok_or("no hay escalera en curso")?;
        state.record_result(index, result)?;
        state.injuries.record_match(&[home], &injuries);
        let message = format!(
            "{} {} {} {} · {} · {}/{} pts",
            team_name(world, home),
            report.home_goals,
            report.away_goals,
            team_name(world, away),
            result.letter(),
            state.points,
            state.spec.promote_at
        );
        self.last = Some(message.clone());
        Ok(message)
    }

    /// Cierra la temporada cuando ya se jugó todo: aplica ascenso/descenso.
    pub fn close_season(&mut self) -> Result<String, String> {
        let state = self.state.as_mut().ok_or("no hay escalera en curso")?;
        let record = state.finish_season()?;
        Ok(season_record_line(&record))
    }

    /// ¿La temporada está completa?
    pub fn season_complete(&self) -> bool {
        self.state
            .as_ref()
            .map(|state| state.is_season_complete())
            .unwrap_or(false)
    }

    /// Guarda la escalera en `dir/ladder.json`.
    pub fn save(&self, dir: &Path) -> Result<PathBuf, String> {
        let state = self.state.as_ref().ok_or("no hay escalera para guardar")?;
        write_json(&mode_path(dir, LADDER_FILE), &state.to_json())
    }

    /// ¿Hay una escalera guardada en `dir`?
    pub fn has_save(dir: &Path) -> bool {
        save_exists(dir, LADDER_FILE)
    }

    /// Recupera la escalera guardada.
    pub fn load(&mut self, dir: &Path) -> Result<String, String> {
        let state = LadderState::from_json(&read_json(&mode_path(dir, LADDER_FILE))?)?;
        let message = format!(
            "escalera recuperada: temporada {} · división {} · {} pts",
            state.season, state.division, state.points
        );
        self.state = Some(state);
        self.last = None;
        Ok(message)
    }

    /// Líneas del hub: división, temporada, calendario e historial.
    pub fn lines(&self, world: &World) -> Vec<String> {
        let Some(state) = &self.state else {
            return vec![
                "No hay escalera en curso: arrancá una con «Nueva escalera».".into(),
                format!(
                    "Cada temporada son {} partidos; con {} puntos se asciende y con {} o menos se desciende.",
                    LadderSpec::default().matches_per_season,
                    LadderSpec::default().promote_at,
                    LadderSpec::default().relegate_at
                ),
            ];
        };
        let mut lines = vec![
            format!(
                "División {} de 10 · temporada {} · {} puntos ({}G {}E {}P)",
                state.division, state.season, state.points, state.wins, state.draws, state.losses
            ),
            format!(
                "Umbrales: asciende con {} · desciende con {} o menos · faltan {} partidos",
                state.spec.promote_at,
                state.spec.relegate_at,
                state.remaining()
            ),
            format!(
                "Veredicto si cerrara hoy: {}",
                state.evaluate().label()
            ),
        ];
        if let Some(team) = self.team(world) {
            lines.push(format!("Tu equipo: {}", team_name(world, team)));
        }
        lines.push(String::new());
        lines.push("CALENDARIO DE LA TEMPORADA".into());
        for m in state.schedule() {
            let marker = match m.result {
                Some(result) => format!("{} ({})", result.letter(), m.points()),
                None => "pendiente".into(),
            };
            lines.push(format!(
                "  {}. {} · {}",
                m.index + 1,
                m.rival_difficulty.label(),
                marker
            ));
        }
        if let Some(next) = state.next_match() {
            if let Some(rival) = self.rival(world) {
                lines.push(format!(
                    "Próximo rival: {} · {}",
                    team_name(world, rival),
                    next.rival_difficulty.label()
                ));
            }
        }
        if !state.history.is_empty() {
            lines.push(String::new());
            lines.push("HISTORIAL".into());
            for record in state.history.iter().rev().take(6) {
                lines.push(format!("  {}", season_record_line(record)));
            }
        }
        if let Some(last) = &self.last {
            lines.push(String::new());
            lines.push(last.clone());
        }
        lines
    }
}

/// Texto de una temporada cerrada de la escalera.
fn season_record_line(record: &LadderSeasonRecord) -> String {
    format!(
        "Temporada {} · división {} → {} · {} pts ({}G {}E {}P) · {}",
        record.season,
        record.division,
        record.next_division,
        record.points,
        record.wins,
        record.draws,
        record.losses,
        record.verdict.label()
    )
}

// ---------------------------------------------------------------------------
// Torneo local
// ---------------------------------------------------------------------------

/// Estado del modo torneo local.
#[derive(Debug, Clone)]
pub struct LocalMode {
    /// Configuración elegida en la pantalla de setup.
    pub spec: LocalTournamentSpec,
    /// Torneo en curso, si se arrancó.
    pub state: Option<LocalTournamentState>,
    /// Último partido jugado.
    pub last: Option<String>,
}

impl Default for LocalMode {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalMode {
    pub fn new() -> Self {
        Self {
            spec: LocalTournamentSpec::default(),
            state: None,
            last: None,
        }
    }

    /// Ajusta la configuración al mundo: dos humanos con sus equipos por
    /// defecto.
    pub fn sync_world(&mut self, world: &World) {
        if self.spec.players.is_empty() {
            let teams: Vec<TeamId> = world.teams.keys().copied().take(MAX_HUMANS).collect();
            for (index, team) in teams.iter().take(2).enumerate() {
                self.spec
                    .players
                    .push(HumanEntry::new(format!("Jugador {}", index + 1), *team));
            }
        }
    }

    /// Rota el formato del torneo.
    pub fn cycle_format(&mut self) {
        let all = LocalTournamentFormat::ALL;
        let index = all
            .iter()
            .position(|format| *format == self.spec.format)
            .unwrap_or(0);
        self.spec.format = all[(index + 1) % all.len()];
    }

    /// Suma o resta un humano (entre 2 y 4 y con vuelta). Al sumar se asigna
    /// el primer equipo libre.
    pub fn cycle_humans(&mut self, world: &World, delta: isize) {
        let current = self.spec.players.len() as isize;
        let range = (MAX_HUMANS - MIN_HUMANS + 1) as isize;
        let offset = (current - MIN_HUMANS as isize + delta).rem_euclid(range);
        let count = MIN_HUMANS as isize + offset;
        let count = count as usize;
        while self.spec.players.len() < count {
            let used: Vec<TeamId> = self.spec.players.iter().map(|player| player.team).collect();
            let team = world
                .teams
                .keys()
                .copied()
                .find(|team| !used.contains(team));
            let Some(team) = team else {
                break;
            };
            let index = self.spec.players.len();
            self.spec
                .players
                .push(HumanEntry::new(format!("Jugador {}", index + 1), team));
        }
        self.spec.players.truncate(count);
    }

    /// Cambia el equipo de un humano.
    pub fn set_team(&mut self, index: usize, team: TeamId) {
        if let Some(entry) = self.spec.players.get_mut(index) {
            entry.team = team;
        }
    }

    /// Rota la opción de completar la grilla con equipos IA.
    pub fn cycle_ai_fill(&mut self) {
        self.spec.ai_fill = !self.spec.ai_fill;
    }

    /// Rota los partidos por cruce: 1 (una rueda) o 2 (ida y vuelta).
    pub fn cycle_legs(&mut self) {
        self.spec.legs = if self.spec.legs == 2 { 1 } else { 2 };
    }

    /// Arranca el torneo con la configuración elegida.
    pub fn start(&mut self, world: &World) -> Result<String, String> {
        let state = LocalTournamentState::start(world, self.spec.clone())?;
        let message = format!(
            "torneo iniciado: {} · {} participantes · {} partidos",
            state.spec.format.label(),
            state.participants().len(),
            state.match_count()
        );
        self.state = Some(state);
        self.last = None;
        Ok(message)
    }

    /// Juega el próximo partido pendiente (lo simula el motor de partidos).
    ///
    /// Los equipos humanos juegan con el parte médico del torneo, que viaja en
    /// el estado ([`LocalTournamentState::injuries`]): los lesionados no entran
    /// y las lesiones del partido quedan para los siguientes. Como el libro es
    /// parte del estado guardado, al reanudar un torneo las bajas siguen
    /// dejando fuera a los jugadores. Un amistoso no toca el libro.
    pub fn play_next(&mut self, world: &World, seed: u64) -> Result<String, String> {
        let state = self.state.as_mut().ok_or("no hay torneo en curso")?;
        let next = state.next_match().ok_or("el torneo ya terminó")?;
        // Equipos humanos que juegan este partido: los únicos cuyo parte
        // médico se sigue.
        let human_teams: Vec<TeamId> = state
            .participants()
            .iter()
            .filter(|participant| {
                participant.is_human()
                    && (participant.team == next.home || participant.team == next.away)
            })
            .map(|participant| participant.team)
            .collect();
        let unavailable = state.injuries.unavailable_for(&human_teams);
        let rules = rb_data::CompetitionRules::standard();
        // Un partido con humanos corre el motor completo para que haya
        // lesiones reales que registrar; los de la IA van por el camino barato.
        let (report, injuries) = if human_teams.is_empty() {
            (
                simulate_match(world, next.home, next.away, &rules, seed),
                Vec::new(),
            )
        } else {
            simulate_match_with_unavailable(
                world,
                next.home,
                next.away,
                &rules,
                seed,
                &unavailable,
            )
        };
        let mut result = report.result();
        // En eliminación directa un empate necesita penales para resolver.
        if next.phase != MatchPhase::League && result.winner(next.home, next.away).is_none() {
            let (hp, ap) = shootout(seed.wrapping_add(11), next.home, next.away);
            result = result.with_penalties(hp, ap);
        }
        let played = state.record_match(result)?;
        // El libro se cierra al registrar el partido: descuenta las bajas
        // vigentes de los equipos humanos que jugaron y suma las nuevas (que
        // no se descuentan en el partido en que ocurrieron).
        state.injuries.record_match(&human_teams, &injuries);
        let message = format!(
            "{} {} {} {}",
            team_name(world, played.home),
            report.home_goals,
            report.away_goals,
            team_name(world, played.away)
        );
        let message = if let Some(home_human) = played.home_human {
            format!("{message} · {} (local)", human_label(state, home_human))
        } else if let Some(away_human) = played.away_human {
            format!("{message} · {} (visitante)", human_label(state, away_human))
        } else {
            message
        };
        self.last = Some(message.clone());
        Ok(message)
    }

    /// Juega todos los partidos pendientes de la ronda actual.
    pub fn play_round(&mut self, world: &World, seed: u64) -> Result<String, String> {
        let Some(state) = &self.state else {
            return Err("no hay torneo en curso".into());
        };
        let round = state
            .next_match()
            .map(|m| m.round)
            .ok_or("el torneo ya terminó")?;
        let mut played = 0;
        loop {
            let current = self
                .state
                .as_ref()
                .and_then(|state| state.next_match())
                .map(|m| m.round);
            if current != Some(round) {
                break;
            }
            self.play_next(world, seed.wrapping_add(played as u64))?;
            played += 1;
        }
        Ok(format!("{} partido(s) jugados de la fecha {}", played, round + 1))
    }

    /// ¿El torneo terminó?
    pub fn finished(&self) -> bool {
        self.state.as_ref().map(|state| state.is_finished()).unwrap_or(false)
    }

    /// Guarda el torneo en `dir/local.json`.
    pub fn save(&self, dir: &Path) -> Result<PathBuf, String> {
        let state = self.state.as_ref().ok_or("no hay torneo para guardar")?;
        let path = mode_path(dir, LOCAL_FILE);
        state.save(&path)?;
        Ok(path)
    }

    /// ¿Hay un torneo guardado en `dir`?
    pub fn has_save(dir: &Path) -> bool {
        save_exists(dir, LOCAL_FILE)
    }

    /// Recupera el torneo guardado.
    pub fn load(&mut self, dir: &Path) -> Result<String, String> {
        let state = LocalTournamentState::load(mode_path(dir, LOCAL_FILE))?;
        let message = format!(
            "torneo recuperado: {} · {}/{} partidos",
            state.spec.format.label(),
            state.played_count(),
            state.match_count()
        );
        self.spec = state.spec.clone();
        self.state = Some(state);
        self.last = None;
        Ok(message)
    }

    /// Líneas de la configuración.
    pub fn setup_lines(&self, world: &World, save_dir: &Path) -> Vec<String> {
        let spec = &self.spec;
        let mut lines = vec![
            format!(
                "Formato: {} · {}",
                spec.format.label(),
                spec.format.description()
            ),
            format!(
                "{} humano(s) · {} equipo(s) en total · {} partido(s) por cruce",
                spec.human_count(),
                spec.participant_count(),
                spec.legs
            ),
            {
                let problems = spec.validate();
                if problems.is_empty() {
                    "Validación: listo para arrancar.".into()
                } else {
                    format!("⚠ {}", problems.join("; "))
                }
            },
            format!(
                "Semilla del sorteo: {} · completar con IA: {}",
                spec.seed,
                if spec.ai_fill { "sí" } else { "no" }
            ),
        ];
        for (index, player) in spec.players.iter().enumerate() {
            lines.push(format!(
                "  H{}: {} · {}",
                index + 1,
                player.name,
                team_name(world, player.team)
            ));
        }
        if Self::has_save(save_dir) {
            lines.push("Hay un torneo guardado en disco: se puede continuar.".into());
        }
        lines
    }

    /// Líneas de la tabla / llaves del torneo en curso.
    pub fn table_lines(&self, world: &World) -> Vec<String> {
        let Some(state) = &self.state else {
            return vec!["No hay torneo en curso: arrancá uno desde la configuración.".into()];
        };
        let mut lines = vec![
            format!(
                "{} · jugados {}/{}",
                state.spec.format.label(),
                state.played_count(),
                state.match_count()
            ),
            format!(
                "Participantes: {}",
                state
                    .participants()
                    .iter()
                    .map(|participant| participant.label())
                    .collect::<Vec<_>>()
                    .join(" · ")
            ),
        ];
        if let Some(next) = state.next_match() {
            lines.push(format!(
                "Próximo: {} vs {}{}",
                team_name(world, next.home),
                team_name(world, next.away),
                match (next.home_human, next.away_human) {
                    (Some(home), Some(away)) => format!(
                        " · H{} vs H{}",
                        home + 1,
                        away + 1
                    ),
                    (Some(home), None) => format!(" · H{} de local", home + 1),
                    (None, Some(away)) => format!(" · H{} de visitante", away + 1),
                    (None, None) => " · IA vs IA".into(),
                }
            ));
        }
        let standings = state.standings();
        for (index, _) in standings.iter().enumerate() {
            if let Some(table) = state.table(index) {
                if standings.len() > 1 {
                    lines.push(format!("Grupo {}:", index + 1));
                }
                lines.extend(crate::text::table_lines(world, table));
            }
        }
        if let Some(bracket) = state.bracket() {
            lines.push(String::new());
            lines.extend(bracket_lines(bracket, |team| team_name(world, team)));
        }
        if let Some(champion) = state.champion_participant() {
            lines.push(format!("Campeón: {}", champion.label()));
        }
        if let Some(last) = &self.last {
            lines.push(String::new());
            lines.push(last.clone());
        }
        lines
    }
}

/// Nombre del humano `index` del torneo local.
fn human_label(state: &LocalTournamentState, index: usize) -> String {
    state
        .human(index)
        .map(|participant| participant.label())
        .unwrap_or_else(|| format!("Humano {}", index + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.as_nanos())
            .unwrap_or(0);
        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball-modes-{tag}-{}-{stamp}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn strength_result_is_deterministic() {
        let first = strength_result(7, TeamId(1), 800, TeamId(2), 700);
        let again = strength_result(7, TeamId(1), 800, TeamId(2), 700);
        assert_eq!(first, again);
        // Nunca panickea con fuerzas extremas.
        for seed in 0..20 {
            let _ = strength_result(seed, TeamId(1), 0, TeamId(2), 1300);
        }
    }

    #[test]
    fn bracket_lines_name_rounds_and_winners() {
        let bracket =
            KnockoutBracket::new(&[TeamId(3), TeamId(1), TeamId(2), TeamId(4)], 1, false, false)
                .unwrap();
        let lines = bracket_lines(&bracket, |team| format!("T{}", team.0));
        assert!(lines.iter().any(|line| line.contains("Semifinales")));
        assert_eq!(lines.len(), 1 + 2, "ronda + dos series");
        // Al resolverse las semifinales aparece la final en la lista.
        let mut bracket = bracket;
        bracket
            .record_leg(0, 0, MatchResult::new(2, 0))
            .expect("primera semifinal");
        bracket
            .record_leg(0, 1, MatchResult::new(1, 0))
            .expect("segunda semifinal");
        let lines = bracket_lines(&bracket, |team| format!("T{}", team.0));
        assert!(lines.iter().any(|line| line.contains("Final")));
        assert!(lines.iter().any(|line| line.contains("gana")));
    }

    #[test]
    fn local_human_count_wraps_between_the_limits() {
        let world = World::sample();
        let mut mode = LocalMode::new();
        mode.sync_world(&world);
        assert_eq!(mode.spec.human_count(), MIN_HUMANS);
        mode.cycle_humans(&world, 1);
        assert_eq!(mode.spec.human_count(), 3);
        mode.cycle_humans(&world, 1);
        assert_eq!(mode.spec.human_count(), MAX_HUMANS);
        mode.cycle_humans(&world, 1);
        assert_eq!(mode.spec.human_count(), MIN_HUMANS, "da la vuelta");
        mode.cycle_humans(&world, -1);
        assert_eq!(mode.spec.human_count(), MAX_HUMANS);
        // Los equipos de los humanos no se repiten.
        let teams: std::collections::BTreeSet<TeamId> =
            mode.spec.players.iter().map(|player| player.team).collect();
        assert_eq!(teams.len(), mode.spec.players.len());
    }

    #[test]
    fn draft_save_and_load_roundtrip() {
        let world = World::sample();
        let dir = temp_dir("draft");
        let mut mode = DraftMode::new();
        mode.sync_world(&world);
        mode.start(&world, 5).unwrap();
        mode.pick_best().unwrap();
        let picks = mode.state.as_ref().unwrap().picks_made();
        assert!(picks >= 2, "el humano elige y la IA responde");
        mode.save(&dir).unwrap();
        assert!(DraftMode::has_save(&dir));

        let mut loaded = DraftMode::new();
        loaded.load(&dir).unwrap();
        assert_eq!(loaded.state.unwrap().picks_made(), picks);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ladder_save_and_load_roundtrip() {
        let world = World::sample();
        let dir = temp_dir("ladder");
        let mut mode = LadderMode::new();
        mode.start(&world, None, 9).unwrap();
        mode.play_next(&world).unwrap();
        let played = mode.state.as_ref().unwrap().played;
        mode.save(&dir).unwrap();
        assert!(LadderMode::has_save(&dir));

        let mut loaded = LadderMode::new();
        loaded.load(&dir).unwrap();
        assert_eq!(loaded.state.unwrap().played, played);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_tournament_injuries_carry_into_the_next_match_after_reload() {
        use crate::contracts::{Injury, InjuryKind};

        let world = World::sample();
        let mut mode = LocalMode::new();
        mode.sync_world(&world);
        // Ida y vuelta: cada humano juega dos partidos seguidos.
        mode.cycle_legs();
        mode.start(&world).unwrap();
        // Una baja de tres partidos para un jugador de cada equipo humano, en
        // el parte médico que viaja dentro del estado del torneo.
        let seeded: Vec<(TeamId, PlayerId)> = mode
            .state
            .as_ref()
            .unwrap()
            .participants()
            .iter()
            .filter(|participant| participant.is_human())
            .map(|participant| (participant.team, world.team(participant.team).unwrap().squad[0]))
            .collect();
        for (team, player) in &seeded {
            mode.state.as_mut().unwrap().injuries.register(
                *team,
                *player,
                Injury {
                    kind: InjuryKind::Muscle,
                    matches_out: 3,
                },
            );
        }
        // Se guarda y se reanuda antes de jugar: el libro viaja en local.json.
        let dir = temp_dir("local-injuries");
        mode.save(&dir).unwrap();
        let saved_book = mode.state.as_ref().unwrap().injuries.clone();
        let mut resumed = LocalMode::new();
        resumed.load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            resumed.state.as_ref().unwrap().injuries,
            saved_book,
            "las lesiones se conservan al guardar y recargar"
        );
        assert_eq!(resumed.state.as_ref().unwrap().played_count(), 0);

        // Se juegan partidos hasta que cada humano haya jugado al menos dos.
        let mut played_by: std::collections::BTreeMap<TeamId, u8> =
            std::collections::BTreeMap::new();
        for _ in 0..6 {
            let Some(next) = resumed.state.as_ref().unwrap().next_match() else {
                break;
            };
            for team in [next.home, next.away] {
                if seeded.iter().any(|(seeded_team, _)| *seeded_team == team) {
                    *played_by.entry(team).or_insert(0) += 1;
                }
            }
            resumed.play_next(&world, 17).unwrap();
        }
        assert!(
            played_by.values().any(|count| *count >= 2),
            "algún humano juega dos partidos: {played_by:?}"
        );
        let book = &resumed.state.as_ref().unwrap().injuries;
        for (team, player) in &seeded {
            let Some(count) = played_by.get(team) else {
                continue;
            };
            assert_eq!(
                book.injury(*team, *player)
                    .map(|injury| injury.matches_out)
                    .unwrap_or(0),
                3u8.saturating_sub(*count),
                "la baja de {team:?} se descuenta una vez por partido jugado"
            );
        }
    }

    #[test]
    fn ladder_injuries_persist_and_are_discounted() {
        use crate::contracts::{Injury, InjuryKind};

        let world = World::sample();
        let dir = temp_dir("ladder-injuries");
        let mut mode = LadderMode::new();
        mode.start(&world, None, 9).unwrap();
        let team = mode.team(&world).unwrap();
        let player = world.team(team).unwrap().squad[0];
        mode.state.as_mut().unwrap().injuries.register(
            team,
            player,
            Injury {
                kind: InjuryKind::Muscle,
                matches_out: 3,
            },
        );
        mode.save(&dir).unwrap();

        let mut loaded = LadderMode::new();
        loaded.load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            loaded
                .state
                .as_ref()
                .unwrap()
                .injuries
                .injury(team, player)
                .map(|injury| injury.matches_out),
            Some(3),
            "la lesión se conserva al reanudar"
        );
        loaded.play_next(&world).unwrap();
        assert_eq!(
            loaded
                .state
                .as_ref()
                .unwrap()
                .injuries
                .injury(team, player)
                .map(|injury| injury.matches_out),
            Some(2),
            "el partido jugado descuenta la baja"
        );
    }
}
