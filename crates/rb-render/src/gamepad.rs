//! Entrada de gamepad: XInput cargado dinámicamente en tiempo de ejecución.
//!
//! En Windows se resuelve `XInputGetState` con `LoadLibraryW`/`GetProcAddress`
//! sobre `xinput1_4.dll` (con `xinput1_3.dll` como respaldo), así que no hace
//! falta enlazar contra la import library. En otras plataformas el módulo
//! compila igual y [`poll_gamepads`] devuelve siempre `None`.
//!
//! Convenciones: sticks en -1..=1 con deadzone radial, X a la derecha e Y hacia
//! arriba (igual que XInput); gatillos en 0..=1; hasta [`MAX_GAMEPADS`] mandos.
//!
//! Ejemplo de mapeo puro (sin hardware):
//! ```
//! use rb_render::gamepad::{map_raw_state, GamepadDeadzone, RawGamepadState};
//!
//! let raw = RawGamepadState::default();
//! let state = map_raw_state(raw, GamepadDeadzone::default());
//! assert!(state.is_neutral());
//! ```

/// Cantidad máxima de gamepads que se consultan a la vez.
///
/// XInput soporta hasta cuatro mandos, pero Rustball expone dos (jugador local
/// y segundo jugador).
pub const MAX_GAMEPADS: usize = 2;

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

/// Consulta el estado de hasta [`MAX_GAMEPADS`] gamepads conectados.
///
/// Cada posición es `None` si ese mando no está conectado o si XInput no está
/// disponible. Usa las deadzones por defecto ([`GamepadDeadzone::XINPUT`]).
pub fn poll_gamepads() -> [Option<GamepadState>; MAX_GAMEPADS] {
    poll_gamepads_with(GamepadDeadzone::default())
}

/// Igual que [`poll_gamepads`] pero con deadzones propias.
pub fn poll_gamepads_with(deadzone: GamepadDeadzone) -> [Option<GamepadState>; MAX_GAMEPADS] {
    [
        poll_gamepad_with(0, deadzone),
        poll_gamepad_with(1, deadzone),
    ]
}

/// Consulta un mando por índice (0 o 1) con las deadzones por defecto.
pub fn poll_gamepad(index: usize) -> Option<GamepadState> {
    poll_gamepad_with(index, GamepadDeadzone::default())
}

/// Consulta un mando por índice (0 o 1) con deadzones propias.
pub fn poll_gamepad_with(index: usize, deadzone: GamepadDeadzone) -> Option<GamepadState> {
    read_raw_gamepad(index).map(|raw| map_raw_state(raw, deadzone))
}

#[cfg(windows)]
fn read_raw_gamepad(index: usize) -> Option<RawGamepadState> {
    platform::read_raw_gamepad(index)
}

#[cfg(not(windows))]
fn read_raw_gamepad(_index: usize) -> Option<RawGamepadState> {
    None
}

#[cfg(windows)]
mod platform {
    //! Carga dinámica de XInput sobre `kernel32`.

    use std::cell::Cell;
    use std::ffi::c_void;

    use super::{RawGamepadState, MAX_GAMEPADS};

    type Hmodule = *mut c_void;
    type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;

    /// Código de retorno de éxito de XInput.
    const ERROR_SUCCESS: u32 = 0;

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
        /// La DLL y el símbolo están disponibles.
        Loaded(XInputGetStateFn),
        /// No hay XInput disponible en esta máquina.
        Unavailable,
    }

    thread_local! {
        static BACKEND: Cell<Backend> = const { Cell::new(Backend::Unloaded) };
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Resuelve `XInputGetState` probando las versiones conocidas de la DLL.
    fn load_xinput() -> Option<XInputGetStateFn> {
        // xinput1_4 es la versión actual; 1_3 cubre Windows 7/8.
        const DLLS: [&str; 2] = ["xinput1_4.dll", "xinput1_3.dll"];
        const SYMBOL: &[u8] = b"XInputGetState\0";

        unsafe {
            for dll in DLLS {
                let name = wide(dll);
                let module = LoadLibraryW(name.as_ptr());
                if module.is_null() {
                    continue;
                }
                let proc = GetProcAddress(module, SYMBOL.as_ptr());
                if proc.is_null() {
                    FreeLibrary(module);
                    continue;
                }
                // La firma corresponde a la declaración de xinput.h.
                return Some(std::mem::transmute::<*mut c_void, XInputGetStateFn>(proc));
            }
            None
        }
    }

    /// Devuelve el puntero a `XInputGetState`, cargando la DLL la primera vez.
    fn get_state_fn() -> Option<XInputGetStateFn> {
        BACKEND.with(|backend| {
            let mut current = backend.get();
            if let Backend::Unloaded = current {
                current = match load_xinput() {
                    Some(get_state) => Backend::Loaded(get_state),
                    None => Backend::Unavailable,
                };
                backend.set(current);
            }
            match current {
                Backend::Loaded(get_state) => Some(get_state),
                _ => None,
            }
        })
    }

    pub fn read_raw_gamepad(index: usize) -> Option<RawGamepadState> {
        if index >= MAX_GAMEPADS {
            return None;
        }
        let get_state = get_state_fn()?;
        let mut state = XInputState::default();
        // SAFETY: `state` es válido y XInputGetState solo escribe en él.
        let result = unsafe { get_state(index as u32, &mut state) };
        if result != ERROR_SUCCESS {
            return None;
        }
        let gamepad = state.gamepad;
        Some(RawGamepadState {
            buttons: gamepad.buttons,
            left_trigger: gamepad.left_trigger,
            right_trigger: gamepad.right_trigger,
            left_thumb_x: gamepad.left_thumb_x,
            left_thumb_y: gamepad.left_thumb_y,
            right_thumb_x: gamepad.right_thumb_x,
            right_thumb_y: gamepad.right_thumb_y,
        })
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

    #[cfg(not(windows))]
    #[test]
    fn polling_without_windows_returns_none() {
        assert_eq!(poll_gamepads(), [None, None]);
        assert_eq!(poll_gamepad(0), None);
    }
}
