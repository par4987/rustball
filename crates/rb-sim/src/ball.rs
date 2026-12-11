//! Física del balón.

use rb_core::math::Vec2;
use rb_data::PhysicsSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerRef {
    pub team: usize,
    pub player: usize,
}

#[derive(Debug, Clone)]
pub struct MatchBall {
    pub pos: Vec2,
    pub velocity: Vec2,
    pub height: f32,
    pub vertical_velocity: f32,
    /// Efecto lateral (rad/s aproximados): positiva curva hacia la izquierda
    /// del vector de velocidad.
    pub spin: f32,
    /// Rotación visual del balón en radianes (para el render).
    pub rotation: f32,
    pub owner: Option<PlayerRef>,
    pub last_touch: Option<PlayerRef>,
}

impl Default for MatchBall {
    fn default() -> Self {
        Self::new()
    }
}

impl MatchBall {
    pub fn new() -> Self {
        Self {
            pos: Vec2::ZERO,
            velocity: Vec2::ZERO,
            height: 0.0,
            vertical_velocity: 0.0,
            spin: 0.0,
            rotation: 0.0,
            owner: None,
            last_touch: None,
        }
    }

    pub fn speed(&self) -> f32 {
        self.velocity.length()
    }

    /// Patea el balón: deja de pertenecer a un jugador.
    pub fn kick(&mut self, velocity: Vec2, vertical_velocity: f32, by: PlayerRef) {
        self.kick_with_spin(velocity, vertical_velocity, 0.0, by);
    }

    /// Patea con efecto lateral.
    pub fn kick_with_spin(
        &mut self,
        velocity: Vec2,
        vertical_velocity: f32,
        spin: f32,
        by: PlayerRef,
    ) {
        self.owner = None;
        self.velocity = velocity;
        self.vertical_velocity = vertical_velocity.max(0.0);
        self.spin = spin.clamp(-24.0, 24.0);
        self.last_touch = Some(by);
    }

    /// Avanza la física un paso de `dt` segundos reales.
    pub fn step(&mut self, dt: f32, physics: &PhysicsSettings) {
        if self.owner.is_some() {
            return;
        }

        let airborne = self.height > 0.001 || self.vertical_velocity > 0.001;
        if airborne {
            self.vertical_velocity -= physics.gravity * dt;
            self.height += self.vertical_velocity * dt;
            if self.height <= 0.0 {
                self.height = 0.0;
                if self.vertical_velocity < -0.5 {
                    self.vertical_velocity = -self.vertical_velocity * 0.55;
                } else {
                    self.vertical_velocity = 0.0;
                }
            }
            let drag = (1.0 - physics.ball_air_drag * dt).clamp(0.0, 1.0);
            self.velocity = self.velocity * drag;
        } else {
            let friction = (1.0 - physics.ball_friction * dt).clamp(0.0, 1.0);
            self.velocity = self.velocity * friction;
        }

        // Efecto Magnus: aceleración perpendicular a la velocidad.
        if self.spin.abs() > 0.01 && self.velocity.length_sq() > 0.01 {
            let perpendicular = self.velocity.normalized_or(Vec2::X).perp();
            self.velocity += perpendicular * (self.spin * 0.35 * dt);
        }
        self.spin *= (1.0 - 1.2 * dt).clamp(0.0, 1.0);

        if self.velocity.length_sq() < 0.0004 {
            self.velocity = Vec2::ZERO;
        }

        self.pos += self.velocity * dt;
        // Rotación visual proporcional a la distancia recorrida (radio ~0.11 m).
        self.rotation = (self.rotation + self.velocity.length() * dt / 0.11)
            % std::f32::consts::TAU;
    }

    pub fn is_airborne(&self) -> bool {
        self.height > 0.05 || self.vertical_velocity > 0.05
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn physics() -> PhysicsSettings {
        PhysicsSettings::default()
    }

    #[test]
    fn airborne_ball_falls_and_bounces() {
        let mut ball = MatchBall::new();
        ball.pos = Vec2::new(50.0, 34.0);
        ball.height = 3.0;
        ball.vertical_velocity = 0.0;
        let mut bounces = 0;
        let mut last_height = ball.height;
        for _ in 0..600 {
            ball.step(1.0 / 60.0, &physics());
            if last_height > 0.01 && ball.height <= 0.001 {
                bounces += 1;
            }
            last_height = ball.height;
        }
        assert!(bounces >= 1, "debería haber rebotado");
        assert_eq!(ball.height, 0.0);
    }

    #[test]
    fn ground_ball_slows_down() {
        let mut ball = MatchBall::new();
        ball.velocity = Vec2::new(20.0, 0.0);
        let start_x = ball.pos.x;
        for _ in 0..180 {
            ball.step(1.0 / 60.0, &physics());
        }
        assert!(ball.pos.x > start_x);
        assert!(ball.speed() < 20.0);
    }

    #[test]
    fn kick_clears_owner_and_sets_last_touch() {
        let mut ball = MatchBall::new();
        let who = PlayerRef { team: 0, player: 3 };
        ball.owner = Some(who);
        ball.kick(Vec2::new(10.0, 0.0), 2.0, who);
        assert!(ball.owner.is_none());
        assert_eq!(ball.last_touch, Some(who));
        assert_eq!(ball.vertical_velocity, 2.0);
    }

    #[test]
    fn spin_curves_the_ball_and_decays() {
        let mut ball = MatchBall::new();
        ball.pos = Vec2::new(50.0, 34.0);
        ball.velocity = Vec2::new(20.0, 0.0);
        ball.spin = 10.0;
        for _ in 0..60 {
            ball.step(1.0 / 60.0, &physics());
        }
        assert!(ball.pos.y > 34.5, "debería curvar: {:?}", ball.pos);
        assert!(ball.spin.abs() < 10.0, "el efecto debe decaer");
    }

    #[test]
    fn kick_with_spin_sets_spin_and_clears_owner() {
        let mut ball = MatchBall::new();
        let who = PlayerRef { team: 0, player: 1 };
        ball.owner = Some(who);
        ball.kick_with_spin(Vec2::new(10.0, 0.0), 1.0, 40.0, who);
        assert!(ball.owner.is_none());
        assert_eq!(ball.spin, 24.0, "el spin se limita");
    }

    #[test]
    fn ball_rotates_when_moving() {
        let mut ball = MatchBall::new();
        ball.velocity = Vec2::new(10.0, 0.0);
        for _ in 0..60 {
            ball.step(1.0 / 60.0, &physics());
        }
        assert!(ball.rotation > 0.0);
    }

    #[test]
    fn owner_ball_does_not_move() {
        let mut ball = MatchBall::new();
        ball.owner = Some(PlayerRef { team: 0, player: 0 });
        ball.pos = Vec2::new(10.0, 10.0);
        ball.step(1.0 / 60.0, &physics());
        assert_eq!(ball.pos, Vec2::new(10.0, 10.0));
    }
}
