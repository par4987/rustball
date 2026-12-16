//! Física del balón.

use rb_core::math::Vec2;
use rb_data::PhysicsSettings;

/// Restitución del rebote contra el césped: un balón que cae pierde energía.
const BOUNCE_RESTITUTION: f32 = 0.56;
/// Velocidad vertical por debajo de la cual el balón deja de rebotar.
const BOUNCE_CUTOFF: f32 = 0.5;
/// Radio aproximado del balón en metros: se usa para la rotación visual y para
/// las reglas de "todo el balón" (salida por la línea y gol, Leyes 9 y 10: se
/// decide con el borde del balón, no con su centro).
pub const BALL_RADIUS: f32 = 0.11;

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
                if self.vertical_velocity < -BOUNCE_CUTOFF {
                    // Rebote: el césped absorbe energía y el efecto amortigua.
                    let restitution =
                        (BOUNCE_RESTITUTION - self.spin.abs() * 0.006).clamp(0.3, BOUNCE_RESTITUTION);
                    self.vertical_velocity = -self.vertical_velocity * restitution;
                    self.velocity = self.velocity * 0.9;
                    self.spin *= 0.75;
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

        // Efecto Magnus: aceleración perpendicular a la velocidad. En el aire
        // el efecto se nota mucho más que rodando por el pasto.
        if self.spin.abs() > 0.01 && self.velocity.length_sq() > 0.01 {
            let perpendicular = self.velocity.normalized_or(Vec2::X).perp();
            let magnus = if airborne { 0.35 } else { 0.2 };
            self.velocity += perpendicular * (self.spin * magnus * dt);
        }
        self.spin *= (1.0 - 1.2 * dt).clamp(0.0, 1.0);

        if self.velocity.length_sq() < 0.0004 {
            self.velocity = Vec2::ZERO;
        }

        self.pos += self.velocity * dt;
        // Rotación visual proporcional a la distancia recorrida.
        self.rotation = (self.rotation + self.velocity.length() * dt / BALL_RADIUS)
            % std::f32::consts::TAU;
    }

    /// Impulso vertical para que el balón alcance `apex` metros de altura.
    pub fn lift_for_apex(apex: f32, gravity: f32) -> f32 {
        (2.0 * gravity.max(0.1) * apex.max(0.0)).sqrt()
    }

    /// Tiempo de vuelo total (subida y bajada) de un impulso vertical.
    pub fn air_time(vertical_velocity: f32, gravity: f32) -> f32 {
        2.0 * vertical_velocity.max(0.0) / gravity.max(0.1)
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

    #[test]
    fn lifted_ball_rises_to_apex_and_comes_back() {
        let physics = physics();
        let apex = 3.0;
        let lift = MatchBall::lift_for_apex(apex, physics.gravity);
        let mut ball = MatchBall::new();
        ball.kick(Vec2::new(12.0, 0.0), lift, PlayerRef { team: 0, player: 0 });
        let expected = MatchBall::air_time(lift, physics.gravity);
        let mut max_height = 0f32;
        let mut airborne_time = 0f32;
        let mut landed = false;
        for _ in 0..600 {
            ball.step(1.0 / 60.0, &physics);
            max_height = max_height.max(ball.height);
            if !landed && ball.height > 0.01 {
                airborne_time += 1.0 / 60.0;
            } else if !landed && airborne_time > 0.0 {
                landed = true;
            }
        }
        assert!(
            (max_height - apex).abs() < 0.35,
            "el pico debería rondar {apex} m: {max_height}"
        );
        assert!(
            (airborne_time - expected).abs() < 0.25,
            "tiempo de vuelo {airborne_time} vs {expected}"
        );
        assert!(ball.height < 0.01, "debe volver al piso: {}", ball.height);
    }

    #[test]
    fn bounces_lose_energy() {
        let physics = physics();
        let mut ball = MatchBall::new();
        ball.height = 4.0;
        let mut peaks = Vec::new();
        let mut previous = ball.height;
        let mut rising = false;
        for _ in 0..600 {
            ball.step(1.0 / 60.0, &physics);
            if ball.height > previous {
                rising = true;
            } else if rising && ball.height < previous {
                peaks.push(previous);
                rising = false;
            }
            previous = ball.height;
        }
        assert!(!peaks.is_empty(), "debería haber al menos un rebote");
        assert!(
            peaks.windows(2).all(|pair| pair[1] < pair[0]),
            "cada rebote debe ser más bajo: {peaks:?}"
        );
    }

    #[test]
    fn spin_curves_more_in_the_air_than_on_the_ground() {
        let physics = physics();
        let mut ground = MatchBall::new();
        ground.velocity = Vec2::new(18.0, 0.0);
        ground.spin = 8.0;
        let mut air = MatchBall::new();
        air.height = 2.0;
        air.vertical_velocity = 2.0;
        air.velocity = Vec2::new(18.0, 0.0);
        air.spin = 8.0;
        for _ in 0..30 {
            ground.step(1.0 / 60.0, &physics);
            air.step(1.0 / 60.0, &physics);
        }
        assert!(
            air.pos.y.abs() > ground.pos.y.abs(),
            "en el aire curva más: aire {:?} piso {:?}",
            air.pos,
            ground.pos
        );
    }
}
