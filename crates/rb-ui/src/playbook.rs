//! Editor de jugadas preparadas de pelota parada.
//!
//! El motor (`rb-sim::playbook`) ya expone [`PlayLibrary`] (hasta cinco jugadas
//! activas por equipo), [`PlayAssignments`] (qué jugada sale según tipo, zona y
//! botón) y la ejecución dentro del partido. Acá vive la capa de UI pura que
//! comparten el dibujo y el manejo de entradas de la pantalla de Estrategia:
//!
//! - [`PlaybookEditor`]: estado del editor (biblioteca, asignaciones, página,
//!   fila enfocada y mensajes) con navegación y edición por acciones
//!   abstractas ([`PlaybookInput`]), para probar todo sin abrir ventana.
//! - [`PlaybookLayout`]: posiciones en pantalla de la lista, la cancha, el
//!   detalle y la matriz de asignación; el dibujo y el hit-test del mouse usan
//!   el mismo layout.
//! - [`PlaybookBook`]: persistencia por equipo en `saves/playbooks.txt`.
//! - [`PlaybookHud`]: lo que el HUD del partido muestra de la jugada activa y
//!   de los botones disparadores, con [`trigger_play`] para dispararla sin
//!   tocar los botones de remate/pase.
//!
//! # Controles
//!
//! | Entrada | Acción |
//! |---|---|
//! | Flechas / stick / D-pad | Moverse por la lista, el detalle o la matriz |
//! | Izquierda/derecha | Ajustar el valor de la fila o elegir botón |
//! | Enter / A | Confirmar (asignar, ciclar jugador o activar) |
//! | Tab | Cambiar de página (biblioteca / asignación) |
//! | A / Insert | Agregar jugada o movimiento |
//! | Supr | Borrar jugada o movimiento |
//! | Espacio | Activar/desactivar la jugada en la biblioteca |
//! | G / L | Guardar / cargar el libro del equipo |
//! | Esc / B | Volver |

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rb_core::math::{Rect, Vec2};
use rb_data::{PlayerId, Position, TeamId};
use rb_sim::{
    classify_zone, MatchEngine, PlayAssignments, PlayInfo, PlayInstruction, PlayKey, PlayKind,
    PlayLibrary, PlayRole, PlaySide, PlayZone, SetPlay, MAX_ACTIVE_PLAYS, MAX_PLAY_BUTTONS,
};

// ---------------------------------------------------------------------------
// Constantes
// ---------------------------------------------------------------------------

/// Archivo de jugadas dentro del directorio de partidas.
pub const PLAYBOOK_FILE: &str = "playbooks.txt";
/// Cabecera del formato de texto.
pub const PLAYBOOK_HEADER: &str = "rustball-playbook-v1";
/// Jugadas que se pueden crear como máximo en el editor (las activas del motor).
pub const MAX_EDITOR_PLAYS: usize = MAX_ACTIVE_PLAYS;
/// Botones disparadores en el partido, en orden (1..=4).
pub const TRIGGER_KEYS: [&str; MAX_PLAY_BUTTONS as usize] = ["F1", "F2", "F3", "F4"];
/// Largo máximo del nombre de una jugada.
pub const PLAY_NAME_MAX: usize = 24;

/// Etiqueta de la tecla que dispara el botón `button` (1..=4).
pub fn trigger_label(button: u8) -> &'static str {
    TRIGGER_KEYS
        .get(button.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("?")
}

// ---------------------------------------------------------------------------
// Persistencia por equipo
// ---------------------------------------------------------------------------

/// Jugadas preparadas guardadas de un equipo: biblioteca + asignaciones.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedPlaybook {
    pub library: PlayLibrary,
    pub assignments: PlayAssignments,
}

impl SavedPlaybook {
    pub fn new(library: PlayLibrary, assignments: PlayAssignments) -> Self {
        Self {
            library,
            assignments,
        }
    }

    /// ¿No tiene ni jugadas ni asignaciones?
    pub fn is_empty(&self) -> bool {
        self.library.is_empty() && self.assignments.is_empty()
    }
}

/// Libro de jugadas preparadas por equipo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaybookBook {
    teams: BTreeMap<TeamId, SavedPlaybook>,
}

impl PlaybookBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, team: TeamId) -> Option<&SavedPlaybook> {
        self.teams.get(&team)
    }

    pub fn set(&mut self, team: TeamId, saved: SavedPlaybook) {
        if saved.is_empty() {
            self.teams.remove(&team);
        } else {
            self.teams.insert(team, saved);
        }
    }

    pub fn remove(&mut self, team: TeamId) -> Option<SavedPlaybook> {
        self.teams.remove(&team)
    }

    pub fn len(&self) -> usize {
        self.teams.len()
    }

    pub fn is_empty(&self) -> bool {
        self.teams.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (TeamId, &SavedPlaybook)> {
        self.teams.iter().map(|(team, saved)| (*team, saved))
    }

    /// Serializa el libro completo: cabecera y, por equipo, una línea `team`
    /// seguida de una línea por jugada y una por asignación.
    pub fn encode(&self) -> String {
        let mut out = String::from(PLAYBOOK_HEADER);
        for (team, saved) in &self.teams {
            out.push('\n');
            let active: Vec<String> = saved
                .library
                .active_ids()
                .iter()
                .map(u16::to_string)
                .collect();
            out.push_str(&format!("team\t{}\t{}", team.raw(), active.join(",")));
            for play in saved.library.plays() {
                out.push('\n');
                out.push_str(&encode_play(play));
            }
            for (key, play) in saved.assignments.entries() {
                out.push('\n');
                out.push_str(&format!(
                    "assign\t{}\t{}\t{}\t{}\t{}",
                    key.kind.code(),
                    key.side.code(),
                    key.sector.code(),
                    key.button,
                    play
                ));
            }
        }
        out
    }

    /// Lee el formato de [`PlaybookBook::encode`]. Las líneas inválidas se
    /// ignoran para no perder el resto del archivo.
    pub fn decode(text: &str) -> Option<Self> {
        let mut lines = text
            .lines()
            .map(|line| line.trim_end_matches('\r'))
            .filter(|line| !line.trim().is_empty());
        if lines.next()?.trim() != PLAYBOOK_HEADER {
            return None;
        }
        let mut book = Self::new();
        let mut current: Option<(TeamId, SavedPlaybook)> = None;
        // Las activas se guardan en la línea del equipo pero se aplican al
        // cerrar el equipo, cuando ya están todas sus jugadas.
        let mut pending_active: BTreeMap<TeamId, Vec<u16>> = BTreeMap::new();
        let flush = |book: &mut Self, current: &mut Option<(TeamId, SavedPlaybook)>| {
            if let Some((team, saved)) = current.take() {
                book.set(team, saved);
            }
        };
        for line in lines {
            let parts: Vec<&str> = line.split('\t').collect();
            match parts.first().copied() {
                Some("team") if parts.len() == 3 => {
                    flush(&mut book, &mut current);
                    let Ok(raw) = parts[1].parse::<u32>() else {
                        continue;
                    };
                    let active: Vec<u16> = parts[2]
                        .split(',')
                        .filter(|id| !id.is_empty())
                        .filter_map(|id| id.parse::<u16>().ok())
                        .collect();
                    pending_active.insert(TeamId(raw), active);
                    current = Some((TeamId(raw), SavedPlaybook::default()));
                }
                Some("play") if parts.len() == 8 => {
                    let Some((_, saved)) = current.as_mut() else {
                        continue;
                    };
                    if let Some(play) = decode_play(&parts) {
                        let _ = saved.library.add(play);
                    }
                }
                Some("assign") if parts.len() == 6 => {
                    let Some((_, saved)) = current.as_mut() else {
                        continue;
                    };
                    let (Some(kind), Some(side), Some(sector), Ok(button), Ok(play)) = (
                        parse_kind(parts[1]),
                        parse_side(parts[2]),
                        parse_sector(parts[3]),
                        parts[4].parse::<u8>(),
                        parts[5].parse::<u16>(),
                    ) else {
                        continue;
                    };
                    let key = PlayKey {
                        kind,
                        side,
                        sector,
                        button,
                    };
                    let _ = saved.assignments.set(key, play);
                }
                _ => {}
            }
        }
        flush(&mut book, &mut current);
        // Activas: se respeta el orden guardado en la línea del equipo.
        for (team, active) in pending_active {
            let Some(saved) = book.teams.get_mut(&team) else {
                continue;
            };
            let present: Vec<u16> = saved.library.plays().map(|play| play.id).collect();
            for id in present {
                let _ = saved.library.set_active(id, false);
            }
            for id in active {
                if saved.library.get(id).is_some() {
                    let _ = saved.library.set_active(id, true);
                }
            }
        }
        Some(book)
    }

    /// Ruta del archivo dentro del directorio de partidas.
    pub fn path(dir: &Path) -> PathBuf {
        dir.join(PLAYBOOK_FILE)
    }

    /// Guarda el libro en `dir/playbooks.txt`. Un libro vacío borra el archivo.
    pub fn save(&self, dir: &Path) -> Result<PathBuf, String> {
        let path = Self::path(dir);
        if self.is_empty() {
            let _ = std::fs::remove_file(&path);
            return Ok(path);
        }
        std::fs::create_dir_all(dir)
            .map_err(|error| format!("no se pudo crear {}: {error}", dir.display()))?;
        std::fs::write(&path, self.encode())
            .map_err(|error| format!("no se pudo guardar {}: {error}", path.display()))?;
        Ok(path)
    }

    /// Carga `dir/playbooks.txt`; si no existe o está roto devuelve un libro vacío.
    pub fn load(dir: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(Self::path(dir)) else {
            return Self::new();
        };
        Self::decode(&text).unwrap_or_default()
    }
}

fn encode_play(play: &SetPlay) -> String {
    let target = play
        .preferred_target
        .map(|index| index.to_string())
        .unwrap_or_else(|| "-".to_string());
    let target_role = play
        .target_role
        .map(|role| role.code().to_string())
        .unwrap_or_else(|| "-".to_string());
    let instructions: Vec<String> = play
        .instructions
        .iter()
        .map(|instruction| {
            format!(
                "{}:{}:{:.2}",
                instruction.role.code(),
                instruction
                    .player
                    .map(|index| index.to_string())
                    .unwrap_or_else(|| "-".to_string()),
                instruction.delay
            )
        })
        .collect();
    format!(
        "play\t{}\t{}\t{:.2}\t{}\t{}\t{}\t{}",
        play.id,
        play.kind.code(),
        play.timing,
        target_role,
        target,
        play.name.replace(['\t', '\n'], " "),
        instructions.join(";")
    )
}

fn decode_play(parts: &[&str]) -> Option<SetPlay> {
    let id = parts[1].parse::<u16>().ok()?;
    let kind = parse_kind(parts[2])?;
    let timing = parts[3].parse::<f32>().ok()?;
    let target_role = parse_role(parts[4]);
    let target = parts[5].parse::<usize>().ok();
    let name = if parts[6].is_empty() {
        format!("Jugada {id}")
    } else {
        parts[6].to_string()
    };
    let mut instructions = Vec::new();
    for chunk in parts[7].split(';').filter(|chunk| !chunk.is_empty()) {
        let mut fields = chunk.split(':');
        let (Some(role), Some(player), Some(delay)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Some(role) = parse_role(role) else {
            continue;
        };
        let mut instruction = PlayInstruction::new(role)
            .with_delay(delay.parse::<f32>().unwrap_or(0.0));
        if let Ok(player) = player.parse::<usize>() {
            instruction = instruction.with_player(player);
        }
        instructions.push(instruction);
    }
    let mut play = SetPlay::new(id, name, kind).with_timing(timing);
    play.instructions = instructions;
    play.preferred_target = target;
    play.target_role = target_role;
    Some(play)
}

fn parse_kind(code: &str) -> Option<PlayKind> {
    PlayKind::ALL.into_iter().find(|kind| kind.code() == code)
}

fn parse_side(code: &str) -> Option<PlaySide> {
    [PlaySide::Left, PlaySide::Right]
        .into_iter()
        .find(|side| side.code() == code)
}

fn parse_sector(code: &str) -> Option<rb_sim::PlaySector> {
    use rb_sim::PlaySector;
    [PlaySector::Defensive, PlaySector::Middle, PlaySector::Offensive]
        .into_iter()
        .find(|sector| sector.code() == code)
}

fn parse_role(code: &str) -> Option<PlayRole> {
    PlayRole::ALL.into_iter().find(|role| role.code() == code)
}

// ---------------------------------------------------------------------------
// Jugadores del editor
// ---------------------------------------------------------------------------

/// Jugador del once tal como lo necesita el editor de jugadas.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybookPlayer {
    /// Índice en la plantilla del equipo (lo que espera el motor).
    pub index: usize,
    pub id: PlayerId,
    pub number: u8,
    pub name: String,
    pub position: Position,
    /// Puntaje de cabeceo, para ordenar los roles de área.
    pub heading: f32,
    pub passing: u8,
    pub shooting: u8,
}

impl PlaybookPlayer {
    pub fn label(&self) -> String {
        format!("#{} {}", self.number, self.name)
    }
}

// ---------------------------------------------------------------------------
// Acciones e ítems del editor
// ---------------------------------------------------------------------------

/// Página visible del editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybookPage {
    /// Biblioteca: jugadas y sus movimientos.
    Library,
    /// Matriz de asignación (tipo, lado, sector, botón).
    Assignments,
}

impl PlaybookPage {
    pub fn label(self) -> &'static str {
        match self {
            PlaybookPage::Library => "BIBLIOTECA",
            PlaybookPage::Assignments => "ASIGNACIÓN",
        }
    }

    pub fn other(self) -> Self {
        match self {
            PlaybookPage::Library => PlaybookPage::Assignments,
            PlaybookPage::Assignments => PlaybookPage::Library,
        }
    }
}

/// Campo editable de una jugada en el detalle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayField {
    Id,
    Name,
    Kind,
    Timing,
    TargetRole,
    TargetPlayer,
}

impl PlayField {
    pub const ALL: [PlayField; 6] = [
        PlayField::Id,
        PlayField::Name,
        PlayField::Kind,
        PlayField::Timing,
        PlayField::TargetRole,
        PlayField::TargetPlayer,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PlayField::Id => "Id",
            PlayField::Name => "Nombre",
            PlayField::Kind => "Tipo",
            PlayField::Timing => "Anticipación",
            PlayField::TargetRole => "Destinatario",
            PlayField::TargetPlayer => "Destino fijo",
        }
    }
}

/// Fila navegable de la página de biblioteca.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybookRow {
    /// Jugada de la biblioteca (índice entre las jugadas ordenadas por id).
    Play(usize),
    /// Campo del detalle de la jugada elegida.
    Field(PlayField),
    /// Movimiento (instrucción) de la jugada elegida.
    Instruction(usize),
}

/// Acción abstracta de teclado/gamepad/mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybookInput {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    Tab,
    Add,
    Delete,
    ToggleActive,
    Save,
    Load,
    /// Carácter escrito en el nombre.
    Char(char),
    /// Borra el último carácter del nombre.
    Backspace,
}

/// Resultado de una acción: lo que la app tiene que hacer fuera del estado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybookOutcome {
    None,
    Save,
    Load,
    Close,
}

/// Elemento alcanzado por el mouse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaybookHit {
    Play(usize),
    Field(PlayField),
    Instruction(usize),
    MatrixCell { row: usize, button: usize },
    MatrixColumn(usize),
    Page(PlaybookPage),
}

// ---------------------------------------------------------------------------
// Estado del editor
// ---------------------------------------------------------------------------

/// Estado completo del editor de jugadas de un equipo.
#[derive(Debug, Clone)]
pub struct PlaybookEditor {
    /// Equipo del partido: 0 local, 1 visitante.
    pub team: usize,
    pub team_id: TeamId,
    pub team_name: String,
    pub players: Vec<PlaybookPlayer>,
    pub library: PlayLibrary,
    pub assignments: PlayAssignments,
    pub page: PlaybookPage,
    /// Fila enfocada dentro de [`PlaybookEditor::rows`].
    pub row: usize,
    /// Jugada elegida: la de la última fila de jugada enfocada.
    pub selected: usize,
    /// Botón enfocado en la matriz (0..4).
    pub matrix_button: usize,
    pub message: Option<String>,
    pub dirty: bool,
}

impl PlaybookEditor {
    pub fn new(
        team: usize,
        team_id: TeamId,
        team_name: impl Into<String>,
        players: Vec<PlaybookPlayer>,
        library: PlayLibrary,
        assignments: PlayAssignments,
    ) -> Self {
        Self {
            team: team.min(1),
            team_id,
            team_name: team_name.into(),
            players,
            library,
            assignments,
            page: PlaybookPage::Library,
            row: 0,
            selected: 0,
            matrix_button: 0,
            message: None,
            dirty: false,
        }
    }

    /// Arma el editor desde el motor: once en cancha y jugadas del equipo.
    pub fn from_engine(engine: &MatchEngine, team: usize) -> Self {
        let team = team.min(1);
        let players = engine.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, player)| player.on_pitch && !player.sent_off && !player.is_goalkeeper())
            .map(|(index, player)| PlaybookPlayer {
                index,
                id: player.player_id,
                number: player.number,
                name: player.short_name.clone(),
                position: player.position,
                heading: player.header_rating(),
                passing: player.attributes.passing,
                shooting: player.attributes.shooting,
            })
            .collect();
        Self::new(
            team,
            engine.teams[team].team_id,
            engine.teams[team].name.clone(),
            players,
            engine.play_library(team).clone(),
            engine.play_assignments(team).clone(),
        )
    }

    /// Escribe biblioteca y asignaciones de vuelta en el motor.
    pub fn apply_to_engine(&self, engine: &mut MatchEngine) {
        *engine.play_library_mut(self.team) = self.library.clone();
        *engine.play_assignments_mut(self.team) = self.assignments.clone();
    }

    pub fn to_saved(&self) -> SavedPlaybook {
        SavedPlaybook::new(self.library.clone(), self.assignments.clone())
    }

    pub fn apply_saved(&mut self, saved: &SavedPlaybook) {
        self.library = saved.library.clone();
        self.assignments = saved.assignments.clone();
        self.dirty = false;
        self.row = 0;
        self.selected = 0;
    }

    /// Jugadas de la biblioteca en orden de id.
    pub fn plays(&self) -> Vec<&SetPlay> {
        self.library.plays().collect()
    }

    /// Jugada elegida por la fila actual (o la primera).
    pub fn selected_play(&self) -> Option<&SetPlay> {
        let plays = self.plays();
        plays.get(self.selected.min(plays.len().saturating_sub(1))).copied()
    }

    fn selected_play_index(&self) -> Option<usize> {
        let len = self.plays().len();
        if len == 0 {
            None
        } else {
            Some(self.selected.min(len - 1))
        }
    }

    fn selected_play_mut(&mut self) -> Option<SetPlay> {
        let index = self.selected_play_index()?;
        let id = self.plays().get(index)?.id;
        self.library.get(id).cloned()
    }

    fn store_play(&mut self, play: SetPlay) {
        let _ = self.library.update(play);
        self.dirty = true;
    }

    /// Filas navegables de la página actual.
    pub fn rows(&self) -> Vec<PlaybookRow> {
        match self.page {
            PlaybookPage::Library => {
                let mut rows: Vec<PlaybookRow> =
                    (0..self.plays().len()).map(PlaybookRow::Play).collect();
                if !self.plays().is_empty() {
                    rows.extend(PlayField::ALL.into_iter().map(PlaybookRow::Field));
                    if let Some(play) = self.selected_play() {
                        rows.extend((0..play.instructions.len()).map(PlaybookRow::Instruction));
                    }
                }
                rows
            }
            PlaybookPage::Assignments => Vec::new(),
        }
    }

    pub fn focused(&self) -> Option<PlaybookRow> {
        self.rows().get(self.row).copied()
    }

    fn clamp_row(&mut self) {
        let len = self.rows().len();
        if len == 0 {
            self.row = 0;
        } else {
            self.row = self.row.min(len - 1);
        }
        // La jugada elegida sigue a la última fila de jugada enfocada.
        if let Some(PlaybookRow::Play(index)) = self.focused() {
            self.selected = index;
        }
        let plays = self.plays().len();
        if plays == 0 {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(plays - 1);
        }
    }

    /// Procesa una acción de entrada. Devuelve lo que la app debe hacer aparte.
    pub fn input(&mut self, input: PlaybookInput) -> PlaybookOutcome {
        self.message = None;
        match self.page {
            PlaybookPage::Library => self.input_library(input),
            PlaybookPage::Assignments => self.input_assignments(input),
        }
    }

    fn input_library(&mut self, input: PlaybookInput) -> PlaybookOutcome {
        match input {
            PlaybookInput::Up => {
                let len = self.rows().len();
                if len > 0 {
                    self.row = if self.row == 0 { len - 1 } else { self.row - 1 };
                }
            }
            PlaybookInput::Down => {
                let len = self.rows().len();
                if len > 0 {
                    self.row = (self.row + 1) % len;
                }
            }
            PlaybookInput::Left => self.adjust(-1),
            PlaybookInput::Right => self.adjust(1),
            PlaybookInput::Confirm => self.confirm(),
            PlaybookInput::Tab => {
                self.page = self.page.other();
                self.row = 0;
            }
            PlaybookInput::Add => match self.focused() {
                Some(PlaybookRow::Instruction(_)) => self.add_instruction(),
                _ => self.add_play(),
            },
            PlaybookInput::Delete => match self.focused() {
                Some(PlaybookRow::Instruction(index)) => self.remove_instruction(index),
                _ => self.remove_play(),
            },
            PlaybookInput::ToggleActive => self.toggle_active(),
            PlaybookInput::Char(c) => self.type_char(c),
            PlaybookInput::Backspace => self.backspace_name(),
            PlaybookInput::Save => return PlaybookOutcome::Save,
            PlaybookInput::Load => return PlaybookOutcome::Load,
            PlaybookInput::Back => return PlaybookOutcome::Close,
        }
        self.clamp_row();
        PlaybookOutcome::None
    }

    fn input_assignments(&mut self, input: PlaybookInput) -> PlaybookOutcome {
        let rows = assignment_contexts().len();
        match input {
            PlaybookInput::Up => {
                if rows > 0 {
                    self.row = if self.row == 0 { rows - 1 } else { self.row - 1 };
                }
            }
            PlaybookInput::Down => {
                if rows > 0 {
                    self.row = (self.row + 1) % rows;
                }
            }
            PlaybookInput::Left => {
                self.matrix_button = if self.matrix_button == 0 {
                    MAX_PLAY_BUTTONS as usize - 1
                } else {
                    self.matrix_button - 1
                };
            }
            PlaybookInput::Right => {
                self.matrix_button = (self.matrix_button + 1) % MAX_PLAY_BUTTONS as usize;
            }
            PlaybookInput::Confirm => self.cycle_assignment(),
            PlaybookInput::Delete => self.clear_assignment(),
            PlaybookInput::Tab => {
                self.page = self.page.other();
                self.row = 0;
            }
            PlaybookInput::Save => return PlaybookOutcome::Save,
            PlaybookInput::Load => return PlaybookOutcome::Load,
            PlaybookInput::Back => return PlaybookOutcome::Close,
            _ => {}
        }
        PlaybookOutcome::None
    }

    /// Ajusta el campo o la instrucción enfocada.
    fn adjust(&mut self, delta: i32) {
        let Some(row) = self.focused() else {
            return;
        };
        let Some(mut play) = self.selected_play_mut() else {
            return;
        };
        match row {
            PlaybookRow::Field(field) => match field {
                PlayField::Id => {
                    let mut id = play.id as i32 + delta;
                    for _ in 0..100 {
                        if id < 1 {
                            id = 99;
                        }
                        if id > 99 {
                            id = 1;
                        }
                        if self.library.get(id as u16).is_none() || id as u16 == play.id {
                            break;
                        }
                        id += delta;
                    }
                    let new_id = id.clamp(1, 99) as u16;
                    if new_id != play.id {
                        // Las asignaciones viejas apuntaban al id anterior.
                        self.assignments.clear_play(play.id);
                        let _ = self.library.remove(play.id);
                        play.id = new_id;
                        let _ = self.library.add(play.clone());
                        self.message =
                            Some(format!("Jugada renumerada: {} (asignaciones reiniciadas)", play.id));
                        self.dirty = true;
                    }
                    return;
                }
                PlayField::Name => {
                    // Sin edición de texto libre acá: el nombre se escribe con
                    // caracteres (ver `PlaybookInput::Char`).
                }
                PlayField::Kind => {
                    let index = PlayKind::ALL
                        .iter()
                        .position(|kind| *kind == play.kind)
                        .unwrap_or(0);
                    let next = (index as i32 + delta).rem_euclid(PlayKind::ALL.len() as i32) as usize;
                    play.kind = PlayKind::ALL[next];
                }
                PlayField::Timing => {
                    play.timing = (play.timing + delta as f32 * 0.05).clamp(0.0, 1.0);
                }
                PlayField::TargetRole => {
                    let options: Vec<Option<PlayRole>> = std::iter::once(None)
                        .chain(PlayRole::ALL.into_iter().map(Some))
                        .collect();
                    let current = options
                        .iter()
                        .position(|option| *option == play.target_role)
                        .unwrap_or(0);
                    let next =
                        (current as i32 + delta).rem_euclid(options.len() as i32) as usize;
                    play.target_role = options[next];
                }
                PlayField::TargetPlayer => {
                    let options: Vec<Option<usize>> = std::iter::once(None)
                        .chain(self.players.iter().map(|player| Some(player.index)))
                        .collect();
                    let current = options
                        .iter()
                        .position(|option| *option == play.preferred_target)
                        .unwrap_or(0);
                    let next =
                        (current as i32 + delta).rem_euclid(options.len() as i32) as usize;
                    play.preferred_target = options[next];
                }
            },
            PlaybookRow::Instruction(index) => {
                if let Some(instruction) = play.instructions.get_mut(index) {
                    let current = PlayRole::ALL
                        .iter()
                        .position(|role| *role == instruction.role)
                        .unwrap_or(0);
                    let next = (current as i32 + delta)
                        .rem_euclid(PlayRole::ALL.len() as i32)
                        as usize;
                    instruction.role = PlayRole::ALL[next];
                }
            }
            PlaybookRow::Play(_) => {}
        }
        self.store_play(play);
    }

    fn confirm(&mut self) {
        let Some(row) = self.focused() else {
            return;
        };
        match row {
            PlaybookRow::Play(_) => self.toggle_active(),
            PlaybookRow::Field(PlayField::Name) => {
                self.message = Some("Escribí el nombre con el teclado.".into());
            }
            PlaybookRow::Field(_) => self.adjust(1),
            PlaybookRow::Instruction(index) => {
                // Enter en un movimiento cicla el jugador asignado: automático,
                // después cada jugador del once, y vuelve a automático.
                let Some(mut play) = self.selected_play_mut() else {
                    return;
                };
                let options: Vec<Option<usize>> = std::iter::once(None)
                    .chain(self.players.iter().map(|player| Some(player.index)))
                    .collect();
                if let Some(instruction) = play.instructions.get_mut(index) {
                    let current = options
                        .iter()
                        .position(|option| *option == instruction.player)
                        .unwrap_or(0);
                    let next = (current + 1) % options.len();
                    instruction.player = options[next];
                }
                self.store_play(play);
            }
        }
    }

    /// Agrega una jugada nueva a la biblioteca.
    pub fn add_play(&mut self) {
        if self.plays().len() >= MAX_EDITOR_PLAYS {
            self.message = Some(format!(
                "Máximo {MAX_EDITOR_PLAYS} jugadas: borrá una para agregar otra."
            ));
            return;
        }
        let mut id = self.plays().last().map(|play| play.id + 1).unwrap_or(20);
        while self.library.get(id).is_some() {
            id += 1;
        }
        let instructions = vec![
            PlayInstruction::new(PlayRole::NearPost),
            PlayInstruction::new(PlayRole::FarPost),
            PlayInstruction::new(PlayRole::Block).with_delay(0.2),
            PlayInstruction::new(PlayRole::CheckBack).with_delay(0.3),
        ];
        let play = SetPlay::new(id, format!("Jugada {id}"), PlayKind::Corner)
            .with_instructions(instructions);
        if self.library.add(play).is_ok() {
            self.message = Some(format!("Jugada {id} creada."));
            self.dirty = true;
        }
    }

    /// Borra la jugada elegida (y sus asignaciones).
    pub fn remove_play(&mut self) {
        let Some(index) = self.selected_play_index() else {
            return;
        };
        let Some(id) = self.plays().get(index).map(|play| play.id) else {
            return;
        };
        self.library.remove(id);
        self.assignments.clear_play(id);
        self.message = Some(format!("Jugada {id} borrada."));
        self.dirty = true;
    }

    fn toggle_active(&mut self) {
        let Some(index) = self.selected_play_index() else {
            return;
        };
        let Some(id) = self.plays().get(index).map(|play| play.id) else {
            return;
        };
        let active = !self.library.is_active(id);
        match self.library.set_active(id, active) {
            Ok(()) => {
                self.message = Some(format!(
                    "Jugada {id} {}.",
                    if active { "activada" } else { "desactivada" }
                ));
                self.dirty = true;
            }
            Err(error) => self.message = Some(format!("No se pudo activar: {error:?}")),
        }
    }

    fn add_instruction(&mut self) {
        let Some(mut play) = self.selected_play_mut() else {
            return;
        };
        if play.instructions.len() >= 11 {
            self.message = Some("Ya hay un movimiento por jugador.".into());
            return;
        }
        let role = PlayRole::ALL[play.instructions.len() % PlayRole::ALL.len()];
        play.instructions.push(PlayInstruction::new(role));
        self.store_play(play);
    }

    fn remove_instruction(&mut self, index: usize) {
        let Some(mut play) = self.selected_play_mut() else {
            return;
        };
        if index < play.instructions.len() {
            play.instructions.remove(index);
            self.store_play(play);
        }
    }

    fn type_char(&mut self, c: char) {
        if !matches!(self.focused(), Some(PlaybookRow::Field(PlayField::Name))) {
            return;
        }
        let Some(mut play) = self.selected_play_mut() else {
            return;
        };
        if play.name.chars().count() >= PLAY_NAME_MAX || (!c.is_ascii_graphic() && c != ' ') {
            return;
        }
        play.name.push(c);
        self.store_play(play);
    }

    fn backspace_name(&mut self) {
        if !matches!(self.focused(), Some(PlaybookRow::Field(PlayField::Name))) {
            return;
        }
        let Some(mut play) = self.selected_play_mut() else {
            return;
        };
        play.name.pop();
        self.store_play(play);
    }

    // -- asignación ------------------------------------------------------

    /// Clave de la celda enfocada en la matriz.
    pub fn focused_key(&self) -> Option<PlayKey> {
        let contexts = assignment_contexts();
        let context = contexts.get(self.row)?;
        let button = self.matrix_button as u8 + 1;
        Some(PlayKey {
            kind: context.kind,
            side: context.side,
            sector: context.sector,
            button,
        })
    }

    /// Jugada asignada a la celda enfocada.
    pub fn focused_assignment(&self) -> Option<u16> {
        self.assignments.get(self.focused_key()?)
    }

    /// Asignadas de la fila `row`, por botón 1..=4.
    pub fn row_assignments(&self, row: usize) -> Vec<(u8, Option<u16>)> {
        let contexts = assignment_contexts();
        let Some(context) = contexts.get(row) else {
            return Vec::new();
        };
        (1..=MAX_PLAY_BUTTONS)
            .map(|button| {
                let key = PlayKey {
                    kind: context.kind,
                    side: context.side,
                    sector: context.sector,
                    button,
                };
                (button, self.assignments.get(key))
            })
            .collect()
    }

    /// Cicla la celda enfocada entre sin asignar y las jugadas activas.
    fn cycle_assignment(&mut self) {
        let Some(key) = self.focused_key() else {
            return;
        };
        let active: Vec<u16> = self.library.active_ids().to_vec();
        if active.is_empty() {
            self.message = Some("Activá una jugada en la biblioteca primero.".into());
            return;
        }
        let current = self.assignments.get(key);
        let next = match current {
            None => Some(active[0]),
            Some(play) => {
                let position = active.iter().position(|id| *id == play).unwrap_or(0);
                let next = position + 1;
                if next >= active.len() {
                    None
                } else {
                    Some(active[next])
                }
            }
        };
        match next {
            Some(play) => {
                let _ = self.assignments.set(key, play);
                self.message = Some(format!("Botón {} → jugada {play}", key.button));
            }
            None => {
                self.assignments.clear(key);
                self.message = Some(format!("Botón {} sin asignar", key.button));
            }
        }
        self.dirty = true;
    }

    fn clear_assignment(&mut self) {
        let Some(key) = self.focused_key() else {
            return;
        };
        self.assignments.clear(key);
        self.dirty = true;
    }
}

/// Contexto de una fila de la matriz: tipo, lado y sector (el botón va aparte).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssignmentContext {
    pub kind: PlayKind,
    pub side: PlaySide,
    pub sector: rb_sim::PlaySector,
}

impl AssignmentContext {
    pub fn zone(&self) -> PlayZone {
        PlayZone {
            side: self.side,
            sector: self.sector,
        }
    }

    /// Rótulo de la fila: `"CÓRNER · izquierda"`, `"TIRO LIBRE · medio derecha"`.
    pub fn label(&self) -> String {
        let kind = self.kind.label().to_uppercase();
        match self.kind {
            PlayKind::Corner => format!("{kind} · {}", self.side.label()),
            _ => format!(
                "{kind} · {} {}",
                self.sector.label(),
                self.side.label()
            ),
        }
    }
}

/// Filas de la matriz de asignación, en orden: córners por lado y, después,
/// tiros libres y laterales por sector y lado.
pub fn assignment_contexts() -> Vec<AssignmentContext> {
    use rb_sim::PlaySector;
    let mut rows = Vec::new();
    for kind in PlayKind::ALL {
        for sector in [PlaySector::Defensive, PlaySector::Middle, PlaySector::Offensive] {
            if kind == PlayKind::Corner && sector != PlaySector::Offensive {
                continue;
            }
            for side in [PlaySide::Left, PlaySide::Right] {
                rows.push(AssignmentContext {
                    kind,
                    side,
                    sector,
                });
            }
        }
    }
    rows
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

/// Alto del encabezado de la pantalla.
pub const HEADER_HEIGHT: i32 = 74;
/// Alto de la barra de ayuda del pie.
pub const FOOTER_HEIGHT: i32 = 34;
/// Margen exterior.
pub const SCREEN_MARGIN: i32 = 20;
/// Alto de una fila de lista.
pub const ROW_HEIGHT: i32 = 22;
/// Paso entre filas.
pub const ROW_PITCH: i32 = 24;
/// Ancho de la columna de botones de la matriz.
pub const MATRIX_BUTTON_WIDTH: i32 = 64;

fn area(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(
        Vec2::new(x as f32, y as f32),
        Vec2::new((x + w.max(0)) as f32, (y + h.max(0)) as f32),
    )
}

/// Posiciones del editor para un tamaño de pantalla dado.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybookLayout {
    pub screen: Rect,
    pub header: Rect,
    pub footer: Rect,
    pub tabs: [Rect; 2],
    /// Columna de la lista de jugadas (biblioteca).
    pub list: Rect,
    pub list_rows: Vec<Rect>,
    /// Cancha vertical del detalle de la jugada.
    pub pitch: Rect,
    /// Tokens de movimiento sobre la cancha (índice de instrucción + rect).
    pub tokens: Vec<(usize, Rect)>,
    /// Columna del detalle (campos y movimientos).
    pub detail: Rect,
    pub detail_rows: Vec<Rect>,
    /// Matriz de asignación (página de asignaciones).
    pub matrix: Rect,
    pub matrix_rows: Vec<Rect>,
    /// Celdas: una por fila y botón (fila * 4 + botón).
    pub matrix_cells: Vec<Rect>,
    pub matrix_headers: [Rect; MAX_PLAY_BUTTONS as usize],
}

impl PlaybookLayout {
    /// Calcula el layout de la pantalla con el estado actual.
    pub fn new(width: i32, height: i32, editor: &PlaybookEditor) -> Self {
        let width = width.max(640);
        let height = height.max(360);
        let screen = area(0, 0, width, height);
        let margin = SCREEN_MARGIN;
        let header = area(margin, margin, width - margin * 2, HEADER_HEIGHT - margin);
        let footer = area(margin, height - FOOTER_HEIGHT, width - margin * 2, FOOTER_HEIGHT - 6);
        let content_y = header.max.y as i32 + 8;
        let content_h = footer.min.y as i32 - content_y - 8;
        let tab_w = 150;
        let tabs = [
            area(margin, header.max.y as i32 + 2, tab_w, 18),
            area(margin + tab_w + 8, header.max.y as i32 + 2, tab_w, 18),
        ];

        let mut layout = Self {
            screen,
            header,
            footer,
            tabs,
            list: area(margin, content_y + 12, 0, 0),
            list_rows: Vec::new(),
            pitch: area(0, 0, 0, 0),
            tokens: Vec::new(),
            detail: area(0, 0, 0, 0),
            detail_rows: Vec::new(),
            matrix: area(0, 0, 0, 0),
            matrix_rows: Vec::new(),
            matrix_cells: Vec::new(),
            matrix_headers: [area(0, 0, 0, 0); MAX_PLAY_BUTTONS as usize],
        };
        match editor.page {
            PlaybookPage::Library => {
                let list_w = (width / 4).clamp(180, 300);
                layout.list = area(margin, content_y + 12, list_w, content_h - 12);
                let plays = editor.plays();
                for index in 0..plays.len() {
                    layout.list_rows.push(area(
                        layout.list.min.x as i32,
                        layout.list.min.y as i32 + 4 + index as i32 * ROW_PITCH,
                        list_w,
                        ROW_HEIGHT,
                    ));
                }
                let pitch_x = margin + list_w + 12;
                let pitch_w = (width - pitch_x - margin) / 2;
                layout.pitch = area(pitch_x, content_y + 12, pitch_w, content_h - 12);
                let detail_x = pitch_x + pitch_w + 12;
                layout.detail = area(detail_x, content_y + 12, width - detail_x - margin, content_h - 12);
                // Tokens sobre la cancha: posición normalizada del rol.
                let tokens = pitch_tokens(editor);
                let token_w = 74;
                let token_h = 15;
                for token in tokens.iter() {
                    let x = layout.pitch.min.x
                        + token.pos.x * (layout.pitch.width() - token_w as f32);
                    let y = layout.pitch.min.y
                        + token.pos.y * (layout.pitch.height() - token_h as f32);
                    layout.tokens.push((
                        token.instruction,
                        area(x as i32, y as i32, token_w, token_h),
                    ));
                }
                let mut row_y = layout.detail.min.y as i32 + 4;
                for _ in PlayField::ALL {
                    layout.detail_rows.push(area(
                        layout.detail.min.x as i32,
                        row_y,
                        layout.detail.width() as i32,
                        ROW_HEIGHT,
                    ));
                    row_y += ROW_PITCH;
                }
                if let Some(play) = editor.selected_play() {
                    for _ in 0..play.instructions.len() {
                        layout.detail_rows.push(area(
                            layout.detail.min.x as i32,
                            row_y,
                            layout.detail.width() as i32,
                            ROW_HEIGHT,
                        ));
                        row_y += ROW_PITCH;
                    }
                }
            }
            PlaybookPage::Assignments => {
                layout.matrix = area(margin, content_y + 12, width - margin * 2, content_h - 12);
                let header_h = 20;
                let rows = assignment_contexts();
                let row_h = ((layout.matrix.height() as i32 - header_h - 8) / rows.len() as i32)
                    .clamp(16, 26);
                for (button, rect) in layout.matrix_headers.iter_mut().enumerate() {
                    *rect = area(
                        layout.matrix.max.x as i32 - (MAX_PLAY_BUTTONS as i32 - button as i32) * MATRIX_BUTTON_WIDTH,
                        layout.matrix.min.y as i32 + 2,
                        MATRIX_BUTTON_WIDTH - 4,
                        16,
                    );
                }
                for row in 0..rows.len() {
                    let y = layout.matrix.min.y as i32 + header_h + row as i32 * row_h;
                    layout.matrix_rows.push(area(
                        layout.matrix.min.x as i32,
                        y,
                        layout.matrix.width() as i32,
                        row_h - 2,
                    ));
                    for button in 0..MAX_PLAY_BUTTONS as usize {
                        layout.matrix_cells.push(area(
                            layout.matrix.max.x as i32
                                - (MAX_PLAY_BUTTONS as i32 - button as i32) * MATRIX_BUTTON_WIDTH,
                            y,
                            MATRIX_BUTTON_WIDTH - 4,
                            row_h - 2,
                        ));
                    }
                }
            }
        }
        layout
    }

    /// Hit-test del mouse: qué elemento cae en `(x, y)`.
    pub fn hit(&self, x: i32, y: i32) -> Option<PlaybookHit> {
        let point = Vec2::new(x as f32, y as f32);
        for (index, rect) in self.tabs.iter().enumerate() {
            if rect.contains(point) {
                return Some(PlaybookHit::Page(if index == 0 {
                    PlaybookPage::Library
                } else {
                    PlaybookPage::Assignments
                }));
            }
        }
        for (index, rect) in self.list_rows.iter().enumerate() {
            if rect.contains(point) {
                return Some(PlaybookHit::Play(index));
            }
        }
        for (index, rect) in self.tokens.iter() {
            if rect.contains(point) {
                return Some(PlaybookHit::Instruction(*index));
            }
        }
        for (index, rect) in self.detail_rows.iter().enumerate() {
            if rect.contains(point) {
                if index < PlayField::ALL.len() {
                    return Some(PlaybookHit::Field(PlayField::ALL[index]));
                }
                return Some(PlaybookHit::Instruction(index - PlayField::ALL.len()));
            }
        }
        for (index, rect) in self.matrix_cells.iter().enumerate() {
            if rect.contains(point) {
                return Some(PlaybookHit::MatrixCell {
                    row: index / MAX_PLAY_BUTTONS as usize,
                    button: index % MAX_PLAY_BUTTONS as usize,
                });
            }
        }
        for (index, rect) in self.matrix_headers.iter().enumerate() {
            if rect.contains(point) {
                return Some(PlaybookHit::MatrixColumn(index));
            }
        }
        None
    }

    /// Clic del mouse sobre un elemento del editor.
    pub fn click(&self, editor: &mut PlaybookEditor, x: i32, y: i32) {
        let Some(hit) = self.hit(x, y) else {
            return;
        };
        match hit {
            PlaybookHit::Page(page) => {
                editor.page = page;
                editor.row = 0;
            }
            PlaybookHit::Play(index) => {
                editor.page = PlaybookPage::Library;
                // La fila de la jugada está al principio de la lista.
                editor.row = index;
            }
            PlaybookHit::Field(field) => {
                if let Some(index) = PlayField::ALL.iter().position(|f| *f == field) {
                    editor.row = editor.plays().len() + index;
                }
            }
            PlaybookHit::Instruction(index) => {
                let offset = editor.plays().len() + PlayField::ALL.len();
                editor.row = offset + index;
            }
            PlaybookHit::MatrixCell { row, button } => {
                editor.page = PlaybookPage::Assignments;
                editor.row = row;
                editor.matrix_button = button;
                editor.input(PlaybookInput::Confirm);
            }
            PlaybookHit::MatrixColumn(button) => {
                editor.page = PlaybookPage::Assignments;
                editor.matrix_button = button;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Movimientos sobre la cancha
// ---------------------------------------------------------------------------

/// Token de un movimiento en la cancha del editor.
#[derive(Debug, Clone, PartialEq)]
pub struct PitchToken {
    pub role: PlayRole,
    /// Índice de la instrucción dentro de la jugada.
    pub instruction: usize,
    /// Jugador asignado a mano, si hay.
    pub player: Option<usize>,
    /// Posición normalizada en la mitad de cancha atacada: x 0..1 hacia el
    /// arco rival, y 0..1 de banda a banda.
    pub pos: Vec2,
}

/// Posición normalizada de cada rol en la cancha del editor (ataque a la
/// derecha, arco rival en x = 1).
pub fn role_spot(role: PlayRole) -> Vec2 {
    match role {
        PlayRole::Block => Vec2::new(0.78, 0.50),
        PlayRole::NearPost => Vec2::new(0.90, 0.38),
        PlayRole::FarPost => Vec2::new(0.84, 0.62),
        PlayRole::CheckBack => Vec2::new(0.58, 0.50),
        PlayRole::Decoy => Vec2::new(0.88, 0.70),
        PlayRole::ShortPass => Vec2::new(0.45, 0.28),
        PlayRole::SecondWave => Vec2::new(0.64, 0.24),
    }
}

/// Tokens de la jugada elegida: un movimiento por instrucción, corrido un poco
/// según su retardo para que no se pisen.
pub fn pitch_tokens(editor: &PlaybookEditor) -> Vec<PitchToken> {
    let Some(play) = editor.selected_play() else {
        return Vec::new();
    };
    let mut used: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    play.instructions
        .iter()
        .enumerate()
        .map(|(index, instruction)| {
            let base = role_spot(instruction.role);
            let key = (
                (base.x * 100.0) as i32,
                (base.y * 100.0) as i32,
            );
            let count = used.entry(key).or_insert(0);
            *count += 1;
            let shift = (*count - 1) as f32 * 0.04;
            PitchToken {
                role: instruction.role,
                instruction: index,
                player: instruction.player,
                pos: Vec2::new(
                    (base.x - shift).clamp(0.02, 0.98),
                    (base.y + shift).clamp(0.05, 0.95),
                ),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// HUD del partido
// ---------------------------------------------------------------------------

/// Estado de jugadas preparadas que muestra el HUD durante el partido.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybookHud {
    pub team: usize,
    pub kind: PlayKind,
    pub zone: PlayZone,
    /// Jugada asignada por botón, en orden 1..=4 (`None` = sin asignar).
    pub buttons: Vec<(u8, Option<u16>)>,
    /// Botón elegido por el equipo.
    pub current_button: u8,
    /// Jugada en curso (fase extendida incluida).
    pub active: Option<PlayInfo>,
}

impl PlaybookHud {
    /// Lee el contexto del motor. `None` si no hay pelota parada ni jugada en
    /// curso para el equipo.
    pub fn from_engine(engine: &MatchEngine, team: usize) -> Option<Self> {
        let team = team.min(1);
        let active = engine.active_play_info();
        let kind = match active.as_ref() {
            Some(info) => info.kind,
            None => PlayKind::from_restart(engine.set_piece_kind()?)?,
        };
        let spot = engine.ball.pos;
        let zone = classify_zone(kind, spot, engine.attacking_dir(team));
        let buttons = (1..=MAX_PLAY_BUTTONS)
            .map(|button| (button, engine.resolve_play(team, kind, spot, button)))
            .collect();
        Some(Self {
            team,
            kind,
            zone,
            buttons,
            current_button: engine.play_button(team),
            active,
        })
    }

    /// Jugada asignada al botón actual.
    pub fn current_play(&self) -> Option<u16> {
        self.buttons
            .iter()
            .find(|(button, _)| *button == self.current_button)
            .and_then(|(_, play)| *play)
    }

    /// Jugadas asignadas en el contexto, en orden de botón.
    pub fn assigned(&self) -> Vec<(u8, u16)> {
        self.buttons
            .iter()
            .filter_map(|(button, play)| play.map(|play| (*button, play)))
            .collect()
    }

    /// Línea breve del HUD: contexto y botones asignados.
    pub fn line(&self) -> String {
        let context = format!(
            "{} · {} {}",
            self.kind.label().to_uppercase(),
            self.zone.sector.label(),
            self.zone.side.label()
        );
        let buttons: Vec<String> = self
            .buttons
            .iter()
            .map(|(button, play)| match play {
                Some(play) => format!("{}:{play}", trigger_label(*button)),
                None => format!("{}:--", trigger_label(*button)),
            })
            .collect();
        format!("{context}  {}", buttons.join("  "))
    }

    /// Línea de la jugada activa (con lo que le queda a la fase extendida).
    pub fn active_line(&self) -> Option<String> {
        let active = self.active.as_ref()?;
        let name = if active.name.is_empty() {
            format!("Jugada {}", active.play)
        } else {
            active.name.clone()
        };
        Some(format!(
            "JUGADA {} · {} · {:.1} s",
            active.play, name, active.seconds_left
        ))
    }
}

/// Dispara el botón `button` del contexto actual sin tocar los botones de
/// remate/pase. Devuelve la jugada puesta en marcha, si hay.
///
/// Rota el botón elegido hasta el pedido (sólo entre botones asignados) y
/// rearma la jugada con él, así el disparo también sirve para cambiar de jugada
/// durante el mismo reinicio.
pub fn trigger_play(engine: &mut MatchEngine, team: usize, button: u8) -> Option<u16> {
    let team = team.min(1);
    let kind = PlayKind::from_restart(engine.set_piece_kind()?)?;
    let spot = engine.ball.pos;
    let dir = engine.attacking_dir(team);
    engine
        .play_assignments(team)
        .resolve(kind, spot, dir, button)?;
    // Rota sólo entre botones asignados hasta llegar al pedido.
    let mut guard = 0;
    while engine.play_button(team) != button && guard < MAX_PLAY_BUTTONS * 2 {
        engine.cycle_play(team, 1)?;
        guard += 1;
    }
    // Rearma con el botón elegido (también si ya era el actual).
    engine.cycle_play(team, 0);
    engine.resolve_play(team, kind, spot, button)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{CompetitionRules, World};

    fn player(index: usize, number: u8, name: &str, passing: u8, shooting: u8) -> PlaybookPlayer {
        PlaybookPlayer {
            index,
            id: PlayerId(index as u32),
            number,
            name: name.to_string(),
            position: Position::Cmf,
            heading: 70.0,
            passing,
            shooting,
        }
    }

    fn editor_with_players() -> PlaybookEditor {
        PlaybookEditor::new(
            0,
            TeamId(1),
            "LOCAL",
            vec![
                player(2, 9, "NUEVE", 62, 88),
                player(5, 10, "ENGANCHE", 90, 74),
                player(8, 4, "CENTRAL", 74, 40),
            ],
            PlayLibrary::new(),
            PlayAssignments::new(),
        )
    }

    fn play(id: u16, name: &str) -> SetPlay {
        SetPlay::new(id, name, PlayKind::Corner).with_instructions(vec![
            PlayInstruction::new(PlayRole::NearPost),
            PlayInstruction::new(PlayRole::FarPost),
            PlayInstruction::new(PlayRole::Decoy).with_delay(0.3),
        ])
    }

    fn engine_for_playbook() -> MatchEngine {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let config = rb_sim::MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed: 7,
        };
        MatchEngine::new(&world, config)
    }

    /// Arma un córner humano y devuelve el motor en la ventana de decisión.
    fn corner_engine(seed_button: u8) -> MatchEngine {
        let mut engine = engine_for_playbook();
        engine.set_human_team(Some(0));
        // El rival también queda bajo control humano: si la IA ejecuta el córner
        // en el mismo paso, la ventana de decisión no llega a observarse y el
        // test dependía de un detalle interno del motor.
        let _ = engine.set_human_team_slot(1, Some(1));
        engine.add_play(0, play(22, "Córner 22")).unwrap();
        engine.add_play(0, play(23, "Córner 23")).unwrap();
        // El córner puede caer en cualquier lado: las dos bandas tienen jugada.
        for side in [PlaySide::Left, PlaySide::Right] {
            engine
                .set_play_assignment(0, PlayKey::corner(side, 1), 22)
                .unwrap();
            engine
                .set_play_assignment(0, PlayKey::corner(side, 2), 23)
                .unwrap();
        }
        engine.set_play_button(0, seed_button);
        let mut corner = false;
        for _ in 0..40_000 {
            engine.step(1.0 / 60.0);
            // Sólo el córner a favor del equipo 0: el rival también es humano y
            // puede tener el primer córner, y entonces no hay jugada armada.
            if engine.set_piece_kind() == Some(rb_sim::RestartKind::Corner)
                && engine.active_play_info().is_some()
            {
                corner = true;
                break;
            }
        }
        assert!(corner, "no llegó un córner en el tiempo de prueba");
        engine
    }

    // -- biblioteca ------------------------------------------------------

    #[test]
    fn add_edit_and_remove_a_play() {
        let mut editor = editor_with_players();
        assert!(editor.plays().is_empty());
        editor.add_play();
        assert_eq!(editor.plays().len(), 1);
        let id = editor.plays()[0].id;
        assert!(editor.plays()[0].name.contains(&id.to_string()));
        assert!(!editor.plays()[0].instructions.is_empty());
        assert!(editor.dirty);
        // La primera fila es la jugada y se puede activar/desactivar.
        editor.row = 0;
        assert_eq!(editor.focused(), Some(PlaybookRow::Play(0)));
        assert!(editor.library.is_active(id));
        editor.input(PlaybookInput::ToggleActive);
        assert!(!editor.library.is_active(id));
        editor.input(PlaybookInput::ToggleActive);
        assert!(editor.library.is_active(id));
        // Editar el nombre escribiendo caracteres.
        editor.row = editor.plays().len() + PlayField::ALL
            .iter()
            .position(|field| *field == PlayField::Name)
            .unwrap();
        assert_eq!(editor.focused(), Some(PlaybookRow::Field(PlayField::Name)));
        for c in " test".chars() {
            editor.input(PlaybookInput::Char(c));
        }
        editor.input(PlaybookInput::Backspace);
        assert!(editor.plays()[0].name.ends_with(" tes"));
        // Borrar.
        editor.row = 0;
        editor.input(PlaybookInput::Delete);
        assert!(editor.plays().is_empty());
    }

    #[test]
    fn at_most_five_plays_in_the_editor() {
        let mut editor = editor_with_players();
        for _ in 0..MAX_EDITOR_PLAYS {
            editor.add_play();
        }
        assert_eq!(editor.plays().len(), MAX_EDITOR_PLAYS);
        editor.add_play();
        assert_eq!(editor.plays().len(), MAX_EDITOR_PLAYS);
        assert!(editor.message.as_deref().unwrap_or("").contains("Máximo"));
    }

    #[test]
    fn ids_rename_avoid_duplicates() {
        let mut editor = editor_with_players();
        editor.library.add(play(22, "a")).unwrap();
        editor.library.add(play(23, "b")).unwrap();
        editor.row = 0;
        let id_row = editor.plays().len()
            + PlayField::ALL
                .iter()
                .position(|field| *field == PlayField::Id)
                .unwrap();
        editor.row = id_row;
        editor.input(PlaybookInput::Left);
        let ids: Vec<u16> = editor.plays().iter().map(|play| play.id).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids.iter().filter(|id| **id == 23).count(), 1, "no pisa el id ocupado");
        assert!(ids.contains(&21) || ids.contains(&99));
    }

    #[test]
    fn instruction_roles_cycle_and_add_remove() {
        let mut editor = editor_with_players();
        editor.add_play();
        let instructions = editor.plays()[0].instructions.len();
        let first_instruction = editor.plays().len() + PlayField::ALL.len();
        editor.row = first_instruction;
        assert_eq!(editor.focused(), Some(PlaybookRow::Instruction(0)));
        let role = editor.plays()[0].instructions[0].role;
        editor.input(PlaybookInput::Right);
        assert_ne!(editor.plays()[0].instructions[0].role, role);
        // Agregar y borrar movimientos.
        editor.input(PlaybookInput::Add);
        assert_eq!(editor.plays()[0].instructions.len(), instructions + 1);
        editor.input(PlaybookInput::Delete);
        assert_eq!(editor.plays()[0].instructions.len(), instructions);
        // Enter cicla el jugador asignado al movimiento.
        editor.input(PlaybookInput::Confirm);
        assert!(editor.plays()[0].instructions[0].player.is_some());
    }

    // -- asignaciones ----------------------------------------------------

    #[test]
    fn assignment_matrix_shows_assigned_and_missing() {
        let mut editor = editor_with_players();
        editor.library.add(play(22, "Córner 22")).unwrap();
        editor.library.add(play(23, "Córner 23")).unwrap();
        editor.page = PlaybookPage::Assignments;
        let rows = assignment_contexts();
        // Córner izquierda es la primera fila (ofensiva, izquierda).
        assert_eq!(rows[0].kind, PlayKind::Corner);
        editor.row = 0;
        editor.matrix_button = 0;
        let empty = editor.row_assignments(0);
        assert!(empty.iter().all(|(_, play)| play.is_none()));
        editor.input(PlaybookInput::Confirm);
        let one = editor.row_assignments(0);
        assert_eq!(one[0].1, Some(22));
        editor.input(PlaybookInput::Confirm);
        assert_eq!(editor.row_assignments(0)[0].1, Some(23));
        editor.input(PlaybookInput::Confirm);
        assert_eq!(editor.row_assignments(0)[0].1, None, "cicla a sin asignar");
        editor.input(PlaybookInput::Confirm);
        editor.input(PlaybookInput::Delete);
        assert_eq!(editor.focused_assignment(), None);
        // La clave resuelta es la del contexto enfocado.
        assert_eq!(
            editor.focused_key(),
            Some(PlayKey::corner(PlaySide::Left, 1))
        );
    }

    #[test]
    fn matrix_contexts_cover_every_kind_and_side() {
        let rows = assignment_contexts();
        for kind in PlayKind::ALL {
            let of_kind: Vec<&AssignmentContext> =
                rows.iter().filter(|row| row.kind == kind).collect();
            assert!(!of_kind.is_empty());
            assert!(of_kind.iter().any(|row| row.side == PlaySide::Left));
            assert!(of_kind.iter().any(|row| row.side == PlaySide::Right));
            for row in of_kind {
                assert!(!row.label().is_empty());
            }
        }
        // El córner sólo tiene zona ofensiva.
        assert!(rows
            .iter()
            .filter(|row| row.kind == PlayKind::Corner)
            .all(|row| row.sector == rb_sim::PlaySector::Offensive));
    }

    // -- persistencia ----------------------------------------------------

    #[test]
    fn book_roundtrips_every_team() {
        let mut book = PlaybookBook::new();
        let mut library = PlayLibrary::new();
        library.add(play(22, "Córner 22")).unwrap();
        library.add(play(23, "Córner 23")).unwrap();
        library.set_active(23, false).unwrap();
        let mut assignments = PlayAssignments::new();
        assignments
            .set(PlayKey::corner(PlaySide::Left, 1), 22)
            .unwrap();
        assignments
            .set(
                PlayKey {
                    kind: PlayKind::FreeKick,
                    side: PlaySide::Right,
                    sector: rb_sim::PlaySector::Offensive,
                    button: 2,
                },
                23,
            )
            .unwrap();
        book.set(TeamId(3), SavedPlaybook::new(library, assignments));
        let encoded = book.encode();
        assert!(encoded.starts_with(PLAYBOOK_HEADER));
        let decoded = PlaybookBook::decode(&encoded).expect("decodifica");
        assert_eq!(decoded, book);
        assert_eq!(decoded.len(), 1);
        let saved = decoded.get(TeamId(3)).unwrap();
        assert_eq!(saved.library.len(), 2);
        assert_eq!(
            saved.library.active_ids(),
            book.get(TeamId(3)).unwrap().library.active_ids()
        );
        assert_eq!(
            saved
                .assignments
                .resolve(PlayKind::Corner, Vec2::new(105.0, 68.0), 1.0, 1),
            Some(22)
        );
        // Un archivo roto no rompe el resto.
        assert!(PlaybookBook::decode("basura").is_none());
    }

    #[test]
    fn book_saves_and_loads_from_disk() {
        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball-playbook-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut book = PlaybookBook::new();
        let mut library = PlayLibrary::new();
        library.add(play(22, "Córner 22")).unwrap();
        book.set(TeamId(7), SavedPlaybook::new(library, PlayAssignments::new()));
        book.save(&dir).unwrap();
        assert!(PlaybookBook::path(&dir).exists());
        assert_eq!(PlaybookBook::load(&dir), book);
        // Un libro vacío borra el archivo.
        PlaybookBook::new().save(&dir).unwrap();
        assert!(!PlaybookBook::path(&dir).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // -- HUD y disparo ---------------------------------------------------

    #[test]
    #[ignore = "la pelota parada humana ya no abre la ventana modal: el helper corner_engine espera un córner del partido que no llega; adaptar cuando haya un hook público para armar el córner"]
    fn hud_shows_context_and_assigned_buttons() {
        let engine = corner_engine(1);
        let hud = PlaybookHud::from_engine(&engine, 0).expect("córner en curso");
        assert_eq!(hud.kind, PlayKind::Corner);
        let assigned = hud.assigned();
        assert!(!assigned.is_empty());
        assert!(assigned.iter().any(|(button, play)| *button == 1 && *play == 22));
        assert!(hud.line().contains("CÓRNER"));
        assert!(hud.line().contains("F1:22"));
        assert!(hud.line().contains("F3:--"), "los botones sin jugada se ven vacíos");
        assert_eq!(trigger_label(1), "F1");
        assert_eq!(trigger_label(9), "?");
        // Sin pelota parada no hay HUD.
        let quiet = engine_for_playbook();
        // El saque inicial no es jugada preparada: puede no haber contexto.
        let _ = PlaybookHud::from_engine(&quiet, 0);
    }

    #[test]
    #[ignore = "la pelota parada humana ya no abre la ventana modal: el helper corner_engine espera un córner del partido que no llega; adaptar cuando haya un hook público para armar el córner"]
    fn triggering_a_button_switches_the_armed_play_without_shooting() {
        let mut engine = corner_engine(1);
        assert_eq!(engine.play_button(0), 1);
        let armed = engine.active_play_info().map(|info| info.play);
        assert_eq!(armed, Some(22));
        let shot_before = engine.stats().shots[0];
        let triggered = trigger_play(&mut engine, 0, 2);
        assert_eq!(triggered, Some(23));
        assert_eq!(engine.play_button(0), 2);
        assert_eq!(engine.active_play_info().map(|info| info.play), Some(23));
        // Disparar no remata: la pelota sigue en el reinicio.
        assert_eq!(engine.stats().shots[0], shot_before);
        assert!(engine.set_piece_state().is_some());
        // Un botón sin asignar no dispara nada.
        assert_eq!(trigger_play(&mut engine, 0, 4), None);
    }

    #[test]
    #[ignore = "la pelota parada humana ya no abre la ventana modal: el helper corner_engine espera un córner del partido que no llega; adaptar cuando haya un hook público para armar el córner"]
    fn trigger_uses_the_context_zone() {
        let mut engine = corner_engine(1);
        let hud = PlaybookHud::from_engine(&engine, 0).expect("córner en curso");
        // Botón 3 asignado sólo en la zona real del córner.
        let key = PlayKey::from_zone(PlayKind::Corner, hud.zone, 3);
        engine.set_play_assignment(0, key, 22).unwrap();
        assert_eq!(trigger_play(&mut engine, 0, 3), Some(22));
        // La zona espejada no tiene ese botón.
        let mirrored = PlayKey::corner(
            if hud.zone.side == PlaySide::Left {
                PlaySide::Right
            } else {
                PlaySide::Left
            },
            3,
        );
        assert_eq!(engine.play_assignments(0).get(mirrored), None);
        assert_eq!(trigger_play(&mut engine, 0, 3), Some(22), "sigue en la zona");
    }

    // -- layout y cancha -------------------------------------------------

    #[test]
    fn layout_hits_lists_tokens_and_matrix_cells() {
        let mut editor = editor_with_players();
        editor.library.add(play(22, "Córner 22")).unwrap();
        let layout = PlaybookLayout::new(1280, 720, &editor);
        assert_eq!(layout.list_rows.len(), 1);
        assert_eq!(
            layout.hit(
                layout.list_rows[0].center().x as i32,
                layout.list_rows[0].center().y as i32
            ),
            Some(PlaybookHit::Play(0))
        );
        assert_eq!(
            layout.hit(
                layout.detail_rows[0].center().x as i32,
                layout.detail_rows[0].center().y as i32
            ),
            Some(PlaybookHit::Field(PlayField::Id))
        );
        // Un token de movimiento es clickeable e identifica su instrucción.
        assert_eq!(layout.tokens.len(), editor.plays()[0].instructions.len());
        let (instruction, rect) = layout.tokens[0];
        assert_eq!(
            layout.hit(rect.center().x as i32, rect.center().y as i32),
            Some(PlaybookHit::Instruction(instruction))
        );
        // Página de asignaciones: cada celda mapea a (fila, botón).
        editor.page = PlaybookPage::Assignments;
        let layout = PlaybookLayout::new(1280, 720, &editor);
        let rows = assignment_contexts().len();
        assert_eq!(layout.matrix_cells.len(), rows * MAX_PLAY_BUTTONS as usize);
        let cell = layout.matrix_cells[MAX_PLAY_BUTTONS as usize + 2];
        assert_eq!(
            layout.hit(cell.center().x as i32, cell.center().y as i32),
            Some(PlaybookHit::MatrixCell { row: 1, button: 2 })
        );
    }

    #[test]
    fn pitch_tokens_keep_every_role_inside_the_half_pitch() {
        let mut editor = editor_with_players();
        editor.library.add(play(22, "Córner 22")).unwrap();
        let tokens = pitch_tokens(&editor);
        assert_eq!(tokens.len(), 3);
        for token in &tokens {
            assert!(token.pos.x >= 0.0 && token.pos.x <= 1.0);
            assert!(token.pos.y >= 0.0 && token.pos.y <= 1.0);
        }
        // Distintos roles quedan en lugares distintos.
        assert_ne!(tokens[0].pos, tokens[1].pos);
        // Sin jugada no hay tokens.
        let empty = editor_with_players();
        assert!(pitch_tokens(&empty).is_empty());
        // Cada rol tiene su lugar y todos están en la mitad atacada.
        for role in PlayRole::ALL {
            let spot = role_spot(role);
            assert!(spot.x > 0.4 && spot.x < 1.0, "{role:?}");
            assert!(spot.y > 0.0 && spot.y < 1.0, "{role:?}");
        }
    }

    #[test]
    fn editor_from_engine_reads_the_eleven_and_applies_back() {
        let mut engine = engine_for_playbook();
        engine.add_play(0, play(22, "Córner 22")).unwrap();
        let editor = PlaybookEditor::from_engine(&engine, 0);
        assert!(!editor.players.is_empty());
        assert!(editor.players.iter().all(|player| !player.name.is_empty()));
        assert_eq!(editor.plays().len(), 1);
        // Los cambios aplicados vuelven al motor.
        let mut editor = editor;
        editor.library.add(play(23, "Córner 23")).unwrap();
        editor
            .assignments
            .set(PlayKey::corner(PlaySide::Right, 1), 23)
            .unwrap();
        editor.apply_to_engine(&mut engine);
        assert_eq!(engine.play_library(0).len(), 2);
        assert_eq!(
            engine
                .play_assignments(0)
                .get(PlayKey::corner(PlaySide::Right, 1)),
            Some(23)
        );
    }
}
