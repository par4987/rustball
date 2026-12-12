//! Perfiles de control del partido: mapeo de teclado y gamepad.
//!
//! El perfil activo se cambia con `P` (teclado) o `Back` (gamepad, en pausa) y
//! se muestra en el HUD y en el menú de pausa. El perfil se aplica al jugador 1
//! de teclado y a los dos gamepads; el teclado del jugador 2 (bloque numérico)
//! conserva su mapeo fijo.
//!
//! # Perfil `Clásico` (el mapeo histórico)
//!
//! Teclado:
//! - WASD mover, `Shift` sprint, `Espacio` pase raso, `L` pase filtrado.
//! - `J` remate (mantener para cargar); `Shift+J` tiro raso, `Ctrl+J` tiro
//!   bombeado.
//! - `I` gambeta, `K` quitar, `Tab` cambiar de jugador.
//!
//! Gamepad (XInput):
//! - Stick izquierdo mover, `RT` sprint.
//! - `A` pase, `B` remate (mantener), `X` quitar, `Y` filtrado, `LB` cambiar.
//!
//! # Perfil `PES` (inspirado en PES 2017)
//!
//! Conserva pase, remate, sprint y cambio, y acerca gambeta, pase bombeado,
//! tiro raso y quite a los botones que usa PES:
//!
//! Teclado:
//! - WASD mover, `Shift` sprint, `Espacio` pase raso, `L` pase filtrado.
//! - `J` remate (mantener) **y** quitar: igual que el cuadrado de PES, que
//!   remata cuando tenés la pelota y barre cuando la tiene el rival.
//! - `B` tiro bombeado (mantener con `J`), `V` tiro raso (mantener con `J`).
//! - `Q` gambeta, `Tab` cambiar de jugador.
//!
//! Gamepad (XInput):
//! - Stick izquierdo mover, `RB` sprint (R1 en PES).
//! - `A` pase, `Y` pase filtrado, `X` remate (mantener) y quite.
//! - `B` tiro bombeado (mantener con `X`), `LT` tiro raso (mantener con `X`).
//! - `RT` gambeta (R2 en PES), `LB` cambiar de jugador.

use std::collections::HashSet;

use rb_render::{GamepadButtons, GamepadState, Key};
use rb_sim::ShotKind;

/// Umbral a partir del cual un gatillo cuenta como apretado.
pub const TRIGGER_THRESHOLD: f32 = 0.5;

/// Acción discreta del partido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlAction {
    Pass,
    Through,
    Shoot,
    Tackle,
    Switch,
    Skill,
}

impl ControlAction {
    /// Todas las acciones, para recorrer mapeos.
    pub const ALL: [ControlAction; 6] = [
        ControlAction::Pass,
        ControlAction::Through,
        ControlAction::Shoot,
        ControlAction::Tackle,
        ControlAction::Switch,
        ControlAction::Skill,
    ];
}

/// Conjunto de acciones disparadas por una tecla o un botón.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActionSet {
    pub pass: bool,
    pub through: bool,
    pub shoot: bool,
    pub tackle: bool,
    pub switch: bool,
    pub skill: bool,
}

impl ActionSet {
    /// Ninguna acción.
    pub const NONE: ActionSet = ActionSet {
        pass: false,
        through: false,
        shoot: false,
        tackle: false,
        switch: false,
        skill: false,
    };

    pub fn set(&mut self, action: ControlAction) {
        match action {
            ControlAction::Pass => self.pass = true,
            ControlAction::Through => self.through = true,
            ControlAction::Shoot => self.shoot = true,
            ControlAction::Tackle => self.tackle = true,
            ControlAction::Switch => self.switch = true,
            ControlAction::Skill => self.skill = true,
        }
    }

    pub fn contains(self, action: ControlAction) -> bool {
        match action {
            ControlAction::Pass => self.pass,
            ControlAction::Through => self.through,
            ControlAction::Shoot => self.shoot,
            ControlAction::Tackle => self.tackle,
            ControlAction::Switch => self.switch,
            ControlAction::Skill => self.skill,
        }
    }

    pub fn is_empty(self) -> bool {
        self == ActionSet::NONE
    }
}

/// Botón lógico del gamepad, incluidos los gatillos analógicos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadButton {
    A,
    B,
    X,
    Y,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
}

/// Estado del gamepad que consume el mapeo.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PadState {
    pub buttons: GamepadButtons,
    pub left_trigger: f32,
    pub right_trigger: f32,
}

impl PadState {
    /// Gamepad en reposo.
    pub const NEUTRAL: PadState = PadState {
        buttons: GamepadButtons::NONE,
        left_trigger: 0.0,
        right_trigger: 0.0,
    };

    pub fn from_gamepad(pad: &GamepadState) -> PadState {
        PadState {
            buttons: pad.buttons,
            left_trigger: pad.left_trigger,
            right_trigger: pad.right_trigger,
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
        }
    }
}

/// Perfil de control activo del partido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControlProfile {
    /// Mapeo histórico de Rustball.
    #[default]
    Classic,
    /// Mapeo inspirado en PES 2017.
    Pes,
}

impl ControlProfile {
    /// Nombre corto para mostrar en pantalla.
    pub fn label(self) -> &'static str {
        match self {
            ControlProfile::Classic => "Clásico",
            ControlProfile::Pes => "PES",
        }
    }

    /// Perfil siguiente en la rotación (Clásico → PES → Clásico).
    pub fn next(self) -> ControlProfile {
        match self {
            ControlProfile::Classic => ControlProfile::Pes,
            ControlProfile::Pes => ControlProfile::Classic,
        }
    }

    /// Acciones que dispara una tecla del jugador 1 en el partido.
    pub fn key_actions(self, key: Key) -> ActionSet {
        let mut actions = ActionSet::NONE;
        match self {
            ControlProfile::Classic => match key {
                Key::Space => actions.set(ControlAction::Pass),
                Key::L => actions.set(ControlAction::Through),
                Key::J => actions.set(ControlAction::Shoot),
                Key::K => actions.set(ControlAction::Tackle),
                Key::I => actions.set(ControlAction::Skill),
                Key::Tab => actions.set(ControlAction::Switch),
                _ => {}
            },
            ControlProfile::Pes => match key {
                Key::Space => actions.set(ControlAction::Pass),
                Key::L => actions.set(ControlAction::Through),
                // Cuadrado de PES: remate con pelota, barrida sin ella.
                Key::J => {
                    actions.set(ControlAction::Shoot);
                    actions.set(ControlAction::Tackle);
                }
                Key::Q => actions.set(ControlAction::Skill),
                Key::Tab => actions.set(ControlAction::Switch),
                _ => {}
            },
        }
        actions
    }

    /// Si alguna tecla apretada carga el remate (se mantiene para cargar).
    pub fn key_shoot_held(self, pressed: &HashSet<Key>) -> bool {
        pressed
            .iter()
            .any(|key| self.key_actions(*key).contains(ControlAction::Shoot))
    }

    /// Tipo de remate según los modificadores apretados en el teclado.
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
                if pressed.contains(&Key::B) {
                    ShotKind::Chip
                } else if pressed.contains(&Key::V) {
                    ShotKind::Low
                } else {
                    ShotKind::Normal
                }
            }
        }
    }

    /// Botón del gamepad que dispara una acción (`None` si el perfil no la usa).
    pub fn pad_binding(self, action: ControlAction) -> Option<PadButton> {
        match self {
            ControlProfile::Classic => match action {
                ControlAction::Pass => Some(PadButton::A),
                ControlAction::Through => Some(PadButton::Y),
                ControlAction::Shoot => Some(PadButton::B),
                ControlAction::Tackle => Some(PadButton::X),
                ControlAction::Switch => Some(PadButton::LeftShoulder),
                ControlAction::Skill => None,
            },
            ControlProfile::Pes => match action {
                ControlAction::Pass => Some(PadButton::A),
                ControlAction::Through => Some(PadButton::Y),
                ControlAction::Shoot => Some(PadButton::X),
                ControlAction::Tackle => Some(PadButton::X),
                ControlAction::Switch => Some(PadButton::LeftShoulder),
                ControlAction::Skill => Some(PadButton::RightTrigger),
            },
        }
    }

    /// Acciones disparadas por flancos de botones del gamepad.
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

    /// Sprint del gamepad: `RT` en Clásico, `RB` en PES (R1).
    pub fn pad_sprint(self, state: PadState) -> bool {
        match self {
            ControlProfile::Classic => state.is_down(PadButton::RightTrigger),
            ControlProfile::Pes => state.is_down(PadButton::RightShoulder),
        }
    }

    /// Si el botón de remate está apretado (se mantiene para cargar).
    pub fn pad_shoot_held(self, state: PadState) -> bool {
        self.pad_binding(ControlAction::Shoot)
            .map(|button| state.is_down(button))
            .unwrap_or(false)
    }

    /// Tipo de remate según los modificadores del gamepad.
    pub fn pad_shot_kind(self, state: PadState) -> ShotKind {
        match self {
            ControlProfile::Classic => ShotKind::Normal,
            ControlProfile::Pes => {
                if state.is_down(PadButton::B) {
                    ShotKind::Chip
                } else if state.is_down(PadButton::LeftTrigger) {
                    ShotKind::Low
                } else {
                    ShotKind::Normal
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[Key]) -> HashSet<Key> {
        list.iter().copied().collect()
    }

    fn pad_with(buttons: GamepadButtons) -> PadState {
        PadState {
            buttons,
            ..PadState::NEUTRAL
        }
    }

    #[test]
    fn classic_keyboard_keeps_the_original_mapping() {
        let profile = ControlProfile::Classic;
        assert!(profile.key_actions(Key::Space).pass);
        assert!(profile.key_actions(Key::L).through);
        assert!(profile.key_actions(Key::J).shoot);
        assert!(!profile.key_actions(Key::J).tackle);
        assert!(profile.key_actions(Key::K).tackle);
        assert!(profile.key_actions(Key::I).skill);
        assert!(profile.key_actions(Key::Tab).switch);
        assert!(profile.key_actions(Key::Q).is_empty());
    }

    #[test]
    fn pes_keyboard_shares_shoot_and_tackle_and_moves_skill() {
        let profile = ControlProfile::Pes;
        assert!(profile.key_actions(Key::Space).pass);
        assert!(profile.key_actions(Key::L).through);
        let shot = profile.key_actions(Key::J);
        assert!(shot.shoot && shot.tackle);
        assert!(profile.key_actions(Key::Q).skill);
        assert!(profile.key_actions(Key::Tab).switch);
        // Las teclas viejas de gambeta y quite quedan libres.
        assert!(profile.key_actions(Key::I).is_empty());
        assert!(profile.key_actions(Key::K).is_empty());
    }

    #[test]
    fn shoot_hold_follows_the_profile_shot_key() {
        assert!(ControlProfile::Classic.key_shoot_held(&keys(&[Key::J])));
        assert!(ControlProfile::Pes.key_shoot_held(&keys(&[Key::J])));
        assert!(!ControlProfile::Pes.key_shoot_held(&keys(&[Key::K])));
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
        assert_eq!(
            ControlProfile::Pes.key_shot_kind(&keys(&[Key::B])),
            ShotKind::Chip
        );
        assert_eq!(
            ControlProfile::Pes.key_shot_kind(&keys(&[Key::V])),
            ShotKind::Low
        );
        assert_eq!(
            ControlProfile::Pes.key_shot_kind(&keys(&[Key::Shift])),
            ShotKind::Normal
        );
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
        }
        // Clásico: B remata, X quita, sin botón de gambeta.
        assert_eq!(
            ControlProfile::Classic.pad_binding(ControlAction::Shoot),
            Some(PadButton::B)
        );
        assert_eq!(
            ControlProfile::Classic.pad_binding(ControlAction::Tackle),
            Some(PadButton::X)
        );
        assert_eq!(
            ControlProfile::Classic.pad_binding(ControlAction::Skill),
            None
        );
        // PES: X remata y quita (cuadrado), RT gambetea.
        assert_eq!(
            ControlProfile::Pes.pad_binding(ControlAction::Shoot),
            Some(PadButton::X)
        );
        assert_eq!(
            ControlProfile::Pes.pad_binding(ControlAction::Tackle),
            Some(PadButton::X)
        );
        assert_eq!(
            ControlProfile::Pes.pad_binding(ControlAction::Skill),
            Some(PadButton::RightTrigger)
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
    }

    #[test]
    fn profile_cycles_and_has_distinct_labels() {
        assert_eq!(ControlProfile::default(), ControlProfile::Classic);
        assert_eq!(ControlProfile::Classic.next(), ControlProfile::Pes);
        assert_eq!(ControlProfile::Pes.next(), ControlProfile::Classic);
        assert_ne!(ControlProfile::Classic.label(), ControlProfile::Pes.label());
    }
}
