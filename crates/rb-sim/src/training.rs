//! Entrenamiento jugable: mini-sesiones con la misma física del partido.
//!
//! Cada ejercicio dura [`SESSION_SECONDS`] segundos reales y suma puntos por
//! acierto. El humano controla a un jugador (o al arquero, según el ejercicio).

use rb_core::math::Vec2;
use rb_core::rng::Rng;
use rb_data::{PhysicsSettings, PlayerId, TeamId, World};

use crate::ball::{MatchBall, PlayerRef};
use crate::geometry::{self, GoalSide};
use crate::input::PlayerInput;
use crate::player::{build_match_team, MatchPlayer};

pub const SESSION_SECONDS: f32 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainingDrill {
    Shooting,
    FreeKick,
    Passing,
    Dribbling,
    Sprint,
    Goalkeeping,
}

impl TrainingDrill {
    pub fn label(self) -> &'static str {
        match self {
            TrainingDrill::Shooting => "Remate",
            TrainingDrill::FreeKick => "Tiro libre",
            TrainingDrill::Passing => "Pases",
            TrainingDrill::Dribbling => "Gambeta",
            TrainingDrill::Sprint => "Velocidad",
            TrainingDrill::Goalkeeping => "Arquero",
        }
    }

    fn uses_goalkeeper(self) -> bool {
        !matches!(self, TrainingDrill::Passing | TrainingDrill::Dribbling | TrainingDrill::Sprint)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrainingGate {
    pub pos: Vec2,
    pub radius: f32,
    pub passed: bool,
}

#[derive(Debug, Clone)]
pub struct TrainingEngine {
    pub drill: TrainingDrill,
    pub player: MatchPlayer,
    pub goalkeeper: Option<MatchPlayer>,
    pub wall: Vec<MatchPlayer>,
    pub ball: MatchBall,
    pub gates: Vec<TrainingGate>,
    pub score: u32,
    pub combo: u32,
    pub best_combo: u32,
    pub attempts: u32,
    pub successes: u32,
    pub time_left: f32,
    pub finished: bool,
    pub message: Option<String>,
    pub goal_side: GoalSide,
    possession: bool,
    physics: PhysicsSettings,
    rng: Rng,
    reset_timer: f32,
    machine_timer: f32,
    dive_timer: f32,
}

impl TrainingEngine {
    pub fn new(
        world: &World,
        team: TeamId,
        drill: TrainingDrill,
        player: Option<PlayerId>,
        seed: u64,
    ) -> Self {
        let squad_team = build_match_team(world, team, 1.0, 0);
        let goalkeeper_data = squad_team
            .players
            .iter()
            .find(|p| p.is_goalkeeper())
            .cloned();

        let chosen = if drill == TrainingDrill::Goalkeeping {
            goalkeeper_data
                .clone()
                .unwrap_or_else(|| squad_team.players[0].clone())
        } else {
            player
                .and_then(|id| squad_team.players.iter().position(|p| p.player_id == id))
                .or_else(|| {
                    squad_team
                        .players
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| !p.is_goalkeeper())
                        .max_by_key(|(_, p)| p.overall())
                        .map(|(i, _)| i)
                })
                .map(|i| squad_team.players[i].clone())
                .unwrap_or_else(|| squad_team.players[0].clone())
        };

        let mut engine = Self {
            drill,
            player: chosen,
            goalkeeper: if drill.uses_goalkeeper() && drill != TrainingDrill::Goalkeeping {
                goalkeeper_data
            } else {
                None
            },
            wall: Vec::new(),
            ball: MatchBall::new(),
            gates: Vec::new(),
            score: 0,
            combo: 0,
            best_combo: 0,
            attempts: 0,
            successes: 0,
            time_left: SESSION_SECONDS,
            finished: false,
            message: Some(format!("Ejercicio: {}", drill.label())),
            goal_side: GoalSide::Right,
            possession: false,
            physics: world.physics,
            rng: Rng::new(seed),
            reset_timer: 0.0,
            machine_timer: 1.0,
            dive_timer: 0.0,
        };
        engine.player.on_pitch = true;
        engine.player.sent_off = false;
        engine.setup_positions();
        engine
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn possession(&self) -> bool {
        self.possession
    }

    pub fn summary(&self) -> Vec<String> {
        vec![
            format!("Ejercicio: {}", self.drill.label()),
            format!("Puntaje: {}", self.score),
            format!(
                "Aciertos: {} · intentos: {} · mejor combo: {}",
                self.successes, self.attempts, self.best_combo
            ),
        ]
    }

    fn setup_positions(&mut self) {
        self.possession = false;
        self.ball.owner = None;
        self.ball.velocity = Vec2::ZERO;
        self.ball.height = 0.0;
        self.ball.vertical_velocity = 0.0;
        self.gates.clear();
        self.wall.clear();
        self.reset_timer = 0.0;
        let goal = geometry::goal_center(self.goal_side);

        match self.drill {
            TrainingDrill::Shooting => {
                self.player.pos = Vec2::new(78.0, 34.0);
                self.ball.pos = self.player.pos + Vec2::new(0.6, 0.0);
                self.player.facing = Vec2::X;
            }
            TrainingDrill::FreeKick => {
                self.player.pos = Vec2::new(62.0, 28.0);
                self.ball.pos = self.player.pos + Vec2::new(0.6, 0.0);
                self.player.facing = (goal - self.player.pos).normalized_or(Vec2::X);
                let wall_center = self.ball.pos
                    + (goal - self.ball.pos).normalized_or(Vec2::X) * 9.15;
                for i in 0..3 {
                    let mut defender = self.player.clone();
                    defender.number = (i + 2) as u8;
                    defender.position = rb_data::Position::Cb;
                    defender.pos = wall_center
                        + Vec2::new(0.0, (i as f32 - 1.0) * 0.9);
                    defender.target = defender.pos;
                    defender.on_pitch = true;
                    self.wall.push(defender);
                }
            }
            TrainingDrill::Passing => {
                self.player.pos = Vec2::new(40.0, 34.0);
                self.ball.pos = self.player.pos + Vec2::new(0.6, 0.0);
                self.player.facing = Vec2::X;
                for _ in 0..5 {
                    self.gates.push(TrainingGate {
                        pos: Vec2::new(
                            self.rng.range_f32(52.0, 92.0),
                            self.rng.range_f32(10.0, 58.0),
                        ),
                        radius: 2.6,
                        passed: false,
                    });
                }
            }
            TrainingDrill::Dribbling | TrainingDrill::Sprint => {
                self.player.pos = Vec2::new(25.0, 34.0);
                self.ball.pos = self.player.pos + Vec2::new(0.5, 0.0);
                self.player.facing = Vec2::X;
                let gates = if self.drill == TrainingDrill::Sprint { 8 } else { 7 };
                for i in 0..gates {
                    self.gates.push(TrainingGate {
                        pos: Vec2::new(
                            34.0 + i as f32 * 8.0,
                            if i % 2 == 0 { 22.0 } else { 46.0 },
                        ),
                        radius: 2.4,
                        passed: false,
                    });
                }
            }
            TrainingDrill::Goalkeeping => {
                self.player.pos = Vec2::new(goal.x - 1.0, goal.y);
                self.player.facing = -Vec2::X;
                self.ball.pos = Vec2::new(60.0, goal.y);
                self.machine_timer = 1.0;
            }
        }
        if let Some(gk) = self.goalkeeper.as_mut() {
            gk.pos = Vec2::new(goal.x - 1.0, goal.y);
            gk.target = gk.pos;
            gk.vel = Vec2::ZERO;
        }
        self.player.target = self.player.pos;
        self.player.vel = Vec2::ZERO;
        for defender in self.wall.iter_mut() {
            defender.target = defender.pos;
            defender.vel = Vec2::ZERO;
        }
    }

    pub fn step(&mut self, dt: f32, input: PlayerInput) {
        if self.finished {
            return;
        }
        self.time_left = (self.time_left - dt).max(0.0);
        if self.time_left <= 0.0 {
            self.finished = true;
            self.message = Some("Fin del entrenamiento.".into());
            return;
        }

        match self.drill {
            TrainingDrill::Goalkeeping => self.step_goalkeeping(dt, input),
            _ => self.step_outfield(dt, input),
        }

        if self.reset_timer > 0.0 {
            self.reset_timer -= dt;
            if self.reset_timer <= 0.0 {
                self.setup_positions();
            }
        }
    }

    fn step_outfield(&mut self, dt: f32, input: PlayerInput) {
        self.player.sprint = input.sprint;
        self.player.target = if input.move_dir.length_sq() > 0.01 {
            geometry::clamp_to_pitch(
                self.player.pos + input.move_dir.normalized_or_zero() * 8.0,
            )
        } else {
            self.player.pos
        };
        move_player(&mut self.player, dt);

        if !self.possession
            && self.ball.height < 1.0
            && self.ball.speed() < 16.0
            && self.player.pos.distance(self.ball.pos) < self.player.control_radius() + 0.4
        {
            self.possession = true;
        }

        if self.possession {
            self.ball.pos = self.player.pos + self.player.facing * 0.5;
            self.ball.velocity = self.player.vel;
            self.ball.height = 0.0;
            self.ball.vertical_velocity = 0.0;
        } else {
            self.ball.step(dt, &self.physics);
        }

        if self.possession {
            if input.shoot {
                self.shoot_practice(input);
            } else if input.pass {
                self.pass_practice();
            }
        }

        if self.goalkeeper.is_some() {
            self.update_practice_goalkeeper(dt);
        }
        for defender in self.wall.iter_mut() {
            move_player(defender, dt);
        }
        self.check_outfield_progress();
    }

    fn shoot_practice(&mut self, input: PlayerInput) {
        let goal = geometry::goal_center(self.goal_side);
        let finishing = self.player.attributes.finishing as f32;
        let spread = (1.0 - finishing / 99.0) * 3.5;
        let aim_y = (goal.y
            + input.move_dir.y.clamp(-1.0, 1.0) * 3.2
            + self.rng.range_f32(-spread, spread))
            .clamp(goal.y - 7.0, goal.y + 7.0);
        let target = Vec2::new(goal.x, aim_y);
        let distance = self.player.pos.distance(target);
        let power = 16.0 + input.shot_power.clamp(0.2, 1.0) * 16.0;
        let lift = if distance > 16.0 { 1.0 } else { 0.25 };
        self.ball.kick(
            (target - self.player.pos).normalized_or(Vec2::X) * power,
            lift,
            PlayerRef {
                team: 0,
                player: 0,
            },
        );
        self.possession = false;
        self.attempts += 1;
    }

    fn pass_practice(&mut self) {
        let Some(gate) = self.gates.iter().find(|g| !g.passed).copied() else {
            return;
        };
        let distance = self.player.pos.distance(gate.pos);
        let power = (distance * 0.8).clamp(8.0, 22.0);
        self.ball.kick(
            (gate.pos - self.player.pos).normalized_or(Vec2::X) * power,
            0.4,
            PlayerRef {
                team: 0,
                player: 0,
            },
        );
        self.possession = false;
        self.attempts += 1;
    }

    fn update_practice_goalkeeper(&mut self, dt: f32) {
        let Some(mut gk) = self.goalkeeper.take() else {
            return;
        };
        let goal = geometry::goal_center(self.goal_side);
        gk.target = Vec2::new(
            goal.x - 0.8,
            self.ball.pos.y.clamp(goal.y - 3.4, goal.y + 3.4),
        );
        move_player(&mut gk, dt);
        if self.ball.speed() > 5.0
            && self.ball.height < 2.2
            && self.ball.pos.distance(gk.pos) < 1.9
        {
            let chance = (0.35 + gk.attributes.gk_reflexes as f32 / 240.0).clamp(0.2, 0.9);
            if self.rng.chance(chance) {
                let away = (self.ball.pos - goal).normalized_or(Vec2::X);
                self.ball.velocity = away * self.ball.speed() * 0.4
                    + Vec2::new(0.0, self.rng.range_f32(-5.0, 5.0));
                self.ball.height = 0.6;
                self.message = Some("¡Atajada!".into());
                self.successes += 1;
                self.score += 50;
                self.combo += 1;
                self.best_combo = self.best_combo.max(self.combo);
                self.reset_timer = 0.8;
            }
        }
        self.goalkeeper = Some(gk);
    }

    fn check_outfield_progress(&mut self) {
        match self.drill {
            TrainingDrill::Shooting | TrainingDrill::FreeKick => {
                let goal_line = self.goal_side.x();
                let crossed = if self.goal_side == GoalSide::Right {
                    self.ball.pos.x >= goal_line - 0.2
                } else {
                    self.ball.pos.x <= goal_line + 0.2
                };
                if crossed
                    && geometry::in_goal_mouth(self.ball.pos.y)
                    && self.ball.height <= geometry::GOAL_HEIGHT
                    && !self.possession
                {
                    let points = if self.drill == TrainingDrill::FreeKick {
                        150
                    } else {
                        100
                    };
                    self.score += points;
                    self.successes += 1;
                    self.combo += 1;
                    self.best_combo = self.best_combo.max(self.combo);
                    self.message = Some(format!("¡Gol! +{points}"));
                    self.reset_timer = 1.0;
                    return;
                }
                let out = self.ball.pos.y < 0.0
                    || self.ball.pos.y > geometry::PITCH_WIDTH
                    || self.ball.pos.x < 0.0
                    || self.ball.pos.x > geometry::PITCH_LENGTH;
                if out || (self.ball.speed() < 0.4 && !self.possession) {
                    self.combo = 0;
                    self.message = Some("Se fue la pelota.".into());
                    self.reset_timer = 0.8;
                }
            }
            TrainingDrill::Passing => {
                for gate in self.gates.iter_mut() {
                    if !gate.passed
                        && self.ball.speed() > 2.0
                        && self.ball.pos.distance(gate.pos) < gate.radius
                    {
                        gate.passed = true;
                        let points = 50 + self.combo * 10;
                        self.score += points;
                        self.successes += 1;
                        self.combo += 1;
                        self.best_combo = self.best_combo.max(self.combo);
                        self.message = Some(format!("Pase al blanco +{points}"));
                    }
                }
                if self.gates.iter().all(|g| g.passed) {
                    self.score += 100;
                    self.message = Some("¡Ronda completa! +100".into());
                    self.reset_timer = 0.8;
                } else if self.ball.speed() < 0.4 && !self.possession {
                    self.reset_timer = 0.6;
                }
            }
            TrainingDrill::Dribbling | TrainingDrill::Sprint => {
                if let Some(next) = self.gates.iter_mut().find(|g| !g.passed) {
                    if self.player.pos.distance(next.pos) < next.radius {
                        next.passed = true;
                        let points = 20 + self.combo * 5;
                        self.score += points;
                        self.successes += 1;
                        self.combo += 1;
                        self.best_combo = self.best_combo.max(self.combo);
                        self.message = Some(format!("Puerta {points}"));
                    }
                }
                if self.gates.iter().all(|g| g.passed) {
                    self.score += 100;
                    self.message = Some("¡Circuito completo! +100".into());
                    self.reset_timer = 0.8;
                }
            }
            _ => {}
        }
    }

    fn step_goalkeeping(&mut self, dt: f32, input: PlayerInput) {
        let goal = geometry::goal_center(self.goal_side);
        self.dive_timer = (self.dive_timer - dt).max(0.0);

        let lateral = input.move_dir.y.clamp(-1.0, 1.0);
        let speed = if self.dive_timer > 0.0 { 22.0 } else { 9.0 };
        self.player.pos.y = (self.player.pos.y + lateral * speed * dt)
            .clamp(goal.y - 4.0, goal.y + 4.0);
        self.player.pos.x = goal.x - 0.8;
        if input.shoot {
            self.dive_timer = 0.3;
        }

        self.machine_timer -= dt;
        if self.machine_timer <= 0.0 {
            self.machine_timer = self.rng.range_f32(1.6, 2.6);
            let from = Vec2::new(
                self.rng.range_f32(78.0, 92.0),
                self.rng.range_f32(14.0, 54.0),
            );
            let target_y = goal.y + self.rng.range_f32(-3.4, 3.4);
            let target = Vec2::new(goal.x, target_y);
            self.ball.pos = from;
            self.ball.height = 0.0;
            self.ball.vertical_velocity = 0.0;
            self.ball.velocity =
                (target - from).normalized_or(Vec2::X) * self.rng.range_f32(20.0, 28.0);
            self.attempts += 1;
        }
        self.ball.step(dt, &self.physics);

        if self.ball.pos.distance(self.player.pos) < 1.6
            && self.ball.speed() > 4.0
            && self.ball.height < 2.2
        {
            let chance = (0.4 + self.player.attributes.gk_reflexes as f32 / 220.0)
                * if self.dive_timer > 0.0 { 1.3 } else { 1.0 };
            if self.rng.chance(chance.clamp(0.2, 0.95)) {
                let away = (self.ball.pos - goal).normalized_or(Vec2::X);
                self.ball.velocity = away * 10.0
                    + Vec2::new(0.0, self.rng.range_f32(-6.0, 6.0));
                self.ball.height = 0.8;
                self.score += 80;
                self.successes += 1;
                self.combo += 1;
                self.best_combo = self.best_combo.max(self.combo);
                self.message = Some("¡Volada y atajada! +80".into());
                self.reset_timer = 0.8;
            }
        }

        let crossed = if self.goal_side == GoalSide::Right {
            self.ball.pos.x >= goal.x - 0.2
        } else {
            self.ball.pos.x <= goal.x + 0.2
        };
        if crossed && geometry::in_goal_mouth(self.ball.pos.y) {
            self.combo = 0;
            self.message = Some("Gol en contra.".into());
            self.reset_timer = 0.8;
        } else if self.ball.pos.y < 0.0
            || self.ball.pos.y > geometry::PITCH_WIDTH
            || self.ball.pos.x < 0.0
            || self.ball.pos.x > geometry::PITCH_LENGTH
        {
            self.reset_timer = 0.6;
        }
    }
}

/// Movimiento simple de un jugador hacia su objetivo.
fn move_player(player: &mut MatchPlayer, dt: f32) {
    let delta = player.target - player.pos;
    let distance = delta.length();
    let speed = player.effective_speed()
        * if player.sprint {
            crate::player::SPRINT_SPEED_FACTOR
        } else {
            1.0
        };
    let desired = if distance > 0.2 {
        delta.normalized_or_zero() * speed.min(distance * 5.0)
    } else {
        Vec2::ZERO
    };
    let dv = desired - player.vel;
    player.vel += dv.clamp_length(player.acceleration() * dt);
    player.pos = geometry::clamp_to_pitch(player.pos + player.vel * dt);
    if player.vel.length() > 0.15 {
        player.facing = player.vel.normalized_or(player.facing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn training(drill: TrainingDrill, seed: u64) -> TrainingEngine {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        TrainingEngine::new(&world, team, drill, None, seed)
    }

    #[test]
    fn drills_start_ready() {
        for drill in [
            TrainingDrill::Shooting,
            TrainingDrill::FreeKick,
            TrainingDrill::Passing,
            TrainingDrill::Dribbling,
            TrainingDrill::Sprint,
            TrainingDrill::Goalkeeping,
        ] {
            let engine = training(drill, 1);
            assert!(!engine.finished());
            assert!((engine.time_left - SESSION_SECONDS).abs() < 1e-3);
        }
    }

    #[test]
    fn shooting_goal_scores_points() {
        let mut engine = training(TrainingDrill::Shooting, 2);
        engine.goalkeeper = None;
        engine.possession = false;
        engine.ball.pos = Vec2::new(104.9, 34.0);
        engine.ball.velocity = Vec2::new(20.0, 0.0);
        engine.step(1.0 / 60.0, PlayerInput::default());
        assert!(engine.score >= 100, "score {}", engine.score);
        assert_eq!(engine.successes, 1);
    }

    #[test]
    fn passing_gate_scores() {
        let mut engine = training(TrainingDrill::Passing, 3);
        let gate = engine.gates[0];
        engine.ball.pos = gate.pos;
        engine.ball.velocity = Vec2::new(8.0, 0.0);
        engine.step(1.0 / 60.0, PlayerInput::default());
        assert!(engine.gates[0].passed);
        assert!(engine.score > 0);
    }

    #[test]
    fn dribbling_gate_scores() {
        let mut engine = training(TrainingDrill::Dribbling, 4);
        let gate = engine.gates[0];
        engine.player.pos = gate.pos;
        engine.step(1.0 / 60.0, PlayerInput::default());
        assert!(engine.gates[0].passed);
        assert!(engine.score > 0);
    }

    #[test]
    fn session_times_out() {
        let mut engine = training(TrainingDrill::Shooting, 5);
        for _ in 0..((SESSION_SECONDS as u32 + 5) * 60) {
            engine.step(1.0 / 60.0, PlayerInput::default());
        }
        assert!(engine.finished());
        assert_eq!(engine.time_left, 0.0);
    }

    #[test]
    fn deterministic_with_same_seed_and_inputs() {
        let mut a = training(TrainingDrill::Shooting, 42);
        let mut b = training(TrainingDrill::Shooting, 42);
        let input = PlayerInput {
            move_dir: Vec2::new(1.0, 0.0),
            sprint: true,
            ..Default::default()
        };
        for _ in 0..300 {
            a.step(1.0 / 60.0, input);
            b.step(1.0 / 60.0, input);
        }
        assert_eq!(a.score, b.score);
        assert!((a.ball.pos.x - b.ball.pos.x).abs() < 1e-4);
    }

    #[test]
    fn goalkeeping_shoots_and_tracks_time() {
        let mut engine = training(TrainingDrill::Goalkeeping, 6);
        let mut saw_moving_ball = false;
        for _ in 0..180 {
            engine.step(1.0 / 60.0, PlayerInput::default());
            if engine.ball.speed() > 1.0 {
                saw_moving_ball = true;
            }
        }
        assert!(saw_moving_ball, "la máquina de remates debería disparar");
        assert!(engine.time_left < SESSION_SECONDS);
    }
}
