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

/// Frecuencia interna de la física del balón (Hz).
///
/// El tick externo del partido sigue a 60 Hz: acá sólo se subdivide cada paso.
/// A 240 Hz un remate de 45 m/s avanza 0,19 m por sub-paso, menos que el
/// diámetro útil de un poste (balón + caño), así que no puede atravesarlo entre
/// dos integraciones. También reduce el error del arrastre, del efecto Magnus y
/// del rebote de pique a rodadura.
pub const PHYSICS_SUBSTEP_HZ: f32 = 240.0;
/// Tope de sub-pasos por tick: con un `dt` raro o acelerado no se dispara el
/// costo de la física.
pub const MAX_PHYSICS_SUBSTEPS: usize = 16;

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

    /// Avanza la física subdividiendo el paso externo a [`PHYSICS_SUBSTEP_HZ`].
    ///
    /// Con el tick de 60 Hz son cuatro sub-pasos de 1/240 s. El resultado es
    /// una integración más fina del mismo modelo: el tick externo no cambia,
    /// sólo la resolución interna.
    pub fn step_substepped(&mut self, dt: f32, physics: &PhysicsSettings) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let wanted = (dt * PHYSICS_SUBSTEP_HZ).ceil() as usize;
        let substeps = wanted.clamp(1, MAX_PHYSICS_SUBSTEPS);
        let h = dt / substeps as f32;
        for _ in 0..substeps {
            self.step(h, physics);
        }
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

    #[test]
    fn substepping_splits_a_sixtieth_into_four_steps() {
        // 1/60 s * 240 Hz = 4 sub-pasos exactos.
        let wanted = ((1.0 / 60.0) * PHYSICS_SUBSTEP_HZ).ceil() as usize;
        assert_eq!(wanted, 4);
        let physics = physics();
        let mut fine = MatchBall::new();
        fine.pos = Vec2::new(50.0, 34.0);
        fine.velocity = Vec2::new(30.0, 0.0);
        fine.spin = 12.0;
        fine.height = 1.5;
        fine.vertical_velocity = 3.0;
        let mut coarse = fine.clone();
        for _ in 0..30 {
            fine.step_substepped(1.0 / 60.0, &physics);
            coarse.step(1.0 / 60.0, &physics);
        }
        // Misma física, distinta resolución: los dos avanzan y no se disparan.
        assert!(fine.pos.x > 50.0 && coarse.pos.x > 50.0);
        assert!((fine.pos.x - coarse.pos.x).abs() < 1.5, "cerca, no idéntico");
        assert!(fine.pos.is_finite() && fine.velocity.is_finite());
    }

    #[test]
    fn a_substep_moves_less_than_the_post_diameter_at_max_shot_speed() {
        // Peor caso: remate de 45 m/s. El poste es un caño de 0.06 m más el
        // radio del balón (0.11 m): 0.34 m de diámetro útil.
        let dt = 1.0 / 60.0;
        let substeps = ((dt * PHYSICS_SUBSTEP_HZ).ceil() as usize).clamp(1, MAX_PHYSICS_SUBSTEPS);
        let per_substep = 45.0 * dt / substeps as f32;
        assert!(
            per_substep < 2.0 * (BALL_RADIUS + 0.06),
            "sub-paso {per_substep} m contra un poste de 0.34 m"
        );
        // Un solo paso de 60 Hz sí podría atravesarlo.
        assert!(45.0 * dt > 2.0 * (BALL_RADIUS + 0.06));
    }

    #[test]
    fn substepping_is_a_no_op_for_owned_balls_and_bad_dt() {
        let physics = physics();
        let mut ball = MatchBall::new();
        ball.owner = Some(PlayerRef { team: 0, player: 0 });
        ball.pos = Vec2::new(10.0, 10.0);
        ball.step_substepped(1.0 / 60.0, &physics);
        assert_eq!(ball.pos, Vec2::new(10.0, 10.0));
        let mut free = MatchBall::new();
        free.velocity = Vec2::new(6.0, 0.0);
        free.step_substepped(f32::NAN, &physics);
        assert_eq!(free.pos, Vec2::ZERO);
        free.step_substepped(-1.0, &physics);
        assert_eq!(free.pos, Vec2::ZERO);
    }

    #[test]
    fn substepping_conserves_the_physical_invariants() {
        let physics = physics();
        let mut ball = MatchBall::new();
        ball.pos = Vec2::new(50.0, 34.0);
        ball.velocity = Vec2::new(28.0, 6.0);
        ball.height = 2.0;
        ball.vertical_velocity = 4.0;
        // Energía mecánica (sin efecto, que es una fuerza no conservativa del
        // modelo discreto): rebotes y arrastre sólo la reducen.
        let energy = |b: &MatchBall| {
            0.5 * (b.velocity.length_sq() + b.vertical_velocity * b.vertical_velocity)
                + physics.gravity * b.height
        };
        let mut previous = energy(&ball);
        let mut max_height: f32 = ball.height;
        for _ in 0..600 {
            ball.step_substepped(1.0 / 60.0, &physics);
            max_height = max_height.max(ball.height);
            let now = energy(&ball);
            assert!(
                now <= previous + 1e-2,
                "la energía no puede crecer: {previous} -> {now}"
            );
            previous = now;
            assert!(ball.height >= 0.0, "no se hunde bajo el césped");
            assert!(ball.pos.is_finite() && ball.velocity.is_finite());
        }
        // La altura máxima es la del vuelo inicial (v²/2g ≈ 0.8 m sobre 2 m).
        assert!(max_height <= 3.5, "altura máxima razonable: {max_height}");
    }
}
