//! Modos multijugador local y asignación de controles por ranura.
//!
//! El motor (`rb-sim`) acepta hasta [`MAX_HUMAN_SLOTS`] ranuras humanas y
//! varias pueden compartir equipo (co-op). Esta capa decide, antes del
//! partido, cuántas ranuras juegan cada modo, con qué equipo y desde qué
//! dispositivo (dos bloques de teclado y dos gamepads).
//!
//! Es lógica pura: no dibuja ni lee entradas. La app usa
//! [`MultiplayerSetup::seats`] para configurar el motor y
//! [`MultiplayerSetup::device`] para saber qué dispositivo alimenta cada
//! ranura.

use rb_sim::MAX_HUMAN_SLOTS;

/// Cantidad de gamepads que pueden jugar a la vez (dos jugadores con mando).
pub const MAX_GAMEPADS: usize = 2;

/// Ranuras XInput donde Windows puede tener un mando (índice 0 a 3).
///
/// Un mando puede estar en cualquier ranura: el jugador elige con
/// [`MultiplayerSetup::assign_gamepad`] cuál usa.
pub const GAMEPAD_SLOTS: usize = 4;

/// Bloque de teclas de un jugador de teclado.
///
/// `Main` es el bloque principal (WASD/flechas + teclas de acción del perfil);
/// `Numpad` es el bloque numérico, pensado para el segundo jugador de teclado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyboardBlock {
    Main,
    Numpad,
}

impl KeyboardBlock {
    pub const ALL: [KeyboardBlock; 2] = [KeyboardBlock::Main, KeyboardBlock::Numpad];

    pub fn label(self) -> &'static str {
        match self {
            KeyboardBlock::Main => "Teclado 1",
            KeyboardBlock::Numpad => "Teclado 2 (numpad)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            KeyboardBlock::Main => "TECLADO 1",
            KeyboardBlock::Numpad => "TECLADO 2",
        }
    }

    /// Índice del bloque (0 = principal, 1 = numpad).
    pub fn index(self) -> usize {
        match self {
            KeyboardBlock::Main => 0,
            KeyboardBlock::Numpad => 1,
        }
    }

    /// Movimiento de referencia del bloque, para la ayuda en pantalla.
    pub fn move_hint(self) -> &'static str {
        match self {
            KeyboardBlock::Main => "WASD / flechas",
            // El bloque de acciones del 2° jugador es la fila 0-9 (también el
            // teclado numérico físico); el movimiento es IJKL en PES y
            // flechas en Clásico.
            KeyboardBlock::Numpad => "IJKL / flechas + teclas 0-9",
        }
    }
}

/// Dispositivo que controla una ranura humana.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlotDevice {
    Keyboard(KeyboardBlock),
    Gamepad(usize),
}

impl SlotDevice {
    /// Orden de asignación por defecto y de rotación: teclados primero.
    pub const ALL: [SlotDevice; 4] = [
        SlotDevice::Keyboard(KeyboardBlock::Main),
        SlotDevice::Keyboard(KeyboardBlock::Numpad),
        SlotDevice::Gamepad(0),
        SlotDevice::Gamepad(1),
    ];

    pub fn label(self) -> &'static str {
        match self {
            SlotDevice::Keyboard(block) => block.label(),
            SlotDevice::Gamepad(index) => match index {
                0 => "Gamepad 1",
                _ => "Gamepad 2",
            },
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            SlotDevice::Keyboard(block) => block.short_label(),
            SlotDevice::Gamepad(index) => match index {
                0 => "PAD 1",
                _ => "PAD 2",
            },
        }
    }

    pub fn is_keyboard(self) -> bool {
        matches!(self, SlotDevice::Keyboard(_))
    }

    pub fn keyboard_block(self) -> Option<KeyboardBlock> {
        match self {
            SlotDevice::Keyboard(block) => Some(block),
            SlotDevice::Gamepad(_) => None,
        }
    }

    pub fn gamepad_index(self) -> Option<usize> {
        match self {
            SlotDevice::Gamepad(index) if index < MAX_GAMEPADS => Some(index),
            _ => None,
        }
    }

    /// Siguiente dispositivo en la rotación (sin repetir el actual).
    pub fn next(self) -> SlotDevice {
        let index = Self::ALL.iter().position(|d| *d == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    /// Ícono textual del dispositivo para el indicador del HUD.
    pub fn indicator(self) -> &'static str {
        match self {
            SlotDevice::Keyboard(KeyboardBlock::Main) => "[T1]",
            SlotDevice::Keyboard(KeyboardBlock::Numpad) => "[T2]",
            SlotDevice::Gamepad(0) => "[P1]",
            SlotDevice::Gamepad(_) => "[P2]",
        }
    }
}

impl Default for SlotDevice {
    fn default() -> Self {
        SlotDevice::Keyboard(KeyboardBlock::Main)
    }
}

/// Lugar de un humano en el partido: ranura del motor y equipo (0 local, 1
/// visitante).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seat {
    pub slot: usize,
    pub team: usize,
}

impl Seat {
    pub const fn new(slot: usize, team: usize) -> Self {
        Self { slot, team }
    }

    /// Etiqueta del equipo que juega la ranura.
    pub fn team_label(self) -> &'static str {
        if self.team == 0 {
            "LOCAL"
        } else {
            "VISITANTE"
        }
    }
}

/// Modo de partido elegido en el menú de amistoso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MatchMode {
    /// Un humano contra la PC.
    #[default]
    OneVsCpu,
    /// Dos humanos, uno por equipo (1v1).
    TwoPlayers,
    /// Dos humanos en el mismo equipo contra la PC (co-op).
    Coop,
    /// Dos humanos en un equipo contra un humano en el otro (2v1).
    TwoVsOne,
    /// Dos humanos por equipo (2v2).
    TwoVsTwo,
}

/// Ranuras de cada modo (constantes para poder devolverlas por referencia).
const ONE_VS_CPU_SEATS: [Seat; 1] = [Seat::new(0, 0)];
const TWO_PLAYERS_SEATS: [Seat; 2] = [Seat::new(0, 0), Seat::new(1, 1)];
const COOP_SEATS: [Seat; 2] = [Seat::new(0, 0), Seat::new(1, 0)];
const TWO_VS_ONE_SEATS: [Seat; 3] = [Seat::new(0, 0), Seat::new(1, 0), Seat::new(2, 1)];
const TWO_VS_TWO_SEATS: [Seat; 4] = [
    Seat::new(0, 0),
    Seat::new(1, 0),
    Seat::new(2, 1),
    Seat::new(3, 1),
];

impl MatchMode {
    pub const ALL: [MatchMode; 5] = [
        MatchMode::OneVsCpu,
        MatchMode::TwoPlayers,
        MatchMode::Coop,
        MatchMode::TwoVsOne,
        MatchMode::TwoVsTwo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MatchMode::OneVsCpu => "1P vs PC",
            MatchMode::TwoPlayers => "2P (1v1)",
            MatchMode::Coop => "Co-op (2 vs PC)",
            MatchMode::TwoVsOne => "2v1",
            MatchMode::TwoVsTwo => "2v2",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            MatchMode::OneVsCpu => "Un jugador humano contra la máquina.",
            MatchMode::TwoPlayers => "Dos humanos, uno por equipo.",
            MatchMode::Coop => "Dos humanos en el mismo equipo contra la máquina.",
            MatchMode::TwoVsOne => "Dos humanos en un equipo contra uno en el otro.",
            MatchMode::TwoVsTwo => "Dos humanos por equipo.",
        }
    }

    /// Ranuras humanas del modo, con su equipo, en orden de ranura.
    pub fn seats(self) -> &'static [Seat] {
        match self {
            MatchMode::OneVsCpu => &ONE_VS_CPU_SEATS,
            MatchMode::TwoPlayers => &TWO_PLAYERS_SEATS,
            MatchMode::Coop => &COOP_SEATS,
            MatchMode::TwoVsOne => &TWO_VS_ONE_SEATS,
            MatchMode::TwoVsTwo => &TWO_VS_TWO_SEATS,
        }
    }

    pub fn human_count(self) -> usize {
        self.seats().len()
    }

    /// Siguiente modo en la rotación del menú.
    pub fn next(self) -> MatchMode {
        let index = Self::ALL.iter().position(|m| *m == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }
}

/// Configuración completa del partido multijugador: modo y dispositivos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MultiplayerSetup {
    mode: MatchMode,
    devices: [Option<SlotDevice>; MAX_HUMAN_SLOTS],
    /// Ranuras XInput conectadas en esta sesión (índice = ranura). Un pad
    /// ausente no se ofrece: la ventana actualiza esto con lo que detecta.
    slots: [bool; GAMEPAD_SLOTS],
    /// Ranura XInput asignada a cada mando de jugador, si hay una conectada.
    pad_slots: [Option<usize>; MAX_GAMEPADS],
    /// Equipo al que juega cada ranura humana (0 = local, 1 = visitante).
    /// Se inicializa desde los asientos del modo y puede cambiarse por ranura
    /// con [`Self::set_team`], como en PES.
    slot_teams: [Option<usize>; MAX_HUMAN_SLOTS],
}

impl Default for MultiplayerSetup {
    fn default() -> Self {
        Self::new(MatchMode::OneVsCpu)
    }
}

impl MultiplayerSetup {
    /// Configuración por defecto para un modo: teclados primero, pads después.
    pub fn new(mode: MatchMode) -> Self {
        let mut devices = [None; MAX_HUMAN_SLOTS];
        for seat in mode.seats() {
            devices[seat.slot] = Some(SlotDevice::ALL[seat.slot.min(SlotDevice::ALL.len() - 1)]);
        }
        let mut slot_teams = [None; MAX_HUMAN_SLOTS];
        for seat in mode.seats() {
            slot_teams[seat.slot] = Some(seat.team);
        }
        let mut setup = Self {
            mode,
            devices,
            // Sin información de hardware se ofrecen todos: la app avisa los
            // que realmente detecta.
            slots: [true, true, false, false],
            pad_slots: [None; MAX_GAMEPADS],
            slot_teams,
        };
        setup.assign_pads();
        setup
    }

    pub fn mode(&self) -> MatchMode {
        self.mode
    }

    /// Cambia el modo conservando los dispositivos ya asignados (las ranuras
    /// nuevas reciben el primer dispositivo libre).
    pub fn set_mode(&mut self, mode: MatchMode) {
        // Un modo que pide más humanos que dispositivos disponibles no se
        // puede jugar: se baja al más grande que entre.
        let mode = self.largest_mode_fitting(mode);
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        for seat in mode.seats() {
            if self.devices[seat.slot].is_none() {
                self.devices[seat.slot] = self.first_free_device();
            }
            // El equipo de la ranura se toma del asiento del modo, a menos que
            // el usuario lo haya cambiado previamente con set_team.
            self.slot_teams[seat.slot] = Some(seat.team);
        }
    }

    pub fn cycle_mode(&mut self) {
        self.set_mode(self.mode.next());
    }

    pub fn device(&self, slot: usize) -> Option<SlotDevice> {
        self.devices.get(slot).copied().flatten()
    }

    /// Equipo al que juega la ranura `slot` (0 = local, 1 = visitante).
    ///
    /// Se inicializa desde los asientos del modo y puede cambiarse con
    /// [`Self::set_team`], como en PES: cada mando puede elegir su equipo
    /// independientemente del modo de partido.
    pub fn slot_team(&self, slot: usize) -> Option<usize> {
        self.slot_teams.get(slot).copied().flatten()
    }

    /// Cambia el equipo al que juega la ranura `slot`.
    ///
    /// Devuelve `false` si la ranura no existe o `team` no es 0 ni 1.
    /// Múltiples ranuras pueden compartir el mismo equipo (co-op).
    pub fn set_team(&mut self, slot: usize, team: usize) -> bool {
        if slot >= MAX_HUMAN_SLOTS || team >= 2 {
            return false;
        }
        // La ranura debe existir en el modo actual.
        if !self.mode.seats().iter().any(|s| s.slot == slot) {
            return false;
        }
        self.slot_teams[slot] = Some(team);
        true
    }

    /// Vista legada de dos mandos: marca las ranuras XInput 0 y 1.
    ///
    /// Las ranuras 2 y 3 se conservan, así un mando conectado ahí sigue
    /// contando. Para informar las cuatro de una vez,
    /// [`Self::set_gamepad_slots`].
    pub fn set_gamepads_available(&mut self, available: [bool; MAX_GAMEPADS]) {
        let mut slots = self.slots;
        for (slot, connected) in available.into_iter().enumerate() {
            slots[slot] = connected;
        }
        self.set_gamepad_slots(slots);
    }

    /// Marca qué ranuras XInput están conectadas (las cuatro).
    ///
    /// Reasigna los mandos de jugador a ranuras conectadas y, si un mando dejó
    /// de estar disponible, las ranuras pasan a teclado y el modo baja al mayor
    /// que se pueda jugar con los dispositivos presentes.
    pub fn set_gamepad_slots(&mut self, available: [bool; GAMEPAD_SLOTS]) {
        if self.slots == available {
            return;
        }
        self.slots = available;
        self.assign_pads();
        // Un modo de 2v2 no se puede jugar sin dos mandos: se baja al modo
        // más grande que entre en los dispositivos conectados.
        self.mode = self.largest_mode_fitting(self.mode);
        // Ranuras del modo sin mando ausente ni dispositivo repetido.
        let mut used: Vec<SlotDevice> = Vec::new();
        for seat in self.mode.seats() {
            let current = self.devices[seat.slot]
                .filter(|device| self.device_available(*device))
                .filter(|device| !used.contains(device));
            let assigned = current.or_else(|| {
                self.available_devices()
                    .into_iter()
                    .find(|device| !used.contains(device))
            });
            if let Some(device) = assigned {
                used.push(device);
                self.devices[seat.slot] = Some(device);
            }
        }
    }

    /// Reacomoda la ranura de cada mando de jugador entre las conectadas.
    ///
    /// Va en orden de jugador: el jugador 1 tiene prioridad sobre el 2 cuando
    /// queda un solo mando.
    fn assign_pads(&mut self) {
        let mut used: Vec<usize> = Vec::new();
        for pad in 0..MAX_GAMEPADS {
            let current =
                self.pad_slots[pad].filter(|slot| self.slots[*slot] && !used.contains(slot));
            let slot = current.or_else(|| {
                (0..GAMEPAD_SLOTS).find(|slot| self.slots[*slot] && !used.contains(slot))
            });
            self.pad_slots[pad] = slot;
            if let Some(slot) = slot {
                used.push(slot);
            }
        }
    }

    /// ¿El mando de jugador `index` tiene una ranura conectada?
    pub fn gamepad_available(&self, index: usize) -> bool {
        self.pad_slots.get(index).copied().flatten().is_some()
    }

    /// ¿Hay algún mando conectado en cualquiera de las cuatro ranuras?
    pub fn any_gamepad(&self) -> bool {
        self.slots.iter().any(|connected| *connected)
    }

    /// ¿Está conectada la ranura XInput `slot`?
    pub fn gamepad_slot_available(&self, slot: usize) -> bool {
        self.slots.get(slot).copied().unwrap_or(false)
    }

    /// Ranuras XInput conectadas, en orden.
    pub fn connected_pad_slots(&self) -> Vec<usize> {
        (0..GAMEPAD_SLOTS)
            .filter(|slot| self.slots[*slot])
            .collect()
    }

    /// Cuántos mandos hay conectados (en las cuatro ranuras).
    pub fn connected_pad_count(&self) -> usize {
        self.slots.iter().filter(|connected| **connected).count()
    }

    /// Ranura XInput asignada al mando de jugador `index`.
    pub fn gamepad_slot(&self, index: usize) -> Option<usize> {
        self.pad_slots.get(index).copied().flatten()
    }

    /// Elige qué mando (ranura XInput) usa el jugador `index` (0 o 1).
    ///
    /// Si otro jugador tenía esa ranura, se intercambian: nunca dos jugadores
    /// comparten mando. Devuelve `false` si el jugador no existe, la ranura no
    /// existe o no está conectada.
    pub fn assign_gamepad(&mut self, index: usize, slot: usize) -> bool {
        if index >= MAX_GAMEPADS || slot >= GAMEPAD_SLOTS || !self.slots[slot] {
            return false;
        }
        if let Some(other) =
            (0..MAX_GAMEPADS).find(|other| *other != index && self.pad_slots[*other] == Some(slot))
        {
            self.pad_slots[other] = self.pad_slots[index];
        }
        self.pad_slots[index] = Some(slot);
        true
    }

    /// Líneas de los mandos conectados con el jugador que usa cada uno.
    ///
    /// Vacío si no hay ninguno: es lo que decide si mostrar "SIN GAMEPAD".
    pub fn gamepads_summary(&self) -> Vec<String> {
        (0..MAX_GAMEPADS)
            .filter_map(|pad| {
                self.gamepad_slot(pad)
                    .map(|slot| format!("PAD {} (ranura {})", pad + 1, slot + 1))
            })
            .collect()
    }

    /// Dispositivos que se pueden ofrecer ahora mismo.
    pub fn available_devices(&self) -> Vec<SlotDevice> {
        SlotDevice::ALL
            .iter()
            .copied()
            .filter(|device| self.device_available(*device))
            .collect()
    }

    fn device_available(&self, device: SlotDevice) -> bool {
        match device {
            SlotDevice::Gamepad(index) => self.gamepad_available(index),
            SlotDevice::Keyboard(_) => true,
        }
    }

    /// El modo pedido o, si no entran sus humanos, el más grande que entre en
    /// los dispositivos disponibles (sin pads como mucho hay dos teclados).
    fn largest_mode_fitting(&self, mode: MatchMode) -> MatchMode {
        let capacity = self.available_devices().len();
        if mode.human_count() <= capacity {
            return mode;
        }
        // Se prefiere el modo con más humanos que entre y, a igual cantidad,
        // el que use más equipos (1v1 antes que co-op).
        MatchMode::ALL
            .iter()
            .copied()
            .filter(|candidate| candidate.human_count() <= capacity)
            .max_by_key(|candidate| {
                let mut teams: Vec<usize> = candidate
                    .seats()
                    .iter()
                    .map(|seat| seat.team)
                    .collect();
                teams.sort_unstable();
                teams.dedup();
                (candidate.human_count(), teams.len())
            })
            .unwrap_or(MatchMode::OneVsCpu)
    }

    /// Asigna un dispositivo a una ranura. Si otro slot lo tenía, se
    /// intercambian (nunca hay dos ranuras con el mismo dispositivo).
    /// Devuelve false si la ranura no existe.
    pub fn set_device(&mut self, slot: usize, device: SlotDevice) -> bool {
        if slot >= MAX_HUMAN_SLOTS {
            return false;
        }
        if let Some(other) = (0..MAX_HUMAN_SLOTS).find(|s| *s != slot && self.devices[*s] == Some(device)) {
            self.devices[other] = self.devices[slot];
        }
        self.devices[slot] = Some(device);
        true
    }

    /// Rota el dispositivo de la ranura entre los que no usa otra ranura.
    pub fn cycle_device(&mut self, slot: usize) -> Option<SlotDevice> {
        if slot >= MAX_HUMAN_SLOTS {
            return None;
        }
        let current = self.devices[slot].unwrap_or_default();
        let mut candidate = current.next();
        for _ in 0..SlotDevice::ALL.len() {
            let taken = (0..MAX_HUMAN_SLOTS)
                .any(|s| s != slot && self.devices[s] == Some(candidate));
            if !taken && self.device_available(candidate) {
                self.devices[slot] = Some(candidate);
                return Some(candidate);
            }
            candidate = candidate.next();
        }
        None
    }

    /// Primer dispositivo que no usa ninguna ranura.
    fn first_free_device(&self) -> Option<SlotDevice> {
        SlotDevice::ALL
            .iter()
            .copied()
            .find(|device| {
                self.device_available(*device) && !self.devices.contains(&Some(*device))
            })
    }

    /// Ranuras activas del modo con su equipo y dispositivo, en orden.
    ///
    /// El equipo de cada ranura se toma de [`Self::slot_teams`], que puede
    /// haberse modificado con [`Self::set_team`] (estilo PES: cada mando elige
    /// su equipo independientemente del modo).
    pub fn active_slots(&self) -> Vec<(Seat, SlotDevice)> {
        self.mode
            .seats()
            .iter()
            .copied()
            .map(|seat| {
                let team = self.slot_teams[seat.slot].unwrap_or(seat.team);
                let seat = Seat { slot: seat.slot, team };
                let device = self.devices[seat.slot]
                    .filter(|device| self.device_available(*device))
                    .or_else(|| {
                        self.available_devices()
                            .into_iter()
                            .find(|device| !self.devices.contains(&Some(*device)))
                    })
                    .or_else(|| self.available_devices().into_iter().next())
                    .unwrap_or_default();
                (seat, device)
            })
            .collect()
    }

    /// Lugares humanos del modo (para configurar el motor).
    pub fn seats(&self) -> &'static [Seat] {
        self.mode.seats()
    }

    pub fn human_count(&self) -> usize {
        self.mode.human_count()
    }

    /// Hay dos bloques de teclado activos: el bloque principal ya no puede
    /// compartir las flechas con el segundo jugador.
    pub fn two_keyboards(&self) -> bool {
        self.active_slots()
            .iter()
            .filter(|(_, device)| device.is_keyboard())
            .count()
            > 1
    }

    /// Bloques de teclado en uso, en orden.
    pub fn keyboard_blocks(&self) -> Vec<KeyboardBlock> {
        let mut blocks: Vec<KeyboardBlock> = self
            .active_slots()
            .iter()
            .filter_map(|(_, device)| device.keyboard_block())
            .collect();
        blocks.sort_by_key(|block| block.index());
        blocks.dedup();
        blocks
    }

    /// Dispositivo de cada ranura activa, indexado por slot del motor.
    pub fn device_for_slot(&self, slot: usize) -> Option<SlotDevice> {
        self.active_slots()
            .into_iter()
            .find(|(seat, _)| seat.slot == slot)
            .map(|(_, device)| device)
    }

    /// Resumen de una línea para el menú: modo y dispositivos.
    pub fn summary(&self) -> String {
        let devices: Vec<String> = self
            .active_slots()
            .iter()
            .map(|(seat, device)| {
                format!("P{} {}", seat.slot + 1, device.short_label().to_lowercase())
            })
            .collect();
        format!("{} · {}", self.mode.label(), devices.join(" · "))
    }

    /// Líneas de ayuda por ranura para el HUD y la pausa.
    pub fn help_lines(&self) -> Vec<String> {
        self.active_slots()
            .iter()
            .map(|(seat, device)| {
                format!(
                    "P{} ({}) · {} · {}",
                    seat.slot + 1,
                    seat.team_label(),
                    device.label(),
                    match device {
                        SlotDevice::Keyboard(block) => block.move_hint(),
                        SlotDevice::Gamepad(_) => "stick izquierdo",
                    }
                )
            })
            .collect()
    }
}

/// Etiqueta corta de una ranura humana: `P1`..`P4`.
pub fn slot_label(slot: usize) -> String {
    format!("P{}", slot + 1)
}

/// Color identificatorio de cada ranura humana en el HUD.
pub fn slot_color(slot: usize) -> (u8, u8, u8) {
    match slot {
        0 => (255, 220, 40),
        1 => (80, 190, 255),
        2 => (255, 150, 60),
        _ => (200, 120, 255),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_fits_the_engine_limits() {
        for mode in MatchMode::ALL {
            let seats = mode.seats();
            assert_eq!(seats.len(), mode.human_count());
            assert!(!seats.is_empty());
            for seat in seats {
                assert!(seat.slot < MAX_HUMAN_SLOTS, "{mode:?} ranura {}", seat.slot);
                assert!(seat.team < 2);
            }
            // Ranuras únicas y en orden.
            for pair in seats.windows(2) {
                assert!(pair[0].slot < pair[1].slot);
            }
        }
    }

    #[test]
    fn modes_cover_single_coop_and_versus_layouts() {
        assert_eq!(MatchMode::OneVsCpu.seats(), &[Seat::new(0, 0)]);
        assert_eq!(
            MatchMode::TwoPlayers.seats(),
            &[Seat::new(0, 0), Seat::new(1, 1)]
        );
        // Co-op: dos ranuras en el mismo equipo.
        let coop = MatchMode::Coop.seats();
        assert_eq!(coop.len(), 2);
        assert!(coop.iter().all(|seat| seat.team == 0));
        // 2v1: dos humanos juntos contra uno.
        let two_v_one = MatchMode::TwoVsOne.seats();
        assert_eq!(two_v_one.iter().filter(|s| s.team == 0).count(), 2);
        assert_eq!(two_v_one.iter().filter(|s| s.team == 1).count(), 1);
        // 2v2: dos por equipo.
        let two_v_two = MatchMode::TwoVsTwo.seats();
        assert_eq!(two_v_two.iter().filter(|s| s.team == 0).count(), 2);
        assert_eq!(two_v_two.iter().filter(|s| s.team == 1).count(), 2);
    }

    #[test]
    fn mode_rotation_visits_every_mode() {
        let mut mode = MatchMode::default();
        for _ in 0..MatchMode::ALL.len() {
            mode = mode.next();
        }
        assert_eq!(mode, MatchMode::default());
    }

    #[test]
    fn default_setup_assigns_unique_devices() {
        for mode in MatchMode::ALL {
            let setup = MultiplayerSetup::new(mode);
            let devices: Vec<SlotDevice> =
                setup.active_slots().iter().map(|(_, device)| *device).collect();
            assert_eq!(devices.len(), mode.human_count());
            for (index, device) in devices.iter().enumerate() {
                assert!(
                    !devices[index + 1..].contains(device),
                    "{mode:?}: {device:?} repetido"
                );
            }
            // El primer humano siempre juega con el teclado principal.
            assert_eq!(devices[0], SlotDevice::Keyboard(KeyboardBlock::Main));
        }
    }

    #[test]
    fn changing_mode_keeps_devices_unique_and_fills_new_slots() {
        let mut setup = MultiplayerSetup::default();
        for _ in 0..MatchMode::ALL.len() * 2 {
            setup.cycle_mode();
            let devices: Vec<SlotDevice> = setup
                .active_slots()
                .iter()
                .map(|(_, device)| *device)
                .collect();
            for (index, device) in devices.iter().enumerate() {
                assert!(
                    !devices[index + 1..].contains(device),
                    "{:?}: repetido",
                    setup.mode()
                );
            }
        }
    }

    #[test]
    fn device_assignment_swaps_instead_of_duplicating() {
        let mut setup = MultiplayerSetup::new(MatchMode::TwoVsTwo);
        let before_p3 = setup.device(2).unwrap();
        let before_p1 = setup.device(0).unwrap();
        assert!(setup.set_device(0, before_p3));
        assert_eq!(setup.device(0), Some(before_p3));
        assert_eq!(setup.device(2), Some(before_p1));
        // Una ranura inexistente no se asigna.
        assert!(!setup.set_device(MAX_HUMAN_SLOTS, SlotDevice::Gamepad(0)));
    }

    #[test]
    fn cycling_a_device_never_collides() {
        let mut setup = MultiplayerSetup::new(MatchMode::TwoVsTwo);
        for _ in 0..12 {
            let device = setup.cycle_device(1).expect("hay dispositivos libres");
            let others: Vec<SlotDevice> = (0..MAX_HUMAN_SLOTS)
                .filter(|slot| *slot != 1)
                .filter_map(|slot| setup.device(slot))
                .collect();
            assert!(!others.contains(&device));
        }
    }

    #[test]
    fn two_keyboards_only_when_both_blocks_are_assigned() {
        let mut setup = MultiplayerSetup::new(MatchMode::OneVsCpu);
        assert!(!setup.two_keyboards());
        setup.set_mode(MatchMode::TwoPlayers);
        assert!(setup.two_keyboards());
        assert_eq!(
            setup.keyboard_blocks(),
            vec![KeyboardBlock::Main, KeyboardBlock::Numpad]
        );
        // Con pads en su lugar queda un solo teclado.
        setup.set_device(1, SlotDevice::Gamepad(0));
        assert!(!setup.two_keyboards());
    }

    #[test]
    fn labels_and_summary_are_human_readable() {
        let setup = MultiplayerSetup::new(MatchMode::TwoVsOne);
        let summary = setup.summary();
        assert!(summary.starts_with("2v1"));
        assert!(summary.contains("P1"));
        assert!(summary.contains("P3"));
        assert_eq!(SlotDevice::Gamepad(0).label(), "Gamepad 1");
        assert_eq!(SlotDevice::Gamepad(1).indicator(), "[P2]");
        assert_eq!(KeyboardBlock::Numpad.short_label(), "TECLADO 2");
        let help = setup.help_lines();
        assert_eq!(help.len(), 3);
        assert!(help[0].contains("LOCAL"));
        assert!(help[2].contains("VISITANTE"));
    }

    #[test]
    fn slot_colors_are_distinct() {
        let colors: Vec<(u8, u8, u8)> = (0..MAX_HUMAN_SLOTS).map(slot_color).collect();
        for (index, color) in colors.iter().enumerate() {
            assert!(!colors[index + 1..].contains(color));
        }
    }

    #[test]
    fn seat_team_labels_match_sides() {
        assert_eq!(Seat::new(0, 0).team_label(), "LOCAL");
        assert_eq!(Seat::new(2, 1).team_label(), "VISITANTE");
    }

    #[test]
    fn without_gamepads_only_keyboards_are_offered() {
        let mut setup = MultiplayerSetup::new(MatchMode::TwoVsTwo);
        setup.set_gamepads_available([false, false]);
        assert!(!setup.any_gamepad());
        assert_eq!(
            setup.available_devices(),
            vec![
                SlotDevice::Keyboard(KeyboardBlock::Main),
                SlotDevice::Keyboard(KeyboardBlock::Numpad),
            ]
        );
        // Rotar nunca ofrece un mando ausente y las ranuras quedan con teclado.
        for _ in 0..8 {
            if let Some(device) = setup.cycle_device(0) {
                assert!(!matches!(device, SlotDevice::Gamepad(_)));
            }
        }
        for (_, device) in setup.active_slots() {
            assert!(device.is_keyboard(), "{device:?} no debería ofrecerse");
        }
        // Asignados a mano tampoco sobreviven a la detección.
        setup.set_device(0, SlotDevice::Gamepad(0));
        setup.set_gamepads_available([true, false]);
        setup.set_gamepads_available([false, false]);
        assert!(setup.device(0).map(|d| d.is_keyboard()).unwrap_or(false));
    }

    #[test]
    fn detected_gamepads_are_offered_again() {
        let mut setup = MultiplayerSetup::new(MatchMode::TwoPlayers);
        setup.set_gamepads_available([false, false]);
        let before = setup.available_devices().len();
        setup.set_gamepads_available([true, true]);
        assert_eq!(setup.available_devices().len(), before + 2);
        assert!(setup.any_gamepad());
        assert!(setup.gamepad_available(1));
        assert!(!setup.gamepad_available(2));
        // Con pad disponible la rotación puede asignarlo.
        let mut seen_pad = false;
        for _ in 0..6 {
            if let Some(SlotDevice::Gamepad(_)) = setup.cycle_device(1) {
                seen_pad = true;
            }
        }
        assert!(seen_pad);
    }

    #[test]
    fn modes_that_need_missing_gamepads_are_not_offered() {
        let mut setup = MultiplayerSetup::new(MatchMode::OneVsCpu);
        setup.set_gamepads_available([false, false]);
        // 2v2 pide cuatro dispositivos y sin pads sólo hay dos teclados.
        setup.set_mode(MatchMode::TwoVsTwo);
        assert!(setup.mode().human_count() <= 2, "{:?}", setup.mode());
        assert_eq!(setup.mode(), MatchMode::TwoPlayers);
        for (_, device) in setup.active_slots() {
            assert!(device.is_keyboard(), "{device:?}");
        }
        // Con dos pads el 2v2 vuelve a estar disponible.
        setup.set_gamepads_available([true, true]);
        setup.set_mode(MatchMode::TwoVsTwo);
        assert_eq!(setup.mode(), MatchMode::TwoVsTwo);
    }

    #[test]
    fn a_pad_in_any_slot_counts_as_connected() {
        let mut setup = MultiplayerSetup::new(MatchMode::TwoPlayers);
        // El caso que reportaba "SIN GAMEPAD": el mando está en la ranura 4.
        setup.set_gamepad_slots([false, false, false, true]);
        assert!(setup.any_gamepad(), "un mando en la ranura 4 tiene que contar");
        assert_eq!(setup.connected_pad_slots(), vec![3]);
        assert_eq!(setup.connected_pad_count(), 1);
        assert!(setup.gamepad_slot_available(3));
        assert_eq!(setup.gamepad_slot(0), Some(3));
        assert!(setup.gamepad_available(0));
        let summary = setup.gamepads_summary();
        assert_eq!(summary.len(), 1, "{summary:?}");
        assert!(summary[0].contains("PAD 1") && summary[0].contains("ranura 4"));
    }

    #[test]
    fn no_pad_in_any_slot_leaves_the_summary_empty() {
        let mut setup = MultiplayerSetup::new(MatchMode::TwoPlayers);
        setup.set_gamepad_slots([false; GAMEPAD_SLOTS]);
        assert!(!setup.any_gamepad());
        assert_eq!(setup.connected_pad_count(), 0);
        assert!(setup.connected_pad_slots().is_empty());
        assert!(setup.gamepads_summary().is_empty());
        assert!(!setup.gamepad_available(0));
    }

    #[test]
    fn each_player_can_choose_its_pad_slot() {
        let mut setup = MultiplayerSetup::new(MatchMode::TwoPlayers);
        setup.set_gamepad_slots([true, true, true, false]);
        assert_eq!(setup.gamepad_slot(0), Some(0));
        assert_eq!(setup.gamepad_slot(1), Some(1));
        assert!(setup.assign_gamepad(0, 2));
        assert_eq!(setup.gamepad_slot(0), Some(2));
        // Elegir la ranura que ya usa el otro jugador los intercambia.
        let other = setup.gamepad_slot(1).expect("el jugador 2 tiene mando");
        assert!(setup.assign_gamepad(0, other));
        assert_eq!(setup.gamepad_slot(0), Some(other));
        assert_eq!(setup.gamepad_slot(1), Some(2));
        // Ranuras inválidas o desconectadas no se asignan.
        assert!(!setup.assign_gamepad(0, GAMEPAD_SLOTS));
        assert!(!setup.assign_gamepad(0, 3));
        assert!(!setup.assign_gamepad(MAX_GAMEPADS, 0));
    }

    #[test]
    fn disconnecting_a_pad_reassigns_the_player() {
        let mut setup = MultiplayerSetup::new(MatchMode::TwoPlayers);
        setup.set_gamepad_slots([true, true, false, false]);
        assert!(setup.assign_gamepad(0, 1));
        setup.set_gamepad_slots([true, false, false, false]);
        assert_eq!(setup.gamepad_slot(0), Some(0));
        assert_eq!(setup.connected_pad_count(), 1);
        assert!(!setup
            .gamepad_slot(1)
            .is_some_and(|slot| !setup.gamepad_slot_available(slot)));
    }
}
