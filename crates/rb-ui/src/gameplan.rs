//! Pantalla de estrategia completa (Game Plan) de un equipo.
//!
//! Es la capa de lógica pura que comparten el dibujo y el manejo de entradas
//! (teclado, mouse y gamepad) de la pantalla de estrategia estilo PES/FM:
//!
//! - [`GamePlanState`]: instrucciones del equipo ([`TeamInstructions`]),
//!   órdenes por jugador ([`TeamOrders`]), once en cancha y jugador elegido.
//! - [`GamePlanLayout`]: posiciones en pantalla de los tokens de la cancha, las
//!   filas del panel lateral, los chips de preset y el menú contextual. El
//!   dibujo y el hit-test del mouse usan el mismo layout.
//! - [`PlanInput`]: acciones abstractas de teclado/gamepad, para probar la
//!   navegación sin abrir ventana.
//! - [`GamePlanBook`]: persistencia por equipo con los `encode`/`decode` que ya
//!   exponen `TeamInstructions` y `TeamOrders`.
//!
//! La cancha se dibuja en vertical: el arco propio queda abajo y el rival
//! arriba. Las coordenadas de los slots de [`rb_data::Formation`] son `x` = 0
//! arco propio .. 1 arco rival e `y` = 0 banda izquierda .. 1 derecha.
//!
//! # Controles
//!
//! | Entrada | Acción |
//! |---|---|
//! | Flechas / stick / D-pad | Moverse por la cancha o el panel |
//! | A/D o izquierda/derecha | Ajustar el slider o el valor elegido |
//! | Enter / A | Abrir el menú del jugador, aplicar un preset o activar un botón |
//! | Tab | Alternar foco cancha/panel |
//! | 1-5 o LB/RB | Aplicar el preset anterior/siguiente |
//! | G / L | Guardar / cargar el plan del equipo |
//! | Esc / B | Cerrar el menú o volver a la pausa |
//! | Mouse | Hover, clic en tokens y filas, arrastre de sliders |

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rb_core::math::{Rect, Vec2};
use rb_data::{Formation, PlayerId, Position, TeamId};
use rb_sim::{
    MarkingScheme, MatchEngine, PlayerDuty, PlayingStyle,
    PressingLevel, SetPieceRole, TacticalPreset, TeamInstructions, TeamOrders, ATTACK_SUPPORT_MAX,
    ATTACK_SUPPORT_MIN,
};

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

/// Alto del encabezado de la pantalla (barra de título + chip de contexto).
pub const HEADER_HEIGHT: i32 = 106;
/// Alto de la barra de ayuda del pie.
pub const FOOTER_HEIGHT: i32 = 38;
/// Margen exterior de la pantalla.
pub const SCREEN_MARGIN: i32 = 24;
/// Lado del token de un jugador en la cancha.
pub const TOKEN_SIZE: i32 = 44;
/// Margen interior de los paneles.
pub const PANEL_PADDING: i32 = 16;
/// Alto de una fila del panel lateral.
pub const ROW_HEIGHT: i32 = 26;
/// Separación entre filas.
pub const ROW_GAP: i32 = 4;
/// Paso entre filas (alto + separación).
pub const ROW_PITCH: i32 = ROW_HEIGHT + ROW_GAP;
/// Alto de los chips de preset.
pub const PRESET_HEIGHT: i32 = 22;
/// Alto de una opción del menú contextual.
pub const MENU_ROW_HEIGHT: i32 = 24;
/// Ancho mínimo con el que se calcula el layout.
pub const MIN_WIDTH: i32 = 640;
/// Alto mínimo con el que se calcula el layout.
pub const MIN_HEIGHT: i32 = 360;

const STYLES: [PlayingStyle; 3] = [
    PlayingStyle::Balanced,
    PlayingStyle::Possession,
    PlayingStyle::Counter,
];
const MARKINGS: [MarkingScheme; 2] = [MarkingScheme::Zonal, MarkingScheme::Man];

fn area(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(
        Vec2::new(x as f32, y as f32),
        Vec2::new((x + w.max(0)) as f32, (y + h.max(0)) as f32),
    )
}

fn wrap_index(index: i32, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    index.rem_euclid(len as i32) as usize
}

// ---------------------------------------------------------------------------
// Jugadores
// ---------------------------------------------------------------------------

/// Jugador del once tal como lo necesita la pantalla de estrategia.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanPlayer {
    pub id: PlayerId,
    pub number: u8,
    pub name: String,
    pub position: Position,
    pub slot: usize,
    /// Puntaje de juego aéreo: decide quién sube al área si no hay rol manual.
    pub aerial: f32,
}

impl PlanPlayer {
    pub fn new(
        id: PlayerId,
        number: u8,
        name: impl Into<String>,
        position: Position,
        slot: usize,
        aerial: f32,
    ) -> Self {
        Self {
            id,
            number,
            name: name.into(),
            position,
            slot,
            aerial,
        }
    }

    pub fn is_goalkeeper(&self) -> bool {
        self.position.is_goalkeeper()
    }

    /// `#9 Batistuta`.
    pub fn short_label(&self) -> String {
        format!("#{} {}", self.number, self.name)
    }
}

// ---------------------------------------------------------------------------
// Instrucciones del equipo
// ---------------------------------------------------------------------------

/// Campo editable de las instrucciones del equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlanField {
    Pressing,
    DefensiveLine,
    Width,
    Tempo,
    Style,
    Marking,
    OffsideTrap,
    TackleAggression,
    AttackSupport,
    Fluidity,
}

impl PlanField {
    /// Todos los campos, en el orden del Game Plan de PES.
    pub const ALL: [PlanField; 10] = [
        PlanField::Pressing,
        PlanField::DefensiveLine,
        PlanField::Width,
        PlanField::Tempo,
        PlanField::Style,
        PlanField::Marking,
        PlanField::OffsideTrap,
        PlanField::TackleAggression,
        PlanField::AttackSupport,
        PlanField::Fluidity,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PlanField::Pressing => "Presión",
            PlanField::DefensiveLine => "Línea defensiva",
            PlanField::Width => "Amplitud",
            PlanField::Tempo => "Ritmo",
            PlanField::Style => "Estilo",
            PlanField::Marking => "Marcaje",
            PlanField::OffsideTrap => "Trampa offside",
            PlanField::TackleAggression => "Agresividad",
            PlanField::AttackSupport => "Apoyo al ataque",
            PlanField::Fluidity => "Fluidez",
        }
    }

    /// ¿Se edita como barra continua? Presión y apoyo son discretos.
    pub fn is_slider(self) -> bool {
        matches!(
            self,
            PlanField::DefensiveLine
                | PlanField::Width
                | PlanField::Tempo
                | PlanField::TackleAggression
                | PlanField::Fluidity
        )
    }

    /// Fracción 0..1 para dibujar la barra del campo.
    pub fn fraction(self, i: &TeamInstructions) -> f32 {
        match self {
            PlanField::Pressing => i.pressing as i32 as f32 / 2.0,
            PlanField::DefensiveLine => i.defensive_line as f32 / 100.0,
            PlanField::Width => i.width as f32 / 100.0,
            PlanField::Tempo => i.tempo as f32 / 100.0,
            PlanField::Style => style_index(i.style) as f32 / 2.0,
            PlanField::Marking => marking_index(i.marking) as f32,
            PlanField::OffsideTrap => f32::from(u8::from(i.offside_trap)),
            PlanField::TackleAggression => i.tackle_aggression as f32 / 100.0,
            PlanField::AttackSupport => {
                (i.support_level() - ATTACK_SUPPORT_MIN) as f32
                    / (ATTACK_SUPPORT_MAX - ATTACK_SUPPORT_MIN) as f32
            }
            PlanField::Fluidity => i.fluidity.min(100) as f32 / 100.0,
        }
    }

    /// Valor legible para mostrar al lado de la barra.
    pub fn value_text(self, i: &TeamInstructions) -> String {
        match self {
            PlanField::Pressing => format!("{} ({})", i.pressing.label(), i.pressing.value()),
            PlanField::DefensiveLine => i.defensive_line.to_string(),
            PlanField::Width => i.width.to_string(),
            PlanField::Tempo => i.tempo.to_string(),
            PlanField::Style => i.style.label().to_string(),
            PlanField::Marking => i.marking.label().to_string(),
            PlanField::OffsideTrap => if i.offside_trap { "sí" } else { "no" }.to_string(),
            PlanField::TackleAggression => i.tackle_aggression.to_string(),
            PlanField::AttackSupport => format!(
                "{} · {} acompañan · {} al área",
                i.support_level(),
                i.support_joiners(),
                i.corner_runners()
            ),
            PlanField::Fluidity => {
                let label = if i.fluidity < 34 {
                    "rígida"
                } else if i.fluidity < 67 {
                    "mixta"
                } else {
                    "fluida"
                };
                format!("{} · {label}", i.fluidity.min(100))
            }
        }
    }

    /// Ajusta el campo. `clicks` es la cantidad de pasos: los sliders se mueven
    /// de a 5 y los valores discretos de a uno. Devuelve si hubo cambio.
    pub fn step(self, i: &mut TeamInstructions, clicks: i32) -> bool {
        if clicks == 0 {
            return false;
        }
        match self {
            PlanField::Pressing => {
                let next = wrap_index(i.pressing as i32 + clicks.signum(), 3);
                let level = PressingLevel::ALL[next];
                let changed = level != i.pressing;
                i.pressing = level;
                changed
            }
            PlanField::DefensiveLine => step_u8(&mut i.defensive_line, clicks * 5),
            PlanField::Width => step_u8(&mut i.width, clicks * 5),
            PlanField::Tempo => step_u8(&mut i.tempo, clicks * 5),
            PlanField::TackleAggression => step_u8(&mut i.tackle_aggression, clicks * 5),
            PlanField::Fluidity => step_u8(&mut i.fluidity, clicks * 5),
            PlanField::AttackSupport => {
                let next = (i.support_level() as i32 + clicks.signum())
                    .clamp(ATTACK_SUPPORT_MIN as i32, ATTACK_SUPPORT_MAX as i32);
                let changed = next as u8 != i.support_level();
                i.attack_support = next as u8;
                changed
            }
            PlanField::Style => {
                let next = wrap_index(style_index(i.style) as i32 + clicks.signum(), 3);
                let style = STYLES[next];
                let changed = style != i.style;
                i.style = style;
                changed
            }
            PlanField::Marking => {
                let next = wrap_index(marking_index(i.marking) as i32 + clicks.signum(), 2);
                let marking = MARKINGS[next];
                let changed = marking != i.marking;
                i.marking = marking;
                changed
            }
            PlanField::OffsideTrap => {
                i.offside_trap = !i.offside_trap;
                true
            }
        }
    }

    /// Fija el campo a partir de una fracción 0..1 (clic o arrastre del mouse).
    pub fn set_fraction(self, i: &mut TeamInstructions, fraction: f32) -> bool {
        let fraction = fraction.clamp(0.0, 1.0);
        let before = *i;
        match self {
            PlanField::Pressing => i.pressing = PressingLevel::from_u8((fraction * 100.0) as u8),
            PlanField::DefensiveLine => i.defensive_line = (fraction * 100.0).round() as u8,
            PlanField::Width => i.width = (fraction * 100.0).round() as u8,
            PlanField::Tempo => i.tempo = (fraction * 100.0).round() as u8,
            PlanField::TackleAggression => {
                i.tackle_aggression = (fraction * 100.0).round() as u8
            }
            PlanField::Fluidity => i.fluidity = (fraction * 100.0).round() as u8,
            PlanField::AttackSupport => {
                i.attack_support = ATTACK_SUPPORT_MIN
                    + (fraction * (ATTACK_SUPPORT_MAX - ATTACK_SUPPORT_MIN) as f32).round() as u8
            }
            PlanField::Style => i.style = STYLES[wrap_index((fraction * 2.0).round() as i32, 3)],
            PlanField::Marking => i.marking = MARKINGS[wrap_index(fraction.round() as i32, 2)],
            PlanField::OffsideTrap => i.offside_trap = fraction >= 0.5,
        }
        *i != before
    }
}

fn step_u8(value: &mut u8, delta: i32) -> bool {
    let before = *value;
    *value = (*value as i32 + delta).clamp(0, 100) as u8;
    *value != before
}

fn style_index(style: PlayingStyle) -> usize {
    STYLES.iter().position(|s| *s == style).unwrap_or(0)
}

fn marking_index(marking: MarkingScheme) -> usize {
    MARKINGS.iter().position(|m| *m == marking).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Filas del panel
// ---------------------------------------------------------------------------

/// Fila interactiva del panel lateral.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanRow {
    Field(PlanField),
    Preset(usize),
    Duty,
    CornerRole,
    FreeKickRole,
    Save,
    Load,
    Close,
}

// ---------------------------------------------------------------------------
// Menú contextual
// ---------------------------------------------------------------------------

/// Menú abierto sobre la ficha del jugador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanMenu {
    Duty,
    Mark,
    CornerRole,
    FreeKickRole,
}

/// Qué rol de balón parado se está editando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleField {
    Corner,
    FreeKick,
}

// ---------------------------------------------------------------------------
// Entradas y resultados
// ---------------------------------------------------------------------------

/// Acción abstracta de teclado/gamepad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanInput {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    /// Alterna foco cancha/panel.
    Tab,
    /// Preset siguiente (LB / tecla +).
    PresetNext,
    /// Preset anterior (RB / tecla -).
    PresetPrev,
}

/// Resultado de una acción: lo que la app tiene que hacer fuera del estado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanOutcome {
    None,
    Save,
    Load,
    Close,
}

/// Elemento alcanzado por el mouse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlanHit {
    Token(usize),
    Row(PlanRow),
    Slider { field: PlanField, fraction: f32 },
    MenuOption(usize),
}

// ---------------------------------------------------------------------------
// Estado de la pantalla
// ---------------------------------------------------------------------------

/// Estado completo de la pantalla de estrategia de un equipo.
#[derive(Debug, Clone)]
pub struct GamePlanState {
    /// Equipo del partido: 0 local, 1 visitante.
    pub team: usize,
    pub team_id: TeamId,
    pub team_name: String,
    pub formation: Formation,
    /// Once en cancha, en orden de slot.
    pub players: Vec<PlanPlayer>,
    /// Rivales en cancha (para elegir a quién marcar).
    pub rivals: Vec<PlanPlayer>,
    pub instructions: TeamInstructions,
    pub orders: TeamOrders,
    /// Índice del jugador elegido dentro de `players`.
    pub selected: usize,
    /// Foco en la cancha (true) o en el panel (false).
    pub focus_pitch: bool,
    /// Fila enfocada dentro de [`GamePlanState::targets`].
    pub focus: usize,
    pub menu: Option<PlanMenu>,
    pub menu_cursor: usize,
    pub hover: Option<PlanHit>,
    /// Campo de slider que se está arrastrando con el mouse.
    pub dragging: Option<PlanField>,
    pub message: Option<String>,
    pub dirty: bool,
}

impl GamePlanState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        team: usize,
        team_id: TeamId,
        team_name: impl Into<String>,
        formation: Formation,
        players: Vec<PlanPlayer>,
        rivals: Vec<PlanPlayer>,
        instructions: TeamInstructions,
        orders: TeamOrders,
    ) -> Self {
        Self {
            team: team.min(1),
            team_id,
            team_name: team_name.into(),
            formation,
            players,
            rivals,
            instructions,
            orders,
            selected: 0,
            focus_pitch: false,
            focus: 0,
            menu: None,
            menu_cursor: 0,
            hover: None,
            dragging: None,
            message: None,
            dirty: false,
        }
    }

    /// Arma el estado leyendo el once, las instrucciones y las órdenes del
    /// equipo en un [`MatchEngine`].
    pub fn from_engine(engine: &MatchEngine, team: usize) -> Self {
        let team = team.min(1);
        let match_team = &engine.teams[team];

        let mut starters: Vec<&rb_sim::MatchPlayer> = match_team
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
            .collect();
        starters.sort_by_key(|p| (p.formation_slot, p.number));
        let players: Vec<PlanPlayer> = starters
            .iter()
            .take(11)
            .map(|p| {
                PlanPlayer::new(
                    p.player_id,
                    p.number,
                    p.short_name.clone(),
                    p.position,
                    p.formation_slot,
                    p.header_rating(),
                )
            })
            .collect();

        let mut rivals: Vec<&rb_sim::MatchPlayer> = engine.teams[1 - team]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .collect();
        rivals.sort_by_key(|p| (p.formation_slot, p.number));
        let rivals: Vec<PlanPlayer> = rivals
            .iter()
            .map(|p| {
                PlanPlayer::new(
                    p.player_id,
                    p.number,
                    p.short_name.clone(),
                    p.position,
                    p.formation_slot,
                    p.header_rating(),
                )
            })
            .collect();

        Self::new(
            team,
            match_team.team_id,
            match_team.name.clone(),
            match_team.formation.clone(),
            players,
            rivals,
            engine.instructions(team),
            engine.orders(team).clone(),
        )
    }

    /// Escribe las instrucciones y las órdenes de vuelta en el motor.
    pub fn apply_to_engine(&self, engine: &mut MatchEngine) {
        engine.set_instructions(self.team, self.instructions);
        engine.set_orders(self.team, self.orders.clone());
    }

    pub fn selected_player(&self) -> Option<&PlanPlayer> {
        self.players.get(self.selected)
    }

    pub fn selected_id(&self) -> Option<PlayerId> {
        self.selected_player().map(|p| p.id)
    }

    /// Índice del once con ese id.
    pub fn player_index(&self, id: PlayerId) -> Option<usize> {
        self.players.iter().position(|p| p.id == id)
    }

    pub fn select_player(&mut self, index: usize) {
        if index < self.players.len() {
            self.selected = index;
            self.focus_pitch = true;
        }
    }

    /// Preset activo: sólo si las instrucciones coinciden exactamente con él.
    /// Al editar un valor deja de haber preset activo (el preset sigue siendo
    /// aplicable y la edición se conserva).
    pub fn active_preset(&self) -> Option<TacticalPreset> {
        TacticalPreset::ALL
            .into_iter()
            .find(|preset| preset.instructions() == self.instructions)
    }

    /// Aplica un preset completo; a partir de ahí todos los campos se pueden
    /// editar de nuevo.
    pub fn apply_preset(&mut self, preset: TacticalPreset) {
        self.instructions = preset.instructions();
        self.message = Some(format!("Preset aplicado: {}", preset.label()));
        self.dirty = true;
    }

    /// Filas navegables del panel, en orden.
    pub fn targets(&self) -> Vec<PlanRow> {
        let mut rows: Vec<PlanRow> = PlanField::ALL
            .iter()
            .map(|field| PlanRow::Field(*field))
            .collect();
        rows.push(PlanRow::Duty);
        rows.push(PlanRow::CornerRole);
        rows.push(PlanRow::FreeKickRole);
        rows.extend((0..TacticalPreset::ALL.len()).map(PlanRow::Preset));
        rows.push(PlanRow::Save);
        rows.push(PlanRow::Load);
        rows.push(PlanRow::Close);
        rows
    }

    pub fn focused(&self) -> PlanRow {
        let targets = self.targets();
        targets
            .get(self.focus.min(targets.len().saturating_sub(1)))
            .copied()
            .unwrap_or(PlanRow::Field(PlanField::Pressing))
    }

    /// Lleva el foco a una fila concreta del panel.
    pub fn focus_on_row(&mut self, row: PlanRow) {
        if let Some(index) = self.targets().iter().position(|target| *target == row) {
            self.focus = index;
            self.focus_pitch = false;
        }
    }

    fn move_focus(&mut self, delta: i32) {
        let len = self.targets().len();
        if len == 0 {
            return;
        }
        self.focus = wrap_index(self.focus as i32 + delta, len);
    }

    /// Mueve la selección por la cancha en la dirección pedida (pantalla).
    fn move_selection(&mut self, dx: isize, dy: isize) {
        if self.players.is_empty() {
            return;
        }
        self.selected = self.selected.min(self.players.len() - 1);
        let origin = self.players[self.selected].slot;
        let Some(origin_slot) = self.formation.slots.get(origin) else {
            return;
        };
        let origin = (origin_slot.x, origin_slot.y);
        let mut best: Option<(usize, f32)> = None;
        for (index, player) in self.players.iter().enumerate() {
            if index == self.selected {
                continue;
            }
            let Some(slot) = self.formation.slots.get(player.slot) else {
                continue;
            };
            let delta_x = slot.x - origin.0;
            let delta_y = slot.y - origin.1;
            let forward = match (dx, dy) {
                (0, 1) => delta_x > 0.01,
                (0, -1) => delta_x < -0.01,
                (1, 0) => delta_y > 0.01,
                (-1, 0) => delta_y < -0.01,
                _ => false,
            };
            if !forward {
                continue;
            }
            let primary = (delta_x * dx as f32 + delta_y * dy as f32).abs();
            let secondary = (delta_y * dx as f32 - delta_x * dy as f32).abs();
            let score = primary + secondary * 1.6;
            if best.map(|(_, s)| score < s).unwrap_or(true) {
                best = Some((index, score));
            }
        }
        if let Some((index, _)) = best {
            self.selected = index;
        }
    }

    /// Nombre del rival marcado al hombre, si hay asignación.
    pub fn man_mark_target(&self) -> Option<&PlanPlayer> {
        let id = self.selected_id()?;
        match self.orders.duty(id) {
            PlayerDuty::ManMark(target) => self.rivals.iter().find(|p| p.id == target),
            _ => None,
        }
    }

    /// Texto del deber del jugador elegido.
    pub fn duty_text(&self) -> String {
        let Some(id) = self.selected_id() else {
            return "sin jugador".into();
        };
        match self.orders.duty(id) {
            PlayerDuty::ManMark(_) => match self.man_mark_target() {
                Some(target) => format!("marcar al hombre · {}", target.short_label()),
                None => "marcar al hombre · sin rival".into(),
            },
            duty => duty.label().to_string(),
        }
    }

    /// Texto del rol de balón parado del jugador elegido.
    pub fn role_text(&self, field: RoleField) -> String {
        let Some(id) = self.selected_id() else {
            return "sin jugador".into();
        };
        let role = match field {
            RoleField::Corner => self.orders.corner_role(id),
            RoleField::FreeKick => self.orders.free_kick_role(id),
        };
        role.map(|role| role.label().to_string())
            .unwrap_or_else(|| "sin asignar".into())
    }

    fn assign_role(&mut self, field: RoleField, player: PlayerId, role: Option<SetPieceRole>) {
        let current = match field {
            RoleField::Corner => self.orders.corner_role(player),
            RoleField::FreeKick => self.orders.free_kick_role(player),
        };
        // Repetir el mismo rol lo quita.
        let role = if current == role { None } else { role };
        if let Some(role) = role {
            // Un rol es único: se lo saca al que lo tuviera.
            let holders: Vec<PlayerId> = self
                .players
                .iter()
                .filter(|p| p.id != player)
                .filter(|p| match field {
                    RoleField::Corner => self.orders.corner_role(p.id) == Some(role),
                    RoleField::FreeKick => self.orders.free_kick_role(p.id) == Some(role),
                })
                .map(|p| p.id)
                .collect();
            for holder in holders {
                match field {
                    RoleField::Corner => self.orders.set_corner_role(holder, None),
                    RoleField::FreeKick => self.orders.set_free_kick_role(holder, None),
                }
            }
        }
        match field {
            RoleField::Corner => self.orders.set_corner_role(player, role),
            RoleField::FreeKick => self.orders.set_free_kick_role(player, role),
        }
        self.dirty = true;
    }

    /// Jugadores del once que suben al área en un córner. Primero los roles
    /// manuales que atacan el área y después los mejores cabeceadores hasta el
    /// número que pide el apoyo al ataque (3/5/6).
    pub fn box_runners(&self) -> Vec<usize> {
        let limit = self.instructions.corner_runners();
        let mut chosen: Vec<usize> = Vec::new();
        for (index, player) in self.players.iter().enumerate() {
            if player.is_goalkeeper() {
                continue;
            }
            if self
                .orders
                .corner_role(player.id)
                .map(SetPieceRole::is_box)
                .unwrap_or(false)
            {
                chosen.push(index);
            }
        }
        let mut candidates: Vec<usize> = self
            .players
            .iter()
            .enumerate()
            .filter(|(index, player)| {
                !player.is_goalkeeper()
                    && !chosen.contains(index)
                    && self.orders.corner_role(player.id).is_none()
            })
            .map(|(index, _)| index)
            .collect();
        candidates.sort_by(|a, b| {
            self.players[*b]
                .aerial
                .partial_cmp(&self.players[*a].aerial)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(b))
        });
        for index in candidates {
            if chosen.len() >= limit {
                break;
            }
            chosen.push(index);
        }
        chosen.sort_unstable();
        chosen
    }

    pub fn is_box_runner(&self, index: usize) -> bool {
        self.box_runners().contains(&index)
    }

    /// Opciones del menú contextual abierto.
    pub fn menu_options(&self) -> Vec<String> {
        match self.menu {
            Some(PlanMenu::Duty) => vec![
                "Por defecto".into(),
                "Quedarse atrás".into(),
                "Subir siempre".into(),
                "Marcar al hombre".into(),
            ],
            Some(PlanMenu::Mark) => self.rivals.iter().map(PlanPlayer::short_label).collect(),
            Some(PlanMenu::CornerRole) | Some(PlanMenu::FreeKickRole) => {
                let mut options = vec!["Sin asignar".to_string()];
                options.extend(SetPieceRole::ALL.iter().map(|role| role.label().to_string()));
                options
            }
            None => Vec::new(),
        }
    }

    fn open_menu(&mut self, menu: PlanMenu) {
        let Some(id) = self.selected_id() else {
            return;
        };
        self.menu = Some(menu);
        self.menu_cursor = match menu {
            PlanMenu::Duty => match self.orders.duty(id) {
                PlayerDuty::Default => 0,
                PlayerDuty::StayBack => 1,
                PlayerDuty::AlwaysAttack => 2,
                PlayerDuty::ManMark(_) => 3,
            },
            PlanMenu::Mark => match self.orders.duty(id) {
                PlayerDuty::ManMark(target) => self
                    .rivals
                    .iter()
                    .position(|p| p.id == target)
                    .unwrap_or(0),
                _ => 0,
            },
            PlanMenu::CornerRole => self
                .orders
                .corner_role(id)
                .and_then(|role| SetPieceRole::ALL.iter().position(|r| *r == role))
                .map(|index| index + 1)
                .unwrap_or(0),
            PlanMenu::FreeKickRole => self
                .orders
                .free_kick_role(id)
                .and_then(|role| SetPieceRole::ALL.iter().position(|r| *r == role))
                .map(|index| index + 1)
                .unwrap_or(0),
        };
    }

    fn choose_menu_option(&mut self) -> PlanOutcome {
        let options = self.menu_options();
        if options.is_empty() {
            self.menu = None;
            return PlanOutcome::None;
        }
        let cursor = self.menu_cursor.min(options.len() - 1);
        let Some(id) = self.selected_id() else {
            self.menu = None;
            return PlanOutcome::None;
        };
        match self.menu {
            Some(PlanMenu::Duty) => match cursor {
                0 => self.orders.set_duty(id, PlayerDuty::Default),
                1 => self.orders.set_duty(id, PlayerDuty::StayBack),
                2 => self.orders.set_duty(id, PlayerDuty::AlwaysAttack),
                _ => {
                    if self.rivals.is_empty() {
                        self.message = Some("No hay rivales en cancha para marcar.".into());
                    } else {
                        self.menu = Some(PlanMenu::Mark);
                        self.menu_cursor = match self.orders.duty(id) {
                            PlayerDuty::ManMark(target) => self
                                .rivals
                                .iter()
                                .position(|p| p.id == target)
                                .unwrap_or(0),
                            _ => 0,
                        };
                        return PlanOutcome::None;
                    }
                }
            },
            Some(PlanMenu::Mark) => {
                if let Some(rival) = self.rivals.get(cursor) {
                    self.orders.set_duty(id, PlayerDuty::ManMark(rival.id));
                }
            }
            Some(PlanMenu::CornerRole) => {
                let role = if cursor == 0 {
                    None
                } else {
                    SetPieceRole::ALL.get(cursor - 1).copied()
                };
                self.assign_role(RoleField::Corner, id, role);
            }
            Some(PlanMenu::FreeKickRole) => {
                let role = if cursor == 0 {
                    None
                } else {
                    SetPieceRole::ALL.get(cursor - 1).copied()
                };
                self.assign_role(RoleField::FreeKick, id, role);
            }
            None => {}
        }
        self.menu = None;
        self.dirty = true;
        PlanOutcome::None
    }

    fn cycle_duty(&mut self, direction: i32) {
        let Some(id) = self.selected_id() else {
            return;
        };
        if direction < 0 {
            self.orders.set_duty(id, PlayerDuty::Default);
            self.dirty = true;
            return;
        }
        let options = [
            PlayerDuty::Default,
            PlayerDuty::StayBack,
            PlayerDuty::AlwaysAttack,
        ];
        let current = options
            .iter()
            .position(|duty| *duty == self.orders.duty(id))
            .unwrap_or(0);
        let next = wrap_index(current as i32 + direction.signum(), options.len());
        self.orders.set_duty(id, options[next]);
        self.dirty = true;
    }

    fn cycle_role(&mut self, field: RoleField, direction: i32) {
        let Some(id) = self.selected_id() else {
            return;
        };
        if direction < 0 {
            self.assign_role(field, id, None);
            return;
        }
        let current = match field {
            RoleField::Corner => self.orders.corner_role(id),
            RoleField::FreeKick => self.orders.free_kick_role(id),
        };
        let index = current
            .and_then(|role| SetPieceRole::ALL.iter().position(|r| *r == role))
            .map(|index| index + 1)
            .unwrap_or(0);
        let next = wrap_index(index as i32 + direction.signum(), SetPieceRole::ALL.len() + 1);
        let role = if next == 0 {
            None
        } else {
            Some(SetPieceRole::ALL[next - 1])
        };
        self.assign_role(field, id, role);
    }

    fn adjust_focused(&mut self, clicks: i32) {
        match self.focused() {
            PlanRow::Field(field) => {
                if field.step(&mut self.instructions, clicks) {
                    self.dirty = true;
                }
            }
            PlanRow::Duty => self.cycle_duty(clicks),
            PlanRow::CornerRole => self.cycle_role(RoleField::Corner, clicks),
            PlanRow::FreeKickRole => self.cycle_role(RoleField::FreeKick, clicks),
            _ => {}
        }
    }

    fn confirm_focused(&mut self) -> PlanOutcome {
        match self.focused() {
            PlanRow::Field(field) => {
                if !field.is_slider() && field.step(&mut self.instructions, 1) {
                    self.dirty = true;
                }
                PlanOutcome::None
            }
            PlanRow::Preset(index) => {
                if let Some(preset) = TacticalPreset::ALL.get(index) {
                    self.apply_preset(*preset);
                }
                PlanOutcome::None
            }
            PlanRow::Duty => {
                self.open_menu(PlanMenu::Duty);
                PlanOutcome::None
            }
            PlanRow::CornerRole => {
                self.open_menu(PlanMenu::CornerRole);
                PlanOutcome::None
            }
            PlanRow::FreeKickRole => {
                self.open_menu(PlanMenu::FreeKickRole);
                PlanOutcome::None
            }
            PlanRow::Save => PlanOutcome::Save,
            PlanRow::Load => PlanOutcome::Load,
            PlanRow::Close => PlanOutcome::Close,
        }
    }

    /// Procesa una acción de teclado/gamepad.
    pub fn input(&mut self, input: PlanInput) -> PlanOutcome {
        if self.menu.is_some() {
            let count = self.menu_options().len();
            match input {
                PlanInput::Up => {
                    if count > 0 {
                        self.menu_cursor = wrap_index(self.menu_cursor as i32 - 1, count);
                    }
                }
                PlanInput::Down => {
                    if count > 0 {
                        self.menu_cursor = wrap_index(self.menu_cursor as i32 + 1, count);
                    }
                }
                PlanInput::Confirm => return self.choose_menu_option(),
                PlanInput::Back => {
                    self.menu = None;
                }
                _ => {}
            }
            return PlanOutcome::None;
        }
        match input {
            PlanInput::Up | PlanInput::Down | PlanInput::Left | PlanInput::Right => {
                if self.focus_pitch {
                    let (dx, dy) = match input {
                        PlanInput::Up => (0, 1),
                        PlanInput::Down => (0, -1),
                        PlanInput::Left => (-1, 0),
                        _ => (1, 0),
                    };
                    self.move_selection(dx, dy);
                } else {
                    match input {
                        PlanInput::Up => self.move_focus(-1),
                        PlanInput::Down => self.move_focus(1),
                        PlanInput::Left => self.adjust_focused(-1),
                        _ => self.adjust_focused(1),
                    }
                }
                PlanOutcome::None
            }
            PlanInput::Confirm => {
                if self.focus_pitch {
                    self.focus_on_row(PlanRow::Duty);
                    PlanOutcome::None
                } else {
                    self.confirm_focused()
                }
            }
            PlanInput::Tab => {
                self.focus_pitch = !self.focus_pitch;
                PlanOutcome::None
            }
            PlanInput::PresetNext => {
                let current = self
                    .active_preset()
                    .and_then(|preset| TacticalPreset::ALL.iter().position(|p| *p == preset))
                    .unwrap_or(TacticalPreset::ALL.len() - 1);
                let next = wrap_index(current as i32 + 1, TacticalPreset::ALL.len());
                self.apply_preset(TacticalPreset::ALL[next]);
                PlanOutcome::None
            }
            PlanInput::PresetPrev => {
                let current = self
                    .active_preset()
                    .and_then(|preset| TacticalPreset::ALL.iter().position(|p| *p == preset))
                    .unwrap_or(0);
                let next = wrap_index(current as i32 - 1, TacticalPreset::ALL.len());
                self.apply_preset(TacticalPreset::ALL[next]);
                PlanOutcome::None
            }
            PlanInput::Back => PlanOutcome::Close,
        }
    }

    /// Procesa un clic del mouse.
    pub fn click(&mut self, hit: PlanHit) -> PlanOutcome {
        match hit {
            PlanHit::Token(index) => {
                self.select_player(index);
                PlanOutcome::None
            }
            PlanHit::MenuOption(index) => {
                self.menu_cursor = index;
                self.choose_menu_option()
            }
            PlanHit::Slider { field, fraction } => {
                field.set_fraction(&mut self.instructions, fraction);
                self.focus_on_row(PlanRow::Field(field));
                self.dragging = Some(field);
                self.dirty = true;
                PlanOutcome::None
            }
            PlanHit::Row(row) => {
                self.focus_on_row(row);
                match row {
                    PlanRow::Field(field) => {
                        if !field.is_slider() {
                            field.step(&mut self.instructions, 1);
                            self.dirty = true;
                        }
                        PlanOutcome::None
                    }
                    PlanRow::Preset(index) => {
                        if let Some(preset) = TacticalPreset::ALL.get(index) {
                            self.apply_preset(*preset);
                        }
                        PlanOutcome::None
                    }
                    PlanRow::Duty => {
                        self.open_menu(PlanMenu::Duty);
                        PlanOutcome::None
                    }
                    PlanRow::CornerRole => {
                        self.open_menu(PlanMenu::CornerRole);
                        PlanOutcome::None
                    }
                    PlanRow::FreeKickRole => {
                        self.open_menu(PlanMenu::FreeKickRole);
                        PlanOutcome::None
                    }
                    PlanRow::Save => PlanOutcome::Save,
                    PlanRow::Load => PlanOutcome::Load,
                    PlanRow::Close => PlanOutcome::Close,
                }
            }
        }
    }

    /// Actualiza el hover del mouse con el layout actual.
    pub fn hover_at(&mut self, layout: &GamePlanLayout, x: i32, y: i32) {
        self.hover = layout.hit(x, y);
    }

    /// Arrastra el slider en curso hasta la posición horizontal `x`.
    pub fn drag_to(&mut self, layout: &GamePlanLayout, x: i32, y: i32) {
        let Some(field) = self.dragging else {
            return;
        };
        if let Some(fraction) = layout.slider_fraction(field, x, y) {
            if field.set_fraction(&mut self.instructions, fraction) {
                self.dirty = true;
            }
        }
    }

    /// Suelta el botón del mouse.
    pub fn end_drag(&mut self) {
        self.dragging = None;
    }

    /// Resumen de una línea para la cabecera.
    pub fn summary(&self) -> String {
        format!(
            "{} · {} · {} · {}",
            self.team_name,
            self.instructions.summary(),
            match self.active_preset() {
                Some(preset) => format!("preset {}", preset.label()),
                None => "personalizado".into(),
            },
            format!("{} órdenes", self.orders.len())
        )
    }

    /// Ayuda en pantalla, también útil para tests.
    pub fn help_lines(&self) -> Vec<&'static str> {
        vec![
            "Mouse: clic en un jugador · clic o arrastre en los sliders · clic en presets y botones.",
            "Teclado: flechas mover · A/D ajustar · Enter abrir · Tab cancha/panel · 1-5 preset · G/L guardar/cargar.",
            "Gamepad: stick/D-pad mover · A confirmar · B volver · LB/RB preset.",
            "Esc vuelve a la pausa; el partido queda congelado mientras editás.",
        ]
    }

    /// Datos que se persisten por equipo.
    pub fn to_saved(&self) -> SavedGamePlan {
        SavedGamePlan {
            instructions: self.instructions,
            orders: self.orders.clone(),
        }
    }

    /// Reemplaza instrucciones y órdenes con un plan guardado.
    pub fn apply_saved(&mut self, saved: &SavedGamePlan) {
        self.instructions = saved.instructions;
        self.orders = saved.orders.clone();
        self.dirty = true;
    }
}

// ---------------------------------------------------------------------------
// Layout de la pantalla
// ---------------------------------------------------------------------------

/// Posiciones en pantalla de todos los elementos clickeables de la pantalla.
#[derive(Debug, Clone, PartialEq)]
pub struct GamePlanLayout {
    pub screen: Rect,
    pub pitch: Rect,
    pub panel: Rect,
    /// Ficha del jugador elegido (título + datos) arriba del panel derecho.
    pub detail: Rect,
    pub tokens: Vec<Rect>,
    /// Una entrada por fila navegable (los presets son chips individuales).
    pub rows: Vec<(PlanRow, Rect)>,
    pub menu: Option<Rect>,
    pub menu_options: Vec<Rect>,
}

impl GamePlanLayout {
    /// Calcula el layout para un tamaño lógico de pantalla y el estado actual.
    pub fn new(width: i32, height: i32, state: &GamePlanState) -> Self {
        let width = width.max(MIN_WIDTH);
        let height = height.max(MIN_HEIGHT);
        let screen = area(0, 0, width, height);
        let content_top = HEADER_HEIGHT + 8;
        let content_h = (height - content_top - FOOTER_HEIGHT - 8).max(220);
        let pitch_w = ((width as f32 * 0.42) as i32).clamp(320, 640);
        let pitch = area(SCREEN_MARGIN, content_top, pitch_w, content_h);
        let panel_x = SCREEN_MARGIN + pitch_w + 18;
        let panel = area(
            panel_x,
            content_top,
            width - panel_x - SCREEN_MARGIN,
            content_h,
        );

        let tokens = state
            .players
            .iter()
            .map(|player| token_rect(&state.formation, player.slot, &pitch))
            .collect();

        let inner_x = panel.min.x as i32 + PANEL_PADDING;
        let inner_y = panel.min.y as i32 + PANEL_PADDING;
        let inner_w = panel.width() as i32 - PANEL_PADDING * 2;
        let left_w = (inner_w as f32 * 0.56) as i32;
        let right_x = inner_x + left_w + 12;
        let right_w = inner_w - left_w - 12;

        let mut rows: Vec<(PlanRow, Rect)> = Vec::new();
        // En pantallas bajas las filas se comprimen para que presets y botones
        // entren sin superponerse.
        let button_y = panel.max.y as i32 - PANEL_PADDING - 30;
        let fields_y = inner_y + 34;
        let available = button_y - 8 - PRESET_HEIGHT - 6 - fields_y;
        let row_pitch = if available > 0 {
            (available / PlanField::ALL.len() as i32).clamp(ROW_HEIGHT + 2, ROW_PITCH)
        } else {
            ROW_HEIGHT + 2
        };
        for (index, field) in PlanField::ALL.iter().enumerate() {
            rows.push((
                PlanRow::Field(*field),
                area(inner_x, fields_y + index as i32 * row_pitch, left_w, ROW_HEIGHT),
            ));
        }
        let detail_y = inner_y + 34;
        let player_rows_y = detail_y + 52;
        rows.push((
            PlanRow::Duty,
            area(right_x, player_rows_y, right_w, ROW_HEIGHT),
        ));
        rows.push((
            PlanRow::CornerRole,
            area(right_x, player_rows_y + row_pitch, right_w, ROW_HEIGHT),
        ));
        rows.push((
            PlanRow::FreeKickRole,
            area(right_x, player_rows_y + row_pitch * 2, right_w, ROW_HEIGHT),
        ));
        // Presets debajo de la ficha, a lo ancho de la columna derecha: así las
        // etiquetas completas entran en cualquier resolución.
        let presets_y = player_rows_y + row_pitch * 3 + 24;
        for index in 0..TacticalPreset::ALL.len() {
            rows.push((
                PlanRow::Preset(index),
                area(
                    right_x,
                    presets_y + index as i32 * (PRESET_HEIGHT + 4),
                    right_w,
                    PRESET_HEIGHT,
                ),
            ));
        }

        let (menu, menu_options) = if state.menu.is_some() {
            let options = state.menu_options();
            // El menú es modal sobre la ficha del jugador: se dibuja último y
            // el hit-test lo consulta primero.
            let menu_y = detail_y;
            let menu_h = options.len() as i32 * MENU_ROW_HEIGHT + 10;
            let menu_rect = area(right_x, menu_y, right_w, menu_h);
            let options_rects = (0..options.len())
                .map(|index| {
                    area(
                        right_x + 5,
                        menu_y + 5 + index as i32 * MENU_ROW_HEIGHT,
                        right_w - 10,
                        MENU_ROW_HEIGHT,
                    )
                })
                .collect();
            (Some(menu_rect), options_rects)
        } else {
            (None, Vec::new())
        };

        let button_w = (inner_w - 2 * 10) / 3;
        rows.push((PlanRow::Save, area(inner_x, button_y, button_w, 30)));
        rows.push((
            PlanRow::Load,
            area(inner_x + button_w + 10, button_y, button_w, 30),
        ));
        rows.push((
            PlanRow::Close,
            area(inner_x + (button_w + 10) * 2, button_y, button_w, 30),
        ));

        Self {
            screen,
            pitch,
            panel,
            detail: area(right_x, detail_y, right_w, 44),
            tokens,
            rows,
            menu,
            menu_options,
        }
    }

    /// Rectángulo de una fila navegable.
    pub fn row(&self, row: PlanRow) -> Option<Rect> {
        self.rows
            .iter()
            .find(|(candidate, _)| *candidate == row)
            .map(|(_, rect)| *rect)
    }

    /// Rectángulo de un campo del panel.
    pub fn field(&self, field: PlanField) -> Option<Rect> {
        self.row(PlanRow::Field(field))
    }

    /// Zona de la barra de un slider dentro de su fila.
    pub fn slider_bar(&self, field: PlanField) -> Option<Rect> {
        let row = self.field(field)?;
        if !field.is_slider() {
            return None;
        }
        let x = row.min.x as i32 + 132;
        // Deja lugar a la derecha para el valor numérico.
        let w = (row.width() as i32 - 132 - 74).max(40);
        Some(area(x, row.min.y as i32 + 7, w, 12))
    }

    /// Fracción 0..1 de un slider para la posición horizontal `x`.
    pub fn slider_fraction(&self, field: PlanField, x: i32, _y: i32) -> Option<f32> {
        let bar = self.slider_bar(field)?;
        Some(((x as f32 - bar.min.x) / bar.width().max(1.0)).clamp(0.0, 1.0))
    }

    /// Hit-test del mouse: lo que hay en `(x, y)`.
    pub fn hit(&self, x: i32, y: i32) -> Option<PlanHit> {
        let point = Vec2::new(x as f32, y as f32);
        for (index, rect) in self.menu_options.iter().enumerate() {
            if rect.contains(point) {
                return Some(PlanHit::MenuOption(index));
            }
        }
        for (index, rect) in self.tokens.iter().enumerate() {
            if rect.contains(point) {
                return Some(PlanHit::Token(index));
            }
        }
        for (row, rect) in &self.rows {
            if !rect.contains(point) {
                continue;
            }
            if let PlanRow::Field(field) = row {
                if let Some(bar) = self.slider_bar(*field) {
                    if bar.contains(point) {
                        let fraction =
                            ((point.x - bar.min.x) / bar.width().max(1.0)).clamp(0.0, 1.0);
                        return Some(PlanHit::Slider {
                            field: *field,
                            fraction,
                        });
                    }
                }
            }
            return Some(PlanHit::Row(*row));
        }
        None
    }
}

/// Rectángulo en pantalla del token de un jugador dentro de la cancha.
fn token_rect(formation: &Formation, slot: usize, pitch: &Rect) -> Rect {
    let slot = formation.slots.get(slot).or_else(|| formation.slots.last());
    let center = match slot {
        Some(slot) => Vec2::new(
            pitch.min.x + slot.y * pitch.width(),
            pitch.max.y - slot.x * pitch.height(),
        ),
        None => pitch.center(),
    };
    let half = TOKEN_SIZE as f32 * 0.5;
    let inset = half + 2.0;
    let center = Vec2::new(
        center.x.clamp(pitch.min.x + inset, pitch.max.x - inset),
        center.y.clamp(pitch.min.y + inset, pitch.max.y - inset),
    );
    Rect::from_center_size(center, Vec2::splat(TOKEN_SIZE as f32))
}

// ---------------------------------------------------------------------------
// Persistencia por equipo
// ---------------------------------------------------------------------------

/// Plan guardado de un equipo: instrucciones avanzadas + órdenes por jugador.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedGamePlan {
    pub instructions: TeamInstructions,
    pub orders: TeamOrders,
}

/// Archivo de planes dentro del directorio de partidas.
pub const GAMEPLAN_FILE: &str = "gameplans.txt";
/// Cabecera del formato de texto.
pub const GAMEPLAN_HEADER: &str = "rustball-gameplan-v1";

/// Planes por equipo. Se serializa con [`TeamInstructions::encode`] y
/// [`TeamOrders::encode`], un equipo por línea separada por tabulaciones.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GamePlanBook {
    plans: BTreeMap<TeamId, SavedGamePlan>,
}

impl GamePlanBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, team: TeamId) -> Option<&SavedGamePlan> {
        self.plans.get(&team)
    }

    pub fn set(&mut self, team: TeamId, plan: SavedGamePlan) {
        self.plans.insert(team, plan);
    }

    pub fn set_plan(&mut self, team: TeamId, instructions: TeamInstructions, orders: TeamOrders) {
        self.plans.insert(team, SavedGamePlan { instructions, orders });
    }

    pub fn remove(&mut self, team: TeamId) -> Option<SavedGamePlan> {
        self.plans.remove(&team)
    }

    pub fn len(&self) -> usize {
        self.plans.len()
    }

    pub fn is_empty(&self) -> bool {
        self.plans.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (TeamId, &SavedGamePlan)> {
        self.plans.iter().map(|(team, plan)| (*team, plan))
    }

    /// Serializa el libro completo: cabecera y una línea
    /// `equipo<TAB>instrucciones<TAB>órdenes` por equipo.
    pub fn encode(&self) -> String {
        let mut out = String::from(GAMEPLAN_HEADER);
        for (team, plan) in &self.plans {
            out.push('\n');
            out.push_str(&format!(
                "{}\t{}\t{}",
                team.raw(),
                plan.instructions.encode(),
                plan.orders.encode()
            ));
        }
        out
    }

    /// Lee el formato de [`GamePlanBook::encode`]. Las líneas inválidas se
    /// ignoran para no perder el resto del archivo.
    pub fn decode(text: &str) -> Option<Self> {
        // Ojo: no recortar la línea entera, porque las órdenes vacías dejan una
        // tabulación final significativa (`equipo<TAB>instrucciones<TAB>`).
        let mut lines = text
            .lines()
            .map(|line| line.trim_end_matches('\r'))
            .filter(|line| !line.trim().is_empty());
        if lines.next()?.trim() != GAMEPLAN_HEADER {
            return None;
        }
        let mut book = Self::new();
        for line in lines {
            let mut parts = line.split('\t');
            let (Some(team), Some(instructions), Some(orders), None) = (
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
            ) else {
                continue;
            };
            let Ok(team) = team.parse::<u32>() else {
                continue;
            };
            let (Some(instructions), Some(orders)) =
                (TeamInstructions::decode(instructions), TeamOrders::decode(orders))
            else {
                continue;
            };
            book.plans
                .insert(TeamId(team), SavedGamePlan { instructions, orders });
        }
        Some(book)
    }

    /// Ruta del archivo dentro del directorio de partidas.
    pub fn path(dir: &Path) -> PathBuf {
        dir.join(GAMEPLAN_FILE)
    }

    /// Guarda el libro en `dir/gameplans.txt`. Un libro vacío borra el archivo.
    pub fn save(&self, dir: &Path) -> Result<PathBuf, String> {
        let path = Self::path(dir);
        if self.is_empty() {
            let _ = std::fs::remove_file(&path);
            return Ok(path);
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("no se pudo crear {}: {e}", dir.display()))?;
        std::fs::write(&path, self.encode())
            .map_err(|e| format!("no se pudo guardar {}: {e}", path.display()))?;
        Ok(path)
    }

    /// Carga `dir/gameplans.txt`; si no existe o está roto devuelve un libro vacío.
    pub fn load(dir: &Path) -> Self {
        let path = Self::path(dir);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::new();
        };
        Self::decode(&text).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::World;
    use rb_sim::MatchConfig;

    fn sample_state() -> GamePlanState {
        let formation = Formation::preset("4-3-3").expect("4-3-3");
        let players = (0..11)
            .map(|index| {
                PlanPlayer::new(
                    PlayerId(100 + index as u32),
                    (index + 1) as u8,
                    format!("JUG{index}"),
                    formation.slots[index].position,
                    index,
                    40.0 + index as f32,
                )
            })
            .collect();
        let rivals = (0..11)
            .map(|index| {
                PlanPlayer::new(
                    PlayerId(200 + index as u32),
                    (index + 1) as u8,
                    format!("RIV{index}"),
                    Position::Cmf,
                    index,
                    50.0,
                )
            })
            .collect();
        GamePlanState::new(
            0,
            TeamId(1),
            "Local",
            formation,
            players,
            rivals,
            TacticalPreset::Balanced.instructions(),
            TeamOrders::new(),
        )
    }

    fn engine_for_plan() -> MatchEngine {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let config = MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: rb_data::CompetitionRules::standard(),
            physics: world.physics,
            seed: 7,
        };
        MatchEngine::new(&world, config)
    }

    #[test]
    fn layout_keeps_pitch_panel_tokens_and_rows_on_screen() {
        let state = sample_state();
        for (width, height) in [(1280, 720), (1024, 576), (1600, 900)] {
            let layout = GamePlanLayout::new(width, height, &state);
            assert!(layout.screen.contains(layout.pitch.min));
            assert!(layout.screen.contains(layout.pitch.max));
            assert!(layout.screen.contains(layout.panel.max));
            assert!(
                layout.pitch.max.x <= layout.panel.min.x,
                "la cancha y el panel no se pisan"
            );
            assert_eq!(layout.tokens.len(), 11);
            for token in &layout.tokens {
                assert!(
                    layout.pitch.contains(token.min) && layout.pitch.contains(token.max),
                    "token fuera de la cancha: {token:?}"
                );
            }
            for (row, rect) in &layout.rows {
                assert!(
                    layout.panel.contains(rect.min) && layout.panel.contains(rect.max),
                    "fila {row:?} fuera del panel: {rect:?}"
                );
            }
            // Las filas no se superponen entre sí.
            for (index, (_, a)) in layout.rows.iter().enumerate() {
                for (_, b) in layout.rows.iter().skip(index + 1) {
                    let overlap = a.min.x < b.max.x
                        && b.min.x < a.max.x
                        && a.min.y < b.max.y
                        && b.min.y < a.max.y;
                    assert!(!overlap, "filas superpuestas: {a:?} y {b:?}");
                }
            }
        }
    }

    #[test]
    fn hit_test_reaches_tokens_sliders_presets_and_menu_options() {
        let mut state = sample_state();
        let layout = GamePlanLayout::new(1280, 720, &state);

        let token = layout.tokens[4];
        assert_eq!(
            layout.hit(token.center().x as i32, token.center().y as i32),
            Some(PlanHit::Token(4))
        );

        let bar = layout.slider_bar(PlanField::DefensiveLine).expect("barra");
        let x = bar.min.x + bar.width() * 0.75;
        match layout.hit(x as i32, bar.center().y as i32) {
            Some(PlanHit::Slider { field, fraction }) => {
                assert_eq!(field, PlanField::DefensiveLine);
                assert!((fraction - 0.75).abs() < 0.01, "fracción {fraction}");
            }
            other => panic!("se esperaba un slider: {other:?}"),
        }

        let preset = layout.row(PlanRow::Preset(2)).expect("chip");
        assert_eq!(
            layout.hit(preset.center().x as i32, preset.center().y as i32),
            Some(PlanHit::Row(PlanRow::Preset(2)))
        );

        state.menu = Some(PlanMenu::CornerRole);
        let layout = GamePlanLayout::new(1280, 720, &state);
        assert_eq!(layout.menu_options.len(), 10);
        let option = layout.menu_options[3];
        assert_eq!(
            layout.hit(option.center().x as i32, option.center().y as i32),
            Some(PlanHit::MenuOption(3))
        );
    }

    #[test]
    fn clicking_a_token_selects_the_player_and_focuses_the_pitch() {
        let mut state = sample_state();
        state.focus_on_row(PlanRow::Save);
        assert!(!state.focus_pitch);
        let outcome = state.click(PlanHit::Token(6));
        assert_eq!(outcome, PlanOutcome::None);
        assert_eq!(state.selected, 6);
        assert!(state.focus_pitch);
        assert_eq!(state.selected_id(), Some(PlayerId(106)));
    }

    #[test]
    fn slider_click_and_drag_clamp_and_update() {
        let mut state = sample_state();
        let layout = GamePlanLayout::new(1280, 720, &state);
        let bar = layout.slider_bar(PlanField::Tempo).expect("barra");

        state.click(PlanHit::Slider {
            field: PlanField::Tempo,
            fraction: 0.5,
        });
        assert_eq!(state.instructions.tempo, 50);
        assert_eq!(state.dragging, Some(PlanField::Tempo));

        state.drag_to(&layout, bar.min.x as i32 - 200, bar.center().y as i32);
        assert_eq!(state.instructions.tempo, 0);
        state.drag_to(&layout, bar.max.x as i32 + 200, bar.center().y as i32);
        assert_eq!(state.instructions.tempo, 100);
        state.end_drag();
        assert_eq!(state.dragging, None);

        // Un clic fuera de la barra no mueve el valor.
        let row = layout.field(PlanField::Tempo).expect("fila");
        let outcome = state.click(PlanHit::Row(PlanRow::Field(PlanField::Tempo)));
        assert_eq!(outcome, PlanOutcome::None);
        assert_eq!(state.instructions.tempo, 100);
        assert!(row.contains(Vec2::new(row.min.x + 2.0, row.center().y)));
    }

    #[test]
    fn preset_applies_and_editing_turns_it_custom() {
        let mut state = sample_state();
        assert_eq!(state.active_preset(), Some(TacticalPreset::Balanced));

        state.focus_on_row(PlanRow::Preset(1));
        state.input(PlanInput::Confirm);
        assert_eq!(state.instructions, TacticalPreset::TikiTaka.instructions());
        assert_eq!(state.active_preset(), Some(TacticalPreset::TikiTaka));

        state.focus_on_row(PlanRow::Field(PlanField::Fluidity));
        state.input(PlanInput::Right);
        assert_eq!(state.instructions.fluidity, 85);
        assert_eq!(state.active_preset(), None, "al editar deja de ser preset");
        // El resto del preset se conserva.
        assert_eq!(state.instructions.style, PlayingStyle::Possession);

        // LB/RB recorren los presets.
        state.input(PlanInput::PresetNext);
        assert!(state.active_preset().is_some());
        state.input(PlanInput::PresetPrev);
        assert!(state.active_preset().is_some());
    }

    #[test]
    fn every_field_steps_clamps_and_round_trips_through_fraction() {
        let mut instructions = TacticalPreset::Balanced.instructions();
        for field in PlanField::ALL {
            for _ in 0..40 {
                field.step(&mut instructions, 1);
            }
            let text = field.value_text(&instructions);
            assert!(!text.is_empty(), "{field:?} sin valor");
            let fraction = field.fraction(&instructions);
            assert!((0.0..=1.0).contains(&fraction), "{field:?} {fraction}");
            field.set_fraction(&mut instructions, 0.0);
            field.set_fraction(&mut instructions, 1.0);
            assert_eq!(field.fraction(&instructions), 1.0, "{field:?} al máximo");
        }
        assert_eq!(instructions.defensive_line, 100);
        assert_eq!(instructions.attack_support, ATTACK_SUPPORT_MAX);
        assert_eq!(instructions.pressing, PressingLevel::High);
        assert_eq!(instructions.style, PlayingStyle::Counter);
        assert_eq!(instructions.marking, MarkingScheme::Man);
        assert!(instructions.offside_trap);
    }

    #[test]
    fn corner_role_selection_is_unique_toggles_and_feeds_the_box_indicator() {
        let mut state = sample_state();
        state.instructions.attack_support = 1;
        assert_eq!(state.box_runners().len(), 3);

        state.select_player(3);
        state.focus_on_row(PlanRow::CornerRole);
        state.input(PlanInput::Confirm);
        // Opción 2 = primer palo.
        state.menu_cursor = 2;
        state.input(PlanInput::Confirm);
        assert_eq!(
            state.orders.corner_role(PlayerId(103)),
            Some(SetPieceRole::NearPost)
        );
        assert!(state.is_box_runner(3));

        // Asignar el mismo rol a otro jugador se lo saca al primero.
        state.select_player(7);
        state.focus_on_row(PlanRow::CornerRole);
        state.input(PlanInput::Confirm);
        state.menu_cursor = 2;
        state.input(PlanInput::Confirm);
        assert_eq!(
            state.orders.corner_role(PlayerId(103)),
            None,
            "el rol es único"
        );
        assert_eq!(
            state.orders.corner_role(PlayerId(107)),
            Some(SetPieceRole::NearPost)
        );

        // Repetir el mismo rol en el mismo jugador lo quita.
        state.focus_on_row(PlanRow::CornerRole);
        state.input(PlanInput::Confirm);
        state.menu_cursor = 2;
        state.input(PlanInput::Confirm);
        assert_eq!(state.orders.corner_role(PlayerId(107)), None);

        // Un "quedarse" manual no sube al área.
        state.select_player(4);
        state.focus_on_row(PlanRow::CornerRole);
        state.input(PlanInput::Confirm);
        state.menu_cursor = 8; // quedarse
        state.input(PlanInput::Confirm);
        assert!(!state.is_box_runner(4));
    }

    #[test]
    fn free_kick_roles_are_independent_from_corner_roles() {
        let mut state = sample_state();
        state.select_player(2);
        state.focus_on_row(PlanRow::FreeKickRole);
        state.input(PlanInput::Confirm);
        state.menu_cursor = 4; // punto penal
        state.input(PlanInput::Confirm);
        assert_eq!(
            state.orders.free_kick_role(PlayerId(102)),
            Some(SetPieceRole::PenaltySpot)
        );
        assert_eq!(state.orders.corner_role(PlayerId(102)), None);
        assert_eq!(state.role_text(RoleField::FreeKick), "punto penal");

        // Izquierda limpia la asignación.
        state.input(PlanInput::Left);
        assert_eq!(state.orders.free_kick_role(PlayerId(102)), None);
    }

    #[test]
    fn man_marking_opens_the_rival_list_and_stores_the_target() {
        let mut state = sample_state();
        state.select_player(5);
        state.focus_on_row(PlanRow::Duty);
        state.input(PlanInput::Confirm);
        assert_eq!(state.menu, Some(PlanMenu::Duty));
        state.menu_cursor = 3;
        state.input(PlanInput::Confirm);
        assert_eq!(state.menu, Some(PlanMenu::Mark), "abre la lista de rivales");
        state.menu_cursor = 2;
        state.input(PlanInput::Confirm);
        assert_eq!(
            state.orders.duty(PlayerId(105)),
            PlayerDuty::ManMark(PlayerId(202))
        );
        assert_eq!(state.menu, None);
        assert!(state.duty_text().contains("RIV2"));
    }

    #[test]
    fn attack_support_changes_the_automatic_box_runners() {
        let mut state = sample_state();
        state.instructions.attack_support = 1;
        assert_eq!(state.box_runners().len(), 3);
        state.instructions.attack_support = 2;
        assert_eq!(state.box_runners().len(), 5);
        state.instructions.attack_support = 3;
        assert_eq!(state.box_runners().len(), 6);
        // El arquero nunca sube.
        assert!(!state.is_box_runner(0));
        // El mejor cabeceador entra primero entre los automáticos.
        let best = state
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.is_goalkeeper())
            .max_by(|(_, a), (_, b)| {
                a.aerial
                    .partial_cmp(&b.aerial)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(index, _)| index)
            .unwrap();
        assert!(state.is_box_runner(best));
    }

    #[test]
    fn keyboard_navigation_wraps_and_switches_between_pitch_and_panel() {
        let mut state = sample_state();
        assert_eq!(state.focused(), PlanRow::Field(PlanField::Pressing));
        state.input(PlanInput::Up);
        assert_eq!(state.focused(), PlanRow::Close, "da la vuelta");
        state.input(PlanInput::Down);
        assert_eq!(state.focused(), PlanRow::Field(PlanField::Pressing));

        state.input(PlanInput::Tab);
        assert!(state.focus_pitch);
        let before = state.selected;
        state.input(PlanInput::Up);
        assert_ne!(state.selected, before, "en cancha elige otro jugador");
        state.input(PlanInput::Confirm);
        assert!(!state.focus_pitch);
        assert_eq!(state.focused(), PlanRow::Duty);
    }

    #[test]
    fn book_encodes_and_decodes_every_team() {
        let mut book = GamePlanBook::new();
        let mut home_orders = TeamOrders::new();
        home_orders.set_duty(PlayerId(9), PlayerDuty::AlwaysAttack);
        home_orders.set_corner_role(PlayerId(9), Some(SetPieceRole::NearPost));
        home_orders.set_free_kick_role(PlayerId(9), Some(SetPieceRole::Taker));
        book.set_plan(TeamId(3), TacticalPreset::HighPress.instructions(), home_orders);
        book.set_plan(
            TeamId(7),
            TacticalPreset::Catenaccio.instructions(),
            TeamOrders::new(),
        );

        let encoded = book.encode();
        assert!(encoded.starts_with(GAMEPLAN_HEADER));
        assert_eq!(encoded.lines().count(), 3, "cabecera + un equipo por línea");
        let decoded = GamePlanBook::decode(&encoded).expect("decodifica");
        assert_eq!(decoded, book);
        assert_eq!(decoded.len(), 2);
        assert_eq!(
            decoded.get(TeamId(3)).unwrap().orders.duty(PlayerId(9)),
            PlayerDuty::AlwaysAttack
        );

        // Líneas rotas se ignoran y la cabecera es obligatoria.
        let mut broken = encoded.clone();
        broken.push_str("\nno-es-un-equipo\tv1,1\tx,y");
        let decoded = GamePlanBook::decode(&broken).expect("el resto sobrevive");
        assert_eq!(decoded.len(), 2);
        assert_eq!(GamePlanBook::decode("basura"), None);
    }

    #[test]
    fn book_saves_and_loads_from_disk() {
        let dir = std::env::temp_dir().join(format!(
            "rustball-gameplan-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut book = GamePlanBook::new();
        let mut orders = TeamOrders::new();
        orders.set_corner_role(PlayerId(4), Some(SetPieceRole::PenaltySpot));
        book.set_plan(TeamId(2), TacticalPreset::CounterAttack.instructions(), orders);
        let path = book.save(&dir).expect("guarda");
        assert!(path.exists());

        let loaded = GamePlanBook::load(&dir);
        assert_eq!(loaded, book);

        // Un libro vacío borra el archivo.
        GamePlanBook::new().save(&dir).expect("borra");
        assert!(!path.exists());
        assert!(GamePlanBook::load(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_round_trips_through_the_engine() {
        let mut engine = engine_for_plan();
        let mut state = GamePlanState::from_engine(&engine, 0);
        assert_eq!(state.players.len(), 11);
        assert_eq!(state.rivals.len(), 10, "los rivales de campo");
        assert_eq!(state.team_id, engine.teams[0].team_id);

        state.instructions = TacticalPreset::HighPress.instructions();
        state.orders.set_duty(state.players[6].id, PlayerDuty::StayBack);
        state
            .orders
            .set_corner_role(state.players[8].id, Some(SetPieceRole::NearPost));
        state.apply_to_engine(&mut engine);

        assert_eq!(engine.instructions(0), state.instructions);
        assert_eq!(engine.orders(0), &state.orders);
        // El panel clásico (Tactics) queda coherente con lo escrito.
        assert_eq!(
            engine.teams[0].tactics.offside_trap,
            state.instructions.offside_trap
        );

        // El estado reconstruido conserva las órdenes.
        let rebuilt = GamePlanState::from_engine(&engine, 0);
        assert_eq!(
            rebuilt.orders.corner_role(state.players[8].id),
            Some(SetPieceRole::NearPost)
        );
    }

    #[test]
    fn help_and_labels_cover_every_control() {
        let state = sample_state();
        let help = state.help_lines();
        assert!(help.len() >= 3);
        assert!(help.iter().any(|line| line.contains("Mouse")));
        assert!(help.iter().any(|line| line.contains("Gamepad")));

        let mut labels: Vec<&str> = PlanField::ALL.iter().map(|field| field.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), PlanField::ALL.len());
        assert!(!state.summary().is_empty());
    }
}
