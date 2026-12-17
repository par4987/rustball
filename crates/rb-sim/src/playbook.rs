//! Jugadas preparadas de pelota parada: biblioteca, asignación por contexto y
//! transición de salida.
//!
//! Una jugada preparada (`SetPlay`) es un guion de córner, tiro libre o lateral:
//! qué rol cumple cada jugador en el área, cuánto tarda el movimiento, quién es
//! el destinatario preferido del centro y con qué id numérico (22, 23, ...) se
//! guarda. La `PlayLibrary` las colecciona (hasta cinco activas) y
//! `PlayAssignments` decide cuál sale según el tipo de jugada, la zona del campo
//! y el botón que se aprieta, sin mezclarse con el disparo.
//!
//! `PlayTransition` define cuándo termina la fase extendida: el equipo atacante
//! se queda en el área mientras conserva la pelota en zona de ataque, con
//! histéresis para que un microtoque no desarme la jugada y un tope de tiempo.
//! En cuanto pierde la pelota, la jugada sale por la línea o el fondo, o se
//! agota el tope, se rearma la formación habitual.

use std::collections::BTreeMap;

use rb_core::math::Vec2;

use crate::engine::RestartKind;
use crate::geometry;
use crate::tactics::SetPieceRole;

/// Botones de jugada ensayada disponibles por equipo (1..=4).
pub const MAX_PLAY_BUTTONS: u8 = 4;
/// Jugadas activas como máximo en la biblioteca de un equipo.
pub const MAX_ACTIVE_PLAYS: usize = 5;
/// Segundos de posesión sostenida en ataque para confirmar la fase extendida.
pub const PLAY_EXTENDED_HOLD: f32 = 0.35;
/// Segundos de pérdida sostenida para rearmar (histéresis anti microtoque).
pub const PLAY_LOSS_GRACE: f32 = 0.8;
/// Tope de la fase extendida (segundos reales).
pub const PLAY_EXTENDED_MAX: f32 = 12.0;
/// Progreso (x normalizada hacia el arco rival) desde el que se considera que
/// el balón está en zona de ataque.
pub const PLAY_ATTACK_X: f32 = 0.62;

/// Tipo de jugada preparada: se arma en córner, tiro libre o lateral.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlayKind {
    Corner,
    FreeKick,
    ThrowIn,
}

impl PlayKind {
    /// Las tres clases de jugada preparada.
    pub const ALL: [PlayKind; 3] = [PlayKind::Corner, PlayKind::FreeKick, PlayKind::ThrowIn];

    /// Tipo de jugada de un reinicio. `None` en saque inicial, arco y penal.
    pub fn from_restart(kind: RestartKind) -> Option<Self> {
        match kind {
            RestartKind::Corner => Some(PlayKind::Corner),
            RestartKind::FreeKick => Some(PlayKind::FreeKick),
            RestartKind::ThrowIn => Some(PlayKind::ThrowIn),
            RestartKind::Kickoff | RestartKind::GoalKick | RestartKind::Penalty => None,
        }
    }

    /// Nombre corto en español.
    pub fn label(self) -> &'static str {
        match self {
            PlayKind::Corner => "córner",
            PlayKind::FreeKick => "tiro libre",
            PlayKind::ThrowIn => "lateral",
        }
    }

    /// Código estable para claves y guardado.
    pub fn code(self) -> &'static str {
        match self {
            PlayKind::Corner => "corner",
            PlayKind::FreeKick => "free-kick",
            PlayKind::ThrowIn => "throw-in",
        }
    }
}

/// Lado de la cancha desde la perspective del equipo que ataca.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlaySide {
    Left,
    Right,
}

impl PlaySide {
    pub fn label(self) -> &'static str {
        match self {
            PlaySide::Left => "izquierda",
            PlaySide::Right => "derecha",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            PlaySide::Left => "left",
            PlaySide::Right => "right",
        }
    }
}

/// Sector del campo donde se cobra un tiro libre o un lateral.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlaySector {
    Defensive,
    Middle,
    Offensive,
}

impl PlaySector {
    pub fn label(self) -> &'static str {
        match self {
            PlaySector::Defensive => "defensivo",
            PlaySector::Middle => "medio",
            PlaySector::Offensive => "ofensivo",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            PlaySector::Defensive => "defensive",
            PlaySector::Middle => "middle",
            PlaySector::Offensive => "offensive",
        }
    }
}

/// Zona de la cancha de un reinicio, relativa al equipo que lo ejecuta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayZone {
    pub side: PlaySide,
    pub sector: PlaySector,
}

/// Clasifica la posición del balón en lado y sector para el equipo que ataca
/// en `attacking_dir` (+1 hacia x creciente, -1 hacia x decreciente).
///
/// El lado es el de la banda visto por el que ataca (su izquierda/derecha) y el
/// sector mide el avance hacia el arco rival: defensivo, medio u ofensivo. Un
/// córner es siempre zona ofensiva.
pub fn classify_zone(kind: PlayKind, spot: Vec2, attacking_dir: f32) -> PlayZone {
    let facing = if attacking_dir >= 0.0 { 1.0 } else { -1.0 };
    // Frente al arco rival, la izquierda del atacante es +y si mira a +x y -y
    // si mira a -x.
    let side = if (spot.y - geometry::CENTER.y) * facing >= 0.0 {
        PlaySide::Left
    } else {
        PlaySide::Right
    };
    let sector = if kind == PlayKind::Corner {
        PlaySector::Offensive
    } else {
        let forward_x = if facing > 0.0 {
            spot.x
        } else {
            geometry::PITCH_LENGTH - spot.x
        };
        let third = geometry::PITCH_LENGTH / 3.0;
        if forward_x < third {
            PlaySector::Defensive
        } else if forward_x < third * 2.0 {
            PlaySector::Middle
        } else {
            PlaySector::Offensive
        }
    };
    PlayZone { side, sector }
}

/// Rol de un jugador dentro de la jugada preparada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlayRole {
    /// Bloque: se interpone en la trayectoria para liberar a otro.
    Block,
    /// Ataca el primer palo.
    NearPost,
    /// Ataca el segundo palo.
    FarPost,
    /// Desmarque hacia atrás para recibir el pase corto.
    CheckBack,
    /// Señuelo: arrastra a su marca hacia un palo para abrir el otro.
    Decoy,
    /// Ofrece el pase corto.
    ShortPass,
    /// Llega en segunda ola desde el borde del área.
    SecondWave,
}

impl PlayRole {
    pub const ALL: [PlayRole; 7] = [
        PlayRole::Block,
        PlayRole::NearPost,
        PlayRole::FarPost,
        PlayRole::CheckBack,
        PlayRole::Decoy,
        PlayRole::ShortPass,
        PlayRole::SecondWave,
    ];

    /// Nombre corto en español.
    pub fn label(self) -> &'static str {
        match self {
            PlayRole::Block => "bloque",
            PlayRole::NearPost => "primer palo",
            PlayRole::FarPost => "segundo palo",
            PlayRole::CheckBack => "desmarque atrás",
            PlayRole::Decoy => "señuelo",
            PlayRole::ShortPass => "pase corto",
            PlayRole::SecondWave => "segunda ola",
        }
    }

    /// Código estable.
    pub fn code(self) -> &'static str {
        match self {
            PlayRole::Block => "block",
            PlayRole::NearPost => "near-post",
            PlayRole::FarPost => "far-post",
            PlayRole::CheckBack => "check-back",
            PlayRole::Decoy => "decoy",
            PlayRole::ShortPass => "short-pass",
            PlayRole::SecondWave => "second-wave",
        }
    }

    /// Rol equivalente del reparto de área que ya usa el motor.
    pub fn set_piece_role(self) -> SetPieceRole {
        match self {
            PlayRole::Block => SetPieceRole::EdgeOfBox,
            PlayRole::NearPost => SetPieceRole::NearPost,
            PlayRole::FarPost => SetPieceRole::FarPost,
            PlayRole::CheckBack => SetPieceRole::Rebound,
            PlayRole::Decoy => SetPieceRole::PenaltySpot,
            PlayRole::ShortPass => SetPieceRole::ShortPass,
            PlayRole::SecondWave => SetPieceRole::SecondWave,
        }
    }

    /// ¿Ataca el área?
    pub fn is_box(self) -> bool {
        self != PlayRole::ShortPass
    }
}

/// Instrucción de un jugador en la jugada.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayInstruction {
    /// Índice en la plantilla del equipo. `None`: el motor elige al mejor para
    /// el rol.
    pub player: Option<usize>,
    pub role: PlayRole,
    /// Retardo (0..1) del movimiento respecto del avance de la jugada.
    pub delay: f32,
}

impl PlayInstruction {
    pub fn new(role: PlayRole) -> Self {
        Self {
            player: None,
            role,
            delay: 0.0,
        }
    }

    pub fn with_player(mut self, player: usize) -> Self {
        self.player = Some(player);
        self
    }

    pub fn with_delay(mut self, delay: f32) -> Self {
        self.delay = delay.clamp(0.0, 0.95);
        self
    }
}

/// Una jugada preparada.
#[derive(Debug, Clone, PartialEq)]
pub struct SetPlay {
    /// Id numérico visible (22, 23, ...).
    pub id: u16,
    pub name: String,
    pub kind: PlayKind,
    /// Reparto de roles en el área.
    pub instructions: Vec<PlayInstruction>,
    /// Anticipación del movimiento (0..1): cuánto se adelanta el desmarque
    /// antes del centro.
    pub timing: f32,
    /// Destinatario preferido del centro: índice en la plantilla. `None` deja
    /// que el motor busque el mejor cabeceador en el área.
    pub preferred_target: Option<usize>,
    /// Rol que el centro busca si no hay jugador preferido fijo.
    pub target_role: Option<PlayRole>,
}

impl SetPlay {
    /// Jugada nueva sin instrucciones (plan automático).
    pub fn new(id: u16, name: impl Into<String>, kind: PlayKind) -> Self {
        Self {
            id,
            name: name.into(),
            kind,
            instructions: Vec::new(),
            timing: 0.5,
            preferred_target: None,
            target_role: None,
        }
    }

    pub fn with_instructions(mut self, instructions: Vec<PlayInstruction>) -> Self {
        self.instructions = instructions;
        self
    }

    pub fn with_timing(mut self, timing: f32) -> Self {
        self.timing = timing.clamp(0.0, 1.0);
        self
    }

    pub fn with_target(mut self, player: usize) -> Self {
        self.preferred_target = Some(player);
        self
    }

    pub fn with_target_role(mut self, role: PlayRole) -> Self {
        self.target_role = Some(role);
        self
    }

    /// Instrucción de un rol, si la jugada la define.
    pub fn instruction(&self, role: PlayRole) -> Option<&PlayInstruction> {
        self.instructions.iter().find(|i| i.role == role)
    }

    /// Roles usados en la jugada, sin repetir y en orden.
    pub fn roles(&self) -> Vec<PlayRole> {
        let mut out = Vec::new();
        for instruction in &self.instructions {
            if !out.contains(&instruction.role) {
                out.push(instruction.role);
            }
        }
        out
    }
}

/// Clave de asignación: tipo de jugada + zona + botón.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlayKey {
    pub kind: PlayKind,
    pub side: PlaySide,
    pub sector: PlaySector,
    pub button: u8,
}

impl PlayKey {
    /// Clave de un córner (el sector es siempre el ofensivo).
    pub fn corner(side: PlaySide, button: u8) -> Self {
        Self {
            kind: PlayKind::Corner,
            side,
            sector: PlaySector::Offensive,
            button,
        }
    }

    /// Clave de un tiro libre o lateral en una zona.
    pub fn from_zone(kind: PlayKind, zone: PlayZone, button: u8) -> Self {
        Self {
            kind,
            side: zone.side,
            sector: zone.sector,
            button,
        }
    }

    /// Botón válido (1..=[`MAX_PLAY_BUTTONS`]).
    pub fn is_valid(&self) -> bool {
        self.button >= 1 && self.button <= MAX_PLAY_BUTTONS
    }

    /// Normaliza el sector de un córner al ofensivo, que es su única zona.
    pub fn normalized(self) -> Self {
        if self.kind == PlayKind::Corner {
            Self {
                sector: PlaySector::Offensive,
                ..self
            }
        } else {
            self
        }
    }
}

/// Errores de la biblioteca y de las asignaciones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayError {
    /// Ya existe una jugada con ese id.
    DuplicateId,
    /// No existe la jugada.
    NotFound,
    /// No se pueden activar más jugadas.
    ActiveFull,
    /// Botón fuera de 1..=[`MAX_PLAY_BUTTONS`].
    InvalidButton,
}

/// Biblioteca de jugadas preparadas de un equipo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayLibrary {
    plays: BTreeMap<u16, SetPlay>,
    /// Ids activos, en orden de activación (máximo cinco).
    active: Vec<u16>,
}

impl PlayLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.plays.len()
    }

    pub fn is_empty(&self) -> bool {
        self.plays.is_empty()
    }

    /// Alta de una jugada. Si hay lugar queda activa de entrada.
    pub fn add(&mut self, play: SetPlay) -> Result<(), PlayError> {
        if self.plays.contains_key(&play.id) {
            return Err(PlayError::DuplicateId);
        }
        let id = play.id;
        self.plays.insert(id, play);
        if self.active.len() < MAX_ACTIVE_PLAYS {
            self.active.push(id);
        }
        Ok(())
    }

    /// Baja de una jugada (también la saca de activas).
    pub fn remove(&mut self, id: u16) -> Option<SetPlay> {
        self.active.retain(|active| *active != id);
        self.plays.remove(&id)
    }

    /// Edición completa de una jugada existente.
    pub fn update(&mut self, play: SetPlay) -> Result<(), PlayError> {
        if !self.plays.contains_key(&play.id) {
            return Err(PlayError::NotFound);
        }
        self.plays.insert(play.id, play);
        Ok(())
    }

    pub fn get(&self, id: u16) -> Option<&SetPlay> {
        self.plays.get(&id)
    }

    pub fn get_mut(&mut self, id: u16) -> Option<&mut SetPlay> {
        self.plays.get_mut(&id)
    }

    /// Todas las jugadas, en orden de id.
    pub fn plays(&self) -> impl Iterator<Item = &SetPlay> {
        self.plays.values()
    }

    /// Ids activos en orden.
    pub fn active_ids(&self) -> &[u16] {
        &self.active
    }

    pub fn is_active(&self, id: u16) -> bool {
        self.active.contains(&id)
    }

    /// Jugadas activas, en orden.
    pub fn active_plays(&self) -> Vec<&SetPlay> {
        self.active
            .iter()
            .filter_map(|id| self.plays.get(id))
            .collect()
    }

    /// Activa o desactiva una jugada. Activar con la lista llena falla.
    pub fn set_active(&mut self, id: u16, active: bool) -> Result<(), PlayError> {
        if !self.plays.contains_key(&id) {
            return Err(PlayError::NotFound);
        }
        if active {
            if self.active.contains(&id) {
                return Ok(());
            }
            if self.active.len() >= MAX_ACTIVE_PLAYS {
                return Err(PlayError::ActiveFull);
            }
            self.active.push(id);
        } else {
            self.active.retain(|active_id| *active_id != id);
        }
        Ok(())
    }

    /// Cicla entre las jugadas activas: `delta` positivo avanza. Devuelve el id
    /// elegido.
    pub fn cycle_active(&self, current: Option<u16>, delta: isize) -> Option<u16> {
        if self.active.is_empty() {
            return None;
        }
        let position = current
            .and_then(|id| self.active.iter().position(|active| *active == id))
            .map(|position| position as isize)
            .unwrap_or(-1);
        let next = (position + delta).rem_euclid(self.active.len() as isize) as usize;
        Some(self.active[next])
    }
}

/// Asignaciones (tipo, zona, botón) -> id de jugada, de un equipo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayAssignments {
    entries: BTreeMap<PlayKey, u16>,
}

impl PlayAssignments {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Asigna una jugada a una clave. El córner normaliza su sector.
    pub fn set(&mut self, key: PlayKey, play: u16) -> Result<(), PlayError> {
        if !key.is_valid() {
            return Err(PlayError::InvalidButton);
        }
        self.entries.insert(key.normalized(), play);
        Ok(())
    }

    /// Borra la asignación de una clave y devuelve la jugada que tenía.
    pub fn clear(&mut self, key: PlayKey) -> Option<u16> {
        self.entries.remove(&key.normalized())
    }

    /// Borra todas las asignaciones a una jugada.
    pub fn clear_play(&mut self, play: u16) {
        self.entries.retain(|_, assigned| *assigned != play);
    }

    pub fn get(&self, key: PlayKey) -> Option<u16> {
        self.entries.get(&key.normalized()).copied()
    }

    /// Clave resultante para un contexto de juego.
    pub fn key_for(
        &self,
        kind: PlayKind,
        spot: Vec2,
        attacking_dir: f32,
        button: u8,
    ) -> PlayKey {
        let zone = classify_zone(kind, spot, attacking_dir);
        PlayKey::from_zone(kind, zone, button)
    }

    /// Jugada asignada para (tipo, posición del balón, botón), si hay.
    pub fn resolve(
        &self,
        kind: PlayKind,
        spot: Vec2,
        attacking_dir: f32,
        button: u8,
    ) -> Option<u16> {
        self.get(self.key_for(kind, spot, attacking_dir, button))
    }

    /// Botones con jugada asignada en este contexto, en orden.
    pub fn assigned_buttons(&self, kind: PlayKind, spot: Vec2, attacking_dir: f32) -> Vec<u8> {
        let zone = classify_zone(kind, spot, attacking_dir);
        (1..=MAX_PLAY_BUTTONS)
            .filter(|button| self.get(PlayKey::from_zone(kind, zone, *button)).is_some())
            .collect()
    }

    /// Siguiente botón con jugada asignada en el contexto (ciclado manual).
    pub fn cycle(
        &self,
        kind: PlayKind,
        spot: Vec2,
        attacking_dir: f32,
        current: u8,
        delta: isize,
    ) -> Option<u8> {
        let buttons = self.assigned_buttons(kind, spot, attacking_dir);
        if buttons.is_empty() {
            return None;
        }
        let position = buttons
            .iter()
            .position(|button| *button == current)
            .map(|position| position as isize)
            .unwrap_or(-1);
        let next = (position + delta).rem_euclid(buttons.len() as isize) as usize;
        Some(buttons[next])
    }

    /// Todas las asignaciones, en orden de clave.
    pub fn entries(&self) -> impl Iterator<Item = (&PlayKey, &u16)> {
        self.entries.iter()
    }
}

/// Fase de la jugada preparada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayPhase {
    /// Elegida al armar el reinicio, todavía no se jugó.
    Ready,
    /// El balón salió: fase extendida en el área mientras se pueda repetir.
    Extended,
    /// Se está rearmando la formación.
    Rearming,
}

/// Motivo de fin de la jugada preparada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayEndReason {
    /// Se perdió la pelota.
    LostPossession,
    /// El balón salió de la zona de ataque (o de la cancha).
    OutOfPlay,
    /// Se agotó el tope de tiempo de la fase extendida.
    Timeout,
    /// Hubo un reinicio nuevo (lateral, fondo, falta...).
    Restart,
}

impl PlayEndReason {
    pub fn label(self) -> &'static str {
        match self {
            PlayEndReason::LostPossession => "se perdió la pelota",
            PlayEndReason::OutOfPlay => "salió de la zona de ataque",
            PlayEndReason::Timeout => "se agotó el tiempo",
            PlayEndReason::Restart => "reinicio",
        }
    }
}

/// Estado de la transición de salida de una jugada preparada.
///
/// Es lógica pura (sin motor) para poder testear la histéresis y el tope de
/// tiempo de forma determinista: el motor le pasa la posesión y la posición del
/// balón en cada paso.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayTransition {
    pub phase: PlayPhase,
    pub team: usize,
    pub play: u16,
    /// Segundos desde la ejecución.
    pub elapsed: f32,
    /// Posesión sostenida por el equipo atacante en zona de ataque.
    pub hold: f32,
    /// Segundos acumulados fuera de la condición ideal (pérdida o salida).
    pub lost: f32,
}

impl PlayTransition {
    /// Transición armada al elegir la jugada para un reinicio.
    pub fn ready(team: usize, play: u16) -> Self {
        Self {
            phase: PlayPhase::Ready,
            team,
            play,
            elapsed: 0.0,
            hold: 0.0,
            lost: 0.0,
        }
    }

    /// El balón salió: empieza la fase extendida.
    pub fn executed(&mut self) {
        self.phase = PlayPhase::Extended;
        self.elapsed = 0.0;
        self.hold = 0.0;
        self.lost = 0.0;
    }

    /// ¿Sigue la fase extendida?
    pub fn is_extended(&self) -> bool {
        self.phase == PlayPhase::Extended
    }

    /// Segundos que le quedan a la fase extendida.
    pub fn seconds_left(&self) -> f32 {
        (PLAY_EXTENDED_MAX - self.elapsed).max(0.0)
    }

    /// Avanza un paso de la fase extendida con la posesión actual
    /// (`None` = balón libre) y la posición del balón.
    ///
    /// Se mantiene mientras el equipo atacante tenga la pelota en zona de
    /// ataque: la posesión se confirma con histéresis y una pérdida breve (un
    /// microtoque del rival) no rearma la jugada. Devuelve el motivo cuando
    /// corresponde terminarla.
    pub fn update(
        &mut self,
        dt: f32,
        possession: Option<usize>,
        ball: Vec2,
        attacking_dir: f32,
    ) -> Option<PlayEndReason> {
        if self.phase != PlayPhase::Extended {
            return None;
        }
        let dt = dt.max(0.0);
        self.elapsed += dt;
        if self.elapsed >= PLAY_EXTENDED_MAX {
            self.phase = PlayPhase::Rearming;
            return Some(PlayEndReason::Timeout);
        }
        let forward_x = if attacking_dir >= 0.0 {
            ball.x
        } else {
            geometry::PITCH_LENGTH - ball.x
        };
        let in_attack_zone = forward_x / geometry::PITCH_LENGTH >= PLAY_ATTACK_X;
        let out_of_pitch = !(0.0..=geometry::PITCH_LENGTH).contains(&ball.x)
            || !(0.0..=geometry::PITCH_WIDTH).contains(&ball.y);
        if out_of_pitch {
            self.phase = PlayPhase::Rearming;
            return Some(PlayEndReason::OutOfPlay);
        }
        let keeps_ball = possession == Some(self.team) && in_attack_zone;
        if keeps_ball {
            self.hold += dt;
            self.lost = 0.0;
        } else {
            self.hold = 0.0;
            // Un balón libre (sin dueño) no es una pérdida consumada: pesa
            // menos para no rearmar por un microtoque.
            let weight = if possession.is_none() { 0.5 } else { 1.0 };
            self.lost += dt * weight;
            if self.lost >= PLAY_LOSS_GRACE {
                self.phase = PlayPhase::Rearming;
                let reason = if possession == Some(self.team) {
                    PlayEndReason::OutOfPlay
                } else {
                    PlayEndReason::LostPossession
                };
                return Some(reason);
            }
        }
        None
    }

    /// Fuerza el fin (otro reinicio, final del partido).
    pub fn end(&mut self, _reason: PlayEndReason) {
        self.phase = PlayPhase::Rearming;
    }
}

/// Información pública de la jugada preparada en curso, para HUD y app.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayInfo {
    pub team: usize,
    pub play: u16,
    pub name: String,
    pub kind: PlayKind,
    pub button: u8,
    pub phase: PlayPhase,
    pub seconds_left: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corner_play(id: u16) -> SetPlay {
        SetPlay::new(id, format!("Córner {id}"), PlayKind::Corner)
            .with_instructions(vec![
                PlayInstruction::new(PlayRole::NearPost),
                PlayInstruction::new(PlayRole::FarPost),
                PlayInstruction::new(PlayRole::Decoy).with_delay(0.2),
            ])
            .with_timing(0.6)
            .with_target(4)
    }

    // -- biblioteca ------------------------------------------------------

    #[test]
    fn library_roundtrip_and_duplicates() {
        let mut library = PlayLibrary::new();
        assert!(library.is_empty());
        library.add(corner_play(22)).unwrap();
        library.add(corner_play(23)).unwrap();
        assert_eq!(library.len(), 2);
        assert_eq!(library.get(22).unwrap().name, "Córner 22");
        assert!(library.is_active(22));
        // Alta repetida.
        assert_eq!(library.add(corner_play(22)), Err(PlayError::DuplicateId));
        // Edición.
        let mut edited = library.get(23).unwrap().clone();
        edited.name = "Córner 23 editado".into();
        edited.timing = 0.9;
        library.update(edited).unwrap();
        assert_eq!(library.get(23).unwrap().timing, 0.9);
        // Edición de una que no existe.
        assert_eq!(
            library.update(corner_play(99)),
            Err(PlayError::NotFound)
        );
        // Baja.
        let removed = library.remove(22).unwrap();
        assert_eq!(removed.id, 22);
        assert!(!library.is_active(22));
        assert!(library.get(22).is_none());
    }

    #[test]
    fn at_most_five_plays_are_active() {
        let mut library = PlayLibrary::new();
        for id in 20..25 {
            library.add(corner_play(id)).unwrap();
        }
        assert_eq!(library.active_ids().len(), MAX_ACTIVE_PLAYS);
        library.add(corner_play(30)).unwrap();
        assert!(!library.is_active(30), "la sexta queda inactiva");
        assert_eq!(
            library.set_active(30, true),
            Err(PlayError::ActiveFull)
        );
        // Desactivando una entra la otra.
        library.set_active(20, false).unwrap();
        library.set_active(30, true).unwrap();
        assert_eq!(library.active_ids().len(), MAX_ACTIVE_PLAYS);
        // Ciclado entre activas.
        let first = library.active_ids()[0];
        let next = library.cycle_active(Some(first), 1).unwrap();
        assert_ne!(next, first);
        let back = library.cycle_active(Some(next), -1).unwrap();
        assert_eq!(back, first);
    }

    // -- asignaciones ----------------------------------------------------

    #[test]
    fn assignments_roundtrip() {
        let mut assignments = PlayAssignments::new();
        let key = PlayKey::corner(PlaySide::Left, 1);
        assert!(assignments.get(key).is_none());
        assignments.set(key, 22).unwrap();
        assert_eq!(assignments.get(key), Some(22));
        // El sector de un córner se normaliza: pedirlo como medio da igual.
        let odd = PlayKey {
            sector: PlaySector::Middle,
            ..key
        };
        assert_eq!(assignments.get(odd), Some(22));
        // Botón inválido.
        let bad = PlayKey::corner(PlaySide::Left, 0);
        assert_eq!(assignments.set(bad, 22), Err(PlayError::InvalidButton));
        // Borrado.
        assert_eq!(assignments.clear(key), Some(22));
        assert!(assignments.get(key).is_none());
        // Borrar por jugada.
        assignments.set(key, 23).unwrap();
        assignments.set(PlayKey::corner(PlaySide::Right, 2), 23).unwrap();
        assignments.clear_play(23);
        assert!(assignments.is_empty());
    }

    #[test]
    fn zone_is_classified_from_coordinates() {
        // Atacando hacia +x: la izquierda del atacante es +y.
        let left = classify_zone(PlayKind::Corner, Vec2::new(105.0, 68.0), 1.0);
        assert_eq!(left.side, PlaySide::Left);
        assert_eq!(left.sector, PlaySector::Offensive);
        let right = classify_zone(PlayKind::Corner, Vec2::new(105.0, 0.0), 1.0);
        assert_eq!(right.side, PlaySide::Right);
        // Atacando hacia -x se invierte: el córner en y=0 queda a la izquierda.
        let mirrored = classify_zone(PlayKind::Corner, Vec2::new(0.0, 0.0), -1.0);
        assert_eq!(mirrored.side, PlaySide::Left);
        // Sectores por avance hacia el arco rival.
        assert_eq!(
            classify_zone(PlayKind::FreeKick, Vec2::new(15.0, 20.0), 1.0).sector,
            PlaySector::Defensive
        );
        assert_eq!(
            classify_zone(PlayKind::FreeKick, Vec2::new(52.0, 20.0), 1.0).sector,
            PlaySector::Middle
        );
        assert_eq!(
            classify_zone(PlayKind::FreeKick, Vec2::new(85.0, 20.0), 1.0).sector,
            PlaySector::Offensive
        );
        // Con dirección invertida, x=20 es zona ofensiva.
        assert_eq!(
            classify_zone(PlayKind::ThrowIn, Vec2::new(20.0, 20.0), -1.0).sector,
            PlaySector::Offensive
        );
    }

    #[test]
    fn resolution_by_context_and_button() {
        let mut assignments = PlayAssignments::new();
        // Ejemplo del pedido: 22 al botón 1 en córners izquierda; 23 al botón 1
        // en córners derecha.
        assignments
            .set(PlayKey::corner(PlaySide::Left, 1), 22)
            .unwrap();
        assignments
            .set(PlayKey::corner(PlaySide::Right, 1), 23)
            .unwrap();
        // 22 al botón 1 en tiros libres ofensivos izquierda.
        let fk = PlayKey {
            kind: PlayKind::FreeKick,
            side: PlaySide::Left,
            sector: PlaySector::Offensive,
            button: 1,
        };
        assignments.set(fk, 22).unwrap();
        // 23 al botón 1 en laterales ofensivos derecha (cerca del área).
        let throw = PlayKey {
            kind: PlayKind::ThrowIn,
            side: PlaySide::Right,
            sector: PlaySector::Offensive,
            button: 1,
        };
        assignments.set(throw, 23).unwrap();
        let dir = 1.0;
        // Córners.
        assert_eq!(
            assignments.resolve(PlayKind::Corner, Vec2::new(105.0, 68.0), dir, 1),
            Some(22)
        );
        assert_eq!(
            assignments.resolve(PlayKind::Corner, Vec2::new(105.0, 0.0), dir, 1),
            Some(23)
        );
        // Sin asignación para el botón 2.
        assert_eq!(
            assignments.resolve(PlayKind::Corner, Vec2::new(105.0, 0.0), dir, 2),
            None
        );
        // Tiro libre ofensivo izquierda.
        assert_eq!(
            assignments.resolve(PlayKind::FreeKick, Vec2::new(85.0, 60.0), dir, 1),
            Some(22)
        );
        // El mismo tiro libre en zona media no tiene jugada.
        assert_eq!(
            assignments.resolve(PlayKind::FreeKick, Vec2::new(52.0, 60.0), dir, 1),
            None
        );
        // Lateral cerca del área derecha.
        assert_eq!(
            assignments.resolve(PlayKind::ThrowIn, Vec2::new(80.0, 0.0), dir, 1),
            Some(23)
        );
        // Y con la dirección de ataque invertida se resuelve el lado espejado.
        assert_eq!(
            assignments.resolve(PlayKind::Corner, Vec2::new(0.0, 0.0), -1.0, 1),
            Some(22),
            "en y=0 atacando a la izquierda el córner es del lado izquierdo"
        );
        // Ciclado manual entre botones asignados.
        assert_eq!(assignments.assigned_buttons(PlayKind::Corner, Vec2::new(105.0, 0.0), dir), vec![1]);
        assert_eq!(
            assignments.cycle(PlayKind::Corner, Vec2::new(105.0, 0.0), dir, 1, 1),
            Some(1)
        );
    }

    // -- transición ------------------------------------------------------

    #[test]
    fn transition_stays_in_box_while_team_keeps_the_ball() {
        let mut transition = PlayTransition::ready(0, 22);
        transition.executed();
        // Compañero con la pelota en zona de ataque: se mantiene.
        for _ in 0..120 {
            assert_eq!(
                transition.update(
                    1.0 / 60.0,
                    Some(0),
                    Vec2::new(95.0, 34.0),
                    1.0
                ),
                None
            );
        }
        assert!(transition.is_extended());
        assert!(transition.elapsed > 1.5);
    }

    #[test]
    fn transition_ignores_a_brief_touch_but_rearms_on_a_real_loss() {
        let mut transition = PlayTransition::ready(0, 22);
        transition.executed();
        // Primero se afirma la posesión.
        for _ in 0..30 {
            transition.update(1.0 / 60.0, Some(0), Vec2::new(95.0, 34.0), 1.0);
        }
        // Microtoque del rival (menos que la ventana de gracia).
        for _ in 0..20 {
            assert_eq!(
                transition.update(1.0 / 60.0, Some(1), Vec2::new(95.0, 34.0), 1.0),
                None
            );
        }
        // Vuelve la posesión al atacante: la jugada sigue.
        transition.update(1.0 / 60.0, Some(0), Vec2::new(95.0, 34.0), 1.0);
        assert!(transition.is_extended());
        // Pérdida sostenida: se rearma.
        let mut reason = None;
        for _ in 0..90 {
            reason = transition.update(1.0 / 60.0, Some(1), Vec2::new(95.0, 34.0), 1.0);
            if reason.is_some() {
                break;
            }
        }
        assert_eq!(reason, Some(PlayEndReason::LostPossession));
        assert_eq!(transition.phase, PlayPhase::Rearming);
    }

    #[test]
    fn transition_rearms_if_the_ball_leaves_the_attack_zone() {
        let mut transition = PlayTransition::ready(0, 22);
        transition.executed();
        // El equipo conserva la pelota pero la juega hacia atrás, al medio.
        let mut reason = None;
        for _ in 0..120 {
            reason = transition.update(1.0 / 60.0, Some(0), Vec2::new(40.0, 34.0), 1.0);
            if reason.is_some() {
                break;
            }
        }
        assert_eq!(reason, Some(PlayEndReason::OutOfPlay));
        // Salir de la cancha corta de inmediato.
        let mut out = PlayTransition::ready(0, 22);
        out.executed();
        assert_eq!(
            out.update(1.0 / 60.0, Some(0), Vec2::new(106.0, 34.0), 1.0),
            Some(PlayEndReason::OutOfPlay)
        );
    }

    #[test]
    fn transition_has_a_time_cap() {
        let mut transition = PlayTransition::ready(0, 22);
        transition.executed();
        let mut reason = None;
        let mut steps = 0;
        while reason.is_none() && steps < 2000 {
            reason = transition.update(1.0 / 60.0, Some(0), Vec2::new(95.0, 34.0), 1.0);
            steps += 1;
        }
        assert_eq!(reason, Some(PlayEndReason::Timeout));
        assert!(steps as f32 / 60.0 <= PLAY_EXTENDED_MAX + 0.1);
    }

    #[test]
    fn role_mapping_and_labels_are_complete() {
        for role in PlayRole::ALL {
            assert!(!role.label().is_empty());
            assert!(!role.code().is_empty());
        }
        assert_eq!(PlayRole::NearPost.set_piece_role(), SetPieceRole::NearPost);
        assert!(PlayRole::Decoy.is_box());
        assert!(!PlayRole::ShortPass.is_box());
        for kind in PlayKind::ALL {
            assert!(!kind.label().is_empty());
            assert_eq!(PlayKind::from_restart(match kind {
                PlayKind::Corner => RestartKind::Corner,
                PlayKind::FreeKick => RestartKind::FreeKick,
                PlayKind::ThrowIn => RestartKind::ThrowIn,
            }), Some(kind));
        }
        assert_eq!(PlayKind::from_restart(RestartKind::Penalty), None);
    }
}
