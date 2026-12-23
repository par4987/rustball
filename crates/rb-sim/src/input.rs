//! Entrada del jugador humano dentro de un partido.

use rb_core::math::Vec2;

use crate::setpiece::SetPieceAction;

/// Tipo de remate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShotKind {
    #[default]
    Normal,
    /// Remate bajo y potente.
    Low,
    /// Bombeado, por arriba del arquero.
    Chip,
}

/// Tipo de pase elegido con el modificador de control (stick derecho /
/// gatillo). `Auto` es el pase contextual de siempre.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PassKind {
    #[default]
    Auto,
    /// Pase raso al pie.
    Ground,
    /// Pase bombeado medido: cae donde está el compañero.
    Lofted,
    /// Pase conducido: raso y fuerte, para abrir la línea.
    Driven,
    /// Centro raso desde la banda.
    CrossLow,
    /// Centro anticipado: llega al espacio antes que el defensor.
    CrossEarly,
}

/// Acción del arquero cuando tiene el balón en las manos (o salida al campo
/// cuando no lo tiene).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeeperAction {
    /// Saque largo de volea.
    Punt,
    /// Saque raso con la mano al compañero cercano.
    ThrowShort,
    /// Saque al hueco: mano fuerte al espacio del que arranca.
    ThrowThrough,
    /// Suelta el balón al piso para seguir jugando con el pie.
    Roll,
    /// Salida del arquero a cortar el balón.
    Rush,
}

impl KeeperAction {
    /// Etiqueta corta para el HUD o la ayuda de controles.
    pub fn label(self) -> &'static str {
        match self {
            KeeperAction::Punt => "Saque largo de volea",
            KeeperAction::ThrowShort => "Saque corto con la mano",
            KeeperAction::ThrowThrough => "Saque al hueco con la mano",
            KeeperAction::Roll => "Soltar el balón al piso",
            KeeperAction::Rush => "Salir del arco",
        }
    }

    /// ¿Es un saque que se hace con el balón en las manos?
    pub fn is_distribution(self) -> bool {
        matches!(
            self,
            KeeperAction::Punt
                | KeeperAction::ThrowShort
                | KeeperAction::ThrowThrough
                | KeeperAction::Roll
        )
    }
}

/// Acción del arquero que el HUD puede ofrecer en este instante, con su
/// etiqueta y si está disponible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeeperActionOption {
    pub action: KeeperAction,
    pub label: &'static str,
    pub available: bool,
}

/// Estado de los controles en un instante.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerInput {
    /// Dirección de movimiento (-1..1 en cada eje).
    pub move_dir: Vec2,
    pub sprint: bool,
    /// Pase raso (se consume una vez).
    pub pass: bool,
    /// Potencia del pase, 0..1.
    ///
    /// La carga el frontend manteniendo apretado el botón de pase (modelo de
    /// PES: cuanto más se mantiene, más fuerte y largo sale).
    /// `0.0` es el pase automático, con la fuerza calibrada según la distancia
    /// al receptor; los pases de la IA y los tests usan ese valor.
    pub pass_power: f32,
    /// Pase en profundidad / filtrado (se consume una vez).
    pub through: bool,
    /// Remate (se consume una vez).
    pub shoot: bool,
    /// Potencia del remate, 0..1 (la carga el frontend).
    pub shot_power: f32,
    /// Tipo de remate.
    pub shot_kind: ShotKind,
    /// Quite / barrida (se consume una vez).
    pub tackle: bool,
    /// Presión al portador rival sin barrerse: sólo intenta el quite de pie
    /// si el rival está al alcance. En PES es el botón de pase sin balón.
    pub press: bool,
    /// Cambiar de jugador controlado (se consume una vez).
    pub switch: bool,
    /// Toque de gambeta / explosión (se consume una vez).
    pub skill: bool,
    /// Dirección del stick derecho para las filigranas (si es cero se usa la
    /// dirección de movimiento).
    pub skill_dir: Vec2,
    /// Pared (uno-dos): el compañero devuelve automáticamente.
    pub one_two: bool,
    /// Amague de tiro/pase: frena el gesto y permite cambiar de dirección.
    pub fake: bool,
    /// Supercancelación: corta la animación en curso.
    pub super_cancel: bool,
    /// Pide que otro compañero presione al rival.
    pub second_press: bool,
    /// Apuntado manual: el pase/tiro va en la dirección de movimiento.
    pub manual_aim: bool,
    /// Control cerrado / pisar la pelota.
    pub closed_control: bool,
    /// Freno en seco.
    pub stop: bool,
    /// Variante de pase elegida con el modificador.
    pub pass_kind: PassKind,
    /// Acción de arquero pedida (si corresponde).
    pub keeper_action: Option<KeeperAction>,
    /// Rota el ejecutor de la pelota parada al siguiente elegible.
    pub taker_next: bool,
    /// Rota el ejecutor de la pelota parada al anterior elegible.
    pub taker_prev: bool,
    /// Acción elegida en una pelota parada (remate al arco, centro o pase).
    /// Si es `None` valen los botones clásicos: `shoot` ejecuta la acción
    /// principal y `pass` el pase.
    pub set_piece_action: Option<SetPieceAction>,
}

impl Default for PlayerInput {
    fn default() -> Self {
        Self {
            move_dir: Vec2::ZERO,
            sprint: false,
            pass: false,
            pass_power: 0.0,
            through: false,
            shoot: false,
            shot_power: 0.6,
            shot_kind: ShotKind::Normal,
            tackle: false,
            press: false,
            switch: false,
            skill: false,
            skill_dir: Vec2::ZERO,
            one_two: false,
            fake: false,
            super_cancel: false,
            second_press: false,
            manual_aim: false,
            closed_control: false,
            stop: false,
            pass_kind: PassKind::Auto,
            keeper_action: None,
            taker_next: false,
            taker_prev: false,
            set_piece_action: None,
        }
    }
}

impl PlayerInput {
    pub fn moving(&self) -> bool {
        self.move_dir.length_sq() > 0.01
    }

    pub fn move_towards(direction: Vec2) -> Self {
        Self {
            move_dir: direction.normalized_or_zero(),
            ..Default::default()
        }
    }

    /// Limpia las acciones de un solo disparo, conservando movimiento/sprint.
    pub fn clear_actions(&mut self) {
        self.pass = false;
        self.pass_power = 0.0;
        self.through = false;
        self.shoot = false;
        self.tackle = false;
        self.press = false;
        self.switch = false;
        self.skill = false;
        self.skill_dir = Vec2::ZERO;
        self.one_two = false;
        self.fake = false;
        self.super_cancel = false;
        self.second_press = false;
        self.manual_aim = false;
        self.closed_control = false;
        self.stop = false;
        self.pass_kind = PassKind::Auto;
        self.keeper_action = None;
        self.shot_kind = ShotKind::Normal;
        self.taker_next = false;
        self.taker_prev = false;
        self.set_piece_action = None;
    }

    /// Combina la entrada nueva con las acciones pendientes.
    pub fn merge(&mut self, other: PlayerInput) {
        self.move_dir = other.move_dir;
        self.sprint = other.sprint;
        self.pass |= other.pass;
        if other.pass {
            self.pass_power = other.pass_power;
        }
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
        if other.skill_dir.length_sq() > 0.01 {
            self.skill_dir = other.skill_dir;
        }
        if other.pass_kind != PassKind::Auto {
            self.pass_kind = other.pass_kind;
        }
        if other.keeper_action.is_some() {
            self.keeper_action = other.keeper_action;
        }
        self.taker_next |= other.taker_next;
        self.taker_prev |= other.taker_prev;
        if other.set_piece_action.is_some() {
            self.set_piece_action = other.set_piece_action;
        }
        if other.shoot || other.keeper_action.is_some() || other.set_piece_action.is_some() {
            // El saque del arquero también se carga con potencia.
            self.shot_power = other.shot_power.clamp(0.0, 1.0);
            self.shot_kind = other.shot_kind;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_accumulate_and_clear() {
        let mut pending = PlayerInput::default();
        pending.merge(PlayerInput {
            pass: true,
            ..Default::default()
        });
        pending.merge(PlayerInput {
            shoot: true,
            shot_power: 0.9,
            move_dir: Vec2::new(1.0, 0.0),
            sprint: true,
            ..Default::default()
        });
        assert!(pending.pass && pending.shoot && pending.sprint);
        assert!((pending.shot_power - 0.9).abs() < 1e-5);
        assert!(pending.moving());
        pending.clear_actions();
        assert!(!pending.pass && !pending.shoot);
        assert!(pending.sprint);
        assert!(pending.moving());
    }

    #[test]
    fn move_towards_normalizes() {
        let input = PlayerInput::move_towards(Vec2::new(3.0, 4.0));
        assert!((input.move_dir.length() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn default_power_is_playable() {
        let input = PlayerInput::default();
        assert!(input.shot_power > 0.0 && input.shot_power <= 1.0);
        assert_eq!(input.shot_kind, ShotKind::Normal);
    }

    #[test]
    fn shot_kind_travels_with_the_action() {
        let mut pending = PlayerInput::default();
        pending.merge(PlayerInput {
            shoot: true,
            shot_kind: ShotKind::Chip,
            ..Default::default()
        });
        assert_eq!(pending.shot_kind, ShotKind::Chip);
        pending.clear_actions();
        assert_eq!(pending.shot_kind, ShotKind::Normal);
    }

    #[test]
    fn pes_modifiers_accumulate_and_clear() {
        let mut pending = PlayerInput::default();
        pending.merge(PlayerInput {
            one_two: true,
            skill_dir: Vec2::new(0.0, 1.0),
            pass_kind: PassKind::CrossEarly,
            ..Default::default()
        });
        pending.merge(PlayerInput {
            fake: true,
            super_cancel: true,
            second_press: true,
            manual_aim: true,
            closed_control: true,
            stop: true,
            keeper_action: Some(KeeperAction::Punt),
            taker_next: true,
            ..Default::default()
        });
        // Un merge sin modificadores no pisa los ya acumulados.
        pending.merge(PlayerInput::default());
        assert!(pending.one_two && pending.fake && pending.super_cancel);
        assert!(pending.second_press && pending.manual_aim);
        assert!(pending.closed_control && pending.stop);
        assert_eq!(pending.skill_dir, Vec2::new(0.0, 1.0));
        assert_eq!(pending.pass_kind, PassKind::CrossEarly);
        assert_eq!(pending.keeper_action, Some(KeeperAction::Punt));
        assert!(pending.taker_next && !pending.taker_prev);
        pending.clear_actions();
        assert!(!pending.one_two && !pending.fake && !pending.super_cancel);
        assert_eq!(pending.skill_dir, Vec2::ZERO);
        assert_eq!(pending.pass_kind, PassKind::Auto);
        assert_eq!(pending.keeper_action, None);
        assert!(!pending.taker_next && !pending.taker_prev);
    }
}
