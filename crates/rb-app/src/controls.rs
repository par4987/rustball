//! Perfiles de control del partido: mapeo de teclado y gamepad.
//!
//! El perfil activo se cambia con `P` (teclado) o `Back` (gamepad, en pausa o
//! durante el partido) y se muestra en el HUD y en el menú de pausa. En
//! multijugador local (hasta 4 ranuras humanas) los dispositivos se reparten
//! desde [`rb_ui::MultiplayerSetup`]: dos bloques de teclado y dos gamepads.
//! El bloque principal usa las teclas del perfil; el segundo teclado usa el
//! bloque numérico (`Num0` pasar, `Num1` rematar, `Num2` hueco, `Num3` quitar,
//! `Num4` sprint, `Num5` cambiar, `Num6` gambeta, `Num7` pared, `Num8` amague,
//! `Num9` freno, doble `Num0` centro raso) y con el arquero con balón
//! `Num0`/`Num2`/`Num1`/`Num4` saca con la mano, al hueco, volea o suelta.
//!
//! El mapeo se arma en capas:
//!
//! 1. [`ControlProfile::key_actions`] / [`ControlProfile::pad_binding`]: la
//!    acción base de cada tecla o botón, según el contexto (ataque, defensa o
//!    arquero).
//! 2. [`ControlProfile::key_combo_actions`] / [`ControlProfile::pad_action_set`]:
//!    modificadores mantenidos (combinaciones) que eligen variantes de pase,
//!    amagues, supercancelación, control cerrado, etc.
//! 3. [`ControlProfile::pad_stick_actions`]: stick derecho (filigranas y cambio
//!    dirigido).
//! 4. [`TapTracker`]: doble toque (centro raso).
//!
//! El perfil **PES** es el activo por defecto; `Clásico` quedó como esquema
//! secundario (se elige rotando con `P` / `Back`) y se conserva por completo.
//!
//! # Perfil `PES` (esquema Tipo 1 de PES 2018 en PC) · por defecto
//!
//! Teclado fiel al esquema **Tipo 1** por defecto de PES 2018 en PC
//! (`S` = pase raso, `D` = pase bombeado, `A` = remate, `W` = pase al hueco):
//!
//! | Función PES | Tecla | Acción en Rustball |
//! |---|---|---|
//! | Mover | flechas | `move_dir` |
//! | A (cruz) | `S` | `pass` con pelota (mantener carga la potencia) / `tackle` sin ella |
//! | B (círculo) | `D` | `pass` bombeado (`PassKind::Lofted`) con pelota / `tackle` sin ella |
//! | X (cuadrado) | `A` | `shoot` con carga / `second_press` defendiendo |
//! | Y (triángulo) | `W` | `through` / `keeper Rush` si el arquero sale |
//! | LB (L1) | `Q` | `switch` defendiendo; modificador atacando |
//! | RB (R1) | `E` | `sprint`; con `Shift` supercancelación |
//! | LT (L2) | `Ctrl` | apuntado manual / pase raso |
//! | RT (R2) | `Shift` | modificador de tiro, freno y control cerrado |
//! | Stick derecho | `T/G/F/H` (arriba/abajo/izq/der) | `skill` atacando / `switch` defendiendo |
//! | Tácticas | `Z/X/C/V` | `Z`/`X`/`V` sin acción; `C` es cámara |
//!
//! Combinaciones:
//! - `S` mantenida (atacando): medidor de potencia del pase; al soltar, el
//!   pase sale con esa fuerza. Un toque es el pase automático calibrado a la
//!   distancia del receptor. Defendiendo el quite es inmediato al presionar.
//! - `Q+S` pared (uno-dos), `Q+W` pase bombeado medido, `Q+D` centro
//!   anticipado, doble `D` centro raso.
//! - `Shift+S` pase conducido, `Ctrl+S` pase raso + apuntado manual.
//! - `Shift+A` tiro colocado ([`ShotKind::Low`]), `Q+A` vaselina
//!   ([`ShotKind::Chip`]); si se mantienen `Q` y `Shift` gana la vaselina.
//! - `Ctrl` con pase o tiro: apuntado manual. `Shift+flechas`: control
//!   cerrado; `Shift` solo: freno en seco. `E+Shift`: supercancelación.
//! - `A` sin pelota: pedir presión al segundo jugador.
//! - Arquero con balón: `S` saque con la mano, `W` al hueco, `A` volea larga,
//!   `E` suelta el balón; sin balón `W` sale a cortar.
//!
//! Gamepad: mismo esquema (A pase raso, B pase bombeado, X remate, Y hueco,
//! `LB` modificador, `RB` sprint, `LT` apuntado manual, `RT` tiro/freno/control
//! cerrado, stick derecho filigrana o cambio dirigido). Mantener apretado A o
//! B carga la potencia del pase.
//!
//! # Perfil `Clásico` (el mapeo histórico, opcional)
//!
//! Teclado:
//! - WASD mover, `Shift` sprint, `Espacio` pase raso, `L` pase filtrado.
//! - `J` remate (mantener para cargar); `Shift+J` tiro raso, `Ctrl+J` tiro
//!   bombeado.
//! - `I` gambeta, `K` quitar, `Tab` cambiar de jugador.
//! - `Q` modificador de pase: `Q+Espacio` pared, `Q+L` pase bombeado,
//!   `Q+K` segundo jugador.
//! - `Shift+Espacio` pase conducido, `Ctrl+Espacio` pase raso, doble `Espacio`
//!   centro raso, `Ctrl+L` centro anticipado.
//! - `Ctrl` apuntado manual con pase/tiro; `Ctrl+flechas` control cerrado;
//!   `Ctrl` solo freno en seco; `E+Shift` supercancelación.
//! - `T/F/G/H` stick derecho: filigrana (ataque) o cambio dirigido (defensa).
//! - Arquero con balón: `Espacio` mano, `L` al hueco, `J` volea, `Shift` suelta;
//!   sin balón `L` sale a cortar.
//!
//! Gamepad (XInput):
//! - Stick izquierdo mover, `RT` sprint.
//! - `A` pase, `B` remate (mantener), `X` quitar, `Y` filtrado, `LB` cambiar.
//! - Combinaciones: `LB+A` pared, `LB+Y` bombeado, `LB+B` centro anticipado,
//!   `RT+A` conducido, `LT+A` raso (y apuntado manual), `LT+B` amague,
//!   `LT+X` segundo jugador, `RB+RT` supercancelación, `LT` freno o control
//!   cerrado según el stick, doble `A` centro raso, stick derecho filigrana o
//!   cambio dirigido.
//! - Arquero con balón: `A` mano, `Y` al hueco, `B` volea, `RB` suelta; sin
//!   balón `Y` sale a cortar.

use std::collections::HashSet;

use rb_render::{GamepadButtons, GamepadState, Key};
use rb_sim::{KeeperAction, PassKind, ShotKind};
use rb_ui::KeyboardBlock;

/// Umbral a partir del cual un gatillo cuenta como apretado.
pub const TRIGGER_THRESHOLD: f32 = 0.5;

/// Zona muerta de los sticks para leer direcciones.
pub const STICK_DEADZONE: f32 = 0.35;

/// Ventana máxima entre dos toques para contar un doble toque, en segundos.
pub const DOUBLE_TAP_WINDOW: f32 = 0.30;

/// Acción discreta del partido.
///
/// Incluye las acciones base (pase, tiro, quite…) y las variantes que se arman
/// con combinaciones. Un [`ActionSet`] puede contener varias a la vez: el motor
/// resuelve el contexto (con balón, sin balón, arquero).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlAction {
    // --- Base ---
    Pass,
    Through,
    Shoot,
    Tackle,
    Switch,
    Skill,
    // --- Modificadores de PES ---
    OneTwo,
    Fake,
    SuperCancel,
    SecondPress,
    ManualAim,
    ClosedControl,
    Stop,
    // --- Variantes de pase ---
    PassGround,
    PassLofted,
    PassDriven,
    CrossLow,
    CrossEarly,
    // --- Arquero ---
    KeeperPunt,
    KeeperThrowShort,
    KeeperThrowThrough,
    KeeperRoll,
    KeeperRush,
}

impl ControlAction {
    /// Todas las acciones, para recorrer mapeos y tests.
    #[allow(dead_code)] // se usa desde los tests y documenta el mapeo completo.
    pub const ALL: [ControlAction; 23] = [
        ControlAction::Pass,
        ControlAction::Through,
        ControlAction::Shoot,
        ControlAction::Tackle,
        ControlAction::Switch,
        ControlAction::Skill,
        ControlAction::OneTwo,
        ControlAction::Fake,
        ControlAction::SuperCancel,
        ControlAction::SecondPress,
        ControlAction::ManualAim,
        ControlAction::ClosedControl,
        ControlAction::Stop,
        ControlAction::PassGround,
        ControlAction::PassLofted,
        ControlAction::PassDriven,
        ControlAction::CrossLow,
        ControlAction::CrossEarly,
        ControlAction::KeeperPunt,
        ControlAction::KeeperThrowShort,
        ControlAction::KeeperThrowThrough,
        ControlAction::KeeperRoll,
        ControlAction::KeeperRush,
    ];
}

/// Conjunto de acciones disparadas por una tecla, un botón o una combinación.
///
/// Además de los flags lleva la variante de pase, la dirección del stick
/// derecho (`dir`) y la acción de arquero pedida.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActionSet {
    pub pass: bool,
    pub through: bool,
    pub shoot: bool,
    pub tackle: bool,
    /// Presión sin barrida: sólo quite de pie si el rival está al alcance.
    pub press: bool,
    pub switch: bool,
    pub skill: bool,
    pub one_two: bool,
    pub fake: bool,
    pub super_cancel: bool,
    pub second_press: bool,
    pub manual_aim: bool,
    pub closed_control: bool,
    pub stop: bool,
    /// Variante de pase pedida con los modificadores.
    pub pass_kind: PassKind,
    /// Acción del arquero pedida.
    pub keeper: Option<KeeperAction>,
    /// Dirección del stick derecho para la filigrana o el cambio dirigido.
    pub dir: MoveAxes,
}

impl ActionSet {
    /// Ninguna acción.
    pub const NONE: ActionSet = ActionSet {
        pass: false,
        through: false,
        shoot: false,
        tackle: false,
        press: false,
        switch: false,
        skill: false,
        one_two: false,
        fake: false,
        super_cancel: false,
        second_press: false,
        manual_aim: false,
        closed_control: false,
        stop: false,
        pass_kind: PassKind::Auto,
        keeper: None,
        dir: MoveAxes { x: 0, y: 0 },
    };

    /// Suma una acción al conjunto.
    pub fn set(&mut self, action: ControlAction) {
        match action {
            ControlAction::Pass => self.pass = true,
            ControlAction::Through => self.through = true,
            ControlAction::Shoot => self.shoot = true,
            ControlAction::Tackle => self.tackle = true,
            ControlAction::Switch => self.switch = true,
            ControlAction::Skill => self.skill = true,
            ControlAction::OneTwo => self.one_two = true,
            ControlAction::Fake => self.fake = true,
            ControlAction::SuperCancel => self.super_cancel = true,
            ControlAction::SecondPress => self.second_press = true,
            ControlAction::ManualAim => self.manual_aim = true,
            ControlAction::ClosedControl => self.closed_control = true,
            ControlAction::Stop => self.stop = true,
            ControlAction::PassGround => {
                self.pass = true;
                self.pass_kind = PassKind::Ground;
            }
            ControlAction::PassLofted => {
                self.pass = true;
                self.pass_kind = PassKind::Lofted;
            }
            ControlAction::PassDriven => {
                self.pass = true;
                self.pass_kind = PassKind::Driven;
            }
            ControlAction::CrossLow => {
                self.pass = true;
                self.pass_kind = PassKind::CrossLow;
            }
            ControlAction::CrossEarly => {
                self.pass = true;
                self.pass_kind = PassKind::CrossEarly;
            }
            ControlAction::KeeperPunt => self.keeper = Some(KeeperAction::Punt),
            ControlAction::KeeperThrowShort => self.keeper = Some(KeeperAction::ThrowShort),
            ControlAction::KeeperThrowThrough => self.keeper = Some(KeeperAction::ThrowThrough),
            ControlAction::KeeperRoll => self.keeper = Some(KeeperAction::Roll),
            ControlAction::KeeperRush => self.keeper = Some(KeeperAction::Rush),
        }
    }

    /// Si el conjunto dispara la acción.
    #[allow(dead_code)] // API simétrica de `set`, usada en tests.
    pub fn contains(self, action: ControlAction) -> bool {
        match action {
            ControlAction::Pass => self.pass,
            ControlAction::Through => self.through,
            ControlAction::Shoot => self.shoot,
            ControlAction::Tackle => self.tackle,
            ControlAction::Switch => self.switch,
            ControlAction::Skill => self.skill,
            ControlAction::OneTwo => self.one_two,
            ControlAction::Fake => self.fake,
            ControlAction::SuperCancel => self.super_cancel,
            ControlAction::SecondPress => self.second_press,
            ControlAction::ManualAim => self.manual_aim,
            ControlAction::ClosedControl => self.closed_control,
            ControlAction::Stop => self.stop,
            ControlAction::PassGround => self.pass && self.pass_kind == PassKind::Ground,
            ControlAction::PassLofted => self.pass && self.pass_kind == PassKind::Lofted,
            ControlAction::PassDriven => self.pass && self.pass_kind == PassKind::Driven,
            ControlAction::CrossLow => self.pass && self.pass_kind == PassKind::CrossLow,
            ControlAction::CrossEarly => self.pass && self.pass_kind == PassKind::CrossEarly,
            ControlAction::KeeperPunt => self.keeper == Some(KeeperAction::Punt),
            ControlAction::KeeperThrowShort => self.keeper == Some(KeeperAction::ThrowShort),
            ControlAction::KeeperThrowThrough => self.keeper == Some(KeeperAction::ThrowThrough),
            ControlAction::KeeperRoll => self.keeper == Some(KeeperAction::Roll),
            ControlAction::KeeperRush => self.keeper == Some(KeeperAction::Rush),
        }
    }

    /// Combina otro conjunto (por ejemplo la acción base con la del stick).
    pub fn merge(&mut self, other: ActionSet) {
        self.pass |= other.pass;
        self.through |= other.through;
        self.shoot |= other.shoot;
        self.tackle |= other.tackle;
        self.press |= other.press;
        self.switch |= other.switch;
        self.skill |= other.skill;
        self.one_two |= other.one_two;
        self.fake |= other.fake;
        self.super_cancel |= other.super_cancel;
        self.second_press |= other.second_press;
        self.manual_aim |= other.manual_aim;
        self.closed_control |= other.closed_control;
        self.stop |= other.stop;
        if other.pass_kind != PassKind::Auto {
            self.pass_kind = other.pass_kind;
        }
        if other.keeper.is_some() {
            self.keeper = other.keeper;
        }
        if other.dir != MoveAxes::default() {
            self.dir = other.dir;
        }
    }

    pub fn is_empty(self) -> bool {
        self == ActionSet::NONE
    }
}

/// Contexto del jugador controlado para las teclas que PES usa distinto en
/// ataque, defensa o con el arquero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyContext {
    /// El equipo humano tiene la pelota.
    Attacking,
    /// El equipo humano no tiene la pelota.
    Defending,
    /// El jugador controlado es el arquero y tiene el balón en las manos.
    Keeper,
    /// El jugador controlado es el arquero sin balón: puede salir a cortar.
    KeeperRush,
}

impl KeyContext {
    /// Contexto según si el equipo humano tiene la pelota.
    pub fn from_possession(human_has_ball: bool) -> KeyContext {
        if human_has_ball {
            KeyContext::Attacking
        } else {
            KeyContext::Defending
        }
    }

    /// Contexto completo: posesión, si el controlado es arquero y si ese
    /// arquero tiene el balón.
    pub fn from_match(
        human_has_ball: bool,
        controlled_is_keeper: bool,
        keeper_has_ball: bool,
    ) -> KeyContext {
        if controlled_is_keeper {
            if keeper_has_ball {
                KeyContext::Keeper
            } else {
                KeyContext::KeeperRush
            }
        } else {
            KeyContext::from_possession(human_has_ball)
        }
    }
}

/// Ejes de movimiento o de stick: `x` a la derecha, `y` hacia arriba, en
/// `-1..=1`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MoveAxes {
    pub x: i8,
    pub y: i8,
}

impl MoveAxes {
    fn from_dirs(right: bool, left: bool, up: bool, down: bool) -> MoveAxes {
        MoveAxes {
            x: right as i8 - left as i8,
            y: up as i8 - down as i8,
        }
    }

    /// Dirección de un stick analógico, con zona muerta.
    pub fn from_stick(x: f32, y: f32) -> MoveAxes {
        let axis = |value: f32| {
            if value > STICK_DEADZONE {
                1
            } else if value < -STICK_DEADZONE {
                -1
            } else {
                0
            }
        };
        MoveAxes {
            x: axis(x),
            y: axis(y),
        }
    }

    pub fn is_zero(self) -> bool {
        self.x == 0 && self.y == 0
    }
}

/// Teclas del esquema Tipo 1 de PES 2018 en PC.
///
/// Se agrupan acá para que el mapeo y los tests hablen en términos de PES
/// (`A`, `B`, `X`, `Y`, `LB`…) y no de letras sueltas.
#[allow(dead_code)] // algunas constantes documentan el esquema aunque no se usen.
pub mod pes {
    use rb_render::Key;

    // Cruceta: mover.
    pub const MOVE_UP: Key = Key::Up;
    pub const MOVE_DOWN: Key = Key::Down;
    pub const MOVE_LEFT: Key = Key::Left;
    pub const MOVE_RIGHT: Key = Key::Right;

    // Botones frontales según el esquema Tipo 1 de PES 2018 en PC:
    // S = A (pase raso), D = B (pase bombeado), A = X (remate), W = Y (hueco).
    pub const BUTTON_A: Key = Key::S;
    pub const BUTTON_B: Key = Key::D;
    pub const BUTTON_X: Key = Key::A;
    pub const BUTTON_Y: Key = Key::W;

    // Hombros y gatillos: LB=Q, RB=E, LT=Ctrl, RT=Shift.
    pub const LB: Key = Key::Q;
    pub const RB: Key = Key::E;
    pub const LT: Key = Key::Ctrl;
    pub const RT: Key = Key::Shift;

    // Stick derecho: T arriba, G abajo, F izquierda, H derecha.
    pub const RS_UP: Key = Key::T;
    pub const RS_DOWN: Key = Key::G;
    pub const RS_LEFT: Key = Key::F;
    pub const RS_RIGHT: Key = Key::H;

    // Tácticas.
    pub const TACTICS_1: Key = Key::Z;
    pub const TACTICS_2: Key = Key::X;
    pub const TACTICS_3: Key = Key::C;
    pub const TACTICS_4: Key = Key::V;
}

/// Teclas del esquema Tipo 2 de PES 2018 en PC.
///
/// Solo difieren del Tipo 1 en que pase y disparo están intercambiados:
/// A = remate (X en Tipo 1), X = pase raso (A en Tipo 1).
#[allow(dead_code)]
pub mod pes2 {
    use rb_render::Key;

    // Cruceta: mover (igual que Tipo 1).
    pub const MOVE_UP: Key = Key::Up;
    pub const MOVE_DOWN: Key = Key::Down;
    pub const MOVE_LEFT: Key = Key::Left;
    pub const MOVE_RIGHT: Key = Key::Right;

    // Botones frontales según el esquema Tipo 2 de PES 2018 en PC:
    // A = X (remate), S = A (pase raso), D = B (pase bombeado), W = Y (hueco).
    pub const BUTTON_A: Key = Key::A;
    pub const BUTTON_B: Key = Key::D;
    pub const BUTTON_X: Key = Key::S;
    pub const BUTTON_Y: Key = Key::W;

    // Hombros y gatillos: LB=Q, RB=E, LT=Ctrl, RT=Shift (igual que Tipo 1).
    pub const LB: Key = Key::Q;
    pub const RB: Key = Key::E;
    pub const LT: Key = Key::Ctrl;
    pub const RT: Key = Key::Shift;

    // Stick derecho: T arriba, G abajo, F izquierda, H derecha (igual que Tipo 1).
    pub const RS_UP: Key = Key::T;
    pub const RS_DOWN: Key = Key::G;
    pub const RS_LEFT: Key = Key::F;
    pub const RS_RIGHT: Key = Key::H;

    // Tácticas (igual que Tipo 1).
    pub const TACTICS_1: Key = Key::Z;
    pub const TACTICS_2: Key = Key::X;
    pub const TACTICS_3: Key = Key::C;
    pub const TACTICS_4: Key = Key::V;
}

/// Dirección del stick derecho según la tecla (`T/G/F/H`), si es una de ellas.
///
/// Los dos perfiles PES usan las mismas teclas para el stick derecho, así que
/// alcanza con las constantes del Tipo 1.
pub fn right_stick_from_key(key: Key) -> Option<MoveAxes> {
    match key {
        pes::RS_UP => Some(MoveAxes { x: 0, y: 1 }),
        pes::RS_DOWN => Some(MoveAxes { x: 0, y: -1 }),
        pes::RS_LEFT => Some(MoveAxes { x: -1, y: 0 }),
        pes::RS_RIGHT => Some(MoveAxes { x: 1, y: 0 }),
        _ => None,
    }
}

/// Botón lógico del gamepad, incluidos los gatillos analógicos.
#[allow(dead_code)] // el set completo documenta el mapeo aunque no todos se usen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PadButton {
    A,
    B,
    X,
    Y,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    LeftThumb,
    RightThumb,
    Start,
    Back,
}

impl PadButton {
    /// Todos los botones lógicos.
    #[allow(dead_code)] // se usa desde los tests y documenta el mapeo completo.
    pub const ALL: [PadButton; 16] = [
        PadButton::A,
        PadButton::B,
        PadButton::X,
        PadButton::Y,
        PadButton::LeftShoulder,
        PadButton::RightShoulder,
        PadButton::LeftTrigger,
        PadButton::RightTrigger,
        PadButton::DpadUp,
        PadButton::DpadDown,
        PadButton::DpadLeft,
        PadButton::DpadRight,
        PadButton::LeftThumb,
        PadButton::RightThumb,
        PadButton::Start,
        PadButton::Back,
    ];

    /// Clave estable en `saves/controls.json` (no cambia con las etiquetas).
    pub fn key(self) -> &'static str {
        match self {
            PadButton::A => "A",
            PadButton::B => "B",
            PadButton::X => "X",
            PadButton::Y => "Y",
            PadButton::LeftShoulder => "LB",
            PadButton::RightShoulder => "RB",
            PadButton::LeftTrigger => "LT",
            PadButton::RightTrigger => "RT",
            PadButton::DpadUp => "UP",
            PadButton::DpadDown => "DOWN",
            PadButton::DpadLeft => "LEFT",
            PadButton::DpadRight => "RIGHT",
            PadButton::LeftThumb => "L3",
            PadButton::RightThumb => "R3",
            PadButton::Start => "START",
            PadButton::Back => "BACK",
        }
    }

    /// Nombre corto que muestra la pantalla de configuración.
    pub fn label(self) -> &'static str {
        match self {
            PadButton::A => "A",
            PadButton::B => "B",
            PadButton::X => "X",
            PadButton::Y => "Y",
            PadButton::LeftShoulder => "LB",
            PadButton::RightShoulder => "RB",
            PadButton::LeftTrigger => "LT",
            PadButton::RightTrigger => "RT",
            PadButton::DpadUp => "D-pad arriba",
            PadButton::DpadDown => "D-pad abajo",
            PadButton::DpadLeft => "D-pad izquierda",
            PadButton::DpadRight => "D-pad derecha",
            PadButton::LeftThumb => "L3",
            PadButton::RightThumb => "R3",
            PadButton::Start => "Start",
            PadButton::Back => "Back",
        }
    }

    /// Botón a partir de su clave estable.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|button| button.key() == key)
    }
}

/// Estado del gamepad que consume el mapeo.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PadState {
    pub buttons: GamepadButtons,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left_stick: (f32, f32),
    pub right_stick: (f32, f32),
}

impl PadState {
    /// Gamepad en reposo.
    pub const NEUTRAL: PadState = PadState {
        buttons: GamepadButtons::NONE,
        left_trigger: 0.0,
        right_trigger: 0.0,
        left_stick: (0.0, 0.0),
        right_stick: (0.0, 0.0),
    };

    pub fn from_gamepad(pad: &GamepadState) -> PadState {
        PadState {
            buttons: pad.buttons,
            left_trigger: pad.left_trigger,
            right_trigger: pad.right_trigger,
            left_stick: pad.left_stick,
            right_stick: pad.right_stick,
        }
    }

    /// Si el botón lógico está apretado en este estado.
    pub fn is_down(self, button: PadButton) -> bool {
        match button {
            PadButton::A => self.buttons.a,
            PadButton::B => self.buttons.b,
            PadButton::X => self.buttons.x,
            PadButton::Y => self.buttons.y,
            PadButton::LeftShoulder => self.buttons.left_shoulder,
            PadButton::RightShoulder => self.buttons.right_shoulder,
            PadButton::LeftTrigger => self.left_trigger > TRIGGER_THRESHOLD,
            PadButton::RightTrigger => self.right_trigger > TRIGGER_THRESHOLD,
            PadButton::DpadUp => self.buttons.dpad_up,
            PadButton::DpadDown => self.buttons.dpad_down,
            PadButton::DpadLeft => self.buttons.dpad_left,
            PadButton::DpadRight => self.buttons.dpad_right,
            PadButton::LeftThumb => self.buttons.left_thumb,
            PadButton::RightThumb => self.buttons.right_thumb,
            PadButton::Start => self.buttons.start,
            PadButton::Back => self.buttons.back,
        }
    }

    /// Dirección del stick izquierdo con zona muerta.
    pub fn left_dir(self) -> MoveAxes {
        MoveAxes::from_stick(self.left_stick.0, self.left_stick.1)
    }

    /// Dirección del stick derecho con zona muerta.
    pub fn right_dir(self) -> MoveAxes {
        MoveAxes::from_stick(self.right_stick.0, self.right_stick.1)
    }
}

/// Perfil de control activo del partido.
///
/// El perfil por defecto es el esquema PES Tipo 1 (el estándar del género y el
/// que espera un jugador nuevo). PES tiene dos tipos de esquemas de controles
/// (Tipo 1 y Tipo 2) que difieren en la disposición de pase y disparo; el
/// mapeo histórico de Rustball queda como opción secundaria rotando con `P` /
/// `Back`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControlProfile {
    /// Esquema Tipo 1 de PES 2018 en PC: A=pase raso, X=disparo, Y=filtro,
    /// B=bombeado.
    #[default]
    Pes,
    /// Esquema Tipo 2 de PES 2018 en PC: A=disparo, X=pase raso, Y=filtro,
    /// B=bombeado. Pase y disparo están intercambiados respecto al Tipo 1.
    Pes2,
    /// Mapeo histórico de Rustball.
    Classic,
}

/// Botones del gamepad por rol semántico.
///
/// Es la capa que hace configurable el mapeo: el código de acciones usa estos
/// roles (`pass`, `shoot`, …) en vez de botones concretos, y cada perfil trae su
/// mapa por defecto. El usuario puede cambiar cualquiera desde la pantalla de
/// controles; sin cambios, el mapa es exactamente el de siempre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadLayout {
    pub pass: PadButton,
    pub shoot: PadButton,
    pub through: PadButton,
    pub tackle: PadButton,
    pub switch: PadButton,
    pub sprint: PadButton,
    pub left_modifier: PadButton,
    pub right_modifier: PadButton,
}

impl PadLayout {
    /// Esquema PES Tipo 1: A pasa, X remata y quita, Y hueco, LB cambia, RB sprint,
    /// LT apuntado manual, RT freno/control cerrado.
    pub const PES: PadLayout = PadLayout {
        pass: PadButton::A,
        shoot: PadButton::X,
        through: PadButton::Y,
        tackle: PadButton::X,
        switch: PadButton::LeftShoulder,
        sprint: PadButton::RightShoulder,
        left_modifier: PadButton::LeftTrigger,
        right_modifier: PadButton::RightTrigger,
    };

    /// Esquema PES Tipo 2: A remata, X pasa y quita, Y hueco, LB cambia, RB sprint,
    /// LT apuntado manual, RT freno/control cerrado. Pase y disparo están
    /// intercambiados respecto al Tipo 1.
    pub const PES2: PadLayout = PadLayout {
        pass: PadButton::X,
        shoot: PadButton::A,
        through: PadButton::Y,
        tackle: PadButton::A,
        switch: PadButton::LeftShoulder,
        sprint: PadButton::RightShoulder,
        left_modifier: PadButton::LeftTrigger,
        right_modifier: PadButton::RightTrigger,
    };

    /// Esquema clásico: A pasa, B remata, X quita, Y hueco, LB cambia, RT
    /// sprint, LT freno/control, RB supercancelación.
    pub const CLASSIC: PadLayout = PadLayout {
        pass: PadButton::A,
        shoot: PadButton::B,
        through: PadButton::Y,
        tackle: PadButton::X,
        switch: PadButton::LeftShoulder,
        sprint: PadButton::RightTrigger,
        left_modifier: PadButton::LeftTrigger,
        right_modifier: PadButton::RightTrigger,
    };

    /// Mapa por defecto del perfil.
    pub fn for_profile(profile: ControlProfile) -> PadLayout {
        match profile {
            ControlProfile::Pes => PadLayout::PES,
            ControlProfile::Pes2 => PadLayout::PES2,
            ControlProfile::Classic => PadLayout::CLASSIC,
        }
    }

    /// Botón de un rol.
    pub fn button(self, action: crate::controls_config::PadAction) -> PadButton {
        use crate::controls_config::PadAction;
        match action {
            PadAction::Pass => self.pass,
            PadAction::Shoot => self.shoot,
            PadAction::Through => self.through,
            PadAction::Tackle => self.tackle,
            PadAction::Switch => self.switch,
            PadAction::Sprint => self.sprint,
            PadAction::LeftModifier => self.left_modifier,
            PadAction::RightModifier => self.right_modifier,
        }
    }

    /// Cambia el botón de un rol.
    pub fn set(&mut self, action: crate::controls_config::PadAction, button: PadButton) {
        use crate::controls_config::PadAction;
        match action {
            PadAction::Pass => self.pass = button,
            PadAction::Shoot => self.shoot = button,
            PadAction::Through => self.through = button,
            PadAction::Tackle => self.tackle = button,
            PadAction::Switch => self.switch = button,
            PadAction::Sprint => self.sprint = button,
            PadAction::LeftModifier => self.left_modifier = button,
            PadAction::RightModifier => self.right_modifier = button,
        }
    }
}

/// Ayuda del HUD por perfil: resumen de acciones de ataque, defensa y arquero.
const CLASSIC_HELP: &[&str] = &[
    "Clásico · WASD/flechas mover · Shift sprint · Espacio pasar · L hueco · J rematar · K quitar · I/T-F-G-H gambeta · Tab cambiar",
    "Pase: Q+Espacio pared · Shift+Espacio conducido · Ctrl+Espacio raso+apuntado · doble Espacio centro raso · Q+L bombeado · Ctrl+L centro anticipado",
    "Tiro: Shift+J raso · Ctrl+J bombeado · amague Espacio+J · Ctrl apuntado manual · Ctrl+flechas control cerrado · Ctrl solo freno · E+Shift supercancel",
    "Defensa: Q+K segundo jugador · T/F/G/H cambio dirigido · Arquero: Espacio mano · L hueco · J volea · Shift suelta · L salida",
];

/// Ayuda del HUD por perfil: resumen de acciones de ataque, defensa y arquero.
const PES_HELP: &[&str] = &[
    "PES · flechas mover · E sprint · S pasar/presionar · D pase bombeado/barrida · A rematar · W hueco · Q cambiar · T/F/G/H stick",
    "Pase: mantener S carga potencia · Q+S pared · Q+D centro anticipado · doble D centro raso · Q+W bombeado · Shift+S conducido · Ctrl+S raso+apuntado",
    "Tiro: Shift+A colocado · Q+A vaselina · amague S+A · Ctrl apuntado manual · Shift+flechas control cerrado · Shift solo freno · E+Shift supercancel",
    "Defensa: A segundo jugador · T/F/G/H cambio dirigido · Arquero: S mano · W hueco · A volea · E suelta · W salida",
];

/// Ayuda del HUD para PES Tipo 2: pase y disparo intercambiados respecto al
/// Tipo 1.
const PES2_HELP: &[&str] = &[
    "PES2 · flechas mover · E sprint · X pasar/presionar · D pase bombeado/barrida · S rematar · W hueco · Q cambiar · T/F/G/H stick",
    "Pase: mantener X carga potencia · Q+X pared · Q+A centro anticipado · doble X centro raso · Q+W bombeado · Shift+X conducido · Ctrl+X raso+apuntado",
    "Tiro: Shift+S colocado · Q+S vaselina · amague X+S · Ctrl apuntado manual · Shift+flechas control cerrado · Shift solo freno · E+Shift supercancel",
    "Defensa: X segundo jugador · T/F/G/H cambio dirigido · Arquero: X mano · W hueco · A volea · E suelta · W salida",
];

impl ControlProfile {
    /// Nombre corto para mostrar en pantalla.
    pub fn label(self) -> &'static str {
        match self {
            ControlProfile::Classic => "Clásico",
            ControlProfile::Pes => "PES",
            ControlProfile::Pes2 => "PES2",
        }
    }

    /// Perfil siguiente en la rotación (PES → PES2 → Clásico → PES).
    pub fn next(self) -> ControlProfile {
        match self {
            ControlProfile::Pes => ControlProfile::Pes2,
            ControlProfile::Pes2 => ControlProfile::Classic,
            ControlProfile::Classic => ControlProfile::Pes,
        }
    }

    /// Líneas de ayuda del perfil (HUD y pausa).
    pub fn help_lines(self) -> &'static [&'static str] {
        match self {
            ControlProfile::Classic => CLASSIC_HELP,
            ControlProfile::Pes => PES_HELP,
            ControlProfile::Pes2 => PES2_HELP,
        }
    }

    /// Teclas de movimiento del perfil, para las ayudas en pantalla.
    pub fn move_label(self) -> &'static str {
        match self {
            ControlProfile::Classic => "WASD",
            ControlProfile::Pes => "flechas",
            ControlProfile::Pes2 => "flechas",
        }
    }

    /// Ejes de movimiento de teclado para la ranura `slot`.
    ///
    /// En el perfil PES las flechas son del jugador 1; si hay dos jugadores de
    /// teclado, el jugador 2 usa `IJKL` para no compartir el movimiento. En el
    /// perfil Clásico se conserva el reparto histórico (P1 WASD, P2 flechas; un
    /// solo jugador puede usar ambas).
    pub fn key_move(self, pressed: &HashSet<Key>, slot: usize, two_player: bool) -> MoveAxes {
        let has = |key: Key| pressed.contains(&key);
        match self {
            ControlProfile::Classic => match slot {
                0 => MoveAxes::from_dirs(
                    has(Key::D) || (!two_player && has(Key::Right)),
                    has(Key::A) || (!two_player && has(Key::Left)),
                    has(Key::W) || (!two_player && has(Key::Up)),
                    has(Key::S) || (!two_player && has(Key::Down)),
                ),
                _ => MoveAxes::from_dirs(
                    has(Key::Right),
                    has(Key::Left),
                    has(Key::Up),
                    has(Key::Down),
                ),
            },
            ControlProfile::Pes | ControlProfile::Pes2 => match slot {
                0 => MoveAxes::from_dirs(
                    has(pes::MOVE_RIGHT),
                    has(pes::MOVE_LEFT),
                    has(pes::MOVE_UP),
                    has(pes::MOVE_DOWN),
                ),
                _ => MoveAxes::from_dirs(
                    has(Key::L),
                    has(Key::J),
                    has(Key::I),
                    has(Key::K),
                ),
            },
        }
    }

    /// Ejes de movimiento del bloque de teclado `block`.
    ///
    /// El bloque principal es el jugador de teclado 1 y el numérico el 2; el
    /// reparto de teclas de movimiento por perfil es el de [`Self::key_move`]
    /// (Clásico: WASD y flechas; PES: flechas e IJKL).
    pub fn key_move_block(
        self,
        pressed: &HashSet<Key>,
        block: KeyboardBlock,
        two_keyboards: bool,
    ) -> MoveAxes {
        self.key_move(pressed, block.index(), two_keyboards)
    }

    /// Si alguna tecla apretada acelera al jugador de teclado.
    ///
    /// Clásico: `Shift`. PES: `RB` (`E`), porque `Shift` es `RT`.
    pub fn key_sprint(self, pressed: &HashSet<Key>) -> bool {
        match self {
            ControlProfile::Classic => pressed.contains(&Key::Shift),
            ControlProfile::Pes | ControlProfile::Pes2 => {
                pressed.contains(&pes::RB) || pressed.contains(&pes2::RB)
            }
        }
    }

    /// Teclas de movimiento del perfil (las flechas en PES; WASD y flechas en
    /// Clásico).
    fn is_move_key(self, key: Key) -> bool {
        match self {
            ControlProfile::Classic => matches!(
                key,
                Key::W | Key::A | Key::S | Key::D | Key::Up | Key::Down | Key::Left | Key::Right
            ),
            ControlProfile::Pes | ControlProfile::Pes2 => matches!(
                key,
                Key::Up | Key::Down | Key::Left | Key::Right
            ),
        }
    }

    fn key_move_held(self, held: &HashSet<Key>) -> bool {
        match self {
            ControlProfile::Classic => [
                Key::W,
                Key::A,
                Key::S,
                Key::D,
                Key::Up,
                Key::Down,
                Key::Left,
                Key::Right,
            ]
            .iter()
            .any(|key| held.contains(key)),
            ControlProfile::Pes | ControlProfile::Pes2 => [Key::Up, Key::Down, Key::Left, Key::Right]
                .iter()
                .any(|key| held.contains(key)),
        }
    }

    /// Acciones base que dispara una tecla en el partido.
    ///
    /// `context` resuelve las teclas que cambian según el equipo tenga o no la
    /// pelota, y las acciones del arquero cuando el controlado lo es.
    pub fn key_actions(self, key: Key, context: KeyContext) -> ActionSet {
        let mut actions = ActionSet::NONE;
        match self {
            ControlProfile::Classic => match context {
                KeyContext::Keeper => match key {
                    // Con el balón en las manos son saques del arquero; si lo
                    // tiene a los pies (p. ej. tras una cesión) la misma tecla
                    // juega el pase normal con el pie.
                    Key::Space => {
                        actions.set(ControlAction::KeeperThrowShort);
                        actions.set(ControlAction::Pass);
                    }
                    Key::L => {
                        actions.set(ControlAction::KeeperThrowThrough);
                        actions.set(ControlAction::Through);
                    }
                    Key::J => actions.set(ControlAction::KeeperPunt),
                    Key::Shift => actions.set(ControlAction::KeeperRoll),
                    _ => {}
                },
                _ => {
                    match key {
                        Key::Space => actions.set(ControlAction::Pass),
                        Key::L => actions.set(ControlAction::Through),
                        Key::J => actions.set(ControlAction::Shoot),
                        Key::K => actions.set(ControlAction::Tackle),
                        Key::I => actions.set(ControlAction::Skill),
                        Key::Tab => actions.set(ControlAction::Switch),
                        _ => {}
                    }
                    if context == KeyContext::KeeperRush && key == Key::L {
                        actions.set(ControlAction::KeeperRush);
                    }
                }
            },
            ControlProfile::Pes => match context {
                KeyContext::Keeper => match key {
                    pes::BUTTON_A => {
                        actions.set(ControlAction::KeeperThrowShort);
                        actions.set(ControlAction::Pass);
                    }
                    pes::BUTTON_Y => {
                        actions.set(ControlAction::KeeperThrowThrough);
                        actions.set(ControlAction::Through);
                    }
                    pes::BUTTON_X => actions.set(ControlAction::KeeperPunt),
                    pes::RB => actions.set(ControlAction::KeeperRoll),
                    _ => {}
                },
                _ => {
                    // Sólo en contexto defensivo los botones de pase hacen
                    // además de presión/quite: mientras el equipo ataca (y
                    // mientras su propio pase viaja) no se barre.
                    let defending =
                        matches!(context, KeyContext::Defending | KeyContext::KeeperRush);
                    match key {
                        // A (cruz): pase raso con pelota; defendiendo, presión
                        // y quite.
                        pes::BUTTON_A => {
                            actions.set(ControlAction::Pass);
                            if defending {
                                actions.press = true;
                            }
                        }
                        // B (círculo): pase bombeado con pelota; sin pelota,
                        // barrida. El doble toque y el modificador LB lo
                        // convierten en centro raso o anticipado.
                        pes::BUTTON_B => {
                            actions.set(ControlAction::PassLofted);
                            if defending {
                                actions.set(ControlAction::Tackle);
                            }
                        }
                        // Y (triángulo): pase al hueco.
                        pes::BUTTON_Y => actions.set(ControlAction::Through),
                        // X (cuadrado): remate con carga; defendiendo pide
                        // presión al segundo jugador.
                        pes::BUTTON_X => {
                            if matches!(
                                context,
                                KeyContext::Defending | KeyContext::KeeperRush
                            ) {
                                actions.set(ControlAction::SecondPress);
                            } else {
                                actions.set(ControlAction::Shoot);
                            }
                        }
                        // LB: cambiar de jugador sólo defendiendo; atacando es
                        // modificador de pase (bombeado, pared, centro).
                        pes::LB => {
                            if context != KeyContext::Attacking {
                                actions.set(ControlAction::Switch);
                            }
                        }
                        // Stick derecho: regate atacando, cambio manual
                        // defendiendo.
                        pes::RS_UP | pes::RS_DOWN | pes::RS_LEFT | pes::RS_RIGHT => {
                            match context {
                                KeyContext::Attacking => actions.set(ControlAction::Skill),
                                KeyContext::Defending | KeyContext::KeeperRush => {
                                    actions.set(ControlAction::Switch)
                                }
                                KeyContext::Keeper => {}
                            }
                        }
                        _ => {}
                    }
                    if context == KeyContext::KeeperRush && key == pes::BUTTON_Y {
                        actions.set(ControlAction::KeeperRush);
                    }
                }
            },
            ControlProfile::Pes2 => match context {
                KeyContext::Keeper => match key {
                    pes2::BUTTON_A => {
                        actions.set(ControlAction::KeeperThrowShort);
                        actions.set(ControlAction::Pass);
                    }
                    pes2::BUTTON_Y => {
                        actions.set(ControlAction::KeeperThrowThrough);
                        actions.set(ControlAction::Through);
                    }
                    pes2::BUTTON_X => actions.set(ControlAction::KeeperPunt),
                    pes2::RB => actions.set(ControlAction::KeeperRoll),
                    _ => {}
                },
                _ => {
                    let defending =
                        matches!(context, KeyContext::Defending | KeyContext::KeeperRush);
                    match key {
                        // A (cruz): remate con carga; defendiendo pide presión
                        // al segundo jugador.
                        pes2::BUTTON_A => {
                            if matches!(
                                context,
                                KeyContext::Defending | KeyContext::KeeperRush
                            ) {
                                actions.set(ControlAction::SecondPress);
                            } else {
                                actions.set(ControlAction::Shoot);
                            }
                        }
                        // B (círculo): pase bombeado con pelota; sin pelota,
                        // barrida.
                        pes2::BUTTON_B => {
                            actions.set(ControlAction::PassLofted);
                            if defending {
                                actions.set(ControlAction::Tackle);
                            }
                        }
                        // Y (triángulo): pase al hueco.
                        pes2::BUTTON_Y => actions.set(ControlAction::Through),
                        // X (cuadrado): pase raso con pelota; defendiendo,
                        // presión y quite.
                        pes2::BUTTON_X => {
                            actions.set(ControlAction::Pass);
                            if defending {
                                actions.press = true;
                            }
                        }
                        // LB: cambiar de jugador sólo defendiendo; atacando es
                        // modificador de pase.
                        pes2::LB => {
                            if context != KeyContext::Attacking {
                                actions.set(ControlAction::Switch);
                            }
                        }
                        // Stick derecho: regate atacando, cambio manual
                        // defendiendo.
                        pes2::RS_UP | pes2::RS_DOWN | pes2::RS_LEFT | pes2::RS_RIGHT => {
                            match context {
                                KeyContext::Attacking => actions.set(ControlAction::Skill),
                                KeyContext::Defending | KeyContext::KeeperRush => {
                                    actions.set(ControlAction::Switch)
                                }
                                KeyContext::Keeper => {}
                            }
                        }
                        _ => {}
                    }
                    if context == KeyContext::KeeperRush && key == pes2::BUTTON_Y {
                        actions.set(ControlAction::KeeperRush);
                    }
                }
            },
        }
        actions
    }

    /// Acciones completas de una tecla, ya con las combinaciones de
    /// modificadores mantenidos (`held` incluye la propia tecla).
    pub fn key_combo_actions(
        self,
        key: Key,
        held: &HashSet<Key>,
        context: KeyContext,
    ) -> ActionSet {
        let mut actions = self.key_actions(key, context);
        if context == KeyContext::Keeper {
            return actions;
        }
        let has = |k: Key| held.contains(&k);
        // Stick derecho del teclado: dirección para la filigrana o el cambio
        // dirigido. En PES la acción base ya lo resuelve; en Clásico se suma acá.
        if let Some(dir) = right_stick_from_key(key) {
            actions.dir = dir;
            match context {
                KeyContext::Attacking => actions.set(ControlAction::Skill),
                KeyContext::Defending | KeyContext::KeeperRush => {
                    actions.set(ControlAction::Switch)
                }
                KeyContext::Keeper => {}
            }
        }
        match self {
            ControlProfile::Classic => {
                if key == Key::Space {
                    if has(Key::Q) {
                        actions.set(ControlAction::OneTwo);
                    }
                    if has(Key::Shift) {
                        actions.set(ControlAction::PassDriven);
                    }
                    if has(Key::Ctrl) {
                        actions.set(ControlAction::PassGround);
                    }
                    if has(Key::J) {
                        actions.set(ControlAction::Fake);
                    }
                }
                if key == Key::L {
                    if has(Key::Q) {
                        actions.through = false;
                        actions.set(ControlAction::PassLofted);
                    }
                    if has(Key::Ctrl) {
                        actions.through = false;
                        actions.set(ControlAction::CrossEarly);
                    }
                }
                if key == Key::J && has(Key::Space) {
                    actions.set(ControlAction::Fake);
                }
                if key == Key::K && has(Key::Q) {
                    actions.set(ControlAction::SecondPress);
                }
                if key == Key::Ctrl {
                    if self.key_move_held(held) {
                        actions.set(ControlAction::ClosedControl);
                    } else {
                        actions.set(ControlAction::Stop);
                    }
                }
                if self.is_move_key(key) && has(Key::Ctrl) {
                    actions.set(ControlAction::ClosedControl);
                }
                if has(Key::Ctrl) && matches!(key, Key::Space | Key::L | Key::J) {
                    actions.set(ControlAction::ManualAim);
                }
                if (key == Key::E && has(Key::Shift)) || (key == Key::Shift && has(Key::E)) {
                    actions.set(ControlAction::SuperCancel);
                }
            }
            ControlProfile::Pes => {
                if key == pes::BUTTON_A {
                    if has(pes::LB) {
                        actions.set(ControlAction::OneTwo);
                    }
                    if has(pes::RT) {
                        actions.set(ControlAction::PassDriven);
                    }
                    if has(pes::LT) {
                        actions.set(ControlAction::PassGround);
                    }
                    if has(pes::BUTTON_X) {
                        actions.set(ControlAction::Fake);
                    }
                }
                if key == pes::BUTTON_Y && has(pes::LB) {
                    actions.through = false;
                    actions.set(ControlAction::PassLofted);
                }
                if key == pes::BUTTON_B && has(pes::LB) {
                    actions.set(ControlAction::CrossEarly);
                }
                if key == pes::BUTTON_X && has(pes::BUTTON_A) {
                    actions.set(ControlAction::Fake);
                }
                if key == pes::RT {
                    if self.key_move_held(held) {
                        actions.set(ControlAction::ClosedControl);
                    } else {
                        actions.set(ControlAction::Stop);
                    }
                }
                if self.is_move_key(key) && has(pes::RT) {
                    actions.set(ControlAction::ClosedControl);
                }
                if has(pes::LT)
                    && matches!(
                        key,
                        pes::BUTTON_A | pes::BUTTON_B | pes::BUTTON_X | pes::BUTTON_Y
                    )
                {
                    actions.set(ControlAction::ManualAim);
                }
                if (key == pes::RB && has(pes::RT)) || (key == pes::RT && has(pes::RB)) {
                    actions.set(ControlAction::SuperCancel);
                }
            }
            ControlProfile::Pes2 => {
                if key == pes2::BUTTON_X {
                    if has(pes2::LB) {
                        actions.set(ControlAction::OneTwo);
                    }
                    if has(pes2::RT) {
                        actions.set(ControlAction::PassDriven);
                    }
                    if has(pes2::LT) {
                        actions.set(ControlAction::PassGround);
                    }
                    if has(pes2::BUTTON_A) {
                        actions.set(ControlAction::Fake);
                    }
                }
                if key == pes2::BUTTON_Y && has(pes2::LB) {
                    actions.through = false;
                    actions.set(ControlAction::PassLofted);
                }
                if key == pes2::BUTTON_B && has(pes2::LB) {
                    actions.set(ControlAction::CrossEarly);
                }
                if key == pes2::BUTTON_A && has(pes2::BUTTON_X) {
                    actions.set(ControlAction::Fake);
                }
                if key == pes2::RT {
                    if self.key_move_held(held) {
                        actions.set(ControlAction::ClosedControl);
                    } else {
                        actions.set(ControlAction::Stop);
                    }
                }
                if self.is_move_key(key) && has(pes2::RT) {
                    actions.set(ControlAction::ClosedControl);
                }
                if has(pes2::LT)
                    && matches!(
                        key,
                        pes2::BUTTON_A | pes2::BUTTON_B | pes2::BUTTON_X | pes2::BUTTON_Y
                    )
                {
                    actions.set(ControlAction::ManualAim);
                }
                if (key == pes2::RB && has(pes2::RT)) || (key == pes2::RT && has(pes2::RB)) {
                    actions.set(ControlAction::SuperCancel);
                }
            }
        }
        actions
    }

    /// Si alguna tecla apretada pide apuntado manual (LT / `Ctrl`).
    pub fn key_manual_aim(self, held: &HashSet<Key>) -> bool {
        match self {
            ControlProfile::Classic => held.contains(&Key::Ctrl),
            ControlProfile::Pes | ControlProfile::Pes2 => {
                held.contains(&pes::LT) || held.contains(&pes2::LT)
            }
        }
    }

    /// Tecla de pase del jugador 1 de teclado.
    pub fn key_pass(self) -> Key {
        match self {
            ControlProfile::Classic => Key::Space,
            ControlProfile::Pes => pes::BUTTON_A,
            ControlProfile::Pes2 => pes2::BUTTON_X,
        }
    }

    /// Tecla de remate del jugador 1 de teclado.
    pub fn key_shoot(self) -> Key {
        match self {
            ControlProfile::Classic => Key::J,
            ControlProfile::Pes => pes::BUTTON_X,
            ControlProfile::Pes2 => pes2::BUTTON_A,
        }
    }

    /// Etiqueta de la tecla de pase para el HUD.
    pub fn key_pass_label(self) -> &'static str {
        match self {
            ControlProfile::Classic => "Espacio",
            ControlProfile::Pes => "S",
            ControlProfile::Pes2 => "X",
        }
    }

    /// Etiqueta de la tecla de remate para el HUD.
    pub fn key_shoot_label(self) -> &'static str {
        match self {
            ControlProfile::Classic => "J",
            ControlProfile::Pes => "A",
            ControlProfile::Pes2 => "S",
        }
    }

    /// Etiqueta de la tecla de sprint para el HUD.
    pub fn key_sprint_label(self) -> &'static str {
        match self {
            ControlProfile::Classic => "Shift",
            ControlProfile::Pes => "E",
            ControlProfile::Pes2 => "E",
        }
    }

    /// Tecla de pase que cuenta para el doble toque (centro raso).
    pub fn key_double_tap_key(self) -> Key {
        match self {
            ControlProfile::Classic => Key::Space,
            // En PES teclado el pase principal es S (cruz/A) o X (cuadrado en
            // Tipo 2), así que el doble toque es esa tecla, no D (círculo/B).
            ControlProfile::Pes => pes::BUTTON_A,
            ControlProfile::Pes2 => pes2::BUTTON_X,
        }
    }

    /// Botón de gamepad que cuenta para el doble toque (centro raso).
    pub fn pad_double_tap_button(self) -> PadButton {
        match self {
            ControlProfile::Classic => self.pad_layout().pass,
            ControlProfile::Pes => PadButton::A,
            ControlProfile::Pes2 => PadButton::A,
        }
    }

    /// Variante que dispara el doble toque.
    pub fn double_tap_pass_kind(self) -> PassKind {
        PassKind::CrossLow
    }

    /// Si alguna tecla apretada carga el remate (se mantiene para cargar).
    pub fn key_shoot_held(self, pressed: &HashSet<Key>) -> bool {
        pressed.contains(&self.key_shoot())
    }

    /// Tipo de remate según los modificadores apretados en el teclado.
    ///
    /// Clásico: `Ctrl` bombeado, `Shift` raso. PES: `LB` (`Q`) vaselina, `RT`
    /// (`Shift`) tiro colocado; si se mantienen ambos gana la vaselina.
    pub fn key_shot_kind(self, pressed: &HashSet<Key>) -> ShotKind {
        match self {
            ControlProfile::Classic => {
                if pressed.contains(&Key::Ctrl) {
                    ShotKind::Chip
                } else if pressed.contains(&Key::Shift) {
                    ShotKind::Low
                } else {
                    ShotKind::Normal
                }
            }
            ControlProfile::Pes => {
                if pressed.contains(&pes::LB) {
                    ShotKind::Chip
                } else if pressed.contains(&pes::RT) {
                    ShotKind::Low
                } else {
                    ShotKind::Normal
                }
            }
            ControlProfile::Pes2 => {
                if pressed.contains(&pes2::LB) {
                    ShotKind::Chip
                } else if pressed.contains(&pes2::RT) {
                    ShotKind::Low
                } else {
                    ShotKind::Normal
                }
            }
        }
    }

    /// Botón del gamepad que dispara una acción base (`None` si es una
    /// combinación o la maneja el stick derecho).
    pub fn pad_binding(self, action: ControlAction) -> Option<PadButton> {
        let layout = self.pad_layout();
        match action {
            ControlAction::Pass => Some(layout.pass),
            ControlAction::Through => Some(layout.through),
            ControlAction::Shoot => Some(layout.shoot),
            ControlAction::Tackle => Some(layout.tackle),
            ControlAction::Switch => Some(layout.switch),
            _ => None,
        }
    }

    /// Mapa de botones del perfil con los overrides del usuario aplicados.
    ///
    /// Es el punto único de consulta: partido, previa y pausa leen de acá, así
    /// un remapeo se ve en todos lados sin pasarlo de mano en mano.
    pub fn pad_layout(self) -> PadLayout {
        crate::controls_config::active_layout(self)
    }

    /// Acciones disparadas por flancos de botones del gamepad (mapeo base).
    #[allow(dead_code)] // mapeo base documentado; el partido usa `pad_action_set`.
    pub fn pad_actions(self, now: PadState, previous: PadState) -> ActionSet {
        let mut actions = ActionSet::NONE;
        for action in ControlAction::ALL {
            if let Some(button) = self.pad_binding(action) {
                if now.is_down(button) && !previous.is_down(button) {
                    actions.set(action);
                }
            }
        }
        actions
    }

    /// Acciones completas del gamepad: base + combinaciones de modificadores.
    pub fn pad_action_set(
        self,
        now: PadState,
        previous: PadState,
        context: KeyContext,
    ) -> ActionSet {
        let mut actions = ActionSet::NONE;
        let pressed = |button: PadButton| now.is_down(button) && !previous.is_down(button);
        let held = |button: PadButton| now.is_down(button);
        // Roles configurables. Las referencias que no son uno de los ocho roles
        // (B auxiliar de PES, botón de soltar del arquero, RB del supercancel de
        // Clásico) quedan literales: remapearlas rompería combinaciones que
        // mezclan un modificador con dos botones a la vez.
        let layout = self.pad_layout();
        let pass = layout.pass;
        let shoot = layout.shoot;
        let through = layout.through;
        let tackle = layout.tackle;
        let switch = layout.switch;
        let sprint = layout.sprint;
        let left_modifier = layout.left_modifier;
        let right_modifier = layout.right_modifier;
        use PadButton as P;

        if context == KeyContext::Keeper {
            match self {
                ControlProfile::Classic => {
                    if pressed(pass) {
                        actions.set(ControlAction::KeeperThrowShort);
                        actions.set(ControlAction::Pass);
                    }
                    if pressed(through) {
                        actions.set(ControlAction::KeeperThrowThrough);
                        actions.set(ControlAction::Through);
                    }
                    if pressed(shoot) {
                        actions.set(ControlAction::KeeperPunt);
                    }
                    if pressed(P::RightShoulder) {
                        actions.set(ControlAction::KeeperRoll);
                    }
                }
                ControlProfile::Pes => {
                    if pressed(pass) {
                        actions.set(ControlAction::KeeperThrowShort);
                        actions.set(ControlAction::Pass);
                    }
                    if pressed(through) {
                        actions.set(ControlAction::KeeperThrowThrough);
                        actions.set(ControlAction::Through);
                    }
                    if pressed(shoot) {
                        actions.set(ControlAction::KeeperPunt);
                    }
                    if pressed(P::RightShoulder) {
                        actions.set(ControlAction::KeeperRoll);
                    }
                }
                ControlProfile::Pes2 => {
                    if pressed(pass) {
                        actions.set(ControlAction::KeeperThrowShort);
                        actions.set(ControlAction::Pass);
                    }
                    if pressed(through) {
                        actions.set(ControlAction::KeeperThrowThrough);
                        actions.set(ControlAction::Through);
                    }
                    if pressed(shoot) {
                        actions.set(ControlAction::KeeperPunt);
                    }
                    if pressed(P::RightShoulder) {
                        actions.set(ControlAction::KeeperRoll);
                    }
                }
            }
            return actions;
        }
        if context == KeyContext::KeeperRush && pressed(through) {
            actions.set(ControlAction::KeeperRush);
        }
        match self {
            ControlProfile::Classic => {
                if pressed(pass) {
                    actions.set(ControlAction::Pass);
                }
                if pressed(shoot) {
                    actions.set(ControlAction::Shoot);
                }
                if pressed(tackle) {
                    actions.set(ControlAction::Tackle);
                }
                if pressed(through) {
                    actions.set(ControlAction::Through);
                }
                if pressed(switch) {
                    actions.set(ControlAction::Switch);
                }
                if pressed(pass) {
                    if held(switch) {
                        actions.set(ControlAction::OneTwo);
                    }
                    if held(right_modifier) {
                        actions.set(ControlAction::PassDriven);
                    }
                    if held(left_modifier) {
                        actions.set(ControlAction::PassGround);
                        actions.set(ControlAction::ManualAim);
                    }
                }
                if pressed(through) && held(switch) {
                    actions.through = false;
                    actions.set(ControlAction::PassLofted);
                }
                if pressed(shoot) {
                    if held(switch) {
                        actions.set(ControlAction::CrossEarly);
                    }
                    if held(left_modifier) {
                        actions.set(ControlAction::Fake);
                    }
                }
                if pressed(tackle) && held(left_modifier) {
                    actions.set(ControlAction::SecondPress);
                }
                // En Clásico `LT` hace de `Ctrl`: freno o control cerrado.
                if pressed(left_modifier) {
                    if now.left_dir().is_zero() {
                        actions.set(ControlAction::Stop);
                    } else {
                        actions.set(ControlAction::ClosedControl);
                    }
                }
                // RB es literal en Clásico: el combo usa tres botones y el
                // modificador derecho es el único rol remapeable.
                if (pressed(P::RightShoulder) && held(right_modifier))
                    || (pressed(right_modifier) && held(P::RightShoulder))
                {
                    actions.set(ControlAction::SuperCancel);
                }
            }
            ControlProfile::Pes => {
                if pressed(pass) {
                    actions.set(ControlAction::Pass);
                    if matches!(context, KeyContext::Defending | KeyContext::KeeperRush) {
                        // Botón de pase sin balón = presión: quite de pie si el
                        // rival está al alcance, nunca barrida.
                        actions.press = true;
                    }
                }
                if pressed(P::B) {
                    actions.set(ControlAction::PassLofted);
                    if matches!(context, KeyContext::Defending | KeyContext::KeeperRush) {
                        actions.set(ControlAction::Tackle);
                    }
                }
                if pressed(through) {
                    actions.set(ControlAction::Through);
                }
                if pressed(tackle)
                    && matches!(context, KeyContext::Defending | KeyContext::KeeperRush)
                {
                    actions.set(ControlAction::SecondPress);
                }
                if pressed(shoot)
                    && !matches!(context, KeyContext::Defending | KeyContext::KeeperRush)
                {
                    actions.set(ControlAction::Shoot);
                }
                if pressed(switch)
                    && matches!(context, KeyContext::Defending | KeyContext::KeeperRush)
                {
                    actions.set(ControlAction::Switch);
                }
                if pressed(pass) {
                    if held(switch) {
                        actions.set(ControlAction::OneTwo);
                    }
                    if held(right_modifier) {
                        actions.set(ControlAction::PassDriven);
                    }
                    if held(left_modifier) {
                        actions.set(ControlAction::PassGround);
                    }
                }
                if pressed(through) && held(switch) {
                    actions.through = false;
                    actions.set(ControlAction::PassLofted);
                }
                if pressed(P::B) && held(switch) {
                    actions.set(ControlAction::CrossEarly);
                }
                if (pressed(shoot) && held(pass)) || (pressed(pass) && held(shoot)) {
                    actions.set(ControlAction::Fake);
                }
                if held(left_modifier)
                    && (pressed(pass) || pressed(P::B) || pressed(shoot) || pressed(through))
                {
                    actions.set(ControlAction::ManualAim);
                }
                if pressed(right_modifier) {
                    if now.left_dir().is_zero() {
                        actions.set(ControlAction::Stop);
                    } else {
                        actions.set(ControlAction::ClosedControl);
                    }
                }
                if (pressed(sprint) && held(right_modifier))
                    || (pressed(right_modifier) && held(sprint))
                {
                    actions.set(ControlAction::SuperCancel);
                }
            }
            ControlProfile::Pes2 => {
                if pressed(pass) {
                    actions.set(ControlAction::Pass);
                    if matches!(context, KeyContext::Defending | KeyContext::KeeperRush) {
                        actions.press = true;
                    }
                }
                if pressed(P::B) {
                    actions.set(ControlAction::PassLofted);
                    if matches!(context, KeyContext::Defending | KeyContext::KeeperRush) {
                        actions.set(ControlAction::Tackle);
                    }
                }
                if pressed(through) {
                    actions.set(ControlAction::Through);
                }
                if pressed(tackle)
                    && matches!(context, KeyContext::Defending | KeyContext::KeeperRush)
                {
                    actions.set(ControlAction::SecondPress);
                }
                if pressed(shoot)
                    && !matches!(context, KeyContext::Defending | KeyContext::KeeperRush)
                {
                    actions.set(ControlAction::Shoot);
                }
                if pressed(switch)
                    && matches!(context, KeyContext::Defending | KeyContext::KeeperRush)
                {
                    actions.set(ControlAction::Switch);
                }
                if pressed(pass) {
                    if held(switch) {
                        actions.set(ControlAction::OneTwo);
                    }
                    if held(right_modifier) {
                        actions.set(ControlAction::PassDriven);
                    }
                    if held(left_modifier) {
                        actions.set(ControlAction::PassGround);
                    }
                }
                if pressed(through) && held(switch) {
                    actions.through = false;
                    actions.set(ControlAction::PassLofted);
                }
                if pressed(P::B) && held(switch) {
                    actions.set(ControlAction::CrossEarly);
                }
                if (pressed(shoot) && held(pass)) || (pressed(pass) && held(shoot)) {
                    actions.set(ControlAction::Fake);
                }
                if held(left_modifier)
                    && (pressed(pass) || pressed(P::B) || pressed(shoot) || pressed(through))
                {
                    actions.set(ControlAction::ManualAim);
                }
                if pressed(right_modifier) {
                    if now.left_dir().is_zero() {
                        actions.set(ControlAction::Stop);
                    } else {
                        actions.set(ControlAction::ClosedControl);
                    }
                }
                if (pressed(sprint) && held(right_modifier))
                    || (pressed(right_modifier) && held(sprint))
                {
                    actions.set(ControlAction::SuperCancel);
                }
            }
        }
        actions
    }

    /// Acciones del stick derecho del gamepad: filigrana (ataque) o cambio
    /// dirigido (defensa). Sólo dispara cuando cambia la dirección.
    pub fn pad_stick_actions(
        self,
        now: PadState,
        previous: PadState,
        context: KeyContext,
    ) -> ActionSet {
        let mut actions = ActionSet::NONE;
        let dir = now.right_dir();
        if dir.is_zero() || dir == previous.right_dir() {
            return actions;
        }
        actions.dir = dir;
        match context {
            KeyContext::Attacking => actions.set(ControlAction::Skill),
            KeyContext::Defending | KeyContext::KeeperRush => actions.set(ControlAction::Switch),
            KeyContext::Keeper => {}
        }
        actions
    }

    /// Sprint del gamepad: `RT` en Clásico, `RB` en PES (R1).
    pub fn pad_sprint(self, state: PadState) -> bool {
        state.is_down(self.pad_layout().sprint)
    }

    /// Si el botón de remate está apretado (se mantiene para cargar).
    pub fn pad_shoot_held(self, state: PadState) -> bool {
        state.is_down(self.pad_layout().shoot)
    }

    /// Si el gamepad pide apuntado manual (`LT`).
    pub fn pad_manual_aim(self, state: PadState) -> bool {
        state.is_down(self.pad_layout().left_modifier)
    }

    /// Tipo de remate según los modificadores del gamepad.
    pub fn pad_shot_kind(self, state: PadState) -> ShotKind {
        match self {
            ControlProfile::Classic => ShotKind::Normal,
            ControlProfile::Pes => {
                if state.is_down(PadButton::B) {
                    ShotKind::Chip
                } else if state.is_down(self.pad_layout().left_modifier) {
                    ShotKind::Low
                } else {
                    ShotKind::Normal
                }
            }
            ControlProfile::Pes2 => {
                if state.is_down(PadButton::B) {
                    ShotKind::Chip
                } else if state.is_down(self.pad_layout().left_modifier) {
                    ShotKind::Low
                } else {
                    ShotKind::Normal
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Segundo bloque de teclado (numpad)
// ---------------------------------------------------------------------------

/// Tecla de sprint del bloque numérico.
pub const NUMPAD_SPRINT: Key = Key::Num4;
/// Tecla de remate (con carga) del bloque numérico.
pub const NUMPAD_SHOOT: Key = Key::Num1;
/// Tecla de pase del bloque numérico.
pub const NUMPAD_PASS: Key = Key::Num0;


/// Bloque de teclado al que pertenece una tecla de acción.
///
/// Las teclas del bloque numérico son del segundo teclado; el resto (acción,
/// modificadores y stick) son del primero. Las teclas de movimiento se reparten
/// aparte con [`ControlProfile::key_move_block`].
pub fn action_key_block(key: Key) -> KeyboardBlock {
    match key {
        Key::Num0
        | Key::Num1
        | Key::Num2
        | Key::Num3
        | Key::Num4
        | Key::Num5
        | Key::Num6
        | Key::Num7
        | Key::Num8
        | Key::Num9 => KeyboardBlock::Numpad,
        _ => KeyboardBlock::Main,
    }
}

/// Acciones del bloque numérico para una tecla, según el contexto.
///
/// Devuelve `None` si la tecla no pertenece al bloque. El sprint (`Num4`) se
/// lee aparte con [`NUMPAD_SPRINT`] porque no es una acción discreta.
pub fn numpad_actions(key: Key, context: KeyContext) -> Option<ActionSet> {
    let mut set = ActionSet::NONE;
    match key {
        Key::Num0 => match context {
            KeyContext::Keeper => {
                set.set(ControlAction::KeeperThrowShort);
                set.set(ControlAction::Pass);
            }
            _ => set.set(ControlAction::Pass),
        },
        Key::Num1 => match context {
            KeyContext::Keeper => set.set(ControlAction::KeeperPunt),
            _ => set.set(ControlAction::Shoot),
        },
        Key::Num2 => match context {
            KeyContext::Keeper => {
                set.set(ControlAction::KeeperThrowThrough);
                set.set(ControlAction::Through);
            }
            KeyContext::KeeperRush => set.set(ControlAction::KeeperRush),
            _ => set.set(ControlAction::Through),
        },
        Key::Num3 => set.set(ControlAction::Tackle),
        Key::Num5 => set.set(ControlAction::Switch),
        Key::Num6 => set.set(ControlAction::Skill),
        Key::Num7 => set.set(ControlAction::OneTwo),
        Key::Num8 => set.set(ControlAction::Fake),
        Key::Num9 => set.set(ControlAction::Stop),
        _ => return None,
    }
    Some(set)
}

/// Detector de doble toque para una tecla o botón.
///
/// `tap` se llama en cada pulsación nueva (no en las repeticiones de tecla) y
/// devuelve `true` si la anterior fue hace menos de [`DOUBLE_TAP_WINDOW`].
#[derive(Debug, Default, Clone, Copy)]
pub struct TapTracker {
    last: Option<f32>,
}

impl TapTracker {
    pub const WINDOW: f32 = DOUBLE_TAP_WINDOW;

    /// Registra un toque en el instante `now` y dice si es el segundo seguido.
    pub fn tap(&mut self, now: f32) -> bool {
        let double = self
            .last
            .map(|last| (now - last).abs() <= Self::WINDOW)
            .unwrap_or(false);
        // Un tercer toque encadenado no vuelve a contar como doble.
        self.last = if double { None } else { Some(now) };
        double
    }

    /// Olvida el toque anterior.
    #[allow(dead_code)] // se usa desde los tests.
    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[Key]) -> HashSet<Key> {
        list.iter().copied().collect()
    }

    fn no_keys() -> HashSet<Key> {
        HashSet::new()
    }

    fn pad_with(buttons: GamepadButtons) -> PadState {
        PadState {
            buttons,
            ..PadState::NEUTRAL
        }
    }

    fn pad_state(buttons: &[PadButton], left_stick: (f32, f32)) -> PadState {
        let mut state = PadState {
            left_stick,
            ..PadState::NEUTRAL
        };
        for button in buttons {
            match button {
                PadButton::A => state.buttons.a = true,
                PadButton::B => state.buttons.b = true,
                PadButton::X => state.buttons.x = true,
                PadButton::Y => state.buttons.y = true,
                PadButton::LeftShoulder => state.buttons.left_shoulder = true,
                PadButton::RightShoulder => state.buttons.right_shoulder = true,
                PadButton::LeftTrigger => state.left_trigger = 0.9,
                PadButton::RightTrigger => state.right_trigger = 0.9,
                PadButton::DpadUp => state.buttons.dpad_up = true,
                PadButton::DpadDown => state.buttons.dpad_down = true,
                PadButton::DpadLeft => state.buttons.dpad_left = true,
                PadButton::DpadRight => state.buttons.dpad_right = true,
                PadButton::LeftThumb => state.buttons.left_thumb = true,
                PadButton::RightThumb => state.buttons.right_thumb = true,
                PadButton::Start => state.buttons.start = true,
                PadButton::Back => state.buttons.back = true,
            }
        }
        state
    }

    /// Todos los `ActionSet` que producen las entradas de teclado del perfil.
    fn keyboard_sets(profile: ControlProfile) -> Vec<ActionSet> {
        let contexts = [
            KeyContext::Attacking,
            KeyContext::Defending,
            KeyContext::Keeper,
            KeyContext::KeeperRush,
        ];
        let all_keys = [
            Key::Space,
            Key::L,
            Key::J,
            Key::K,
            Key::I,
            Key::Tab,
            Key::Q,
            Key::E,
            Key::Shift,
            Key::Ctrl,
            Key::W,
            Key::A,
            Key::S,
            Key::D,
            Key::T,
            Key::G,
            Key::F,
            Key::H,
            Key::Up,
            Key::Down,
            Key::Left,
            Key::Right,
        ];
        let held_sets = [
            keys(&[]),
            keys(&[Key::Q]),
            keys(&[Key::Shift]),
            keys(&[Key::Ctrl]),
            keys(&[Key::E]),
            keys(&[Key::Q, Key::Shift]),
            keys(&[Key::Ctrl, Key::Shift]),
            keys(&[Key::J]),
            keys(&[Key::Space]),
            keys(&[Key::D]),
            keys(&[Key::S]),
            keys(&[Key::A]),
            keys(&[Key::W]),
            keys(&[Key::Up]),
            keys(&[Key::Shift, Key::Up]),
            keys(&[Key::Ctrl, Key::Up]),
            keys(&[Key::Q, Key::Up]),
        ];
        let mut out = Vec::new();
        for key in all_keys {
            for held in &held_sets {
                for context in contexts {
                    out.push(profile.key_combo_actions(key, held, context));
                }
            }
        }
        out
    }

    /// Todos los `ActionSet` que producen las entradas de gamepad del perfil.
    fn pad_sets(profile: ControlProfile) -> Vec<ActionSet> {
        let contexts = [
            KeyContext::Attacking,
            KeyContext::Defending,
            KeyContext::Keeper,
            KeyContext::KeeperRush,
        ];
        let targets = [
            PadButton::A,
            PadButton::B,
            PadButton::X,
            PadButton::Y,
            PadButton::LeftShoulder,
            PadButton::RightShoulder,
            PadButton::LeftTrigger,
            PadButton::RightTrigger,
        ];
        let modifier_sets: [&[PadButton]; 12] = [
            &[],
            &[PadButton::LeftShoulder],
            &[PadButton::RightTrigger],
            &[PadButton::LeftTrigger],
            &[PadButton::RightShoulder],
            &[PadButton::A],
            &[PadButton::B],
            &[PadButton::X],
            &[PadButton::Y],
            &[PadButton::LeftShoulder, PadButton::RightTrigger],
            &[PadButton::LeftShoulder, PadButton::LeftTrigger],
            &[PadButton::LeftTrigger, PadButton::RightTrigger],
        ];
        let mut out = Vec::new();
        for target in targets {
            for modifiers in modifier_sets {
                let mut now_set: Vec<PadButton> = modifiers.to_vec();
                if !now_set.contains(&target) {
                    now_set.push(target);
                }
                for left_stick in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
                    let now = pad_state(&now_set, left_stick);
                    let previous = pad_state(modifiers, left_stick);
                    for context in contexts {
                        out.push(profile.pad_action_set(now, previous, context));
                    }
                }
            }
        }
        // Stick derecho en las cuatro direcciones.
        for (x, y) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let now = PadState {
                right_stick: (x, y),
                ..PadState::NEUTRAL
            };
            for context in contexts {
                out.push(profile.pad_stick_actions(now, PadState::NEUTRAL, context));
            }
        }
        out
    }

    #[test]
    fn every_action_is_reachable_in_each_profile() {
        for profile in [ControlProfile::Classic, ControlProfile::Pes] {
            let mut seen: HashSet<ControlAction> = HashSet::new();
            for set in keyboard_sets(profile).into_iter().chain(pad_sets(profile)) {
                for action in ControlAction::ALL {
                    if set.contains(action) {
                        seen.insert(action);
                    }
                }
            }
            // El centro raso sale del doble toque, que se detecta aparte.
            let mut tap = TapTracker::default();
            assert!(!tap.tap(0.0));
            assert!(tap.tap(0.1));
            assert_eq!(profile.double_tap_pass_kind(), PassKind::CrossLow);
            seen.insert(ControlAction::CrossLow);
            for action in ControlAction::ALL {
                assert!(
                    seen.contains(&action),
                    "la acción {action:?} no tiene mapeo en el perfil {:?}",
                    profile
                );
            }
        }
    }

    #[test]
    fn classic_keyboard_keeps_the_original_mapping() {
        let profile = ControlProfile::Classic;
        for context in [
            KeyContext::Attacking,
            KeyContext::Defending,
            KeyContext::KeeperRush,
        ] {
            assert!(profile.key_actions(Key::Space, context).pass);
            assert!(profile.key_actions(Key::L, context).through);
            assert!(profile.key_actions(Key::J, context).shoot);
            assert!(!profile.key_actions(Key::J, context).tackle);
            assert!(profile.key_actions(Key::K, context).tackle);
            assert!(profile.key_actions(Key::I, context).skill);
            assert!(profile.key_actions(Key::Tab, context).switch);
            assert!(profile.key_actions(Key::Q, context).is_empty());
        }
    }

    #[test]
    fn pes_face_buttons_map_to_pes_type_1() {
        let profile = ControlProfile::Pes;
        // A (S): pase raso con pelota; defendiendo, presión (quite de pie).
        let pass = profile.key_actions(pes::BUTTON_A, KeyContext::Attacking);
        assert!(pass.pass);
        let press = profile.key_actions(pes::BUTTON_A, KeyContext::Defending);
        assert!(press.press && !press.tackle, "el botón de pase no barre");
        // B (D): pase bombeado con pelota; defendiendo, quite/barrida.
        let lofted = profile.key_actions(pes::BUTTON_B, KeyContext::Attacking);
        assert!(lofted.pass && lofted.pass_kind == rb_sim::PassKind::Lofted);
        let slide = profile.key_actions(pes::BUTTON_B, KeyContext::Defending);
        assert!(slide.tackle);
        // Y (W) pase al hueco; X (A) remate.
        assert!(
            profile
                .key_actions(pes::BUTTON_Y, KeyContext::Attacking)
                .through
        );
        assert!(
            profile
                .key_actions(pes::BUTTON_X, KeyContext::Attacking)
                .shoot
        );
        // X defendiendo pide presión del segundo jugador, no remata.
        let defending = profile.key_actions(pes::BUTTON_X, KeyContext::Defending);
        assert!(defending.second_press);
        assert!(!defending.shoot);
    }

    #[test]
    fn pes_pass_buttons_only_tackle_in_defending_context() {
        let profile = ControlProfile::Pes;
        for key in [pes::BUTTON_A, pes::BUTTON_B] {
            // Atacando (o con el propio pase en vuelo) el botón de pase no
            // dispara quite ni presión: no hay barrida.
            let attacking = profile.key_actions(key, KeyContext::Attacking);
            assert!(!attacking.tackle && !attacking.press);
        }
        // Defendiendo: A (pase) es presión sin barrida; B (bombeado) es el
        // quite/barrida. En KeeperRush igual.
        for context in [KeyContext::Defending, KeyContext::KeeperRush] {
            let press = profile.key_actions(pes::BUTTON_A, context);
            assert!(press.press && !press.tackle);
            let tackle = profile.key_actions(pes::BUTTON_B, context);
            assert!(tackle.tackle && !tackle.press);
        }
        // El pase raso y el bombeado siguen saliendo en ataque.
        let ground = profile.key_actions(pes::BUTTON_A, KeyContext::Attacking);
        assert!(ground.pass && !ground.tackle && !ground.press);
        let lofted = profile.key_actions(pes::BUTTON_B, KeyContext::Attacking);
        assert!(lofted.pass && lofted.pass_kind == rb_sim::PassKind::Lofted);
        assert!(!lofted.tackle);
    }

    #[test]
    fn pes_modifier_keys_do_not_fire_base_actions() {
        let profile = ControlProfile::Pes;
        // RB es sprint, LT y RT son modificadores: no son acciones base.
        for key in [pes::RB, pes::LT, pes::RT] {
            for context in [KeyContext::Attacking, KeyContext::Defending] {
                assert!(profile.key_actions(key, context).is_empty());
            }
        }
    }

    #[test]
    fn pes_left_bumper_switches_only_when_defending() {
        let profile = ControlProfile::Pes;
        assert!(
            profile
                .key_actions(pes::LB, KeyContext::Attacking)
                .is_empty()
        );
        assert!(
            profile
                .key_actions(pes::LB, KeyContext::Defending)
                .switch
        );
    }

    #[test]
    fn pes_right_stick_dribbles_or_switches_by_context() {
        let profile = ControlProfile::Pes;
        for key in [pes::RS_UP, pes::RS_DOWN, pes::RS_LEFT, pes::RS_RIGHT] {
            let attacking = profile.key_actions(key, KeyContext::Attacking);
            assert!(attacking.skill);
            assert!(!attacking.switch);
            let defending = profile.key_actions(key, KeyContext::Defending);
            assert!(defending.switch);
            assert!(!defending.skill);
        }
    }

    #[test]
    fn right_stick_keys_carry_a_direction() {
        let expected = [
            (pes::RS_UP, MoveAxes { x: 0, y: 1 }),
            (pes::RS_DOWN, MoveAxes { x: 0, y: -1 }),
            (pes::RS_LEFT, MoveAxes { x: -1, y: 0 }),
            (pes::RS_RIGHT, MoveAxes { x: 1, y: 0 }),
        ];
        for profile in [ControlProfile::Classic, ControlProfile::Pes] {
            for (key, dir) in expected {
                let attacking = profile.key_combo_actions(
                    key,
                    &keys(&[key]),
                    KeyContext::Attacking,
                );
                assert!(attacking.skill);
                assert_eq!(attacking.dir, dir, "perfil {profile:?}");
                let defending = profile.key_combo_actions(
                    key,
                    &keys(&[key]),
                    KeyContext::Defending,
                );
                assert!(defending.switch);
                assert_eq!(defending.dir, dir);
            }
        }
    }

    #[test]
    fn pes_combos_map_to_pes_2018_actions() {
        let profile = ControlProfile::Pes;
        let attacking = KeyContext::Attacking;
        // Pared: Q+S.
        let one_two = profile.key_combo_actions(
            pes::BUTTON_A,
            &keys(&[pes::BUTTON_A, pes::LB]),
            attacking,
        );
        assert!(one_two.contains(ControlAction::OneTwo));
        // Pase bombeado: Q+W.
        let lofted = profile.key_combo_actions(
            pes::BUTTON_Y,
            &keys(&[pes::BUTTON_Y, pes::LB]),
            attacking,
        );
        assert!(lofted.contains(ControlAction::PassLofted));
        assert!(!lofted.through);
        // Centro anticipado: Q+D (botón B).
        let early = profile.key_combo_actions(
            pes::BUTTON_B,
            &keys(&[pes::BUTTON_B, pes::LB]),
            attacking,
        );
        assert!(early.contains(ControlAction::CrossEarly));
        // Pase conducido: Shift+S.
        let driven = profile.key_combo_actions(
            pes::BUTTON_A,
            &keys(&[pes::BUTTON_A, pes::RT]),
            attacking,
        );
        assert!(driven.contains(ControlAction::PassDriven));
        // Pase raso + apuntado manual: Ctrl+S.
        let ground = profile.key_combo_actions(
            pes::BUTTON_A,
            &keys(&[pes::BUTTON_A, pes::LT]),
            attacking,
        );
        assert!(ground.contains(ControlAction::PassGround));
        assert!(ground.manual_aim);
        // Supercancelación: E+Shift.
        let cancel = profile.key_combo_actions(
            pes::RB,
            &keys(&[pes::RB, pes::RT]),
            attacking,
        );
        assert!(cancel.contains(ControlAction::SuperCancel));
        // Freno: Shift solo. Control cerrado: Shift + flecha.
        assert!(
            profile
                .key_combo_actions(pes::RT, &keys(&[pes::RT]), attacking)
                .contains(ControlAction::Stop)
        );
        assert!(
            profile
                .key_combo_actions(
                    pes::RT,
                    &keys(&[pes::RT, Key::Up]),
                    attacking
                )
                .contains(ControlAction::ClosedControl)
        );
        // Amague: D+S o S+D.
        assert!(
            profile
                .key_combo_actions(
                    pes::BUTTON_X,
                    &keys(&[pes::BUTTON_X, pes::BUTTON_A]),
                    attacking
                )
                .contains(ControlAction::Fake)
        );
    }

    #[test]
    fn pes_layout_matches_pes_2018_type_1() {
        use rb_sim::PassKind;
        // Teclado por defecto de PES 2018 en PC (Tipo 1): W hueco, S pase,
        // A remate, D pase bombeado. Q cambiar, E sprint.
        assert_eq!(pes::BUTTON_A, Key::S);
        assert_eq!(pes::BUTTON_B, Key::D);
        assert_eq!(pes::BUTTON_X, Key::A);
        assert_eq!(pes::BUTTON_Y, Key::W);
        assert_eq!(pes::LB, Key::Q);
        assert_eq!(pes::RB, Key::E);

        let profile = ControlProfile::Pes;
        let attacking = KeyContext::Attacking;
        // S: pase raso contextual.
        let pass = profile.key_actions(Key::S, attacking);
        assert!(pass.pass);
        assert_eq!(pass.pass_kind, PassKind::Auto);
        // D: pase bombeado (botón B / círculo).
        let lofted = profile.key_actions(Key::D, attacking);
        assert!(lofted.pass);
        assert_eq!(lofted.pass_kind, PassKind::Lofted);
        // A: remate.
        assert!(profile.key_actions(Key::A, attacking).shoot);
        // W: pase al hueco.
        assert!(profile.key_actions(Key::W, attacking).through);
        // La etiqueta del HUD coincide con la tecla de remate.
        assert_eq!(profile.key_shoot_label(), "A");
        assert_eq!(profile.key_pass_label(), "S");

        // Gamepad: A pase raso, B pase bombeado, X remate, Y hueco.
        let press = |button: PadButton| {
            let now = pad_state(&[button], (0.0, 0.0));
            profile.pad_action_set(now, PadState::NEUTRAL, attacking)
        };
        let pad_pass = press(PadButton::A);
        assert!(pad_pass.pass);
        assert_eq!(pad_pass.pass_kind, PassKind::Auto);
        let pad_lofted = press(PadButton::B);
        assert!(pad_lofted.pass);
        assert_eq!(pad_lofted.pass_kind, PassKind::Lofted);
        assert!(press(PadButton::X).shoot);
        assert!(press(PadButton::Y).through);
    }

    #[test]
    fn classic_combos_map_to_the_same_action_family() {
        let profile = ControlProfile::Classic;
        let attacking = KeyContext::Attacking;
        let one_two = profile.key_combo_actions(
            Key::Space,
            &keys(&[Key::Space, Key::Q]),
            attacking,
        );
        assert!(one_two.contains(ControlAction::OneTwo));
        let lofted =
            profile.key_combo_actions(Key::L, &keys(&[Key::L, Key::Q]), attacking);
        assert!(lofted.contains(ControlAction::PassLofted));
        assert!(!lofted.through);
        let early =
            profile.key_combo_actions(Key::L, &keys(&[Key::L, Key::Ctrl]), attacking);
        assert!(early.contains(ControlAction::CrossEarly));
        let driven =
            profile.key_combo_actions(Key::Space, &keys(&[Key::Space, Key::Shift]), attacking);
        assert!(driven.contains(ControlAction::PassDriven));
        let ground =
            profile.key_combo_actions(Key::Space, &keys(&[Key::Space, Key::Ctrl]), attacking);
        assert!(ground.contains(ControlAction::PassGround));
        assert!(ground.manual_aim);
        let second = profile.key_combo_actions(Key::K, &keys(&[Key::K, Key::Q]), attacking);
        assert!(second.contains(ControlAction::SecondPress));
        let cancel = profile.key_combo_actions(Key::E, &keys(&[Key::E, Key::Shift]), attacking);
        assert!(cancel.contains(ControlAction::SuperCancel));
        assert!(
            profile
                .key_combo_actions(Key::Ctrl, &keys(&[Key::Ctrl]), attacking)
                .contains(ControlAction::Stop)
        );
        assert!(
            profile
                .key_combo_actions(Key::Ctrl, &keys(&[Key::Ctrl, Key::Up]), attacking)
                .contains(ControlAction::ClosedControl)
        );
    }

    #[test]
    fn keeper_actions_map_per_profile() {
        // En Clásico el arquero usa Espacio/L/J/Shift.
        let classic = ControlProfile::Classic;
        assert_eq!(
            classic.key_actions(Key::Space, KeyContext::Keeper).keeper,
            Some(KeeperAction::ThrowShort)
        );
        assert_eq!(
            classic.key_actions(Key::L, KeyContext::Keeper).keeper,
            Some(KeeperAction::ThrowThrough)
        );
        assert_eq!(
            classic.key_actions(Key::J, KeyContext::Keeper).keeper,
            Some(KeeperAction::Punt)
        );
        assert_eq!(
            classic.key_actions(Key::Shift, KeyContext::Keeper).keeper,
            Some(KeeperAction::Roll)
        );
        assert_eq!(
            classic.key_actions(Key::L, KeyContext::KeeperRush).keeper,
            Some(KeeperAction::Rush)
        );
        // En PES el arquero usa S/W/D/E.
        let pes = ControlProfile::Pes;
        assert_eq!(
            pes.key_actions(pes::BUTTON_A, KeyContext::Keeper).keeper,
            Some(KeeperAction::ThrowShort)
        );
        assert_eq!(
            pes.key_actions(pes::BUTTON_Y, KeyContext::Keeper).keeper,
            Some(KeeperAction::ThrowThrough)
        );
        assert_eq!(
            pes.key_actions(pes::BUTTON_X, KeyContext::Keeper).keeper,
            Some(KeeperAction::Punt)
        );
        assert_eq!(
            pes.key_actions(pes::RB, KeyContext::Keeper).keeper,
            Some(KeeperAction::Roll)
        );
        assert_eq!(
            pes.key_actions(pes::BUTTON_Y, KeyContext::KeeperRush)
                .keeper,
            Some(KeeperAction::Rush)
        );
        // La tecla de pase del arquero deja además armado el pase común: si el
        // arquero tiene la pelota a los pies (no puede usar las manos), la
        // misma tecla juega con el pie en vez de no hacer nada.
        let keeper_pass = classic.key_actions(Key::Space, KeyContext::Keeper);
        assert!(keeper_pass.pass, "la tecla de pase arma el pase con el pie");
        assert_eq!(keeper_pass.keeper, Some(KeeperAction::ThrowShort));
        let keeper_through = pes.key_actions(pes::BUTTON_Y, KeyContext::Keeper);
        assert!(
            keeper_through.through,
            "la tecla de hueco arma el pase filtrado con el pie"
        );
        assert_eq!(keeper_through.keeper, Some(KeeperAction::ThrowThrough));
        let numpad = numpad_actions(Key::Num0, KeyContext::Keeper).expect("acción de lateral");
        assert!(numpad.pass);
        assert_eq!(numpad.keeper, Some(KeeperAction::ThrowShort));
    }

    #[test]
    fn key_context_resolves_possession_and_keeper() {
        assert_eq!(
            KeyContext::from_match(true, false, false),
            KeyContext::Attacking
        );
        assert_eq!(
            KeyContext::from_match(false, false, false),
            KeyContext::Defending
        );
        assert_eq!(
            KeyContext::from_match(true, true, true),
            KeyContext::Keeper
        );
        assert_eq!(
            KeyContext::from_match(false, true, false),
            KeyContext::KeeperRush
        );
    }

    #[test]
    fn pes_keyboard_moves_with_arrows_and_sprints_with_rb() {
        let profile = ControlProfile::Pes;
        assert_eq!(
            profile.key_move(&keys(&[pes::MOVE_RIGHT]), 0, false),
            MoveAxes { x: 1, y: 0 }
        );
        assert_eq!(
            profile.key_move(&keys(&[pes::MOVE_UP, pes::MOVE_LEFT]), 0, false),
            MoveAxes { x: -1, y: 1 }
        );
        // WASD son botones, no movimiento.
        assert_eq!(
            profile.key_move(
                &keys(&[pes::BUTTON_Y, pes::BUTTON_B, pes::BUTTON_A, pes::BUTTON_X]),
                0,
                false
            ),
            MoveAxes::default()
        );
        // Sprint: RB (E); RT (Shift) no acelera.
        assert!(profile.key_sprint(&keys(&[pes::RB])));
        assert!(!profile.key_sprint(&keys(&[pes::RT])));
    }

    #[test]
    fn keyboard_move_splits_between_two_players() {
        let arrows = keys(&[Key::Right, Key::Up]);
        let wasd = keys(&[Key::D, Key::W]);
        // Clásico: P1 WASD; las flechas son de P1 sólo si no hay P2.
        assert_eq!(
            ControlProfile::Classic.key_move(&wasd, 0, true),
            MoveAxes { x: 1, y: 1 }
        );
        assert_eq!(
            ControlProfile::Classic.key_move(&arrows, 0, true),
            MoveAxes::default()
        );
        assert_eq!(
            ControlProfile::Classic.key_move(&arrows, 0, false),
            MoveAxes { x: 1, y: 1 }
        );
        assert_eq!(
            ControlProfile::Classic.key_move(&arrows, 1, true),
            MoveAxes { x: 1, y: 1 }
        );
        // PES: las flechas son de P1; con dos jugadores P2 usa IJKL.
        assert_eq!(
            ControlProfile::Pes.key_move(&arrows, 0, true),
            MoveAxes { x: 1, y: 1 }
        );
        assert_eq!(
            ControlProfile::Pes.key_move(&keys(&[Key::I, Key::L]), 1, true),
            MoveAxes { x: 1, y: 1 }
        );
    }

    #[test]
    fn classic_sprint_is_shift_and_pes_sprint_is_rb() {
        assert!(ControlProfile::Classic.key_sprint(&keys(&[Key::Shift])));
        assert!(!ControlProfile::Classic.key_sprint(&keys(&[pes::RB])));
        assert!(ControlProfile::Pes.key_sprint(&keys(&[pes::RB])));
        assert!(!ControlProfile::Pes.key_sprint(&keys(&[Key::Shift])));
    }

    #[test]
    fn shoot_hold_follows_the_profile_shot_key() {
        assert!(ControlProfile::Classic.key_shoot_held(&keys(&[Key::J])));
        assert!(ControlProfile::Pes.key_shoot_held(&keys(&[pes::BUTTON_X])));
        // J ya no remata en PES; S (A) no es remate en ningún perfil.
        assert!(!ControlProfile::Pes.key_shoot_held(&keys(&[Key::J])));
        assert!(!ControlProfile::Pes.key_shoot_held(&keys(&[pes::BUTTON_A])));
    }

    #[test]
    fn keyboard_shot_modifiers_differ_per_profile() {
        assert_eq!(
            ControlProfile::Classic.key_shot_kind(&keys(&[Key::Ctrl])),
            ShotKind::Chip
        );
        assert_eq!(
            ControlProfile::Classic.key_shot_kind(&keys(&[Key::Shift])),
            ShotKind::Low
        );
        assert_eq!(
            ControlProfile::Classic.key_shot_kind(&keys(&[Key::B])),
            ShotKind::Normal
        );
        // PES: LB (Q) vaselina, RT (Shift) tiro colocado.
        assert_eq!(
            ControlProfile::Pes.key_shot_kind(&keys(&[pes::LB])),
            ShotKind::Chip
        );
        assert_eq!(
            ControlProfile::Pes.key_shot_kind(&keys(&[pes::RT])),
            ShotKind::Low
        );
        assert_eq!(
            ControlProfile::Pes.key_shot_kind(&keys(&[Key::B, Key::V])),
            ShotKind::Normal
        );
        // Si se mantienen LB y RT, gana la vaselina.
        assert_eq!(
            ControlProfile::Pes.key_shot_kind(&keys(&[pes::LB, pes::RT])),
            ShotKind::Chip
        );
        assert_eq!(
            ControlProfile::Pes.key_shot_kind(&no_keys()),
            ShotKind::Normal
        );
    }

    #[test]
    fn manual_aim_modifiers_per_profile() {
        assert!(ControlProfile::Classic.key_manual_aim(&keys(&[Key::Ctrl])));
        assert!(!ControlProfile::Classic.key_manual_aim(&keys(&[Key::Shift])));
        assert!(ControlProfile::Pes.key_manual_aim(&keys(&[pes::LT])));
        assert!(!ControlProfile::Pes.key_manual_aim(&keys(&[pes::LB])));
    }

    #[test]
    fn pad_bindings_match_each_profile() {
        for profile in [ControlProfile::Classic, ControlProfile::Pes] {
            // Pase, filtrado y cambio se conservan en ambos perfiles.
            assert_eq!(profile.pad_binding(ControlAction::Pass), Some(PadButton::A));
            assert_eq!(
                profile.pad_binding(ControlAction::Through),
                Some(PadButton::Y)
            );
            assert_eq!(
                profile.pad_binding(ControlAction::Switch),
                Some(PadButton::LeftShoulder)
            );
            // La gambeta y las combinaciones las resuelve el stick/combos.
            assert_eq!(profile.pad_binding(ControlAction::Skill), None);
            assert_eq!(profile.pad_binding(ControlAction::OneTwo), None);
        }
        // Clásico: B remata, X quita.
        assert_eq!(
            ControlProfile::Classic.pad_binding(ControlAction::Shoot),
            Some(PadButton::B)
        );
        assert_eq!(
            ControlProfile::Classic.pad_binding(ControlAction::Tackle),
            Some(PadButton::X)
        );
        // PES: X remata y quita (cuadrado).
        assert_eq!(
            ControlProfile::Pes.pad_binding(ControlAction::Shoot),
            Some(PadButton::X)
        );
        assert_eq!(
            ControlProfile::Pes.pad_binding(ControlAction::Tackle),
            Some(PadButton::X)
        );
    }

    #[test]
    fn pad_actions_only_fire_on_button_edges() {
        let pressed = pad_with(GamepadButtons {
            a: true,
            ..GamepadButtons::NONE
        });
        let actions = ControlProfile::Pes.pad_actions(pressed, PadState::NEUTRAL);
        assert!(actions.pass);
        assert!(!actions.shoot);
        // Mantener el botón no repite la acción.
        assert!(ControlProfile::Pes.pad_actions(pressed, pressed).is_empty());

        // X dispara remate y quite a la vez en PES (contextual como PES).
        let shoot = pad_with(GamepadButtons {
            x: true,
            ..GamepadButtons::NONE
        });
        let actions = ControlProfile::Pes.pad_actions(shoot, PadState::NEUTRAL);
        assert!(actions.shoot && actions.tackle);

        // En Clásico X solo quita.
        let actions = ControlProfile::Classic.pad_actions(shoot, PadState::NEUTRAL);
        assert!(actions.tackle && !actions.shoot);
    }

    #[test]
    fn pad_combos_map_per_profile() {
        let pes = ControlProfile::Pes;
        let attacking = KeyContext::Attacking;
        // LB+A pared; LB+Y bombeado; LB+B anticipado.
        let now = pad_state(&[PadButton::A, PadButton::LeftShoulder], (0.0, 0.0));
        let previous = pad_state(&[PadButton::LeftShoulder], (0.0, 0.0));
        assert!(pes
            .pad_action_set(now, previous, attacking)
            .contains(ControlAction::OneTwo));
        let now = pad_state(&[PadButton::Y, PadButton::LeftShoulder], (0.0, 0.0));
        let previous = pad_state(&[PadButton::LeftShoulder], (0.0, 0.0));
        assert!(pes
            .pad_action_set(now, previous, attacking)
            .contains(ControlAction::PassLofted));
        let now = pad_state(&[PadButton::B, PadButton::LeftShoulder], (0.0, 0.0));
        let previous = pad_state(&[PadButton::LeftShoulder], (0.0, 0.0));
        assert!(pes
            .pad_action_set(now, previous, attacking)
            .contains(ControlAction::CrossEarly));
        // X defendiendo: segundo jugador.
        let now = pad_state(&[PadButton::X], (0.0, 0.0));
        assert!(pes
            .pad_action_set(now, PadState::NEUTRAL, KeyContext::Defending)
            .contains(ControlAction::SecondPress));
        // Stick derecho: filigrana atacando, cambio dirigido defendiendo.
        let stick = PadState {
            right_stick: (0.0, 1.0),
            ..PadState::NEUTRAL
        };
        assert!(pes
            .pad_stick_actions(stick, PadState::NEUTRAL, attacking)
            .contains(ControlAction::Skill));
        assert!(pes
            .pad_stick_actions(stick, PadState::NEUTRAL, KeyContext::Defending)
            .contains(ControlAction::Switch));
        // Sin movimiento del stick no repite.
        assert!(pes
            .pad_stick_actions(stick, stick, attacking)
            .is_empty());
    }

    #[test]
    fn pad_keeper_actions_map_per_profile() {
        let keeper = KeyContext::Keeper;
        for profile in [ControlProfile::Classic, ControlProfile::Pes] {
            let a = pad_state(&[PadButton::A], (0.0, 0.0));
            assert_eq!(
                profile.pad_action_set(a, PadState::NEUTRAL, keeper).keeper,
                Some(KeeperAction::ThrowShort)
            );
            let y = pad_state(&[PadButton::Y], (0.0, 0.0));
            assert_eq!(
                profile.pad_action_set(y, PadState::NEUTRAL, keeper).keeper,
                Some(KeeperAction::ThrowThrough)
            );
            let roll = pad_state(&[PadButton::RightShoulder], (0.0, 0.0));
            assert_eq!(
                profile.pad_action_set(roll, PadState::NEUTRAL, keeper).keeper,
                Some(KeeperAction::Roll)
            );
        }
        // Volea: PES con X, Clásico con B.
        let x = pad_state(&[PadButton::X], (0.0, 0.0));
        assert_eq!(
            ControlProfile::Pes
                .pad_action_set(x, PadState::NEUTRAL, keeper)
                .keeper,
            Some(KeeperAction::Punt)
        );
        let b = pad_state(&[PadButton::B], (0.0, 0.0));
        assert_eq!(
            ControlProfile::Classic
                .pad_action_set(b, PadState::NEUTRAL, keeper)
                .keeper,
            Some(KeeperAction::Punt)
        );
        // Salida: Y sin balón.
        let y = pad_state(&[PadButton::Y], (0.0, 0.0));
        assert_eq!(
            ControlProfile::Pes
                .pad_action_set(y, PadState::NEUTRAL, KeyContext::KeeperRush)
                .keeper,
            Some(KeeperAction::Rush)
        );
    }

    #[test]
    fn pad_sprint_uses_trigger_or_bumper_per_profile() {
        let trigger = PadState {
            right_trigger: 0.9,
            ..PadState::NEUTRAL
        };
        let bumper = pad_with(GamepadButtons {
            right_shoulder: true,
            ..GamepadButtons::NONE
        });
        assert!(ControlProfile::Classic.pad_sprint(trigger));
        assert!(!ControlProfile::Classic.pad_sprint(bumper));
        assert!(ControlProfile::Pes.pad_sprint(bumper));
        assert!(!ControlProfile::Pes.pad_sprint(trigger));
    }

    #[test]
    fn pad_shoot_hold_and_modifiers_follow_the_profile() {
        let b = pad_with(GamepadButtons {
            b: true,
            ..GamepadButtons::NONE
        });
        let x = pad_with(GamepadButtons {
            x: true,
            ..GamepadButtons::NONE
        });
        let low = PadState {
            left_trigger: 0.8,
            ..PadState::NEUTRAL
        };
        assert!(ControlProfile::Classic.pad_shoot_held(b));
        assert!(!ControlProfile::Classic.pad_shoot_held(x));
        assert!(ControlProfile::Pes.pad_shoot_held(x));
        assert!(!ControlProfile::Pes.pad_shoot_held(b));

        assert_eq!(ControlProfile::Classic.pad_shot_kind(b), ShotKind::Normal);
        assert_eq!(ControlProfile::Pes.pad_shot_kind(b), ShotKind::Chip);
        assert_eq!(ControlProfile::Pes.pad_shot_kind(low), ShotKind::Low);
        assert_eq!(
            ControlProfile::Pes.pad_shot_kind(PadState::NEUTRAL),
            ShotKind::Normal
        );
        assert!(ControlProfile::Pes.pad_manual_aim(low));
        assert!(!ControlProfile::Pes.pad_manual_aim(PadState::NEUTRAL));
    }

    #[test]
    fn double_tap_tracker_detects_a_second_tap_in_window() {
        let mut tap = TapTracker::default();
        assert!(!tap.tap(1.0));
        // Fuera de la ventana: no cuenta (y pasa a ser el toque anterior).
        assert!(!tap.tap(1.0 + TapTracker::WINDOW + 0.05));
        // Dos toques seguidos: cuenta.
        assert!(tap.tap(1.5));
        // Un tercer toque encadenado ya no cuenta como doble.
        assert!(!tap.tap(1.6));
        tap.reset();
        assert!(!tap.tap(3.0));
    }

    #[test]
    fn a_remapped_pad_button_reaches_the_game() {
        use crate::controls_config::{ControlsConfig, PadAction};
        let profile = ControlProfile::Pes;
        // Por defecto X remata...
        let x_pressed = pad_state(&[PadButton::X], (0.0, 0.0));
        assert!(profile
            .pad_action_set(x_pressed, PadState::NEUTRAL, KeyContext::Attacking)
            .shoot);
        // ...y con Tiro remapeado a A, A remata...
        let mut config = ControlsConfig::new();
        config.assign(PadAction::Shoot, PadButton::A);
        crate::controls_config::set_active(config);
        let a_pressed = pad_state(&[PadButton::A], (0.0, 0.0));
        let actions = profile.pad_action_set(a_pressed, PadState::NEUTRAL, KeyContext::Attacking);
        assert!(actions.shoot, "el botón remapeado llega al juego");
        // ...y X ya no remata (sigue siendo quite/segundo en defensa).
        let actions = profile.pad_action_set(x_pressed, PadState::NEUTRAL, KeyContext::Attacking);
        assert!(!actions.shoot, "el botón anterior ya no remata");
        // El sprint sigue el mismo layout.
        let mut config = ControlsConfig::new();
        config.assign(PadAction::Sprint, PadButton::A);
        crate::controls_config::set_active(config);
        assert!(profile.pad_sprint(a_pressed));
        assert!(!profile.pad_sprint(pad_state(&[PadButton::RightShoulder], (0.0, 0.0))));
        // Se restaura para no afectar a otros tests del mismo hilo.
        crate::controls_config::set_active(ControlsConfig::new());
    }

    #[test]
    fn stick_directions_use_a_deadzone() {
        assert_eq!(MoveAxes::from_stick(0.0, 0.0), MoveAxes::default());
        assert_eq!(
            MoveAxes::from_stick(0.9, -0.9),
            MoveAxes { x: 1, y: -1 }
        );
        // Justo por debajo de la zona muerta no hay dirección.
        assert_eq!(
            MoveAxes::from_stick(STICK_DEADZONE - 0.01, 0.0),
            MoveAxes::default()
        );
        let pad = PadState {
            left_stick: (0.0, 1.0),
            right_stick: (-1.0, 0.0),
            ..PadState::NEUTRAL
        };
        assert_eq!(pad.left_dir(), MoveAxes { x: 0, y: 1 });
        assert_eq!(pad.right_dir(), MoveAxes { x: -1, y: 0 });
    }

    #[test]
    fn action_set_merges_and_reports_actions() {
        let mut set = ActionSet::NONE;
        assert!(set.is_empty());
        set.set(ControlAction::PassLofted);
        assert!(set.pass);
        assert_eq!(set.pass_kind, PassKind::Lofted);
        assert!(set.contains(ControlAction::PassLofted));
        assert!(!set.contains(ControlAction::PassDriven));
        let mut other = ActionSet::NONE;
        other.set(ControlAction::Skill);
        other.dir = MoveAxes { x: 0, y: 1 };
        set.merge(other);
        assert!(set.skill);
        assert_eq!(set.dir, MoveAxes { x: 0, y: 1 });
        assert_eq!(set.pass_kind, PassKind::Lofted);
        // Un merge sin variante de pase no pisa la elegida.
        set.merge(ActionSet::NONE);
        assert_eq!(set.pass_kind, PassKind::Lofted);
    }

    #[test]
    fn help_lines_exist_for_each_profile() {
        // La ayuda tiene que cubrir las familias nuevas en ambos perfiles.
        let families = [
            "pared",
            "centro raso",
            "centro anticipado",
            "bombeado",
            "conducido",
            "amague",
            "control cerrado",
            "freno",
            "supercancel",
            "segundo jugador",
            "cambio dirigido",
            "apuntado manual",
            "Arquero",
        ];
        for profile in [ControlProfile::Classic, ControlProfile::Pes] {
            let lines = profile.help_lines();
            assert!(!lines.is_empty());
            assert!(lines.iter().all(|line| !line.is_empty()));
            let joined = lines.join(" ");
            for family in families {
                assert!(
                    joined.contains(family),
                    "la ayuda de {profile:?} no menciona {family:?}: {joined}"
                );
            }
        }
    }

    #[test]
    fn profile_cycles_and_has_distinct_labels() {
        // El perfil por defecto es el esquema PES Tipo 1; PES2 y Clásico siguen
        // en la rotación.
        assert_eq!(ControlProfile::default(), ControlProfile::Pes);
        assert_eq!(ControlProfile::Pes.next(), ControlProfile::Pes2);
        assert_eq!(ControlProfile::Pes2.next(), ControlProfile::Classic);
        assert_eq!(ControlProfile::Classic.next(), ControlProfile::Pes);
        assert_ne!(ControlProfile::Classic.label(), ControlProfile::Pes.label());
        assert_ne!(ControlProfile::Pes.label(), ControlProfile::Pes2.label());
        assert_ne!(ControlProfile::Classic.label(), ControlProfile::Pes2.label());
    }

    #[test]
    fn keyboard_blocks_use_their_own_move_keys() {
        // Clásico con dos teclados: bloque 1 WASD, bloque 2 flechas.
        let pressed = keys(&[Key::D, Key::Left, Key::Up]);
        assert_eq!(
            ControlProfile::Classic.key_move_block(&pressed, KeyboardBlock::Main, true),
            MoveAxes { x: 1, y: 0 }
        );
        assert_eq!(
            ControlProfile::Classic.key_move_block(&pressed, KeyboardBlock::Numpad, true),
            MoveAxes { x: -1, y: 1 }
        );
        // Un solo teclado: el bloque principal también acepta flechas (izquierda
        // anula la D y queda el eje vertical).
        assert_eq!(
            ControlProfile::Classic.key_move_block(&pressed, KeyboardBlock::Main, false),
            MoveAxes { x: 0, y: 1 }
        );
        // PES: bloque 1 flechas, bloque 2 IJKL.
        let pressed = keys(&[Key::Right, Key::I, Key::K]);
        assert_eq!(
            ControlProfile::Pes.key_move_block(&pressed, KeyboardBlock::Main, true),
            MoveAxes { x: 1, y: 0 }
        );
        assert_eq!(
            ControlProfile::Pes.key_move_block(&pressed, KeyboardBlock::Numpad, true),
            MoveAxes { x: 0, y: 0 }
        );
        let pressed = keys(&[Key::I, Key::J]);
        assert_eq!(
            ControlProfile::Pes.key_move_block(&pressed, KeyboardBlock::Numpad, true),
            MoveAxes { x: -1, y: 1 }
        );
    }

    #[test]
    fn numpad_block_owns_its_keys_and_actions() {
        for key in [
            Key::Num0,
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ] {
            assert_eq!(action_key_block(key), KeyboardBlock::Numpad, "{key:?}");
        }
        assert_eq!(action_key_block(Key::Space), KeyboardBlock::Main);
        assert_eq!(action_key_block(Key::J), KeyboardBlock::Main);

        let set = numpad_actions(Key::Num3, KeyContext::Defending).unwrap();
        assert!(set.tackle);
        let set = numpad_actions(Key::Num0, KeyContext::Attacking).unwrap();
        assert!(set.pass && set.pass_kind == PassKind::Auto);
        let set = numpad_actions(Key::Num2, KeyContext::Defending).unwrap();
        assert!(set.through);
        let set = numpad_actions(Key::Num8, KeyContext::Attacking).unwrap();
        assert!(set.fake);
        // Con el arquero el mismo bloque saca con la mano, al hueco o sale.
        let set = numpad_actions(Key::Num1, KeyContext::Keeper).unwrap();
        assert_eq!(set.keeper, Some(KeeperAction::Punt));
        let set = numpad_actions(Key::Num2, KeyContext::Keeper).unwrap();
        assert_eq!(set.keeper, Some(KeeperAction::ThrowThrough));
        let set = numpad_actions(Key::Num2, KeyContext::KeeperRush).unwrap();
        assert_eq!(set.keeper, Some(KeeperAction::Rush));
        // Teclas ajenas al bloque y lecturas aparte.
        assert!(numpad_actions(Key::Space, KeyContext::Attacking).is_none());
        assert_eq!(NUMPAD_SPRINT, Key::Num4);
        assert_eq!(NUMPAD_SHOOT, Key::Num1);
        assert_eq!(NUMPAD_PASS, Key::Num0);
    }
}
