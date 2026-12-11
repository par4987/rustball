//! Entrada del jugador humano dentro de un partido.

use rb_core::math::Vec2;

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

/// Estado de los controles en un instante.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerInput {
    /// Dirección de movimiento (-1..1 en cada eje).
    pub move_dir: Vec2,
    pub sprint: bool,
    /// Pase raso (se consume una vez).
    pub pass: bool,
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
    /// Cambiar de jugador controlado (se consume una vez).
    pub switch: bool,
    /// Toque de gambeta / explosión (se consume una vez).
    pub skill: bool,
}

impl Default for PlayerInput {
    fn default() -> Self {
        Self {
            move_dir: Vec2::ZERO,
            sprint: false,
            pass: false,
            through: false,
            shoot: false,
            shot_power: 0.6,
            shot_kind: ShotKind::Normal,
            tackle: false,
            switch: false,
            skill: false,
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
        self.through = false;
        self.shoot = false;
        self.tackle = false;
        self.switch = false;
        self.skill = false;
        self.shot_kind = ShotKind::Normal;
    }

    /// Combina la entrada nueva con las acciones pendientes.
    pub fn merge(&mut self, other: PlayerInput) {
        self.move_dir = other.move_dir;
        self.sprint = other.sprint;
        self.pass |= other.pass;
        self.through |= other.through;
        self.shoot |= other.shoot;
        self.tackle |= other.tackle;
        self.switch |= other.switch;
        self.skill |= other.skill;
        if other.shoot {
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
}
