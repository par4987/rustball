//! Entrenamiento jugable y academia con progresión.
//!
//! [`TrainingEngine`] es la sesión jugable: la misma física del partido, con
//! ejercicios que suman puntos por acierto. [`TrainingAcademy`] lo envuelve con
//! la API de academia ([`TrainingAcademy::start`], [`TrainingAcademy::step`],
//! [`TrainingAcademy::result`], [`TrainingAcademy::is_finished`],
//! [`TrainingAcademy::restart`]), semilla explícita (la misma semilla y las
//! mismas entradas dan el mismo desarrollo, sin depender del reloj) y progreso
//! por ejercicio/dificultad.

use std::collections::BTreeMap;

use rb_core::math::Vec2;
use rb_core::rng::Rng;
use rb_data::{PhysicsSettings, PlayerId, TeamId, World};

use crate::ball::{MatchBall, PlayerRef};
use crate::geometry::{self, GoalSide};
use crate::input::PlayerInput;
use crate::player::{build_match_team, MatchPlayer, MatchTeam};

/// Duración clásica de una sesión con temporizador.
pub const SESSION_SECONDS: f32 = 60.0;
/// Semilla por defecto: explícita y reproducible (nunca el reloj).
pub const DEFAULT_TRAINING_SEED: u64 = 0x5EED_2017;

/// Ejercicios de la academia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrainingDrill {
    Shooting,
    FreeKick,
    Passing,
    Dribbling,
    Sprint,
    Goalkeeping,
    /// Definición desde el punto penal contra el arquero.
    Penalty,
    /// Remate con rivales que se acercan a presionar.
    FinishingPressure,
    /// Cancha libre: sin reloj, se reinicia a mano.
    FreeArena,
}

impl TrainingDrill {
    pub const ALL: [TrainingDrill; 9] = [
        TrainingDrill::Shooting,
        TrainingDrill::FreeKick,
        TrainingDrill::Passing,
        TrainingDrill::Dribbling,
        TrainingDrill::Sprint,
        TrainingDrill::Goalkeeping,
        TrainingDrill::Penalty,
        TrainingDrill::FinishingPressure,
        TrainingDrill::FreeArena,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TrainingDrill::Shooting => "Remate",
            TrainingDrill::FreeKick => "Tiro libre",
            TrainingDrill::Passing => "Pases",
            TrainingDrill::Dribbling => "Gambeta",
            TrainingDrill::Sprint => "Velocidad",
            TrainingDrill::Goalkeeping => "Arquero",
            TrainingDrill::Penalty => "Penal",
            TrainingDrill::FinishingPressure => "Definición con presión",
            TrainingDrill::FreeArena => "Arena libre",
        }
    }

    /// Duración por defecto: la arena libre no tiene reloj.
    pub fn default_duration(self) -> Option<f32> {
        match self {
            TrainingDrill::FreeArena => None,
            _ => Some(SESSION_SECONDS),
        }
    }

    pub fn is_timed_by_default(self) -> bool {
        self.default_duration().is_some()
    }

    fn uses_goalkeeper(self) -> bool {
        matches!(
            self,
            TrainingDrill::Shooting
                | TrainingDrill::FreeKick
                | TrainingDrill::Goalkeeping
                | TrainingDrill::Penalty
                | TrainingDrill::FinishingPressure
        )
    }
}

/// Exigencia de la sesión: cambia el escenario y los umbrales de medalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Difficulty {
    Easy,
    #[default]
    Normal,
    Hard,
}

impl Difficulty {
    pub const ALL: [Difficulty; 3] = [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard];

    pub fn label(self) -> &'static str {
        match self {
            Difficulty::Easy => "Fácil",
            Difficulty::Normal => "Normal",
            Difficulty::Hard => "Difícil",
        }
    }

    /// Multiplicador de los umbrales de medalla: más difícil, más exigencia.
    pub fn threshold_scale(self) -> f32 {
        match self {
            Difficulty::Easy => 0.8,
            Difficulty::Normal => 1.0,
            Difficulty::Hard => 1.25,
        }
    }

    fn keeper_scale(self) -> f32 {
        match self {
            Difficulty::Easy => 0.8,
            Difficulty::Normal => 1.0,
            Difficulty::Hard => 1.2,
        }
    }

    fn gate_radius_scale(self) -> f32 {
        match self {
            Difficulty::Easy => 1.15,
            Difficulty::Normal => 1.0,
            Difficulty::Hard => 0.85,
        }
    }

    fn pressure_defenders(self) -> usize {
        match self {
            Difficulty::Easy => 1,
            Difficulty::Normal => 2,
            Difficulty::Hard => 3,
        }
    }

    fn pressure_speed_scale(self) -> f32 {
        match self {
            Difficulty::Easy => 0.85,
            Difficulty::Normal => 1.0,
            Difficulty::Hard => 1.15,
        }
    }

    fn machine_shot_scale(self) -> f32 {
        match self {
            Difficulty::Easy => 0.85,
            Difficulty::Normal => 1.0,
            Difficulty::Hard => 1.15,
        }
    }
}

/// Medalla de una sesión. El orden de declaración es el orden de valor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Medal {
    Bronze,
    Silver,
    Gold,
}

impl Medal {
    pub const ALL: [Medal; 3] = [Medal::Bronze, Medal::Silver, Medal::Gold];

    pub fn label(self) -> &'static str {
        match self {
            Medal::Bronze => "Bronce",
            Medal::Silver => "Plata",
            Medal::Gold => "Oro",
        }
    }

    pub fn stars(self) -> u8 {
        match self {
            Medal::Bronze => 1,
            Medal::Silver => 2,
            Medal::Gold => 3,
        }
    }
}

/// Puntajes base (bronce, plata, oro) de cada ejercicio en dificultad normal.
pub fn base_medal_thresholds(drill: TrainingDrill) -> [u32; 3] {
    match drill {
        TrainingDrill::Shooting => [100, 250, 450],
        TrainingDrill::FreeKick => [150, 350, 600],
        TrainingDrill::Passing => [100, 250, 450],
        TrainingDrill::Dribbling => [80, 200, 380],
        TrainingDrill::Sprint => [80, 200, 380],
        TrainingDrill::Goalkeeping => [120, 300, 550],
        TrainingDrill::Penalty => [100, 250, 450],
        TrainingDrill::FinishingPressure => [120, 300, 520],
        TrainingDrill::FreeArena => [100, 250, 450],
    }
}

/// Umbrales (bronce, plata, oro) de un ejercicio según la dificultad.
pub fn medal_thresholds(drill: TrainingDrill, difficulty: Difficulty) -> [u32; 3] {
    let scale = difficulty.threshold_scale();
    let base = base_medal_thresholds(drill);
    let mut thresholds = [
        (base[0] as f32 * scale).round() as u32,
        (base[1] as f32 * scale).round() as u32,
        (base[2] as f32 * scale).round() as u32,
    ];
    // La progresión bronce < plata < oro nunca se rompe por el redondeo.
    thresholds[1] = thresholds[1].max(thresholds[0] + 1);
    thresholds[2] = thresholds[2].max(thresholds[1] + 1);
    thresholds
}

/// Medalla que corresponde a un puntaje (o `None` si no llega al bronce).
pub fn medal_for(drill: TrainingDrill, difficulty: Difficulty, score: u32) -> Option<Medal> {
    let [bronze, silver, gold] = medal_thresholds(drill, difficulty);
    if score >= gold {
        Some(Medal::Gold)
    } else if score >= silver {
        Some(Medal::Silver)
    } else if score >= bronze {
        Some(Medal::Bronze)
    } else {
        None
    }
}

/// Configuración de una sesión de entrenamiento.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrainingSpec {
    pub drill: TrainingDrill,
    /// `None` = sin temporizador (arena libre).
    pub duration: Option<f32>,
    pub seed: u64,
    pub difficulty: Difficulty,
}

impl TrainingSpec {
    pub fn new(drill: TrainingDrill) -> Self {
        Self {
            drill,
            duration: drill.default_duration(),
            seed: DEFAULT_TRAINING_SEED,
            difficulty: Difficulty::Normal,
        }
    }

    pub fn with_duration(mut self, duration: Option<f32>) -> Self {
        self.duration = duration;
        self
    }

    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    pub fn with_difficulty(mut self, difficulty: Difficulty) -> Self {
        self.difficulty = difficulty;
        self
    }

    /// ¿La sesión compite contra el reloj?
    pub fn is_timed(&self) -> bool {
        self.duration.is_some()
    }
}

impl Default for TrainingSpec {
    fn default() -> Self {
        Self::new(TrainingDrill::Shooting)
    }
}

/// Resultado de una sesión (provisional mientras se juega, final al terminar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrainingResult {
    pub score: u32,
    /// Mejor combo de la sesión.
    pub combo: u32,
    /// `None` sin temporizador o si no se llegó al bronce.
    pub medal: Option<Medal>,
    pub stars: u8,
}

impl TrainingResult {
    pub fn new(score: u32, combo: u32, medal: Option<Medal>) -> Self {
        Self {
            score,
            combo,
            medal,
            stars: medal.map(Medal::stars).unwrap_or(0),
        }
    }
}

/// Progreso acumulado de la academia: mejor resultado por ejercicio y
/// dificultad. Es la parte que persiste entre sesiones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AcademyProgress {
    best: BTreeMap<(TrainingDrill, Difficulty), TrainingResult>,
}

impl AcademyProgress {
    /// Guarda el resultado si mejora lo previo. Devuelve si hubo mejora.
    pub fn record(
        &mut self,
        drill: TrainingDrill,
        difficulty: Difficulty,
        result: TrainingResult,
    ) -> bool {
        match self.best.get_mut(&(drill, difficulty)) {
            Some(previous) => {
                let better = result.score > previous.score
                    || (result.score == previous.score && result.stars > previous.stars);
                if better {
                    *previous = result;
                }
                better
            }
            None => {
                self.best.insert((drill, difficulty), result);
                true
            }
        }
    }

    pub fn best(&self, drill: TrainingDrill, difficulty: Difficulty) -> Option<TrainingResult> {
        self.best.get(&(drill, difficulty)).copied()
    }

    pub fn best_medal(&self, drill: TrainingDrill, difficulty: Difficulty) -> Option<Medal> {
        self.best(drill, difficulty).and_then(|r| r.medal)
    }

    /// Estrellas de un ejercicio sumando todas las dificultades.
    pub fn drill_stars(&self, drill: TrainingDrill) -> u32 {
        self.best
            .iter()
            .filter(|((d, _), _)| *d == drill)
            .map(|(_, result)| result.stars as u32)
            .sum()
    }

    pub fn total_stars(&self) -> u32 {
        self.best.values().map(|r| r.stars as u32).sum()
    }

    /// Cantidad de resultados con medalla.
    pub fn medals(&self) -> usize {
        self.best.values().filter(|r| r.medal.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.best.is_empty()
    }

    pub fn entries(
        &self,
    ) -> impl Iterator<Item = ((TrainingDrill, Difficulty), TrainingResult)> + '_ {
        self.best.iter().map(|(key, result)| (*key, *result))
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
    /// Segundos restantes. Sin temporizador queda en 0 y no se descuenta.
    pub time_left: f32,
    pub finished: bool,
    pub message: Option<String>,
    pub goal_side: GoalSide,
    pub difficulty: Difficulty,
    /// `None` = arena libre sin fin de tiempo.
    pub duration: Option<f32>,
    /// Semilla explícita de la sesión: reiniciar vuelve al mismo desarrollo.
    pub seed: u64,
    possession: bool,
    physics: PhysicsSettings,
    rng: Rng,
    reset_timer: f32,
    /// El reinicio pendiente sólo devuelve la pelota al jugador (arena libre).
    soft_reset: bool,
    machine_timer: f32,
    dive_timer: f32,
}

impl TrainingEngine {
    /// Sesión clásica: ejercicio, jugador opcional y semilla.
    pub fn new(
        world: &World,
        team: TeamId,
        drill: TrainingDrill,
        player: Option<PlayerId>,
        seed: u64,
    ) -> Self {
        Self::with_spec(
            world,
            team,
            TrainingSpec::new(drill).with_seed(seed),
            player,
        )
    }

    /// Sesión configurada por una [`TrainingSpec`] completa.
    pub fn with_spec(
        world: &World,
        team: TeamId,
        spec: TrainingSpec,
        player: Option<PlayerId>,
    ) -> Self {
        let squad = build_match_team(world, team, 1.0, 0);
        Self::from_squad(&squad, world.physics, spec, player)
    }

    /// Sesión a partir de un plantel ya armado: evita reconstruir el mundo
    /// cuando la academia encadena sesiones.
    pub fn from_squad(
        squad_team: &MatchTeam,
        physics: PhysicsSettings,
        spec: TrainingSpec,
        player: Option<PlayerId>,
    ) -> Self {
        let drill = spec.drill;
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

        let duration = spec.duration.filter(|d| d.is_finite()).map(|d| d.max(0.0));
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
            time_left: duration.unwrap_or(0.0),
            finished: false,
            message: Some(format!("Ejercicio: {}", drill.label())),
            goal_side: GoalSide::Right,
            difficulty: spec.difficulty,
            duration,
            seed: spec.seed,
            possession: false,
            physics,
            rng: Rng::new(spec.seed),
            reset_timer: 0.0,
            soft_reset: false,
            machine_timer: 1.0,
            dive_timer: 0.0,
        };
        engine.player.on_pitch = true;
        engine.player.sent_off = false;
        engine.setup_positions();
        engine
    }

    pub fn spec(&self) -> TrainingSpec {
        TrainingSpec {
            drill: self.drill,
            duration: self.duration,
            seed: self.seed,
            difficulty: self.difficulty,
        }
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    /// Alias de [`Self::finished`] con el nombre de la API de academia.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Termina la sesión a mano (la arena libre no tiene reloj).
    pub fn finish(&mut self) {
        if !self.finished {
            self.finished = true;
            self.message = Some("Fin del entrenamiento.".into());
        }
    }

    /// Vuelve al estado inicial con la misma semilla: mismo desarrollo.
    pub fn restart(&mut self) {
        self.score = 0;
        self.combo = 0;
        self.best_combo = 0;
        self.attempts = 0;
        self.successes = 0;
        self.time_left = self.duration.unwrap_or(0.0);
        self.finished = false;
        self.message = Some(format!("Ejercicio: {}", self.drill.label()));
        self.rng = Rng::new(self.seed);
        self.machine_timer = 1.0;
        self.dive_timer = 0.0;
        self.reset_timer = 0.0;
        self.soft_reset = false;
        self.setup_positions();
    }

    /// Resultado actual: provisional mientras se juega, final al terminar.
    ///
    /// Las medallas sólo existen con temporizador: en arena libre no hay
    /// reloj contra el que competir.
    pub fn result(&self) -> TrainingResult {
        let medal = if self.duration.is_some() {
            medal_for(self.drill, self.difficulty, self.score)
        } else {
            None
        };
        TrainingResult::new(self.score, self.best_combo, medal)
    }

    pub fn possession(&self) -> bool {
        self.possession
    }

    pub fn summary(&self) -> Vec<String> {
        let result = self.result();
        let mut lines = vec![
            format!("Ejercicio: {}", self.drill.label()),
            format!("Puntaje: {}", self.score),
            format!(
                "Aciertos: {} · intentos: {} · mejor combo: {}",
                self.successes, self.attempts, self.best_combo
            ),
        ];
        if let Some(medal) = result.medal {
            lines.push(format!(
                "Medalla: {} · {} estrella(s)",
                medal.label(),
                result.stars
            ));
        }
        lines
    }

    fn goal_dir(&self) -> f32 {
        match self.goal_side {
            GoalSide::Right => 1.0,
            GoalSide::Left => -1.0,
        }
    }

    fn setup_positions(&mut self) {
        self.possession = false;
        self.ball.owner = None;
        self.ball.velocity = Vec2::ZERO;
        self.ball.height = 0.0;
        self.ball.vertical_velocity = 0.0;
        self.ball.spin = 0.0;
        self.gates.clear();
        self.wall.clear();
        self.reset_timer = 0.0;
        self.soft_reset = false;
        let goal = geometry::goal_center(self.goal_side);
        let dir = self.goal_dir();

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
                let wall_center =
                    self.ball.pos + (goal - self.ball.pos).normalized_or(Vec2::X) * 9.15;
                for i in 0..3 {
                    let mut defender = self.player.clone();
                    defender.number = (i + 2) as u8;
                    defender.position = rb_data::Position::Cb;
                    defender.pos = wall_center + Vec2::new(0.0, (i as f32 - 1.0) * 0.9);
                    defender.target = defender.pos;
                    defender.on_pitch = true;
                    self.wall.push(defender);
                }
            }
            TrainingDrill::Passing => {
                self.player.pos = Vec2::new(40.0, 34.0);
                self.ball.pos = self.player.pos + Vec2::new(0.6, 0.0);
                self.player.facing = Vec2::X;
                let radius = 2.6 * self.difficulty.gate_radius_scale();
                for _ in 0..5 {
                    self.gates.push(TrainingGate {
                        pos: Vec2::new(
                            self.rng.range_f32(52.0, 92.0),
                            self.rng.range_f32(10.0, 58.0),
                        ),
                        radius,
                        passed: false,
                    });
                }
            }
            TrainingDrill::Dribbling | TrainingDrill::Sprint => {
                self.player.pos = Vec2::new(25.0, 34.0);
                self.ball.pos = self.player.pos + Vec2::new(0.5, 0.0);
                self.player.facing = Vec2::X;
                let gates = if self.drill == TrainingDrill::Sprint {
                    8
                } else {
                    7
                };
                let radius = 2.4 * self.difficulty.gate_radius_scale();
                for i in 0..gates {
                    self.gates.push(TrainingGate {
                        pos: Vec2::new(34.0 + i as f32 * 8.0, if i % 2 == 0 { 22.0 } else { 46.0 }),
                        radius,
                        passed: false,
                    });
                }
            }
            TrainingDrill::Goalkeeping => {
                self.player.pos = Vec2::new(goal.x - dir * 1.0, goal.y);
                self.player.facing = -Vec2::X * dir;
                self.ball.pos = Vec2::new(60.0, goal.y);
                self.machine_timer = 1.0;
            }
            TrainingDrill::Penalty => {
                let spot = geometry::penalty_spot(self.goal_side);
                self.player.pos = spot - Vec2::new(dir * 1.2, 0.0);
                self.player.facing = Vec2::new(dir, 0.0);
                self.ball.pos = spot;
            }
            TrainingDrill::FinishingPressure => {
                self.player.pos = Vec2::new(74.0, 34.0);
                self.player.facing = Vec2::X;
                self.ball.pos = self.player.pos + Vec2::new(0.6, 0.0);
                let count = self.difficulty.pressure_defenders();
                for i in 0..count {
                    let mut defender = self.player.clone();
                    defender.number = (i + 2) as u8;
                    defender.position = rb_data::Position::Cb;
                    let offset_y = (i as f32 - (count as f32 - 1.0) * 0.5) * 4.0;
                    defender.pos = self.player.pos + Vec2::new(7.0 + i as f32 * 2.0, offset_y);
                    defender.target = defender.pos;
                    defender.on_pitch = true;
                    self.wall.push(defender);
                }
            }
            TrainingDrill::FreeArena => {
                self.player.pos = geometry::CENTER;
                self.player.facing = Vec2::X;
                self.ball.pos = self.player.pos + Vec2::new(0.6, 0.0);
            }
        }
        if let Some(gk) = self.goalkeeper.as_mut() {
            gk.pos = Vec2::new(goal.x - dir * 0.8, goal.y);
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
        if self.finished || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if self.duration.is_some() {
            self.time_left = (self.time_left - dt).max(0.0);
            if self.time_left <= 0.0 {
                self.finish();
                return;
            }
        }

        match self.drill {
            TrainingDrill::Goalkeeping => self.step_goalkeeping(dt, input),
            _ => self.step_outfield(dt, input),
        }

        if self.reset_timer > 0.0 {
            self.reset_timer -= dt;
            if self.reset_timer <= 0.0 {
                if self.soft_reset {
                    self.soft_reset = false;
                    self.place_ball_at_player();
                } else {
                    self.setup_positions();
                }
            }
        }
    }

    /// Devuelve la pelota al pie sin mover al jugador (arena libre).
    fn place_ball_at_player(&mut self) {
        self.ball.pos = self.player.pos + self.player.facing * 0.5;
        self.ball.velocity = Vec2::ZERO;
        self.ball.height = 0.0;
        self.ball.vertical_velocity = 0.0;
        self.ball.spin = 0.0;
        self.possession = true;
    }

    fn step_outfield(&mut self, dt: f32, input: PlayerInput) {
        self.player.sprint = input.sprint;
        self.player.target = if input.move_dir.length_sq() > 0.01 {
            geometry::clamp_to_pitch(self.player.pos + input.move_dir.normalized_or_zero() * 8.0)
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

        if self.drill == TrainingDrill::FinishingPressure {
            let scale = self.difficulty.pressure_speed_scale();
            for defender in self.wall.iter_mut() {
                defender.target = self.player.pos;
                defender.sprint = true;
                move_player_scaled(defender, dt, scale);
            }
            if self.possession
                && self
                    .wall
                    .iter()
                    .any(|d| d.pos.distance(self.player.pos) < 1.3)
            {
                self.possession = false;
                self.combo = 0;
                self.message = Some("Te presionaron: perdiste la pelota.".into());
                self.reset_timer = 0.8;
            }
        } else {
            for defender in self.wall.iter_mut() {
                move_player(defender, dt);
            }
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
            PlayerRef { team: 0, player: 0 },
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
            PlayerRef { team: 0, player: 0 },
        );
        self.possession = false;
        self.attempts += 1;
    }

    fn update_practice_goalkeeper(&mut self, dt: f32) {
        let Some(mut gk) = self.goalkeeper.take() else {
            return;
        };
        let goal = geometry::goal_center(self.goal_side);
        let dir = self.goal_dir();
        gk.target = Vec2::new(
            goal.x - dir * 0.8,
            self.ball.pos.y.clamp(goal.y - 3.4, goal.y + 3.4),
        );
        move_player(&mut gk, dt);
        if self.ball.speed() > 5.0 && self.ball.height < 2.2 && self.ball.pos.distance(gk.pos) < 1.9
        {
            let chance = ((0.35 + gk.attributes.gk_reflexes as f32 / 240.0)
                * self.difficulty.keeper_scale())
            .clamp(0.2, 0.9);
            if self.rng.chance(chance) {
                let away = (self.ball.pos - goal).normalized_or(Vec2::X);
                self.ball.velocity =
                    away * self.ball.speed() * 0.4 + Vec2::new(0.0, self.rng.range_f32(-5.0, 5.0));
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
        // Mientras dura un reinicio no se vuelve a puntuar la misma jugada.
        if self.reset_timer > 0.0 {
            return;
        }
        match self.drill {
            TrainingDrill::Shooting
            | TrainingDrill::FreeKick
            | TrainingDrill::Penalty
            | TrainingDrill::FinishingPressure => {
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
                    let points = match self.drill {
                        TrainingDrill::FreeKick => 150,
                        TrainingDrill::Penalty => 120,
                        TrainingDrill::FinishingPressure => 130,
                        _ => 100,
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
            TrainingDrill::FreeArena => {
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
                    self.score += 100;
                    self.successes += 1;
                    self.combo += 1;
                    self.best_combo = self.best_combo.max(self.combo);
                    self.message = Some("¡Gol! +100".into());
                    self.soft_reset = true;
                    self.reset_timer = 0.8;
                } else {
                    let out = self.ball.pos.y < 0.0
                        || self.ball.pos.y > geometry::PITCH_WIDTH
                        || self.ball.pos.x < 0.0
                        || self.ball.pos.x > geometry::PITCH_LENGTH;
                    if out || (self.ball.speed() < 0.4 && !self.possession) {
                        self.soft_reset = true;
                        self.reset_timer = 0.5;
                    }
                }
            }
            TrainingDrill::Goalkeeping => {}
        }
    }

    fn step_goalkeeping(&mut self, dt: f32, input: PlayerInput) {
        let goal = geometry::goal_center(self.goal_side);
        let dir = self.goal_dir();
        self.dive_timer = (self.dive_timer - dt).max(0.0);

        let lateral = input.move_dir.y.clamp(-1.0, 1.0);
        let speed = if self.dive_timer > 0.0 { 22.0 } else { 9.0 };
        self.player.pos.y =
            (self.player.pos.y + lateral * speed * dt).clamp(goal.y - 4.0, goal.y + 4.0);
        self.player.pos.x = goal.x - dir * 0.8;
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
            self.ball.velocity = (target - from).normalized_or(Vec2::X)
                * self.rng.range_f32(20.0, 28.0)
                * self.difficulty.machine_shot_scale();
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
                self.ball.velocity = away * 10.0 + Vec2::new(0.0, self.rng.range_f32(-6.0, 6.0));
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

/// Academia: encadena sesiones sobre un mismo plantel y guarda el progreso.
#[derive(Debug, Clone)]
pub struct TrainingAcademy {
    squad: MatchTeam,
    physics: PhysicsSettings,
    team: TeamId,
    player: Option<PlayerId>,
    engine: TrainingEngine,
    progress: AcademyProgress,
}

impl TrainingAcademy {
    /// Academia lista para jugar el ejercicio por defecto (remate).
    pub fn new(world: &World, team: TeamId, player: Option<PlayerId>) -> Self {
        let squad = build_match_team(world, team, 1.0, 0);
        let engine =
            TrainingEngine::from_squad(&squad, world.physics, TrainingSpec::default(), player);
        Self {
            squad,
            physics: world.physics,
            team,
            player,
            engine,
            progress: AcademyProgress::default(),
        }
    }

    /// Academia que arranca directamente con una sesión configurada.
    pub fn with_spec(
        world: &World,
        team: TeamId,
        spec: TrainingSpec,
        player: Option<PlayerId>,
    ) -> Self {
        let mut academy = Self::new(world, team, player);
        academy.start(spec);
        academy
    }

    /// Empieza una sesión nueva (el progreso acumulado se conserva).
    pub fn start(&mut self, spec: TrainingSpec) {
        self.engine = TrainingEngine::from_squad(&self.squad, self.physics, spec, self.player);
    }

    /// Avanza la sesión; al terminar registra el resultado en el progreso.
    pub fn step(&mut self, dt: f32, input: PlayerInput) {
        let was_finished = self.engine.is_finished();
        self.engine.step(dt, input);
        if !was_finished && self.engine.is_finished() {
            self.record_current();
        }
    }

    /// Resultado actual de la sesión.
    pub fn result(&self) -> TrainingResult {
        self.engine.result()
    }

    pub fn is_finished(&self) -> bool {
        self.engine.is_finished()
    }

    /// Reinicia la sesión actual con la misma semilla (mismo desarrollo).
    pub fn restart(&mut self) {
        self.engine.restart();
    }

    /// Termina la sesión a mano; útil en la arena libre, que no tiene reloj.
    pub fn finish(&mut self) {
        let was_finished = self.engine.is_finished();
        self.engine.finish();
        if !was_finished {
            self.record_current();
        }
    }

    pub fn engine(&self) -> &TrainingEngine {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut TrainingEngine {
        &mut self.engine
    }

    pub fn spec(&self) -> TrainingSpec {
        self.engine.spec()
    }

    pub fn progress(&self) -> &AcademyProgress {
        &self.progress
    }

    pub fn team(&self) -> TeamId {
        self.team
    }

    pub fn player_id(&self) -> Option<PlayerId> {
        self.player
    }

    pub fn summary(&self) -> Vec<String> {
        self.engine.summary()
    }

    fn record_current(&mut self) {
        let spec = self.engine.spec();
        let result = self.engine.result();
        self.progress.record(spec.drill, spec.difficulty, result);
    }
}

/// Movimiento simple de un jugador hacia su objetivo.
fn move_player(player: &mut MatchPlayer, dt: f32) {
    move_player_scaled(player, dt, 1.0);
}

/// Igual que [`move_player`] pero con la velocidad escalada (rivales de
/// presión más rápidos o más lentos según la dificultad).
fn move_player_scaled(player: &mut MatchPlayer, dt: f32, speed_scale: f32) {
    let delta = player.target - player.pos;
    let distance = delta.length();
    let speed = player.effective_speed()
        * if player.sprint {
            crate::player::SPRINT_SPEED_FACTOR
        } else {
            1.0
        }
        * speed_scale.max(0.0);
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

    fn training_with(drill: TrainingDrill, difficulty: Difficulty) -> TrainingEngine {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        TrainingEngine::with_spec(
            &world,
            team,
            TrainingSpec::new(drill).with_difficulty(difficulty),
            None,
        )
    }

    fn academy(drill: TrainingDrill, seed: u64) -> TrainingAcademy {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        TrainingAcademy::with_spec(&world, team, TrainingSpec::new(drill).with_seed(seed), None)
    }

    #[test]
    fn drills_start_ready() {
        for drill in TrainingDrill::ALL {
            let engine = training(drill, 1);
            assert!(!engine.finished(), "{drill:?} arrancó terminado");
            match drill.default_duration() {
                Some(duration) => assert!(
                    (engine.time_left - duration).abs() < 1e-3,
                    "{drill:?}: {} vs {duration}",
                    engine.time_left
                ),
                None => assert_eq!(engine.time_left, 0.0),
            }
            assert_eq!(engine.spec().seed, 1);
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
    fn penalty_goal_scores_points() {
        let mut engine = training(TrainingDrill::Penalty, 21);
        engine.goalkeeper = None;
        engine.possession = false;
        engine.ball.pos = Vec2::new(104.9, 34.0);
        engine.ball.velocity = Vec2::new(20.0, 0.0);
        engine.step(1.0 / 60.0, PlayerInput::default());
        assert!(engine.score >= 120, "score {}", engine.score);
        assert_eq!(engine.successes, 1);
    }

    #[test]
    fn pressure_defenders_scale_with_difficulty_and_chase() {
        let easy = training_with(TrainingDrill::FinishingPressure, Difficulty::Easy);
        let normal = training_with(TrainingDrill::FinishingPressure, Difficulty::Normal);
        let hard = training_with(TrainingDrill::FinishingPressure, Difficulty::Hard);
        assert_eq!(easy.wall.len(), 1);
        assert_eq!(normal.wall.len(), 2);
        assert_eq!(hard.wall.len(), 3);

        let mut engine = training_with(TrainingDrill::FinishingPressure, Difficulty::Hard);
        let before: Vec<f32> = engine
            .wall
            .iter()
            .map(|d| d.pos.distance(engine.player.pos))
            .collect();
        for _ in 0..30 {
            engine.step(1.0 / 60.0, PlayerInput::default());
        }
        let after: Vec<f32> = engine
            .wall
            .iter()
            .map(|d| d.pos.distance(engine.player.pos))
            .collect();
        assert!(
            before.iter().zip(after.iter()).any(|(b, a)| *a < *b - 0.1),
            "los rivales deberían acercarse: {before:?} -> {after:?}"
        );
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
    fn academy_is_deterministic_by_seed_and_restart() {
        let input = PlayerInput {
            move_dir: Vec2::new(1.0, 0.3),
            sprint: true,
            ..Default::default()
        };
        let mut a = academy(TrainingDrill::Passing, 42);
        let mut b = academy(TrainingDrill::Passing, 42);
        for _ in 0..240 {
            a.step(1.0 / 60.0, input);
            b.step(1.0 / 60.0, input);
        }
        assert_eq!(a.result(), b.result());
        assert_eq!(a.engine().ball.pos, b.engine().ball.pos);
        assert_eq!(a.engine().gates, b.engine().gates);

        // La semilla realmente manda en el desarrollo.
        let c = academy(TrainingDrill::Passing, 43);
        assert_ne!(a.engine().gates, c.engine().gates);

        // Reiniciar vuelve al mismo estado inicial y al mismo desarrollo.
        a.restart();
        b.restart();
        assert_eq!(a.engine().gates, b.engine().gates);
        for _ in 0..240 {
            a.step(1.0 / 60.0, input);
            b.step(1.0 / 60.0, input);
        }
        assert_eq!(a.result(), b.result());
        assert_eq!(a.engine().ball.pos, b.engine().ball.pos);
    }

    #[test]
    fn free_arena_has_no_timer_and_never_finishes_by_time() {
        let mut academy = academy(TrainingDrill::FreeArena, 5);
        assert_eq!(academy.spec().duration, None);
        for _ in 0..(120 * 60) {
            academy.step(1.0 / 60.0, PlayerInput::default());
        }
        assert!(
            !academy.is_finished(),
            "la arena libre no termina por tiempo"
        );
        assert_eq!(academy.engine().time_left, 0.0);
        let result = academy.result();
        assert_eq!(result.medal, None);
        assert_eq!(result.stars, 0);

        // Reinicio manual: vuelve a empezar sin fin de tiempo.
        academy.restart();
        assert!(!academy.is_finished());
        // Se puede cerrar a mano y el resultado sigue siendo válido.
        academy.finish();
        assert!(academy.is_finished());
        assert_eq!(academy.result().stars, 0);
    }

    #[test]
    fn every_drill_ends_with_a_valid_result() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        for drill in TrainingDrill::ALL {
            let mut academy = TrainingAcademy::with_spec(
                &world,
                team,
                TrainingSpec::new(drill)
                    .with_seed(9)
                    .with_duration(Some(0.5)),
                None,
            );
            let mut guard = 0;
            while !academy.is_finished() && guard < 120 {
                academy.step(1.0 / 60.0, PlayerInput::default());
                guard += 1;
            }
            assert!(academy.is_finished(), "{drill:?} no terminó");
            let result = academy.result();
            assert!(result.stars <= 3);
            assert_eq!(result.stars, result.medal.map(Medal::stars).unwrap_or(0));
            assert!(
                academy.progress().best(drill, Difficulty::Normal).is_some(),
                "{drill:?} no quedó registrado en el progreso"
            );
        }
    }

    #[test]
    fn difficulty_raises_medal_thresholds() {
        for drill in TrainingDrill::ALL {
            let easy = medal_thresholds(drill, Difficulty::Easy);
            let normal = medal_thresholds(drill, Difficulty::Normal);
            let hard = medal_thresholds(drill, Difficulty::Hard);
            assert!(easy[0] < normal[0] && normal[0] < hard[0], "{drill:?}");
            assert!(easy[2] < normal[2] && normal[2] < hard[2], "{drill:?}");
            assert!(easy[0] < easy[1] && easy[1] < easy[2], "{drill:?}");
            assert!(hard[0] < hard[1] && hard[1] < hard[2], "{drill:?}");
        }
    }

    #[test]
    fn medal_boundaries_and_difficulty_demand() {
        let drill = TrainingDrill::Shooting;
        let [bronze, silver, gold] = medal_thresholds(drill, Difficulty::Normal);
        assert_eq!(medal_for(drill, Difficulty::Normal, bronze - 1), None);
        assert_eq!(
            medal_for(drill, Difficulty::Normal, bronze),
            Some(Medal::Bronze)
        );
        assert_eq!(
            medal_for(drill, Difficulty::Normal, silver),
            Some(Medal::Silver)
        );
        assert_eq!(
            medal_for(drill, Difficulty::Normal, gold),
            Some(Medal::Gold)
        );
        assert_eq!(
            medal_for(drill, Difficulty::Normal, gold + 100),
            Some(Medal::Gold)
        );
        // La misma puntuación rinde menos medalla en difícil.
        assert_ne!(
            medal_for(drill, Difficulty::Hard, silver),
            Some(Medal::Silver)
        );
        assert_ne!(
            medal_for(drill, Difficulty::Hard, silver),
            Some(Medal::Gold)
        );
    }

    #[test]
    fn restart_resets_timer_and_state() {
        let mut academy = academy(TrainingDrill::Shooting, 7);
        for _ in 0..60 {
            academy.step(1.0 / 60.0, PlayerInput::default());
        }
        assert!(academy.engine().time_left < SESSION_SECONDS);
        academy.restart();
        assert!(!academy.is_finished());
        assert!((academy.engine().time_left - SESSION_SECONDS).abs() < 1e-3);
        assert_eq!(academy.engine().score, 0);
        assert_eq!(academy.result().stars, 0);
    }

    #[test]
    fn spec_builders_and_engine_spec() {
        let spec = TrainingSpec::new(TrainingDrill::FreeArena);
        assert_eq!(spec.duration, None);
        assert_eq!(spec.difficulty, Difficulty::Normal);
        assert_eq!(spec.seed, DEFAULT_TRAINING_SEED);
        assert!(!spec.is_timed());
        let spec = spec
            .with_duration(Some(30.0))
            .with_seed(7)
            .with_difficulty(Difficulty::Hard);
        assert_eq!(spec.duration, Some(30.0));
        assert_eq!(spec.seed, 7);
        assert_eq!(spec.difficulty, Difficulty::Hard);
        assert!(spec.is_timed());

        let engine = training(TrainingDrill::Shooting, 3);
        assert_eq!(engine.spec().seed, 3);
        assert_eq!(engine.spec().drill, TrainingDrill::Shooting);
    }

    #[test]
    fn progress_keeps_the_best_result() {
        let mut progress = AcademyProgress::default();
        let bronze = TrainingResult::new(100, 1, Some(Medal::Bronze));
        let gold = TrainingResult::new(500, 4, Some(Medal::Gold));
        assert!(progress.record(TrainingDrill::Shooting, Difficulty::Normal, bronze));
        assert!(!progress.record(
            TrainingDrill::Shooting,
            Difficulty::Normal,
            TrainingResult::new(50, 0, None)
        ));
        assert!(progress.record(TrainingDrill::Shooting, Difficulty::Normal, gold));
        assert_eq!(
            progress.best(TrainingDrill::Shooting, Difficulty::Normal),
            Some(gold)
        );
        assert_eq!(progress.total_stars(), 3);
        assert_eq!(progress.medals(), 1);
        assert_eq!(progress.drill_stars(TrainingDrill::Shooting), 3);
        assert_eq!(progress.entries().count(), 1);
        assert!(!progress.is_empty());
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
