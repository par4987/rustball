//! Entrada de gamepad: XInput en Windows y evdev en Linux.
//!
//! En Windows se resuelve `XInputGetState` con `LoadLibraryW`/`GetProcAddress`
//! sobre `xinput1_4.dll` (con `xinput1_3.dll` como respaldo), así que no hace
//! falta enlazar contra la import library. En Linux se leen los dispositivos
//! `/dev/input/event*` (requiere permiso: grupo `input` o regla udev) y en el
//! resto de las plataformas [`poll_gamepads`] devuelve siempre `None`.
//!
//! Convenciones: sticks en -1..=1 con deadzone radial, X a la derecha e Y hacia
//! arriba (igual que XInput); gatillos en 0..=1; se sondean las
//! [`XINPUT_SLOTS`] ranuras de XInput y la API de juego expone hasta
//! [`GAMEPLAY_PADS`] mandos.
//!
//! Ejemplo de mapeo puro (sin hardware):
//! ```
//! use rb_render::gamepad::{map_raw_state, GamepadDeadzone, RawGamepadState};
//!
//! let raw = RawGamepadState::default();
//! let state = map_raw_state(raw, GamepadDeadzone::default());
//! assert!(state.is_neutral());
//! ```

use std::time::Duration;

/// Ranuras que direcciona XInput: cuatro mandos, de `0` a `3`.
pub const XINPUT_SLOTS: usize = 4;

/// Cantidad máxima de mandos que se pueden conectar a la vez.
///
/// Es el total de ranuras XInput. Un mando puede estar en cualquier ranura:
/// [`scan_gamepads`] dice cuál está en cada una.
pub const MAX_GAMEPADS: usize = XINPUT_SLOTS;

/// Mandos que expone la API de juego histórica ([`poll_gamepads`]).
///
/// Los menús y el partido local tienen arreglos de dos mandos, así que esa
/// vista sigue siendo de a dos; [`scan_gamepads`] ve los cuatro.
pub const GAMEPLAY_PADS: usize = 2;

// Bits de `XINPUT_GAMEPAD::wButtons`.
const BUTTON_DPAD_UP: u16 = 0x0001;
const BUTTON_DPAD_DOWN: u16 = 0x0002;
const BUTTON_DPAD_LEFT: u16 = 0x0004;
const BUTTON_DPAD_RIGHT: u16 = 0x0008;
const BUTTON_START: u16 = 0x0010;
const BUTTON_BACK: u16 = 0x0020;
const BUTTON_LEFT_THUMB: u16 = 0x0040;
const BUTTON_RIGHT_THUMB: u16 = 0x0080;
const BUTTON_LEFT_SHOULDER: u16 = 0x0100;
const BUTTON_RIGHT_SHOULDER: u16 = 0x0200;
const BUTTON_A: u16 = 0x1000;
const BUTTON_B: u16 = 0x2000;
const BUTTON_X: u16 = 0x4000;
const BUTTON_Y: u16 = 0x8000;

/// Umbrales de entrada, en 0..=1.
///
/// Por defecto usa los valores de XInput (deadzone radial de 7849 y 8689 sobre
/// 32767, umbral de gatillo 30 sobre 255), que descartan el ruido de los sticks
/// en reposo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GamepadDeadzone {
    /// Deadzone radial del stick izquierdo.
    pub left_stick: f32,
    /// Deadzone radial del stick derecho.
    pub right_stick: f32,
    /// Umbral del gatillo: por debajo se considera 0.
    pub trigger: f32,
}

impl GamepadDeadzone {
    /// Sin deadzone: los valores crudos pasan tal cual.
    pub const NONE: GamepadDeadzone = GamepadDeadzone {
        left_stick: 0.0,
        right_stick: 0.0,
        trigger: 0.0,
    };

    /// Umbrales equivalentes a los `XINPUT_GAMEPAD_*_DEADZONE` de XInput.
    pub const XINPUT: GamepadDeadzone = GamepadDeadzone {
        left_stick: 7849.0 / 32767.0,
        right_stick: 8689.0 / 32767.0,
        trigger: 30.0 / 255.0,
    };
}

impl Default for GamepadDeadzone {
    fn default() -> Self {
        GamepadDeadzone::XINPUT
    }
}

/// Botones de un gamepad ya decodificados.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GamepadButtons {
    /// Cruz direccional.
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
    /// Botones frontales.
    pub a: bool,
    pub b: bool,
    pub x: bool,
    pub y: bool,
    /// Bumpers (LB/RB).
    pub left_shoulder: bool,
    pub right_shoulder: bool,
    /// Start/Back.
    pub start: bool,
    pub back: bool,
    /// Clics de los sticks (L3/R3).
    pub left_thumb: bool,
    pub right_thumb: bool,
}

impl GamepadButtons {
    /// Ningún botón presionado.
    pub const NONE: GamepadButtons = GamepadButtons {
        dpad_up: false,
        dpad_down: false,
        dpad_left: false,
        dpad_right: false,
        a: false,
        b: false,
        x: false,
        y: false,
        left_shoulder: false,
        right_shoulder: false,
        start: false,
        back: false,
        left_thumb: false,
        right_thumb: false,
    };

    /// Decodifica los bits crudos de `wButtons`.
    pub fn from_raw_bits(bits: u16) -> GamepadButtons {
        let pressed = |mask: u16| bits & mask != 0;
        GamepadButtons {
            dpad_up: pressed(BUTTON_DPAD_UP),
            dpad_down: pressed(BUTTON_DPAD_DOWN),
            dpad_left: pressed(BUTTON_DPAD_LEFT),
            dpad_right: pressed(BUTTON_DPAD_RIGHT),
            a: pressed(BUTTON_A),
            b: pressed(BUTTON_B),
            x: pressed(BUTTON_X),
            y: pressed(BUTTON_Y),
            left_shoulder: pressed(BUTTON_LEFT_SHOULDER),
            right_shoulder: pressed(BUTTON_RIGHT_SHOULDER),
            start: pressed(BUTTON_START),
            back: pressed(BUTTON_BACK),
            left_thumb: pressed(BUTTON_LEFT_THUMB),
            right_thumb: pressed(BUTTON_RIGHT_THUMB),
        }
    }

    /// `true` si algún botón está presionado.
    pub fn any(&self) -> bool {
        *self != GamepadButtons::NONE
    }
}

/// Estado normalizado de un gamepad conectado.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GamepadState {
    /// Stick izquierdo `(x, y)` en -1..=1, con deadzone aplicada.
    pub left_stick: (f32, f32),
    /// Stick derecho `(x, y)` en -1..=1, con deadzone aplicada.
    pub right_stick: (f32, f32),
    /// Gatillo izquierdo en 0..=1.
    pub left_trigger: f32,
    /// Gatillo derecho en 0..=1.
    pub right_trigger: f32,
    /// Botones presionados.
    pub buttons: GamepadButtons,
}

impl GamepadState {
    /// `true` si no hay movimiento ni botones (estado de reposo).
    pub fn is_neutral(&self) -> bool {
        const EPSILON: f32 = 1e-6;
        self.left_stick.0.abs() < EPSILON
            && self.left_stick.1.abs() < EPSILON
            && self.right_stick.0.abs() < EPSILON
            && self.right_stick.1.abs() < EPSILON
            && self.left_trigger < EPSILON
            && self.right_trigger < EPSILON
            && !self.buttons.any()
    }
}

/// Estado crudo de un mando, equivalente a `XINPUT_GAMEPAD`.
///
/// Se mantiene separado de [`GamepadState`] para poder testear el mapeo sin
/// hardware ni la DLL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RawGamepadState {
    /// Bits de botones (`wButtons`).
    pub buttons: u16,
    /// Gatillo izquierdo crudo (0..=255).
    pub left_trigger: u8,
    /// Gatillo derecho crudo (0..=255).
    pub right_trigger: u8,
    /// Ejes crudos de los sticks (-32768..=32767).
    pub left_thumb_x: i16,
    pub left_thumb_y: i16,
    pub right_thumb_x: i16,
    pub right_thumb_y: i16,
}

/// Normaliza un eje crudo de XInput (-32768..=32767) a -1..=1.
///
/// El rango negativo se divide por 32768 para que `i16::MIN` llegue justo a -1.
pub fn normalize_axis(raw: i16) -> f32 {
    if raw >= 0 {
        raw as f32 / i16::MAX as f32
    } else {
        raw as f32 / 32768.0
    }
}

/// Aplica una deadzone radial a un stick y reescala el resto a 0..=1.
///
/// La dirección se conserva y la magnitud resultante nunca supera 1 (las
/// diagonales con ambos ejes al máximo se recortan al círculo unitario).
/// Valores no finitos se tratan como reposo.
pub fn apply_stick_deadzone(x: f32, y: f32, deadzone: f32) -> (f32, f32) {
    let deadzone = deadzone.clamp(0.0, 1.0);
    let magnitude = (x * x + y * y).sqrt();
    if !magnitude.is_finite() || magnitude <= deadzone || deadzone >= 1.0 {
        return (0.0, 0.0);
    }
    let scale = ((magnitude - deadzone) / (1.0 - deadzone)).min(1.0) / magnitude;
    (x * scale, y * scale)
}

/// Normaliza un gatillo crudo (0..=255) a 0..=1 aplicando el umbral.
pub fn normalize_trigger(raw: u8, threshold: f32) -> f32 {
    apply_trigger_deadzone(raw as f32 / u8::MAX as f32, threshold)
}

/// Aplica un umbral a un gatillo ya normalizado y reescala el resto a 0..=1.
pub fn apply_trigger_deadzone(value: f32, threshold: f32) -> f32 {
    let threshold = threshold.clamp(0.0, 1.0);
    // Un NaN se trata como gatillo en reposo.
    if value.is_nan() || value <= threshold || threshold >= 1.0 {
        return 0.0;
    }
    ((value - threshold) / (1.0 - threshold)).clamp(0.0, 1.0)
}

/// Convierte el estado crudo de XInput a [`GamepadState`] con las deadzones dadas.
pub fn map_raw_state(raw: RawGamepadState, deadzone: GamepadDeadzone) -> GamepadState {
    GamepadState {
        left_stick: apply_stick_deadzone(
            normalize_axis(raw.left_thumb_x),
            normalize_axis(raw.left_thumb_y),
            deadzone.left_stick,
        ),
        right_stick: apply_stick_deadzone(
            normalize_axis(raw.right_thumb_x),
            normalize_axis(raw.right_thumb_y),
            deadzone.right_stick,
        ),
        left_trigger: normalize_trigger(raw.left_trigger, deadzone.trigger),
        right_trigger: normalize_trigger(raw.right_trigger, deadzone.trigger),
        buttons: GamepadButtons::from_raw_bits(raw.buttons),
    }
}

/// Resultado de sondear una ranura XInput.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SlotStatus {
    /// Hay un mando conectado en la ranura.
    Connected,
    /// La ranura está vacía (`ERROR_DEVICE_NOT_CONNECTED`, 1167).
    #[default]
    Empty,
    /// XInput no está disponible en esta máquina.
    Unavailable,
    /// XInput respondió con otro código de error.
    Error(u32),
}

/// Sondeo de las [`XINPUT_SLOTS`] ranuras XInput en un instante.
///
/// A diferencia de [`poll_gamepads`], conserva la ranura de cada mando: un
/// mando en la ranura 2 o 3 no queda invisible.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GamepadScan {
    slots: [Option<GamepadState>; XINPUT_SLOTS],
    status: [SlotStatus; XINPUT_SLOTS],
}

impl GamepadScan {
    /// Sondeo sin mandos y con todas las ranuras vacías.
    pub const EMPTY: GamepadScan = GamepadScan {
        slots: [None; XINPUT_SLOTS],
        status: [SlotStatus::Empty; XINPUT_SLOTS],
    };

    /// Estado de cada ranura (índice = ranura XInput).
    pub fn slots(&self) -> &[Option<GamepadState>; XINPUT_SLOTS] {
        &self.slots
    }

    /// Estado del mando en la ranura `slot`, si hay uno.
    pub fn slot(&self, slot: usize) -> Option<GamepadState> {
        self.slots.get(slot).copied().flatten()
    }

    /// Resultado de sondear la ranura `slot`.
    pub fn slot_status(&self, slot: usize) -> SlotStatus {
        self.status.get(slot).copied().unwrap_or(SlotStatus::Empty)
    }

    /// ¿Hay un mando conectado en la ranura `slot`?
    pub fn is_connected(&self, slot: usize) -> bool {
        self.slot(slot).is_some()
    }

    /// Cuántos mandos hay conectados.
    pub fn count(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    /// ¿Hay al menos un mando conectado?
    pub fn any(&self) -> bool {
        self.count() > 0
    }

    /// Ranuras ocupadas, en orden.
    pub fn connected_slots(&self) -> Vec<usize> {
        self.connected().map(|(slot, _)| slot).collect()
    }

    /// Mandos conectados con su ranura, en orden de ranura.
    pub fn connected(&self) -> impl Iterator<Item = (usize, GamepadState)> + '_ {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(slot, state)| state.map(|state| (slot, state)))
    }

    /// El mando `pad` (0..count) por orden de ranura: su ranura y su estado.
    pub fn pad(&self, pad: usize) -> Option<(usize, GamepadState)> {
        self.connected().nth(pad)
    }

    /// Ranura XInput del mando `pad` (0..count).
    pub fn pad_slot(&self, pad: usize) -> Option<usize> {
        self.pad(pad).map(|(slot, _)| slot)
    }

    /// Vista de dos jugadores que devuelve [`poll_gamepads`]: los mandos
    /// conectados compactados en orden de ranura.
    ///
    /// Un mando en la ranura 2 o 3 ocupa el primer lugar libre en vez de
    /// quedar invisible.
    pub fn gameplay_pads(&self) -> [Option<GamepadState>; GAMEPLAY_PADS] {
        let mut pads = [None; GAMEPLAY_PADS];
        for (pad, (_, state)) in self.connected().take(GAMEPLAY_PADS).enumerate() {
            pads[pad] = Some(state);
        }
        pads
    }

    /// Arma un sondeo desde estados crudos, sin tocar hardware ni la DLL.
    ///
    /// Cada posición es una ranura: `Some` es mando conectado y `None` ranura
    /// vacía. Es lo que usan los tests para inyectar un mando en la ranura 2.
    pub fn from_raw_slots(
        raw: [Option<RawGamepadState>; XINPUT_SLOTS],
        deadzone: GamepadDeadzone,
    ) -> GamepadScan {
        let mut scan = GamepadScan::EMPTY;
        for (slot, state) in raw.into_iter().enumerate() {
            if let Some(raw) = state {
                scan.slots[slot] = Some(map_raw_state(raw, deadzone));
                scan.status[slot] = SlotStatus::Connected;
            }
        }
        scan
    }
}

// ---------------------------------------------------------------------------
// Vibración
// ---------------------------------------------------------------------------

/// Evento del partido que hace vibrar el mando.
///
/// El mapeo evento -> patrón es puro y se testea sin hardware: la app sólo
/// dispara [`RumbleState::start`] cuando ocurre el evento y aplica los motores
/// que devuelve [`RumbleState::tick`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RumbleEvent {
    /// Golpeo del balón (remate).
    Kick,
    /// Barrida o quite deslizado.
    Slide,
    /// Atajada del arquero.
    Save,
    /// Palo o travesaño.
    Woodwork,
    /// Gol.
    Goal,
}

impl RumbleEvent {
    /// Todos los eventos, para recorrer el mapeo en tests y documentación.
    pub const ALL: [RumbleEvent; 5] = [
        RumbleEvent::Kick,
        RumbleEvent::Slide,
        RumbleEvent::Save,
        RumbleEvent::Woodwork,
        RumbleEvent::Goal,
    ];

    /// Patrón de vibración del evento.
    pub fn pattern(self) -> RumblePattern {
        match self {
            RumbleEvent::Kick => RumblePattern::new(10_000, 6_000, 90),
            RumbleEvent::Slide => RumblePattern::new(18_000, 12_000, 140),
            RumbleEvent::Save => RumblePattern::new(14_000, 20_000, 120),
            RumbleEvent::Woodwork => RumblePattern::new(26_000, 26_000, 160),
            RumbleEvent::Goal => RumblePattern::new(22_000, 22_000, 320),
        }
    }
}

/// Intensidad de cada motor y duración de una vibración.
///
/// Las velocidades usan la escala de XInput (0..=65535); en otros sistemas el
/// backend las ignora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RumblePattern {
    /// Motor izquierdo (golpe seco).
    pub left: u16,
    /// Motor derecho (zumbido).
    pub right: u16,
    pub duration: Duration,
}

impl RumblePattern {
    /// Vibración apagada.
    pub const OFF: RumblePattern = RumblePattern {
        left: 0,
        right: 0,
        duration: Duration::ZERO,
    };

    /// Patrón con duración en milisegundos.
    pub const fn new(left: u16, right: u16, millis: u64) -> Self {
        Self {
            left,
            right,
            duration: Duration::from_millis(millis),
        }
    }

    /// Motores en el instante `elapsed`: sostiene la intensidad y se desvanece
    /// en el último tramo. `None` cuando la vibración ya terminó.
    pub fn motors_at(&self, elapsed: Duration) -> Option<(u16, u16)> {
        if elapsed >= self.duration || self.duration.is_zero() {
            return None;
        }
        let fraction = elapsed.as_secs_f32() / self.duration.as_secs_f32();
        // Sostiene el 60% inicial y baja linealmente hasta 0.
        let scale = if fraction <= 0.6 {
            1.0
        } else {
            (1.0 - (fraction - 0.6) / 0.4).clamp(0.0, 1.0)
        };
        let motor = |value: u16| (value as f32 * scale).round() as u16;
        Some((motor(self.left), motor(self.right)))
    }
}

/// Vibración en curso de un mando, con su reloj.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RumbleState {
    pattern: Option<RumblePattern>,
    elapsed: Duration,
}

impl RumbleState {
    /// Arranca la vibración de un evento (la última manda).
    pub fn start(&mut self, event: RumbleEvent) {
        self.pattern = Some(event.pattern());
        self.elapsed = Duration::ZERO;
    }

    /// Avanza el reloj `dt` y devuelve los motores a aplicar, o `None` si hay
    /// que apagarlos (no había vibración o ya terminó).
    pub fn tick(&mut self, dt: Duration) -> Option<(u16, u16)> {
        let pattern = self.pattern?;
        self.elapsed += dt;
        match pattern.motors_at(self.elapsed) {
            Some(motors) => Some(motors),
            None => {
                self.pattern = None;
                None
            }
        }
    }

    /// Hay una vibración en curso.
    pub fn is_active(&self) -> bool {
        self.pattern.is_some()
    }

    /// Patrón en curso, si lo hay.
    pub fn pattern(&self) -> Option<RumblePattern> {
        self.pattern
    }
}

/// Hace vibrar el mando `index` de la vista de dos jugadores.
///
/// El índice se resuelve a la ranura XInput donde está realmente ese mando, así
/// el jugador 1 vibra aunque su pad esté en la ranura 3. Devuelve `true` si hay
/// mando y la orden se aceptó. Fuera de Windows no hay motor que mover.
pub fn set_gamepad_vibration(index: usize, left: u16, right: u16) -> bool {
    match scan_gamepads().pad_slot(index) {
        Some(slot) => set_gamepad_vibration_slot(slot, left, right),
        None => false,
    }
}

/// Hace vibrar el mando de la ranura XInput `slot` (0..[`XINPUT_SLOTS`]) con
/// las velocidades dadas (0..=65535).
///
/// Devuelve `true` si XInput aceptó la orden (mando conectado en esa ranura).
/// Fuera de Windows no hay motor que mover: devuelve `false`.
pub fn set_gamepad_vibration_slot(slot: usize, left: u16, right: u16) -> bool {
    #[cfg(windows)]
    {
        platform::set_vibration(slot, left, right)
    }
    #[cfg(not(windows))]
    {
        let _ = (slot, left, right);
        false
    }
}

/// Consulta los mandos en la vista de dos jugadores.
///
/// Se sondean las [`XINPUT_SLOTS`] ranuras de XInput y los mandos conectados se
/// compactan en orden de ranura: cada posición es `None` si no hay mando para
/// ese jugador. Así un mando en la ranura 2 o 3 no queda invisible. Para saber
/// en qué ranura está cada uno, [`scan_gamepads`].
///
/// Usa las deadzones por defecto ([`GamepadDeadzone::XINPUT`]).
pub fn poll_gamepads() -> [Option<GamepadState>; GAMEPLAY_PADS] {
    poll_gamepads_with(GamepadDeadzone::default())
}

/// Igual que [`poll_gamepads`] pero con deadzones propias.
pub fn poll_gamepads_with(deadzone: GamepadDeadzone) -> [Option<GamepadState>; GAMEPLAY_PADS] {
    scan_gamepads_with(deadzone).gameplay_pads()
}

/// Consulta el mando `index` (0 o 1) de la vista de dos jugadores.
pub fn poll_gamepad(index: usize) -> Option<GamepadState> {
    poll_gamepad_with(index, GamepadDeadzone::default())
}

/// Igual que [`poll_gamepad`] pero con deadzones propias.
pub fn poll_gamepad_with(index: usize, deadzone: GamepadDeadzone) -> Option<GamepadState> {
    poll_gamepads_with(deadzone).get(index).copied().flatten()
}

/// Sondea las [`XINPUT_SLOTS`] ranuras XInput con las deadzones por defecto.
pub fn scan_gamepads() -> GamepadScan {
    scan_gamepads_with(GamepadDeadzone::default())
}

/// Sondea las [`XINPUT_SLOTS`] ranuras XInput y conserva la ranura de cada mando.
///
/// No guarda resultados negativos: cada llamada vuelve a preguntarle a la
/// plataforma, así que conectar un mando con el juego abierto se ve en el
/// siguiente cuadro.
pub fn scan_gamepads_with(deadzone: GamepadDeadzone) -> GamepadScan {
    let mut raw = [None; XINPUT_SLOTS];
    let mut status = [SlotStatus::Empty; XINPUT_SLOTS];
    for (slot, entry) in raw.iter_mut().enumerate() {
        match probe_raw_slot(slot) {
            SlotProbe::Connected(state) => {
                *entry = Some(state);
                status[slot] = SlotStatus::Connected;
            }
            SlotProbe::Empty => status[slot] = SlotStatus::Empty,
            SlotProbe::Unavailable => status[slot] = SlotStatus::Unavailable,
            SlotProbe::Error(code) => status[slot] = SlotStatus::Error(code),
        }
    }
    let mut scan = GamepadScan::from_raw_slots(raw, deadzone);
    scan.status = status;
    scan
}

/// Resultado de preguntarle a la plataforma por una ranura.
enum SlotProbe {
    /// Hay un mando y este es su estado crudo.
    Connected(RawGamepadState),
    /// La ranura está vacía (`ERROR_DEVICE_NOT_CONNECTED`, 1167).
    Empty,
    /// La API de mandos no está disponible en esta máquina.
    Unavailable,
    /// La API respondió con otro código de error.
    Error(u32),
}

#[cfg(windows)]
fn probe_raw_slot(slot: usize) -> SlotProbe {
    platform::probe_slot(slot)
}

#[cfg(target_os = "linux")]
fn probe_raw_slot(slot: usize) -> SlotProbe {
    platform_linux::probe_slot(slot)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn probe_raw_slot(_slot: usize) -> SlotProbe {
    SlotProbe::Unavailable
}

#[cfg(windows)]
mod platform {
    //! Carga dinámica de XInput sobre `kernel32`.

    use std::cell::Cell;
    use std::ffi::c_void;

    use super::{RawGamepadState, SlotProbe, XINPUT_SLOTS};

    type Hmodule = *mut c_void;
    type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
    type XInputSetStateFn = unsafe extern "system" fn(u32, *mut XInputVibration) -> u32;

    /// Código de retorno de éxito de XInput.
    const ERROR_SUCCESS: u32 = 0;

    /// `ERROR_DEVICE_NOT_CONNECTED`: no hay mando en esa ranura.
    const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;

    /// `XINPUT_GAMEPAD` de `xinput.h`.
    #[repr(C)]
    #[derive(Default)]
    struct XInputGamepad {
        buttons: u16,
        left_trigger: u8,
        right_trigger: u8,
        left_thumb_x: i16,
        left_thumb_y: i16,
        right_thumb_x: i16,
        right_thumb_y: i16,
    }

    /// `XINPUT_STATE` de `xinput.h`.
    #[repr(C)]
    #[derive(Default)]
    struct XInputState {
        packet_number: u32,
        gamepad: XInputGamepad,
    }

    /// `XINPUT_VIBRATION` de `xinput.h`.
    #[repr(C)]
    #[derive(Default)]
    struct XInputVibration {
        left_motor_speed: u16,
        right_motor_speed: u16,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(file_name: *const u16) -> Hmodule;
        fn GetProcAddress(module: Hmodule, proc_name: *const u8) -> *mut c_void;
        fn FreeLibrary(module: Hmodule) -> i32;
    }

    /// Resultado de resolver XInput, cacheado por hilo.
    #[derive(Clone, Copy)]
    enum Backend {
        /// Todavía no se intentó cargar.
        Unloaded,
        /// La DLL está disponible: lectura y, si existe, vibración.
        Loaded {
            get_state: XInputGetStateFn,
            set_state: Option<XInputSetStateFn>,
        },
        /// No hay XInput disponible en esta máquina.
        Unavailable,
    }

    thread_local! {
        static BACKEND: Cell<Backend> = const { Cell::new(Backend::Unloaded) };
        /// Consultas que faltan para reintentar cargar XInput tras un fallo.
        static RETRY_IN: Cell<u32> = const { Cell::new(0) };
    }

    /// Cada cuántas consultas se reintenta cargar XInput si no estaba.
    ///
    /// Es un tope para no llamar `LoadLibraryW` en cada cuadro, no una caché del
    /// resultado: un XInput que aparece tarde se toma sin reiniciar el juego.
    const RETRY_EVERY: u32 = 120;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Resuelve `XInputGetState` y `XInputSetState` probando las versiones
    /// conocidas de la DLL.
    fn load_xinput() -> Option<(XInputGetStateFn, Option<XInputSetStateFn>)> {
        // xinput1_4 es la versión actual; 1_3 cubre Windows 7/8 y 9_1_0 es la
        // que existe en todas las versiones de Windows.
        const DLLS: [&str; 3] = ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"];
        const GET_STATE: &[u8] = b"XInputGetState\0";
        const SET_STATE: &[u8] = b"XInputSetState\0";

        unsafe {
            for dll in DLLS {
                let name = wide(dll);
                let module = LoadLibraryW(name.as_ptr());
                if module.is_null() {
                    continue;
                }
                let get_state = GetProcAddress(module, GET_STATE.as_ptr());
                if get_state.is_null() {
                    FreeLibrary(module);
                    continue;
                }
                // La vibración es opcional: sin ella el mando se lee igual.
                let set_state = GetProcAddress(module, SET_STATE.as_ptr());
                // Las firmas corresponden a las declaraciones de xinput.h.
                let get_state =
                    std::mem::transmute::<*mut c_void, XInputGetStateFn>(get_state);
                let set_state = if set_state.is_null() {
                    None
                } else {
                    Some(std::mem::transmute::<*mut c_void, XInputSetStateFn>(set_state))
                };
                return Some((get_state, set_state));
            }
            None
        }
    }

    /// Devuelve las funciones de XInput, cargando la DLL cuando hace falta.
    ///
    /// Sólo se cachea el éxito: si la carga falló, se reintenta cada
    /// [`RETRY_EVERY`] consultas en vez de quedar sin mandos para siempre.
    fn xinput_api() -> Option<(XInputGetStateFn, Option<XInputSetStateFn>)> {
        BACKEND.with(|backend| {
            let mut current = backend.get();
            if let Backend::Unavailable = current {
                let retry = RETRY_IN.with(|retry| {
                    let left = retry.get();
                    if left == 0 {
                        retry.set(RETRY_EVERY);
                        true
                    } else {
                        retry.set(left - 1);
                        false
                    }
                });
                if !retry {
                    return None;
                }
                current = Backend::Unloaded;
            }
            if let Backend::Unloaded = current {
                current = match load_xinput() {
                    Some((get_state, set_state)) => Backend::Loaded {
                        get_state,
                        set_state,
                    },
                    None => Backend::Unavailable,
                };
                backend.set(current);
            }
            match current {
                Backend::Loaded {
                    get_state,
                    set_state,
                } => Some((get_state, set_state)),
                _ => None,
            }
        })
    }

    /// Estado de la ranura `index`, o por qué no hay uno.
    pub fn probe_slot(index: usize) -> SlotProbe {
        if index >= XINPUT_SLOTS {
            return SlotProbe::Empty;
        }
        let Some((get_state, _)) = xinput_api() else {
            return SlotProbe::Unavailable;
        };
        let mut state = XInputState::default();
        // SAFETY: `state` es válido y XInputGetState solo escribe en él.
        let result = unsafe { get_state(index as u32, &mut state) };
        match result {
            ERROR_SUCCESS => SlotProbe::Connected(raw_from(state.gamepad)),
            ERROR_DEVICE_NOT_CONNECTED => SlotProbe::Empty,
            code => SlotProbe::Error(code),
        }
    }

    /// Traduce un `XINPUT_GAMEPAD` a [`RawGamepadState`].
    fn raw_from(gamepad: XInputGamepad) -> RawGamepadState {
        RawGamepadState {
            buttons: gamepad.buttons,
            left_trigger: gamepad.left_trigger,
            right_trigger: gamepad.right_trigger,
            left_thumb_x: gamepad.left_thumb_x,
            left_thumb_y: gamepad.left_thumb_y,
            right_thumb_x: gamepad.right_thumb_x,
            right_thumb_y: gamepad.right_thumb_y,
        }
    }

    pub fn set_vibration(index: usize, left: u16, right: u16) -> bool {
        if index >= XINPUT_SLOTS {
            return false;
        }
        let Some((_, Some(set_state))) = xinput_api() else {
            return false;
        };
        let mut vibration = XInputVibration {
            left_motor_speed: left,
            right_motor_speed: right,
        };
        // SAFETY: `vibration` es válido y XInputSetState sólo lo lee.
        let result = unsafe { set_state(index as u32, &mut vibration) };
        result == ERROR_SUCCESS
    }
}

#[cfg(target_os = "linux")]
mod platform_linux {
    //! Entrada de gamepad en Linux por evdev (`/dev/input/event*`), sin crates.
    //!
    //! Los dispositivos se abren en modo no bloqueante y se traducen los
    //! eventos crudos a [`RawGamepadState`] (la misma estructura que llena
    //! XInput en Windows); el mapeo a `GamepadState` y las deadzones son código
    //! compartido.
    //!
    //! Requiere permiso de lectura sobre los dispositivos: el usuario debe
    //! pertenecer al grupo `input` (o existir una regla udev/uaccess que lo
    //! permita). Sin permiso simplemente no se detecta ningún mando.

    use std::cell::RefCell;
    use std::ffi::{c_int, c_ulong};
    use std::fs::{File, OpenOptions};
    use std::io::{ErrorKind, Read};
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    use std::path::{Path, PathBuf};

    use super::{
        RawGamepadState, SlotProbe, BUTTON_A, BUTTON_B, BUTTON_BACK, BUTTON_DPAD_DOWN,
        BUTTON_DPAD_LEFT, BUTTON_DPAD_RIGHT, BUTTON_DPAD_UP, BUTTON_LEFT_SHOULDER,
        BUTTON_LEFT_THUMB, BUTTON_RIGHT_SHOULDER, BUTTON_RIGHT_THUMB, BUTTON_START, BUTTON_X,
        BUTTON_Y, XINPUT_SLOTS,
    };

    /// `O_NONBLOCK`: las lecturas no frenan el bucle del juego.
    const O_NONBLOCK: i32 = 0o4000;

    // Tipos y códigos de evento de Linux (`input-event-codes.h`).
    const EV_SYN: u16 = 0x00;
    const EV_KEY: u16 = 0x01;
    const EV_ABS: u16 = 0x03;
    const SYN_DROPPED: u16 = 0x03;

    const ABS_X: u16 = 0x00;
    const ABS_Y: u16 = 0x01;
    const ABS_Z: u16 = 0x02;
    const ABS_RX: u16 = 0x03;
    const ABS_RY: u16 = 0x04;
    const ABS_RZ: u16 = 0x05;
    const ABS_GAS: u16 = 0x09;
    const ABS_BRAKE: u16 = 0x0a;
    const ABS_HAT0X: u16 = 0x10;
    const ABS_HAT0Y: u16 = 0x11;

    const BTN_TRIGGER: u16 = 0x120;
    const BTN_SOUTH: u16 = 0x130;
    const BTN_EAST: u16 = 0x131;
    const BTN_NORTH: u16 = 0x133;
    const BTN_WEST: u16 = 0x134;
    const BTN_TL: u16 = 0x136;
    const BTN_TR: u16 = 0x137;
    const BTN_SELECT: u16 = 0x13a;
    const BTN_START: u16 = 0x13b;
    const BTN_THUMBL: u16 = 0x13d;
    const BTN_THUMBR: u16 = 0x13e;
    const BTN_DPAD_UP: u16 = 0x220;
    const BTN_DPAD_DOWN: u16 = 0x221;
    const BTN_DPAD_LEFT: u16 = 0x222;
    const BTN_DPAD_RIGHT: u16 = 0x223;

    extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }

    /// `_IOC` de Linux: arma el número de un ioctl.
    const fn ioc(direction: u64, kind: u8, number: u8, size: usize) -> c_ulong {
        ((direction << 30) | ((size as u64) << 16) | ((kind as u64) << 8) | number as u64) as c_ulong
    }

    const IOC_READ: u64 = 2;

    /// `EVIOCGBIT(ev, len)`: bitset de códigos soportados por tipo de evento.
    const fn eviocgbit(event: u16, len: usize) -> c_ulong {
        ioc(IOC_READ, b'E', 0x20 + event as u8, len)
    }

    /// `EVIOCGABS(abs)`: rango del eje (`struct input_absinfo`, 6 enteros).
    const fn eviocgabs(axis: u16) -> c_ulong {
        ioc(IOC_READ, b'E', 0x40 + axis as u8, std::mem::size_of::<AbsInfo>())
    }

    /// `struct input_absinfo` de Linux.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    #[allow(dead_code)]
    struct AbsInfo {
        value: i32,
        minimum: i32,
        maximum: i32,
        fuzz: i32,
        flat: i32,
        resolution: i32,
    }

    /// Llama un ioctl que escribe una estructura en `out`.
    fn ioctl_get<T>(file: &File, request: c_ulong, out: &mut T) -> bool {
        // SAFETY: `out` es válido y el request corresponde a su tipo y tamaño.
        unsafe { ioctl(file.as_raw_fd(), request, out as *mut T) >= 0 }
    }

    const TIMEVAL_BYTES: usize = 2 * std::mem::size_of::<usize>();

    /// `struct input_event` de Linux (24 bytes en 64-bit, 16 en 32-bit).
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct InputEvent {
        #[allow(dead_code)]
        time: [u8; TIMEVAL_BYTES],
        kind: u16,
        code: u16,
        value: i32,
    }

    /// Itera los `input_event` completos de un buffer leído.
    fn events(buffer: &[u8]) -> impl Iterator<Item = InputEvent> + '_ {
        let size = std::mem::size_of::<InputEvent>();
        buffer.chunks_exact(size).map(move |chunk| {
            // SAFETY: `chunk` tiene exactamente el tamaño de `InputEvent`; el
            // origen puede no estar alineado, así que se copia sin alineación.
            unsafe { std::ptr::read_unaligned(chunk.as_ptr() as *const InputEvent) }
        })
    }

    /// `true` si el bit `index` está prendido en un bitset estilo evdev.
    fn has_bit(bits: &[u8], index: u16) -> bool {
        bits.get(index as usize / 8)
            .is_some_and(|byte| byte & (1 << (index % 8)) != 0)
    }

    /// Rango de un eje reportado por el dispositivo.
    #[derive(Clone, Copy)]
    struct AxisRange {
        minimum: i32,
        maximum: i32,
    }

    impl AxisRange {
        const STICK: AxisRange = AxisRange {
            minimum: -32768,
            maximum: 32767,
        };
        const TRIGGER: AxisRange = AxisRange {
            minimum: 0,
            maximum: 255,
        };
    }

    /// Rangos de los ejes del mando.
    #[derive(Clone, Copy)]
    struct AxisRanges {
        x: AxisRange,
        y: AxisRange,
        rx: AxisRange,
        ry: AxisRange,
        z: AxisRange,
        rz: AxisRange,
        /// Gatillos alternativos de la API joystick (algunos mandos).
        gas: AxisRange,
        brake: AxisRange,
        /// `true` si el dispositivo expone `ABS_Z`/`ABS_RZ`: en ese caso los
        /// ejes `GAS`/`BRAKE` no se usan para no duplicar gatillos.
        z_present: bool,
        rz_present: bool,
    }

    impl Default for AxisRanges {
        fn default() -> Self {
            Self {
                x: AxisRange::STICK,
                y: AxisRange::STICK,
                rx: AxisRange::STICK,
                ry: AxisRange::STICK,
                z: AxisRange::TRIGGER,
                rz: AxisRange::TRIGGER,
                gas: AxisRange::TRIGGER,
                brake: AxisRange::TRIGGER,
                z_present: false,
                rz_present: false,
            }
        }
    }

    impl AxisRanges {
        /// Consulta los rangos reales con `EVIOCGABS` (si el eje no existe
        /// queda el valor por defecto).
        fn query(file: &File) -> Self {
            let axis = |code: u16| {
                let mut info = AbsInfo::default();
                (ioctl_get(file, eviocgabs(code), &mut info) && info.maximum > info.minimum)
                    .then_some(AxisRange {
                        minimum: info.minimum,
                        maximum: info.maximum,
                    })
            };
            let z = axis(ABS_Z);
            let rz = axis(ABS_RZ);
            Self {
                x: axis(ABS_X).unwrap_or(AxisRange::STICK),
                y: axis(ABS_Y).unwrap_or(AxisRange::STICK),
                rx: axis(ABS_RX).unwrap_or(AxisRange::STICK),
                ry: axis(ABS_RY).unwrap_or(AxisRange::STICK),
                z: z.unwrap_or(AxisRange::TRIGGER),
                rz: rz.unwrap_or(AxisRange::TRIGGER),
                gas: axis(ABS_GAS).unwrap_or(AxisRange::TRIGGER),
                brake: axis(ABS_BRAKE).unwrap_or(AxisRange::TRIGGER),
                z_present: z.is_some(),
                rz_present: rz.is_some(),
            }
        }
    }

    /// Eje crudo a la escala de XInput (-32768..=32767).
    fn scale_axis(value: i32, range: AxisRange) -> i16 {
        let span = range.maximum.saturating_sub(range.minimum) as i64;
        if span <= 0 {
            return value.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        }
        // La resta se hace en i64: con valores extremos de `AbsInfo` en i32
        // se desbordaría.
        ((value as i64 - range.minimum as i64) * 65535 / span - 32768).clamp(-32768, 32767) as i16
    }

    /// Gatillo crudo (cualquier rango) a 0..=255.
    fn scale_trigger(value: i32, range: AxisRange) -> u8 {
        let span = range.maximum.saturating_sub(range.minimum) as i64;
        if span <= 0 {
            return value.clamp(0, 255) as u8;
        }
        ((value as i64 - range.minimum as i64) * 255 / span).clamp(0, 255) as u8
    }

    /// Estado de un mando: eventos evdev traducidos a XInput.
    ///
    /// No toca archivos: se testea con eventos sintéticos.
    #[derive(Default)]
    struct PadState {
        raw: RawGamepadState,
        hat: (i32, i32),
        /// Bits del D-pad llegados como `BTN_DPAD_*` (se combinan con el hat:
        /// un mando puede reportar la cruz por las dos vías y soltar una no
        /// debe borrar lo que mantenía la otra).
        dpad_keys: u16,
        ranges: AxisRanges,
    }

    /// Bits de la cruz.
    const DPAD_BITS: u16 =
        BUTTON_DPAD_UP | BUTTON_DPAD_DOWN | BUTTON_DPAD_LEFT | BUTTON_DPAD_RIGHT;

    impl PadState {
        /// Aplica un evento `EV_KEY`.
        fn on_key(&mut self, code: u16, pressed: bool) {
            let bit = match code {
                BTN_SOUTH => BUTTON_A,
                BTN_EAST => BUTTON_B,
                BTN_WEST => BUTTON_X,
                BTN_NORTH => BUTTON_Y,
                BTN_TL => BUTTON_LEFT_SHOULDER,
                BTN_TR => BUTTON_RIGHT_SHOULDER,
                BTN_SELECT => BUTTON_BACK,
                BTN_START => BUTTON_START,
                BTN_THUMBL => BUTTON_LEFT_THUMB,
                BTN_THUMBR => BUTTON_RIGHT_THUMB,
                BTN_DPAD_UP => BUTTON_DPAD_UP,
                BTN_DPAD_DOWN => BUTTON_DPAD_DOWN,
                BTN_DPAD_LEFT => BUTTON_DPAD_LEFT,
                BTN_DPAD_RIGHT => BUTTON_DPAD_RIGHT,
                _ => return,
            };
            if bit & DPAD_BITS != 0 {
                set_bit(&mut self.dpad_keys, bit, pressed);
                self.apply_hat();
            } else {
                set_bit(&mut self.raw.buttons, bit, pressed);
            }
        }

        /// Aplica un evento `EV_ABS`.
        fn on_abs(&mut self, code: u16, value: i32) {
            match code {
                ABS_X => self.raw.left_thumb_x = scale_axis(value, self.ranges.x),
                // evdev: Y crece hacia abajo; XInput: Y positivo hacia arriba.
                ABS_Y => self.raw.left_thumb_y = scale_axis(value, self.ranges.y).saturating_neg(),
                ABS_RX => self.raw.right_thumb_x = scale_axis(value, self.ranges.rx),
                ABS_RY => self.raw.right_thumb_y = scale_axis(value, self.ranges.ry).saturating_neg(),
                ABS_Z => self.raw.left_trigger = scale_trigger(value, self.ranges.z),
                ABS_RZ => self.raw.right_trigger = scale_trigger(value, self.ranges.rz),
                // Fallback de la API joystick: solo si el mando no reporta
                // Z/RZ (si no, se duplicaría el mismo gatillo).
                ABS_GAS if !self.ranges.rz_present => {
                    self.raw.right_trigger = scale_trigger(value, self.ranges.gas);
                }
                ABS_BRAKE if !self.ranges.z_present => {
                    self.raw.left_trigger = scale_trigger(value, self.ranges.brake);
                }
                ABS_HAT0X => {
                    self.hat.0 = value;
                    self.apply_hat();
                }
                ABS_HAT0Y => {
                    self.hat.1 = value;
                    self.apply_hat();
                }
                _ => {}
            }
        }

        /// Refleja la cruz en los bits de D-pad combinando hat y botones.
        fn apply_hat(&mut self) {
            let (x, y) = self.hat;
            let mut hat_bits = 0u16;
            for (bit, pressed) in [
                (BUTTON_DPAD_UP, y < 0),
                (BUTTON_DPAD_DOWN, y > 0),
                (BUTTON_DPAD_LEFT, x < 0),
                (BUTTON_DPAD_RIGHT, x > 0),
            ] {
                if pressed {
                    hat_bits |= bit;
                }
            }
            // Las dos fuentes se suman: ninguna apaga la dirección de la otra.
            self.raw.buttons = (self.raw.buttons & !DPAD_BITS) | self.dpad_keys | hat_bits;
        }
    }

    /// Prende o apaga un bit de botón.
    fn set_bit(bits: &mut u16, bit: u16, pressed: bool) {
        if pressed {
            *bits |= bit;
        } else {
            *bits &= !bit;
        }
    }

    /// Dispositivo abierto y su estado.
    struct Pad {
        path: PathBuf,
        file: File,
        state: PadState,
    }

    impl Pad {
        /// Abre el dispositivo si se puede leer y es un mando.
        fn open(path: &Path) -> Option<Pad> {
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(O_NONBLOCK)
                .open(path)
                .ok()?;
            if !is_gamepad(&file) {
                return None;
            }
            Some(Pad {
                path: path.to_path_buf(),
                state: PadState {
                    ranges: AxisRanges::query(&file),
                    ..PadState::default()
                },
                file,
            })
        }

        /// Drena los eventos pendientes y devuelve el estado actual.
        /// `None` si el dispositivo desapareció.
        fn poll(&mut self) -> Option<RawGamepadState> {
            let mut buffer = [0u8; std::mem::size_of::<InputEvent>() * 64];
            // Tras un `SYN_DROPPED` (overflow de la cola del kernel) los eventos
            // intermedios no son confiables: se descartan hasta el próximo
            // `SYN_REPORT`, cuando el estado ya está completo otra vez.
            let mut dropped = false;
            loop {
                match self.file.read(&mut buffer) {
                    Ok(0) => return None,
                    Ok(read) => {
                        for event in events(&buffer[..read]) {
                            if event.kind == EV_SYN {
                                if event.code == SYN_DROPPED {
                                    dropped = true;
                                } else if event.code == 0 {
                                    dropped = false;
                                }
                                continue;
                            }
                            if dropped {
                                continue;
                            }
                            match event.kind {
                                EV_KEY => self.state.on_key(event.code, event.value != 0),
                                EV_ABS => self.state.on_abs(event.code, event.value),
                                _ => {}
                            }
                        }
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => return None,
                }
            }
            Some(self.state.raw)
        }
    }

    /// `true` si el dispositivo expone sticks y botones de mando.
    fn is_gamepad(file: &File) -> bool {
        let mut types = [0u8; 8];
        if !ioctl_get(file, eviocgbit(0, types.len()), &mut types) {
            return false;
        }
        if !has_bit(&types, EV_ABS) || !has_bit(&types, EV_KEY) {
            return false;
        }
        let mut axes = [0u8; 8];
        if !ioctl_get(file, eviocgbit(EV_ABS, axes.len()), &mut axes)
            || !has_bit(&axes, ABS_X)
            || !has_bit(&axes, ABS_Y)
        {
            return false;
        }
        let mut keys = [0u8; 96];
        if !ioctl_get(file, eviocgbit(EV_KEY, keys.len()), &mut keys) {
            return false;
        }
        has_bit(&keys, BTN_SOUTH) || has_bit(&keys, BTN_TRIGGER)
    }

    thread_local! {
        /// Mandos abiertos de este hilo (la API es polling desde el bucle).
        static PADS: RefCell<PadSet> = const { RefCell::new(PadSet::new()) };
    }

    /// Mandos detectados, con re-escaneo para hot-plug.
    struct PadSet {
        pads: Vec<Pad>,
        /// Último reescaneo de `/dev/input` (para el hot-plug).
        last_scan: Option<std::time::Instant>,
    }

    impl PadSet {
        const fn new() -> PadSet {
            PadSet {
                pads: Vec::new(),
                last_scan: None,
            }
        }

        /// Reescanea `/dev/input` al arrancar y cada 2 s si faltan mandos.
        fn refresh(&mut self) {
            let due = self.last_scan.is_none()
                || (self.pads.len() < XINPUT_SLOTS
                    && self
                        .last_scan
                        .is_some_and(|last| last.elapsed() >= std::time::Duration::from_secs(2)));
            if !due {
                return;
            }
            self.last_scan = Some(std::time::Instant::now());
            for path in event_devices() {
                if self.pads.len() >= XINPUT_SLOTS {
                    break;
                }
                if self.pads.iter().any(|pad| pad.path == path) {
                    continue;
                }
                if let Some(pad) = Pad::open(&path) {
                    self.pads.push(pad);
                }
            }
        }
    }

    /// Rutas `/dev/input/event*` ordenadas.
    fn event_devices() -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir("/dev/input") else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("event"))
            })
            .collect();
        paths.sort();
        paths
    }

    /// Estado crudo del mando `index`, si hay uno conectado.
    pub(super) fn read_raw_gamepad(index: usize) -> Option<RawGamepadState> {
        PADS.with(|pads| {
            let mut pads = pads.borrow_mut();
            pads.refresh();
            let state = pads.pads.get_mut(index)?.poll();
            if state.is_none() {
                // Desconectado: se libera el lugar para el próximo refresh.
                pads.pads.remove(index);
            }
            state
        })
    }

    /// Estado de la ranura `index`, o por qué no hay uno.
    pub(super) fn probe_slot(index: usize) -> SlotProbe {
        match read_raw_gamepad(index) {
            Some(raw) => SlotProbe::Connected(raw),
            None => SlotProbe::Empty,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn input_event_layout_matches_the_kernel() {
            let expected = if std::mem::size_of::<usize>() == 8 {
                24
            } else {
                16
            };
            assert_eq!(std::mem::size_of::<InputEvent>(), expected);
        }

        #[test]
        fn button_events_fill_the_xinput_bits() {
            let mut state = PadState::default();
            state.on_key(BTN_SOUTH, true);
            state.on_key(BTN_TL, true);
            assert_eq!(state.raw.buttons & BUTTON_A, BUTTON_A);
            assert_eq!(
                state.raw.buttons & BUTTON_LEFT_SHOULDER,
                BUTTON_LEFT_SHOULDER
            );
            state.on_key(BTN_SOUTH, false);
            assert_eq!(state.raw.buttons & BUTTON_A, 0);
        }

        #[test]
        fn hat_becomes_dpad_bits() {
            let mut state = PadState::default();
            state.on_abs(ABS_HAT0X, -1);
            assert_eq!(state.raw.buttons & BUTTON_DPAD_LEFT, BUTTON_DPAD_LEFT);
            state.on_abs(ABS_HAT0X, 0);
            assert_eq!(state.raw.buttons & BUTTON_DPAD_LEFT, 0);
            state.on_abs(ABS_HAT0Y, 1);
            assert_eq!(state.raw.buttons & BUTTON_DPAD_DOWN, BUTTON_DPAD_DOWN);
        }

        #[test]
        fn hat_and_dpad_buttons_do_not_cancel_each_other() {
            // Un mando que reporta la cruz por hat y por BTN_DPAD_*: soltar una
            // fuente no debe borrar la dirección que mantiene la otra.
            let mut state = PadState::default();
            state.on_abs(ABS_HAT0X, -1);
            state.on_key(BTN_DPAD_LEFT, true);
            state.on_abs(ABS_HAT0X, 0);
            assert_eq!(state.raw.buttons & BUTTON_DPAD_LEFT, BUTTON_DPAD_LEFT);
            state.on_key(BTN_DPAD_LEFT, false);
            assert_eq!(state.raw.buttons & BUTTON_DPAD_LEFT, 0);
        }

        #[test]
        fn extreme_axis_ranges_do_not_overflow() {
            let range = AxisRange {
                minimum: i32::MIN,
                maximum: i32::MAX,
            };
            assert_eq!(scale_axis(i32::MAX, range), 32767);
            assert_eq!(scale_axis(i32::MIN, range), -32768);
            assert_eq!(scale_trigger(i32::MAX, range), 255);
        }

        #[test]
        fn sticks_map_to_the_full_xinput_range() {
            let mut state = PadState::default();
            state.on_abs(ABS_X, 32767);
            assert_eq!(state.raw.left_thumb_x, 32767);
            state.on_abs(ABS_X, -32768);
            assert_eq!(state.raw.left_thumb_x, -32768);
        }

        #[test]
        fn y_axis_is_inverted_to_xinput_convention() {
            let mut state = PadState::default();
            // En evdev Y crece hacia abajo; XInput espera positivo hacia arriba.
            state.on_abs(ABS_Y, 32767);
            assert_eq!(state.raw.left_thumb_y, -32767);
        }

        #[test]
        fn unusual_axis_ranges_are_rescaled() {
            let mut state = PadState::default();
            state.ranges.x = AxisRange {
                minimum: 0,
                maximum: 1023,
            };
            state.on_abs(ABS_X, 1023);
            assert_eq!(state.raw.left_thumb_x, 32767);
            state.on_abs(ABS_X, 0);
            assert_eq!(state.raw.left_thumb_x, -32768);
            state.on_abs(ABS_X, 511);
            assert!(state.raw.left_thumb_x.abs() < 64);
        }

        #[test]
        fn triggers_use_0_to_255() {
            let mut state = PadState::default();
            state.on_abs(ABS_Z, 255);
            assert_eq!(state.raw.left_trigger, 255);
            state.on_abs(ABS_RZ, 0);
            assert_eq!(state.raw.right_trigger, 0);
        }

        #[test]
        fn gas_and_brake_are_used_only_without_z_rz() {
            // Mandos de la API joystick que no exponen Z/RZ.
            let mut state = PadState::default();
            state.on_abs(ABS_GAS, 255);
            assert_eq!(state.raw.right_trigger, 255);
            state.on_abs(ABS_BRAKE, 128);
            assert_eq!(state.raw.left_trigger, 128);

            // Con Z/RZ presentes no pisan los gatillos reales.
            let mut state = PadState::default();
            state.ranges.z_present = true;
            state.ranges.rz_present = true;
            state.on_abs(ABS_Z, 200);
            state.on_abs(ABS_RZ, 10);
            state.on_abs(ABS_BRAKE, 255);
            state.on_abs(ABS_GAS, 255);
            assert_eq!(state.raw.left_trigger, 200);
            assert_eq!(state.raw.right_trigger, 10);
        }

        #[test]
        fn event_buffer_parses_complete_records_only() {
            let event = InputEvent {
                time: [0; TIMEVAL_BYTES],
                kind: EV_KEY,
                code: BTN_SOUTH,
                value: 1,
            };
            // SAFETY: `event` es válido y su tamaño es el del struct.
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    &event as *const InputEvent as *const u8,
                    std::mem::size_of::<InputEvent>(),
                )
            };
            let mut buffer = bytes.to_vec();
            buffer.extend_from_slice(&[0xAA, 0xBB]); // resto incompleto: se ignora
            let parsed: Vec<InputEvent> = events(&buffer).collect();
            assert_eq!(parsed.len(), 1);
            assert_eq!(parsed[0].code, BTN_SOUTH);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Compara floats con tolerancia: el mapeo pasa por `sqrt` y divisiones.
    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= 1e-5,
            "esperado {expected}, obtenido {actual}"
        );
    }

    fn magnitude(x: f32, y: f32) -> f32 {
        (x * x + y * y).sqrt()
    }

    #[test]
    fn normalize_axis_covers_the_full_range() {
        assert_eq!(normalize_axis(0), 0.0);
        assert_eq!(normalize_axis(i16::MAX), 1.0);
        assert_eq!(normalize_axis(i16::MIN), -1.0);
        assert_close(normalize_axis(16384), 16384.0 / 32767.0);
        assert_close(normalize_axis(-16384), -0.5);
        // Un valor mínimo negativo sigue siendo negativo.
        assert!(normalize_axis(-1) < 0.0);
        assert!(normalize_axis(1) > 0.0);
    }

    #[test]
    fn stick_deadzone_ignores_the_center() {
        assert_eq!(apply_stick_deadzone(0.0, 0.0, 0.25), (0.0, 0.0));
        assert_eq!(apply_stick_deadzone(0.1, -0.1, 0.25), (0.0, 0.0));
        // Justo en el borde de la deadzone también se descarta.
        assert_eq!(apply_stick_deadzone(0.25, 0.0, 0.25), (0.0, 0.0));
    }

    #[test]
    fn stick_deadzone_rescales_the_rest() {
        // Magnitud 0.5, deadzone 0.25 => (0.5 - 0.25) / (1 - 0.25) = 1/3.
        let (x, y) = apply_stick_deadzone(0.5, 0.0, 0.25);
        assert_close(x, 1.0 / 3.0);
        assert_eq!(y, 0.0);
        // El círculo unitario sigue llegando a 1.
        let (x, y) = apply_stick_deadzone(1.0, 0.0, 0.25);
        assert_close(magnitude(x, y), 1.0);
    }

    #[test]
    fn stick_deadzone_keeps_direction_and_clamps_diagonals() {
        let (x, y) = apply_stick_deadzone(0.6, 0.8, 0.2);
        assert_close(magnitude(x, y), 1.0);
        assert_close(x / y, 0.6 / 0.8);
        // Una diagonal con ambos ejes al máximo se recorta al círculo unitario.
        let (x, y) = apply_stick_deadzone(1.0, 1.0, 0.0);
        assert_close(magnitude(x, y), 1.0);
        assert_close(x, y);
    }

    #[test]
    fn stick_deadzone_edges_are_safe() {
        // Sin deadzone el valor se conserva.
        assert_eq!(apply_stick_deadzone(0.5, 0.0, 0.0), (0.5, 0.0));
        // Una deadzone de 1 apaga el stick.
        assert_eq!(apply_stick_deadzone(0.5, 0.0, 1.0), (0.0, 0.0));
        // Valores no finitos no producen NaN.
        assert_eq!(apply_stick_deadzone(f32::NAN, 0.0, 0.2), (0.0, 0.0));
        assert_eq!(apply_stick_deadzone(f32::INFINITY, 0.0, 0.2), (0.0, 0.0));
    }

    #[test]
    fn triggers_are_normalized_with_threshold() {
        let threshold = 30.0 / 255.0;
        assert_eq!(normalize_trigger(0, threshold), 0.0);
        assert_eq!(normalize_trigger(29, threshold), 0.0);
        assert_eq!(normalize_trigger(30, threshold), 0.0);
        assert_close(normalize_trigger(255, threshold), 1.0);
        // Justo arriba del umbral el valor es chico pero positivo.
        let just_above = normalize_trigger(31, threshold);
        assert!(just_above > 0.0 && just_above < 0.01);
        // Sin umbral el gatillo es lineal.
        assert_close(normalize_trigger(128, 0.0), 128.0 / 255.0);
        // Un NaN no se propaga.
        assert_eq!(apply_trigger_deadzone(f32::NAN, 0.2), 0.0);
    }

    #[test]
    fn button_bits_map_to_individual_buttons() {
        let cases: [(u16, GamepadButtons); 14] = [
            (
                BUTTON_DPAD_UP,
                GamepadButtons {
                    dpad_up: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_DPAD_DOWN,
                GamepadButtons {
                    dpad_down: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_DPAD_LEFT,
                GamepadButtons {
                    dpad_left: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_DPAD_RIGHT,
                GamepadButtons {
                    dpad_right: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_START,
                GamepadButtons {
                    start: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_BACK,
                GamepadButtons {
                    back: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_LEFT_THUMB,
                GamepadButtons {
                    left_thumb: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_RIGHT_THUMB,
                GamepadButtons {
                    right_thumb: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_LEFT_SHOULDER,
                GamepadButtons {
                    left_shoulder: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_RIGHT_SHOULDER,
                GamepadButtons {
                    right_shoulder: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_A,
                GamepadButtons {
                    a: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_B,
                GamepadButtons {
                    b: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_X,
                GamepadButtons {
                    x: true,
                    ..Default::default()
                },
            ),
            (
                BUTTON_Y,
                GamepadButtons {
                    y: true,
                    ..Default::default()
                },
            ),
        ];
        for (bit, expected) in cases {
            assert_eq!(
                GamepadButtons::from_raw_bits(bit),
                expected,
                "bit {bit:#06X} mal mapeado"
            );
        }
    }

    #[test]
    fn unknown_button_bits_are_ignored() {
        // 0x0400 y 0x0800 no son botones de XINPUT_GAMEPAD.
        assert_eq!(GamepadButtons::from_raw_bits(0x0C00), GamepadButtons::NONE);
        assert!(!GamepadButtons::NONE.any());
    }

    #[test]
    fn merged_button_bits_are_all_pressed() {
        let all = BUTTON_DPAD_UP
            | BUTTON_DPAD_DOWN
            | BUTTON_DPAD_LEFT
            | BUTTON_DPAD_RIGHT
            | BUTTON_START
            | BUTTON_BACK
            | BUTTON_LEFT_THUMB
            | BUTTON_RIGHT_THUMB
            | BUTTON_LEFT_SHOULDER
            | BUTTON_RIGHT_SHOULDER
            | BUTTON_A
            | BUTTON_B
            | BUTTON_X
            | BUTTON_Y;
        let buttons = GamepadButtons::from_raw_bits(all);
        assert!(buttons.any());
        assert!(buttons.dpad_up && buttons.dpad_down && buttons.dpad_left && buttons.dpad_right);
        assert!(buttons.a && buttons.b && buttons.x && buttons.y);
        assert!(buttons.left_shoulder && buttons.right_shoulder);
        assert!(buttons.start && buttons.back);
        assert!(buttons.left_thumb && buttons.right_thumb);
    }

    #[test]
    fn neutral_raw_state_maps_to_neutral_gamepad() {
        let state = map_raw_state(RawGamepadState::default(), GamepadDeadzone::default());
        assert_eq!(state, GamepadState::default());
        assert!(state.is_neutral());
        assert!(!state.buttons.any());
    }

    #[test]
    fn full_press_maps_to_extremes() {
        let raw = RawGamepadState {
            buttons: BUTTON_A | BUTTON_LEFT_SHOULDER | BUTTON_START,
            left_trigger: u8::MAX,
            right_trigger: u8::MAX,
            left_thumb_x: i16::MAX,
            left_thumb_y: 0,
            right_thumb_x: 0,
            right_thumb_y: i16::MIN,
        };
        let state = map_raw_state(raw, GamepadDeadzone::default());
        assert_eq!(state.left_stick, (1.0, 0.0));
        assert_eq!(state.right_stick, (0.0, -1.0));
        assert_eq!(state.left_trigger, 1.0);
        assert_eq!(state.right_trigger, 1.0);
        assert!(state.buttons.a);
        assert!(state.buttons.left_shoulder);
        assert!(state.buttons.start);
        assert!(!state.buttons.b);
        assert!(!state.is_neutral());
    }

    #[test]
    fn stick_y_axis_is_up_positive() {
        // Convención XInput: Y positivo hacia arriba.
        let up = map_raw_state(
            RawGamepadState {
                left_thumb_y: i16::MAX,
                ..Default::default()
            },
            GamepadDeadzone::default(),
        );
        assert_eq!(up.left_stick, (0.0, 1.0));
        let down = map_raw_state(
            RawGamepadState {
                left_thumb_y: i16::MIN,
                ..Default::default()
            },
            GamepadDeadzone::default(),
        );
        assert_eq!(down.left_stick, (0.0, -1.0));
    }

    #[test]
    fn small_stick_input_falls_inside_deadzone() {
        let raw = RawGamepadState {
            left_thumb_x: 1000,
            left_thumb_y: -1000,
            right_thumb_x: -500,
            right_thumb_y: 500,
            left_trigger: 10,
            ..Default::default()
        };
        let state = map_raw_state(raw, GamepadDeadzone::default());
        assert_eq!(state.left_stick, (0.0, 0.0));
        assert_eq!(state.right_stick, (0.0, 0.0));
        assert_eq!(state.left_trigger, 0.0);
    }

    #[test]
    fn custom_deadzone_is_respected() {
        let raw = RawGamepadState {
            left_thumb_x: 1000,
            ..Default::default()
        };
        let state = map_raw_state(raw, GamepadDeadzone::NONE);
        assert_close(state.left_stick.0, 1000.0 / 32767.0);
        assert_eq!(state.left_stick.1, 0.0);
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    #[test]
    fn polling_without_a_backend_returns_none() {
        assert_eq!(poll_gamepads(), [None, None]);
        assert_eq!(poll_gamepad(0), None);
    }

    #[test]
    fn every_rumble_event_has_a_bounded_pattern() {
        for event in RumbleEvent::ALL {
            let pattern = event.pattern();
            assert!(!pattern.duration.is_zero(), "{event:?} sin duración");
            assert!(
                pattern.left > 0 || pattern.right > 0,
                "{event:?} no vibra"
            );
            // Al arrancar entrega la intensidad declarada, dentro de la escala.
            assert_eq!(
                pattern.motors_at(Duration::ZERO),
                Some((pattern.left, pattern.right))
            );
        }
    }

    #[test]
    fn goal_is_the_longest_and_woodwork_the_strongest() {
        let goal = RumbleEvent::Goal.pattern();
        assert!(RumbleEvent::ALL
            .iter()
            .all(|event| event.pattern().duration <= goal.duration));
        let woodwork = RumbleEvent::Woodwork.pattern();
        assert!(RumbleEvent::ALL.iter().all(|event| {
            let pattern = event.pattern();
            pattern.left <= woodwork.left && pattern.right <= woodwork.right
        }));
        // Las barridas y los goles se sienten más que un toque de balón.
        assert!(RumbleEvent::Slide.pattern().duration > RumbleEvent::Kick.pattern().duration);
    }

    #[test]
    fn patterns_fade_and_stop_at_the_duration() {
        let pattern = RumbleEvent::Goal.pattern();
        let half = pattern
            .motors_at(pattern.duration / 2)
            .expect("a mitad de camino vibra");
        assert_eq!(half, (pattern.left, pattern.right), "sostiene la intensidad");
        let near_end = pattern
            .motors_at(pattern.duration - Duration::from_millis(1))
            .expect("todavía vibra");
        assert!(near_end.0 < half.0 && near_end.1 < half.1, "el final se desvanece");
        assert_eq!(pattern.motors_at(pattern.duration), None);
        assert_eq!(RumblePattern::OFF.motors_at(Duration::ZERO), None);
    }

    #[test]
    fn rumble_state_runs_and_turns_off() {
        let mut state = RumbleState::default();
        assert!(!state.is_active());
        assert_eq!(state.tick(Duration::from_millis(16)), None);
        state.start(RumbleEvent::Kick);
        assert!(state.is_active());
        let motors = state
            .tick(Duration::from_millis(16))
            .expect("motores encendidos");
        assert!(motors.0 > 0 || motors.1 > 0);
        // Pasada la duración se apaga solo.
        assert_eq!(state.tick(RumbleEvent::Kick.pattern().duration), None);
        assert!(!state.is_active());
        assert_eq!(state.pattern(), None);
    }

    #[test]
    fn a_new_event_restarts_the_rumble() {
        let mut state = RumbleState::default();
        state.start(RumbleEvent::Kick);
        state.tick(Duration::from_millis(80));
        state.start(RumbleEvent::Goal);
        assert_eq!(state.pattern(), Some(RumbleEvent::Goal.pattern()));
        assert!(state.is_active());
    }

    #[cfg(not(windows))]
    #[test]
    fn vibration_without_windows_is_a_no_op() {
        assert!(!set_gamepad_vibration(0, 10_000, 10_000));
        assert!(!set_gamepad_vibration(GAMEPLAY_PADS, 10_000, 10_000));
        assert!(!set_gamepad_vibration_slot(0, 10_000, 10_000));
    }

    #[test]
    fn empty_scan_reports_no_pads() {
        let scan = GamepadScan::from_raw_slots([None; XINPUT_SLOTS], GamepadDeadzone::default());
        assert_eq!(scan.count(), 0);
        assert!(!scan.any());
        assert!(scan.connected_slots().is_empty());
        assert_eq!(scan.gameplay_pads(), [None; GAMEPLAY_PADS]);
        for slot in 0..XINPUT_SLOTS {
            assert_eq!(scan.slot_status(slot), SlotStatus::Empty);
        }
    }

    #[test]
    fn scan_sees_a_pad_in_the_last_slot() {
        // El caso que reportaba "SIN GAMEPAD": el mando está en la ranura 3.
        let mut raw = [None; XINPUT_SLOTS];
        raw[XINPUT_SLOTS - 1] = Some(RawGamepadState::default());
        let scan = GamepadScan::from_raw_slots(raw, GamepadDeadzone::default());
        assert_eq!(scan.count(), 1);
        assert!(scan.any());
        assert!(scan.is_connected(XINPUT_SLOTS - 1));
        assert_eq!(scan.connected_slots(), vec![XINPUT_SLOTS - 1]);
        assert_eq!(scan.pad_slot(0), Some(XINPUT_SLOTS - 1));
        assert_eq!(scan.slot_status(XINPUT_SLOTS - 1), SlotStatus::Connected);
        assert_eq!(scan.slot_status(0), SlotStatus::Empty);
    }

    #[test]
    fn scan_keeps_slot_order_and_skips_holes() {
        let mut raw = [None; XINPUT_SLOTS];
        raw[0] = Some(RawGamepadState {
            buttons: BUTTON_A,
            ..Default::default()
        });
        raw[2] = Some(RawGamepadState {
            buttons: BUTTON_B,
            ..Default::default()
        });
        let scan = GamepadScan::from_raw_slots(raw, GamepadDeadzone::default());
        assert_eq!(scan.connected_slots(), vec![0, 2]);
        assert_eq!(scan.pad_slot(0), Some(0));
        assert_eq!(scan.pad_slot(1), Some(2));
        assert_eq!(scan.pad_slot(2), None);
        assert!(scan.pad(1).expect("segundo mando").1.buttons.b);
    }

    #[test]
    fn gameplay_view_compacts_the_slots() {
        let mut raw = [None; XINPUT_SLOTS];
        raw[2] = Some(RawGamepadState::default());
        raw[3] = Some(RawGamepadState::default());
        let scan = GamepadScan::from_raw_slots(raw, GamepadDeadzone::default());
        let pads = scan.gameplay_pads();
        assert_eq!(pads.len(), GAMEPLAY_PADS);
        // Los dos mandos de las ranuras altas llegan a la vista de juego.
        assert!(pads.iter().all(Option::is_some));
    }

    #[test]
    fn scan_maps_buttons_and_axes_in_any_slot() {
        let raw_state = RawGamepadState {
            buttons: BUTTON_X | BUTTON_DPAD_LEFT,
            left_trigger: u8::MAX,
            right_trigger: 0,
            left_thumb_x: i16::MAX,
            left_thumb_y: 0,
            right_thumb_x: 0,
            right_thumb_y: i16::MIN,
        };
        let mut raw = [None; XINPUT_SLOTS];
        raw[1] = Some(raw_state);
        let scan = GamepadScan::from_raw_slots(raw, GamepadDeadzone::default());
        let pad = scan.slot(1).expect("mando en la ranura 1");
        assert_eq!(pad, map_raw_state(raw_state, GamepadDeadzone::default()));
        assert!(pad.buttons.x && pad.buttons.dpad_left);
        assert_eq!(pad.left_stick, (1.0, 0.0));
        assert_eq!(pad.right_stick, (0.0, -1.0));
        assert_eq!(pad.left_trigger, 1.0);
    }

    #[test]
    fn scan_honours_the_deadzone() {
        let raw_state = RawGamepadState {
            left_thumb_x: 1000,
            ..Default::default()
        };
        let mut raw = [None; XINPUT_SLOTS];
        raw[0] = Some(raw_state);
        let filtered = GamepadScan::from_raw_slots(raw, GamepadDeadzone::default());
        assert_eq!(filtered.slot(0).expect("mando").left_stick, (0.0, 0.0));
        let raw_values = GamepadScan::from_raw_slots(raw, GamepadDeadzone::NONE);
        assert!(raw_values.slot(0).expect("mando").left_stick.0 > 0.0);
    }

    #[test]
    fn out_of_range_slots_are_empty() {
        let scan = GamepadScan::EMPTY;
        assert_eq!(scan.slot(XINPUT_SLOTS), None);
        assert_eq!(scan.slot_status(XINPUT_SLOTS), SlotStatus::Empty);
        assert_eq!(scan.pad_slot(0), None);
        assert_eq!(SlotStatus::default(), SlotStatus::Empty);
    }
}
