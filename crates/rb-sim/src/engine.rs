//! Motor de partido: reloj, fases, IA, reglas, sustituciones y penales.
//!
//! Coordenadas en metros sobre una cancha de 105 x 68:
//! x de 0 a 105 (largo), y de 0 a 68 (ancho). El equipo local arranca atacando
//! hacia +x y el visitante hacia -x; en el entretiempo se cambian los lados.

use rb_core::math::{FixedStep, Vec2};
use rb_core::rng::Rng;
use rb_core::weather::Weather;
use rb_data::{CompetitionRules, Difficulty, PhysicsSettings, PlayerId, TeamId, World};

use crate::ball::{MatchBall, PlayerRef};
use crate::events::{MatchEvent, MatchEventKind};
use crate::geometry::{self, GoalSide};
use crate::input::{PlayerInput, ShotKind};
use crate::player::{build_match_team, MatchPlayer, MatchTeam};

pub const FIXED_DT: f32 = 1.0 / 60.0;
/// Velocidad por defecto del reloj de juego: un partido de 90' se juega en
/// unos 2 minutos y medio de simulación (ritmo comprimido).
pub const DEFAULT_TIME_SCALE: f32 = 9.0;

#[derive(Debug, Clone)]
pub struct MatchConfig {
    pub home: TeamId,
    pub away: TeamId,
    pub rules: CompetitionRules,
    pub physics: PhysicsSettings,
    pub seed: u64,
}

impl MatchConfig {
    pub fn friendly(world: &World, home: TeamId, away: TeamId, seed: u64) -> Self {
        Self {
            home,
            away,
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MatchScore {
    pub home_goals: u8,
    pub away_goals: u8,
    pub home_penalties: Option<u8>,
    pub away_penalties: Option<u8>,
}

impl MatchScore {
    pub fn to_result(self) -> rb_comp::MatchResult {
        rb_comp::MatchResult {
            home_goals: self.home_goals,
            away_goals: self.away_goals,
            home_penalties: self.home_penalties,
            away_penalties: self.away_penalties,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MatchStats {
    pub possession: [f32; 2],
    pub shots: [u32; 2],
    pub shots_on_target: [u32; 2],
    pub passes: [u32; 2],
    pub tackles: [u32; 2],
    pub fouls: [u32; 2],
    pub corners: [u32; 2],
    pub offsides: [u32; 2],
    pub yellow_cards: [u32; 2],
    pub red_cards: [u32; 2],
    pub saves: [u32; 2],
    pub penalties_awarded: [u32; 2],
    pub own_goals: [u32; 2],
    pub injuries: [u32; 2],
    /// Tiempo de posesión por tercio: [equipo][propio, medio, rival].
    pub third_time: [[f32; 3]; 2],
}

impl MatchStats {
    /// Porcentaje de posesión redondeado (0..100).
    pub fn possession_percent(&self) -> [f32; 2] {
        let total = self.possession[0] + self.possession[1];
        if total <= 0.0 {
            [50.0, 50.0]
        } else {
            [
                self.possession[0] / total * 100.0,
                self.possession[1] / total * 100.0,
            ]
        }
    }
}

/// Calificación individual al terminar el partido.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerRating {
    pub team: TeamId,
    pub player: PlayerId,
    pub name: String,
    pub number: u8,
    pub position: rb_data::Position,
    pub goals: u8,
    pub assists: u8,
    pub saves: u16,
    pub tackles: u16,
    pub passes: u16,
    pub minutes: f32,
    pub rating: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartKind {
    Kickoff,
    ThrowIn,
    GoalKick,
    Corner,
    FreeKick,
    Penalty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchPhase {
    Kickoff { team: usize },
    Playing,
    Restart { kind: RestartKind, team: usize },
    Penalty { team: usize },
    /// Tiro libre, córner o penal a cargo del jugador humano.
    SetPiece { team: usize, kind: RestartKind },
    HalfTime,
    ExtraTimeBreak,
    Shootout,
    Finished,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MatchClock {
    /// Segundos de juego transcurridos.
    pub elapsed: f32,
    /// 1..4 (3 y 4 son alargue).
    pub half: u8,
}

impl MatchClock {
    pub fn minute(&self) -> f32 {
        self.elapsed / 60.0
    }
}

#[derive(Debug, Clone)]
struct Shootout {
    team_turn: usize,
    attempts: [u8; 2],
    goals: [u8; 2],
    timer: f32,
    waiting_human: bool,
    idle_timer: f32,
    aim: Vec2,
    power: f32,
    result: Option<ShootoutResult>,
    result_timer: f32,
    /// Palo elegido por el arquero humano en la estirada.
    dive: Option<Vec2>,
}

/// Resultado de un penal de la tanda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShootoutResult {
    Goal,
    Saved,
    Missed,
}

/// Información pública de la tanda para dibujarla.
#[derive(Debug, Clone, PartialEq)]
pub struct ShootoutInfo {
    pub team_turn: usize,
    pub team: TeamId,
    pub attempts: [u8; 2],
    pub goals: [u8; 2],
    pub human_shooting: bool,
    pub waiting_human: bool,
    pub shooter_name: String,
    pub goalkeeper_name: String,
    pub aim: Vec2,
    pub power: f32,
    pub result: Option<ShootoutResult>,
    /// Ronda actual (1-based).
    pub round: u8,
}

#[derive(Debug, Clone, Copy)]
struct ShotInfo {
    team: usize,
}

/// Control humano de un equipo dentro del partido.
#[derive(Debug, Clone)]
struct HumanControl {
    team: usize,
    controlled: Option<usize>,
    /// Si está fijo, el control no cambia de jugador (modo "Ser leyenda").
    fixed: Option<PlayerId>,
}

/// Set piece a cargo del jugador humano.
#[derive(Debug, Clone)]
struct SetPieceState {
    kind: RestartKind,
    team: usize,
    taker: usize,
    aim: Vec2,
}

pub struct MatchEngine {
    pub config: MatchConfig,
    weather: Weather,
    pub teams: [MatchTeam; 2],
    pub ball: MatchBall,
    pub score: MatchScore,
    pub phase: MatchPhase,
    pub clock: MatchClock,
    pub events: Vec<MatchEvent>,
    pub stats: MatchStats,
    pub time_scale: f32,
    pub finished: bool,
    rng: Rng,
    fixed: FixedStep,
    restart_kind: RestartKind,
    restart_team: usize,
    restart_spot: Vec2,
    restart_timer: f32,
    half_time_timer: f32,
    extra_break_timer: f32,
    sub_check_timer: f32,
    offside_pending: Option<(usize, usize)>,
    shootout: Option<Shootout>,
    last_shot: Option<ShotInfo>,
    humans: [Option<HumanControl>; 2],
    pending_inputs: [PlayerInput; 2],
    difficulty: Difficulty,
    last_possession_teams: [Option<usize>; 2],
    last_passer: Option<(PlayerRef, f32)>,
    set_piece: Option<SetPieceState>,
    set_piece_timer: f32,
    referee: Vec2,
    referee_facing: Vec2,
    /// Confianza de cada equipo (-1..1): sube al convertir, baja al recibir.
    momentum: [f32; 2],
}

impl MatchEngine {
    pub fn new(world: &World, config: MatchConfig) -> Self {
        let bench = config.rules.bench_size;
        let mut teams = [
            build_match_team(world, config.home, 1.0, bench),
            build_match_team(world, config.away, -1.0, bench),
        ];
        teams[0].max_subs = config.rules.substitutions;
        teams[1].max_subs = config.rules.substitutions;

        let mut engine = Self {
            config,
            weather: Weather::Clear,
            teams,
            ball: MatchBall::new(),
            score: MatchScore::default(),
            phase: MatchPhase::Playing,
            clock: MatchClock {
                elapsed: 0.0,
                half: 1,
            },
            events: Vec::new(),
            stats: MatchStats::default(),
            time_scale: DEFAULT_TIME_SCALE,
            finished: false,
            rng: Rng::new(0),
            fixed: FixedStep::new(FIXED_DT),
            restart_kind: RestartKind::Kickoff,
            restart_team: 0,
            restart_spot: geometry::CENTER,
            restart_timer: 0.0,
            half_time_timer: 0.0,
            extra_break_timer: 0.0,
            sub_check_timer: 20.0,
            offside_pending: None,
            shootout: None,
            last_shot: None,
            humans: [None, None],
            pending_inputs: [PlayerInput::default(), PlayerInput::default()],
            difficulty: Difficulty::Professional,
            last_possession_teams: [None, None],
            last_passer: None,
            set_piece: None,
            set_piece_timer: 0.0,
            referee: geometry::CENTER + Vec2::new(0.0, 8.0),
            referee_facing: Vec2::X,
            momentum: [0.0, 0.0],
        };
        engine.rng = Rng::new(engine.config.seed);
        engine.begin_restart(RestartKind::Kickoff, 0, geometry::CENTER);
        engine
    }

    // ------------------------------------------------------------------
    // Consultas
    // ------------------------------------------------------------------

    pub fn team_index(&self, id: TeamId) -> Option<usize> {
        self.teams.iter().position(|t| t.team_id == id)
    }

    pub fn score(&self) -> MatchScore {
        self.score
    }

    pub fn events(&self) -> &[MatchEvent] {
        &self.events
    }

    pub fn stats(&self) -> &MatchStats {
        &self.stats
    }

    /// Calificaciones de los jugadores que sumaron minutos, ordenadas de mejor
    /// a peor.
    pub fn player_ratings(&self) -> Vec<PlayerRating> {
        let mut out = Vec::new();
        for (index, team) in self.teams.iter().enumerate() {
            let rival = &self.teams[1 - index];
            let won = team.score > rival.score;
            let lost = team.score < rival.score;
            for player in team.players.iter() {
                if player.minutes_played <= 0.0 {
                    continue;
                }
                out.push(PlayerRating {
                    team: team.team_id,
                    player: player.player_id,
                    name: player.name.clone(),
                    number: player.number,
                    position: player.position,
                    goals: player.goals,
                    assists: player.assists,
                    saves: player.saves,
                    tackles: player.tackles,
                    passes: player.passes,
                    minutes: player.minutes_played,
                    rating: player.match_rating(won, lost),
                });
            }
        }
        out.sort_by(|a, b| {
            b.rating
                .partial_cmp(&a.rating)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.goals.cmp(&a.goals))
                .then(b.assists.cmp(&a.assists))
        });
        out
    }

    /// Mejor jugador del partido, si ya se jugó algo.
    pub fn man_of_the_match(&self) -> Option<PlayerRating> {
        self.player_ratings().into_iter().next()
    }

    pub fn minute(&self) -> f32 {
        self.clock.minute()
    }

    /// Descuento anunciado de la mitad en curso, en segundos de juego.
    pub fn stoppage_seconds(&self) -> f32 {
        self.added_time()
    }

    pub fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = scale.clamp(1.0, 500.0);
    }

    pub fn set_difficulty(&mut self, difficulty: Difficulty) {
        self.difficulty = difficulty;
    }

    pub fn set_weather(&mut self, weather: Weather) {
        self.weather = weather;
    }

    pub fn weather(&self) -> Weather {
        self.weather
    }

    /// Parámetros físicos del partido ajustados por el clima.
    fn effective_physics(&self) -> PhysicsSettings {
        let mut physics = self.config.physics;
        physics.ball_friction =
            (physics.ball_friction * self.weather.ball_friction_factor()).clamp(0.01, 3.0);
        physics
    }

    pub fn difficulty(&self) -> Difficulty {
        self.difficulty
    }

    /// Habilidad efectiva de la IA de un equipo (0..1). El equipo humano
    /// siempre juega en 0.5; el rival depende de la dificultad elegida.
    fn ai_skill(&self, team: usize) -> f32 {
        if self
            .humans
            .iter()
            .flatten()
            .any(|human| human.team == team)
        {
            return 0.5;
        }
        match self.difficulty {
            Difficulty::Beginner => 0.15,
            Difficulty::Amateur => 0.30,
            Difficulty::Regular => 0.45,
            Difficulty::Professional => 0.60,
            Difficulty::TopPlayer => 0.75,
            Difficulty::Superstar => 0.90,
        }
    }

    // ------------------------------------------------------------------
    // Control humano
    // ------------------------------------------------------------------

    /// Asigna un equipo al jugador humano de la ranura 0 (`None` lo libera).
    pub fn set_human_team(&mut self, team: Option<usize>) -> bool {
        self.set_human_team_slot(0, team)
    }

    /// Asigna un equipo a una ranura de jugador humano (0 o 1).
    pub fn set_human_team_slot(&mut self, slot: usize, team: Option<usize>) -> bool {
        if slot >= 2 {
            return false;
        }
        match team {
            Some(t) if t < 2 => {
                let taken = self.humans.iter().enumerate().any(|(other, human)| {
                    other != slot && human.as_ref().map(|h| h.team) == Some(t)
                });
                if taken {
                    return false;
                }
                self.humans[slot] = Some(HumanControl {
                    team: t,
                    controlled: None,
                    fixed: None,
                });
                self.select_controlled(slot);
                true
            }
            _ => {
                self.humans[slot] = None;
                self.pending_inputs[slot] = PlayerInput::default();
                false
            }
        }
    }

    pub fn human_team(&self) -> Option<usize> {
        self.human_team_slot(0)
    }

    pub fn human_team_slot(&self, slot: usize) -> Option<usize> {
        self.humans
            .get(slot)
            .and_then(|human| human.as_ref())
            .map(|human| human.team)
    }

    pub fn human_count(&self) -> usize {
        self.humans.iter().filter(|human| human.is_some()).count()
    }

    pub fn controlled_player(&self) -> Option<PlayerId> {
        let team = self.human_team()?;
        let index = self.controlled_index()?;
        Some(self.teams[team].players[index].player_id)
    }

    pub fn controlled_index(&self) -> Option<usize> {
        self.controlled_index_slot(0)
    }

    pub fn controlled_index_slot(&self, slot: usize) -> Option<usize> {
        self.humans.get(slot)?.as_ref()?.controlled
    }

    /// Fija el control al jugador actual de la ranura (modo jugador único).
    pub fn lock_human_player(&mut self, slot: usize) -> Option<PlayerId> {
        let team = self.human_team_slot(slot)?;
        let index = self.controlled_index_slot(slot)?;
        let id = self.teams[team].players[index].player_id;
        if let Some(human) = self.humans.get_mut(slot).and_then(|h| h.as_mut()) {
            human.fixed = Some(id);
        }
        Some(id)
    }

    pub fn unlock_human_player(&mut self, slot: usize) {
        if let Some(human) = self.humans.get_mut(slot).and_then(|h| h.as_mut()) {
            human.fixed = None;
        }
    }

    pub fn fixed_human_player(&self, slot: usize) -> Option<PlayerId> {
        self.humans.get(slot)?.as_ref()?.fixed
    }

    /// Sustituciones que le quedan a un equipo.
    pub fn remaining_substitutions(&self, team: usize) -> u8 {
        self.teams
            .get(team)
            .map(|t| t.max_subs.saturating_sub(t.subs_used))
            .unwrap_or(0)
    }

    /// Jugadores disponibles en el banco de un equipo.
    pub fn bench_players(&self, team: usize) -> Vec<PlayerId> {
        self.teams
            .get(team)
            .map(|t| {
                t.bench_indices()
                    .into_iter()
                    .map(|i| t.players[i].player_id)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Sustitución manual (la usa el jugador humano).
    pub fn substitute(
        &mut self,
        team: usize,
        out: PlayerId,
        incoming: PlayerId,
    ) -> Result<(), String> {
        if team >= 2 {
            return Err("equipo inválido".into());
        }
        let out_index = self.teams[team]
            .players
            .iter()
            .position(|p| p.player_id == out)
            .ok_or("jugador saliente inexistente")?;
        let in_index = self.teams[team]
            .players
            .iter()
            .position(|p| p.player_id == incoming)
            .ok_or("jugador entrante inexistente")?;
        if !self.teams[team].players[out_index].on_pitch
            || self.teams[team].players[in_index].on_pitch
        {
            return Err("el saliente debe estar en cancha y el entrante en el banco".into());
        }
        if self.teams[team].subs_used >= self.teams[team].max_subs {
            return Err("no quedan sustituciones".into());
        }
        self.do_substitution(team, out_index, in_index);
        Ok(())
    }

    /// Sustitución automática razonable: el más cansado por el mejor del banco.
    /// Devuelve (sale, entra) si se hizo.
    pub fn quick_substitution(&mut self, team: usize) -> Option<(PlayerId, PlayerId)> {
        if team >= 2 || self.teams[team].subs_used >= self.teams[team].max_subs {
            return None;
        }
        let bench = self.teams[team].bench_indices();
        if bench.is_empty() {
            return None;
        }
        let out = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .min_by(|(_, a), (_, b)| {
                a.stamina
                    .partial_cmp(&b.stamina)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)?;
        let incoming = bench
            .into_iter()
            .max_by_key(|i| self.teams[team].players[*i].overall())?;
        let out_id = self.teams[team].players[out].player_id;
        let in_id = self.teams[team].players[incoming].player_id;
        self.do_substitution(team, out, incoming);
        Some((out_id, in_id))
    }

    /// Encola la entrada del jugador humano de la ranura 0.
    pub fn apply_input(&mut self, input: PlayerInput) {
        self.apply_input_slot(0, input);
    }

    pub fn apply_input_slot(&mut self, slot: usize, input: PlayerInput) {
        if let Some(pending) = self.pending_inputs.get_mut(slot) {
            pending.merge(input);
        }
    }

    fn select_controlled(&mut self, slot: usize) {
        let Some(team) = self.human_team_slot(slot) else {
            return;
        };
        // Modo jugador fijo: no se cambia de control mientras siga en cancha.
        if let Some(fixed_id) = self.humans[slot].as_ref().and_then(|h| h.fixed) {
            if let Some(index) = self.teams[team]
                .players
                .iter()
                .position(|p| p.player_id == fixed_id)
            {
                let available = {
                    let player = &self.teams[team].players[index];
                    player.on_pitch && !player.sent_off
                };
                if available {
                    if let Some(human) = self.humans[slot].as_mut() {
                        human.controlled = Some(index);
                    }
                    return;
                }
            }
            if let Some(human) = self.humans[slot].as_mut() {
                human.fixed = None;
            }
        }
        // Con la pelota, se controla al que la tiene.
        if let Some(owner) = self.ball.owner {
            if owner.team == team && self.teams[team].players[owner.player].on_pitch {
                if let Some(human) = self.humans[slot].as_mut() {
                    human.controlled = Some(owner.player);
                }
                return;
            }
        }
        let current_valid = self
            .controlled_index_slot(slot)
            .map(|index| {
                let player = &self.teams[team].players[index];
                player.on_pitch && !player.sent_off
            })
            .unwrap_or(false);
        if current_valid {
            return;
        }
        // La selección automática prefiere jugadores de campo: al arquero se
        // llega cambiando con el botón de cambio (dentro del área) o si la tiene.
        let best = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance_sq(self.ball.pos)
                    .partial_cmp(&b.pos.distance_sq(self.ball.pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i);
        if let Some(human) = self.humans[slot].as_mut() {
            human.controlled = best;
        }
    }

    fn switch_controlled(&mut self, slot: usize) {
        let Some(team) = self.human_team_slot(slot) else {
            return;
        };
        let current = self.controlled_index_slot(slot);
        let in_box = geometry::in_penalty_area(self.ball.pos, self.defending_goal_side(team));
        let mut candidates: Vec<(usize, f32)> = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && (in_box || !p.is_goalkeeper()))
            .map(|(i, p)| (i, p.pos.distance_sq(self.ball.pos)))
            .collect();
        candidates.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        if candidates.is_empty() {
            return;
        }
        let next = candidates
            .iter()
            .position(|(i, _)| Some(*i) == current)
            .map(|p| (p + 1) % candidates.len())
            .unwrap_or(0);
        if let Some(human) = self.humans[slot].as_mut() {
            human.controlled = Some(candidates[next].0);
        }
    }

    /// Aplica movimiento y acciones de todos los jugadores humanos.
    fn apply_human(&mut self, dt: f32) {
        for slot in 0..2 {
            self.apply_human_slot(slot, dt);
        }
    }

    fn apply_human_slot(&mut self, slot: usize, _dt: f32) {
        let Some(team) = self.human_team_slot(slot) else {
            self.pending_inputs[slot].clear_actions();
            return;
        };
        // Al cambiar la posesión, se re-selecciona el jugador más útil.
        let current_possession = self.ball.owner.map(|o| o.team);
        if self.last_possession_teams[slot] != current_possession {
            self.last_possession_teams[slot] = current_possession;
            if current_possession != Some(team) {
                if let Some(human) = self.humans[slot].as_mut() {
                    human.controlled = None;
                }
            }
        }
        self.select_controlled(slot);

        if self.set_piece.is_some() {
            let piece_team = self.set_piece.as_ref().map(|piece| piece.team);
            if piece_team == Some(team) {
                self.handle_set_piece_input(slot);
            } else {
                self.pending_inputs[slot].clear_actions();
            }
            return;
        }

        if self.pending_inputs[slot].switch {
            self.switch_controlled(slot);
        }
        let Some(controlled) = self.controlled_index_slot(slot) else {
            self.pending_inputs[slot].clear_actions();
            return;
        };
        let input = self.pending_inputs[slot];

        if input.moving() {
            let pos = self.teams[team].players[controlled].pos;
            let target =
                geometry::clamp_to_pitch(pos + input.move_dir.normalized_or_zero() * 10.0);
            self.teams[team].players[controlled].target = target;
            self.teams[team].players[controlled].sprint = input.sprint;
        } else {
            self.teams[team].players[controlled].sprint = false;
        }

        let owner = PlayerRef {
            team,
            player: controlled,
        };
        if self.ball.owner == Some(owner) {
            let pos = self.teams[team].players[controlled].pos;
            if input.shoot {
                let distance = pos.distance(self.attacking_goal(team));
                let aim = input.move_dir.y.clamp(-1.0, 1.0);
                self.shoot_aimed_kind(owner, distance, input.shot_power, aim, input.shot_kind);
            } else if input.through {
                let aim = if input.move_dir.length_sq() > 0.01 {
                    Some(input.move_dir)
                } else {
                    None
                };
                self.through_pass_aimed(owner, aim);
            } else if input.pass {
                let receiver = if input.move_dir.length_sq() > 0.01 {
                    self.best_pass_option_towards(team, controlled, input.move_dir, true)
                } else {
                    self.best_pass_option(team, controlled, true)
                };
                if let Some(receiver) = receiver {
                    let mate_pos = self.teams[team].players[receiver].pos;
                    let distance = pos.distance(mate_pos);
                    let power = (distance * 0.75).clamp(9.0, 26.0);
                    let lift = if distance > 24.0 { 4.0 } else { 0.6 };
                    self.kick_ball(owner, mate_pos, power, lift, true, Some(receiver));
                }
            }
        } else if input.tackle {
            // Barrida: arranca el deslizamiento en la dirección de movimiento.
            let direction = if input.move_dir.length_sq() > 0.01 {
                input.move_dir.normalized_or_zero()
            } else {
                self.teams[team].players[controlled].facing
            };
            if self.teams[team].players[controlled].slide_timer <= 0.0 {
                self.teams[team].players[controlled].slide_timer = 0.6;
                self.teams[team].players[controlled].slide_dir = direction;
            }
            if let Some(opponent) = self.ball.owner {
                if opponent.team != team {
                    let controlled_pos = self.teams[team].players[controlled].pos;
                    let rival_pos = self.teams[opponent.team].players[opponent.player].pos;
                    if controlled_pos.distance(rival_pos) < 3.2 {
                        self.try_tackle_committed(team, controlled, opponent, true);
                    }
                }
            }
        }
        if input.skill {
            if self.ball.owner == Some(owner) {
                self.knock_on(owner, input.move_dir);
            } else {
                self.teams[team].players[controlled].burst_timer = 0.35;
            }
        }
        self.pending_inputs[slot].clear_actions();
    }

    /// Dirección de ataque actual del equipo (puede cambiar en el entretiempo).
    pub fn attacking_dir(&self, team: usize) -> f32 {
        self.teams[team].attacking_dir
    }

    fn defending_goal_side(&self, team: usize) -> GoalSide {
        geometry::defending_goal(self.teams[team].attacking_dir)
    }

    fn attacking_goal(&self, team: usize) -> Vec2 {
        geometry::goal_center(geometry::attacking_goal(self.teams[team].attacking_dir))
    }

    fn half_seconds(&self) -> f32 {
        (self.config.rules.match_minutes.max(10) as f32 / 2.0) * 60.0
    }

    fn half_end(&self, half: u8) -> f32 {
        let h = self.half_seconds();
        match half {
            1 => h,
            2 => 2.0 * h,
            3 => 2.0 * h + 15.0 * 60.0,
            4 => 2.0 * h + 30.0 * 60.0,
            _ => f32::MAX,
        }
    }

    fn added_time(&self) -> f32 {
        let goals = (self.teams[0].score + self.teams[1].score) as f32 * 12.0;
        let cards = (self.stats.yellow_cards[0]
            + self.stats.yellow_cards[1]
            + self.stats.red_cards[0]
            + self.stats.red_cards[1]) as f32
            * 6.0;
        let subs = (self.teams[0].subs_used + self.teams[1].subs_used) as f32 * 4.0;
        (30.0 + goals + cards + subs).clamp(30.0, 300.0)
    }

    fn event(&mut self, kind: MatchEventKind) {
        self.events.push(MatchEvent {
            minute: self.clock.minute(),
            kind,
        });
    }

    fn team_id(&self, team: usize) -> TeamId {
        self.teams[team].team_id
    }

    fn player_id(&self, team: usize, player: usize) -> PlayerId {
        self.teams[team].players[player].player_id
    }

    // ------------------------------------------------------------------
    // Bucle principal
    // ------------------------------------------------------------------

    pub fn step(&mut self, dt: f32) {
        let steps = self.fixed.advance(dt);
        for _ in 0..steps {
            self.fixed_update();
        }
    }

    pub fn simulate_to_end(&mut self) {
        let mut guard = 0u32;
        while !self.finished && guard < 400_000 {
            self.fixed_update();
            guard += 1;
        }
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn result(&self) -> Option<MatchScore> {
        if self.finished {
            Some(self.score)
        } else {
            None
        }
    }

    fn fixed_update(&mut self) {
        if self.finished {
            return;
        }
        let dt = FIXED_DT;

        match self.phase {
            MatchPhase::HalfTime => {
                self.half_time_timer -= dt;
                if self.half_time_timer <= 0.0 {
                    self.begin_restart(RestartKind::Kickoff, 1, geometry::CENTER);
                }
                return;
            }
            MatchPhase::ExtraTimeBreak => {
                self.extra_break_timer -= dt;
                if self.extra_break_timer <= 0.0 {
                    let kick = if self.clock.half == 3 { 0 } else { 1 };
                    self.begin_restart(RestartKind::Kickoff, kick, geometry::CENTER);
                }
                return;
            }
            MatchPhase::Shootout => {
                self.step_shootout(dt);
                return;
            }
            MatchPhase::SetPiece { .. } => {
                let game_dt = dt * self.time_scale;
                self.clock.elapsed += game_dt;
                self.set_piece_timer -= game_dt;
                self.update_ai(dt);
                self.move_players(dt, game_dt);
                if self.set_piece_timer <= 0.0 {
                    self.auto_take_set_piece();
                }
                self.check_clock();
                return;
            }
            MatchPhase::Finished => return,
            _ => {}
        }

        let game_dt = dt * self.time_scale;
        self.clock.elapsed += game_dt;

        match self.phase {
            MatchPhase::Kickoff { .. }
            | MatchPhase::Restart { .. }
            | MatchPhase::Penalty { .. } => {
                self.restart_timer -= game_dt;
                self.move_players(dt, game_dt);
                if self.restart_timer <= 0.0 {
                    self.execute_restart();
                }
                self.check_clock();
                return;
            }
            MatchPhase::Playing => {}
            _ => return,
        }

        self.update_ai(dt);
        self.update_referee(dt);
        self.update_momentum(dt);
        self.move_players(dt, game_dt);
        if self.ball.owner.is_none() {
            let physics = self.effective_physics();
            self.ball.step(dt, &physics);
        }
        self.update_possession();
        self.check_goalkeeper_save(dt);
        if self.check_ball_rules() {
            self.check_clock();
            return;
        }
        self.update_possession_stats(game_dt);
        self.update_substitutions(game_dt);
        self.check_clock();
    }

    // ---------------------------------------------------------------------
    // Reinicios y fases
    // ---------------------------------------------------------------------

    fn begin_restart(&mut self, kind: RestartKind, team: usize, spot: Vec2) {
        self.set_piece = None;
        self.last_passer = None;
        self.ball.pos = geometry::clamp_to_pitch(spot);
        self.ball.velocity = Vec2::ZERO;
        self.ball.height = 0.0;
        self.ball.vertical_velocity = 0.0;
        self.ball.owner = None;
        self.offside_pending = None;
        self.last_shot = None;
        self.restart_kind = kind;
        self.restart_team = team.min(1);
        self.restart_spot = spot;
        self.restart_timer = match kind {
            RestartKind::Kickoff => 1.0,
            RestartKind::ThrowIn => 0.6,
            RestartKind::GoalKick => 1.0,
            RestartKind::Corner => 1.0,
            RestartKind::FreeKick => 0.8,
            RestartKind::Penalty => 1.4,
        };
        self.phase = match kind {
            RestartKind::Kickoff => MatchPhase::Kickoff { team },
            RestartKind::Penalty => MatchPhase::Penalty { team },
            other => MatchPhase::Restart { kind: other, team },
        };
        if kind == RestartKind::Kickoff {
            self.setup_kickoff(team);
            self.event(MatchEventKind::Kickoff {
                team: self.team_id(team),
            });
        }
        if kind == RestartKind::Penalty {
            self.setup_penalty(team);
        }
    }

    fn setup_kickoff(&mut self, kicking: usize) {
        self.ball.pos = geometry::CENTER;
        for t in 0..2 {
            let dir = self.teams[t].attacking_dir;
            let goal = geometry::goal_center(self.defending_goal_side(t));
            let count = self.teams[t].players.len();
            for i in 0..count {
                let p = &self.teams[t].players[i];
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                let base = self.teams[t].formation_base(p);
                let mut pos = base;
                if dir > 0.0 {
                    pos.x = pos.x.min(geometry::CENTER.x - 1.0);
                } else {
                    pos.x = pos.x.max(geometry::CENTER.x + 1.0);
                }
                // El arquero no se aleja de su arco.
                if p.is_goalkeeper() {
                    pos = Vec2::new(
                        goal.x + dir * 2.0,
                        goal.y + (p.pos.y - goal.y).clamp(-4.0, 4.0),
                    );
                }
                self.teams[t].players[i].pos = pos;
                self.teams[t].players[i].target = pos;
                self.teams[t].players[i].vel = Vec2::ZERO;
            }
        }
        // Un delantero del equipo que saca, cerca de la pelota.
        if let Some(i) = self.pick_player(kicking, |p| !p.is_goalkeeper()) {
            self.teams[kicking].players[i].pos =
                geometry::CENTER - Vec2::new(self.teams[kicking].attacking_dir * 0.6, 0.0);
            self.teams[kicking].players[i].target = self.teams[kicking].players[i].pos;
        }
    }

    fn setup_penalty(&mut self, team: usize) {
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        let spot = geometry::penalty_spot(side);
        self.ball.pos = spot;
        let shooter = self
            .pick_player(team, |p| !p.is_goalkeeper())
            .unwrap_or(0);
        let keeper = self
            .teams
            .get(1 - team)
            .and_then(|t| t.goalkeeper_index())
            .unwrap_or(0);
        for t in 0..2 {
            let count = self.teams[t].players.len();
            for i in 0..count {
                if !self.teams[t].players[i].on_pitch || self.teams[t].players[i].sent_off {
                    continue;
                }
                if t == team && i == shooter {
                    self.teams[t].players[i].pos = spot - Vec2::new(
                        self.teams[t].attacking_dir * 0.8,
                        0.0,
                    );
                } else if t == 1 - team && i == keeper {
                    self.teams[t].players[i].pos =
                        Vec2::new(side.x(), geometry::CENTER.y);
                } else {
                    // Afuera del área: detrás de la línea del área grande.
                    let mut pos = self.teams[t].players[i].pos;
                    pos.y = pos.y.clamp(8.0, geometry::PITCH_WIDTH - 8.0);
                    match side {
                        GoalSide::Left => pos.x = pos.x.max(geometry::PENALTY_AREA_DEPTH + 2.0),
                        GoalSide::Right => {
                            pos.x = pos.x.min(geometry::PITCH_LENGTH - geometry::PENALTY_AREA_DEPTH - 2.0)
                        }
                    }
                    self.teams[t].players[i].pos = pos;
                }
                self.teams[t].players[i].target = self.teams[t].players[i].pos;
                self.teams[t].players[i].vel = Vec2::ZERO;
            }
        }
    }

    fn execute_restart(&mut self) {
        let human_set_piece = self
            .humans
            .iter()
            .any(|human| human.as_ref().map(|h| h.team) == Some(self.restart_team))
            && matches!(
                self.restart_kind,
                RestartKind::Penalty
                    | RestartKind::FreeKick
                    | RestartKind::Corner
                    | RestartKind::ThrowIn
                    | RestartKind::GoalKick
            );
        if human_set_piece {
            self.enter_set_piece();
            return;
        }
        match self.restart_kind {
            RestartKind::Penalty => {
                self.take_penalty(self.restart_team);
            }
            RestartKind::Kickoff => {
                let team = self.restart_team;
                if let Some(i) = self.pick_player(team, |p| !p.is_goalkeeper()) {
                    self.give_ball_to(team, i);
                }
                self.phase = MatchPhase::Playing;
            }
            _ => {
                let team = self.restart_team;
                let taker = if self.restart_kind == RestartKind::GoalKick {
                    self.teams[team].goalkeeper_index()
                } else {
                    self.nearest_player(team, self.restart_spot)
                };
                if let Some(i) = taker {
                    let spot = self.restart_spot;
                    self.teams[team].players[i].pos = geometry::clamp_to_pitch(
                        spot + Vec2::new(self.teams[team].attacking_dir * -0.4, 0.0),
                    );
                    self.give_ball_to(team, i);
                }
                self.phase = MatchPhase::Playing;
            }
        }
    }

    /// Si hay una set piece humana: (posición del balón, dirección de apuntado,
    /// segundos restantes antes del saque automático).
    pub fn set_piece_state(&self) -> Option<(Vec2, Vec2, f32)> {
        self.set_piece
            .as_ref()
            .map(|piece| (self.ball.pos, piece.aim, self.set_piece_timer))
    }

    pub fn set_piece_kind(&self) -> Option<RestartKind> {
        self.set_piece.as_ref().map(|piece| piece.kind)
    }

    fn nearest_outfield(&self, team: usize, point: Vec2) -> Option<usize> {
        self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance_sq(point)
                    .partial_cmp(&b.pos.distance_sq(point))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
    }

    /// Prepara un tiro libre, córner o penal para que lo ejecute el humano.
    fn enter_set_piece(&mut self) {
        let kind = self.restart_kind;
        if kind == RestartKind::FreeKick {
            self.setup_wall(self.restart_team);
        }
        let team = self.restart_team;
        let spot = self.restart_spot;

        if kind == RestartKind::Penalty {
            self.setup_penalty(team);
        }
        let taker = if kind == RestartKind::GoalKick {
            self.teams[team].goalkeeper_index().unwrap_or(0)
        } else {
            self.nearest_outfield(team, spot).unwrap_or(0)
        };
        let dir = self.teams[team].attacking_dir;
        let behind = spot - Vec2::new(dir, 0.0).normalized_or(Vec2::X) * 0.9;
        self.teams[team].players[taker].pos = geometry::clamp_to_pitch(behind);
        self.teams[team].players[taker].target = self.teams[team].players[taker].pos;
        self.teams[team].players[taker].vel = Vec2::ZERO;
        self.give_ball_to(team, taker);
        self.ball.pos = spot;

        let goal = self.attacking_goal(team);
        let aim = (goal - spot).normalized_or(Vec2::new(dir, 0.0));
        self.set_piece = Some(SetPieceState {
            kind,
            team,
            taker,
            aim,
        });
        self.set_piece_timer = match kind {
            RestartKind::ThrowIn => 5.0,
            RestartKind::GoalKick => 6.0,
            _ => 8.0,
        };
        self.phase = MatchPhase::SetPiece { team, kind };
        if let Some(slot) = self
            .humans
            .iter()
            .position(|human| human.as_ref().map(|h| h.team) == Some(team))
        {
            if let Some(human) = self.humans[slot].as_mut() {
                human.controlled = Some(taker);
            }
        }
    }

    fn handle_set_piece_input(&mut self, slot: usize) {
        let Some((kind, team, taker, mut aim)) = self
            .set_piece
            .as_ref()
            .map(|piece| (piece.kind, piece.team, piece.taker, piece.aim))
        else {
            return;
        };
        if self.pending_inputs[slot].moving() {
            aim = self.pending_inputs[slot].move_dir.normalized_or(aim);
        }
        if let Some(piece) = self.set_piece.as_mut() {
            piece.aim = aim;
        }
        let shoot = self.pending_inputs[slot].shoot;
        let pass = self.pending_inputs[slot].pass;
        let power = self.pending_inputs[slot].shot_power.clamp(0.15, 1.0);
        if shoot || pass {
            self.take_set_piece(kind, team, taker, aim, if shoot { power } else { 0.35 }, pass);
            self.set_piece = None;
            self.phase = MatchPhase::Playing;
        }
        self.pending_inputs[slot].clear_actions();
    }

    /// Arma la barrera defensiva a 9.15 m del balón en un tiro libre.
    fn setup_wall(&mut self, attacking: usize) {
        let defending = 1 - attacking;
        let ball = self.ball.pos;
        let goal = geometry::goal_center(self.defending_goal_side(defending));
        let to_goal = (goal - ball).normalized_or(Vec2::new(-1.0, 0.0));
        let wall_center = ball + to_goal * 9.15;
        let side = to_goal.perp();
        let mut candidates: Vec<(usize, f32)> = self.teams[defending]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|(i, p)| (i, p.pos.distance_sq(wall_center)))
            .collect();
        candidates.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        for (offset, (index, _)) in candidates.into_iter().take(3).enumerate() {
            let lateral = (offset as f32 - 1.0) * 1.1;
            let spot = geometry::clamp_to_pitch(wall_center + side * lateral);
            let player = &mut self.teams[defending].players[index];
            player.pos = spot;
            player.target = spot;
            player.vel = Vec2::ZERO;
        }
    }

    fn take_set_piece(
        &mut self,
        kind: RestartKind,
        team: usize,
        taker: usize,
        aim: Vec2,
        power: f32,
        is_pass: bool,
    ) {
        let owner = PlayerRef {
            team,
            player: taker,
        };
        let pos = self.teams[team].players[taker].pos;
        let goal = self.attacking_goal(team);
        let goal_side = geometry::attacking_goal(self.teams[team].attacking_dir);

        match kind {
            RestartKind::Penalty => {
                let distance = pos.distance(goal);
                self.shoot_aimed(owner, distance, power, aim.y.clamp(-1.0, 1.0));
            }
            RestartKind::Corner => {
                let target = Vec2::new(
                    match goal_side {
                        GoalSide::Left => 6.0,
                        GoalSide::Right => geometry::PITCH_LENGTH - 6.0,
                    },
                    (geometry::PITCH_WIDTH / 2.0 + aim.y.clamp(-1.0, 1.0) * 7.0)
                        .clamp(8.0, geometry::PITCH_WIDTH - 8.0),
                );
                let distance = pos.distance(target);
                self.kick_ball(
                    owner,
                    target,
                    (10.0 + distance * 0.45).clamp(12.0, 22.0),
                    6.0,
                    true,
                    None,
                );
            }
            RestartKind::FreeKick => {
                let distance = pos.distance(goal);
                if is_pass {
                    if let Some(receiver) = self.best_pass_option(team, taker, true) {
                        let mate_pos = self.teams[team].players[receiver].pos;
                        let d = pos.distance(mate_pos);
                        self.kick_ball(
                            owner,
                            mate_pos,
                            (d * 0.75).clamp(9.0, 24.0),
                            0.5,
                            true,
                            Some(receiver),
                        );
                    }
                } else if distance < 32.0 {
                    self.shoot_aimed(owner, distance, power, aim.y.clamp(-1.0, 1.0));
                } else {
                    let target = Vec2::new(
                        match goal_side {
                            GoalSide::Left => 12.0,
                            GoalSide::Right => geometry::PITCH_LENGTH - 12.0,
                        },
                        (geometry::PITCH_WIDTH / 2.0 + aim.y.clamp(-1.0, 1.0) * 8.0)
                            .clamp(8.0, geometry::PITCH_WIDTH - 8.0),
                    );
                    let distance = pos.distance(target);
                    self.kick_ball(
                        owner,
                        target,
                        (10.0 + distance * 0.4).clamp(12.0, 24.0),
                        5.5,
                        true,
                        None,
                    );
                }
            }
            RestartKind::ThrowIn => {
                let target = geometry::clamp_to_pitch(pos + aim * (14.0 + power * 16.0));
                self.kick_ball(owner, target, 10.0 + power * 10.0, 4.5, true, None);
            }
            RestartKind::GoalKick => {
                if is_pass {
                    if let Some(receiver) = self.best_pass_option(team, taker, true) {
                        let mate_pos = self.teams[team].players[receiver].pos;
                        let distance = pos.distance(mate_pos);
                        self.kick_ball(
                            owner,
                            mate_pos,
                            (distance * 0.8).clamp(10.0, 26.0),
                            1.0,
                            true,
                            Some(receiver),
                        );
                    }
                } else {
                    let target = geometry::clamp_to_pitch(pos + aim * 55.0);
                    self.kick_ball(owner, target, 30.0, 7.0, true, None);
                }
            }
            _ => {}
        }
    }

    fn auto_take_set_piece(&mut self) {
        let Some((kind, team, taker)) = self
            .set_piece
            .as_ref()
            .map(|piece| (piece.kind, piece.team, piece.taker))
        else {
            return;
        };
        let goal = self.attacking_goal(team);
        let aim = (goal - self.teams[team].players[taker].pos).normalized_or(Vec2::X);
        self.take_set_piece(kind, team, taker, aim, 0.6, false);
        self.set_piece = None;
        self.phase = MatchPhase::Playing;
    }

    fn give_ball_to(&mut self, team: usize, player: usize) {
        self.ball.owner = Some(PlayerRef { team, player });
        self.ball.last_touch = Some(PlayerRef { team, player });
        self.ball.velocity = Vec2::ZERO;
        self.ball.height = 0.0;
        self.ball.vertical_velocity = 0.0;
        self.teams[team].players[player].touches += 1;
        self.last_shot = None;
    }

    // ---------------------------------------------------------------------
    // IA
    // ---------------------------------------------------------------------

    fn update_ai(&mut self, dt: f32) {
        for t in 0..2 {
            for p in self.teams[t].players.iter_mut() {
                p.action_cooldown = (p.action_cooldown - dt).max(0.0);
                p.tackle_cooldown = (p.tackle_cooldown - dt).max(0.0);
                p.run_timer = (p.run_timer - dt).max(0.0);
                p.kick_timer = (p.kick_timer - dt).max(0.0);
                p.burst_timer = (p.burst_timer - dt).max(0.0);
                p.jump_timer = (p.jump_timer - dt).max(0.0);
                p.dive_timer = (p.dive_timer - dt).max(0.0);
                p.slide_timer = (p.slide_timer - dt).max(0.0);
            }
        }

        let ball_pos = self.ball.pos;
        let possession = self.ball.owner.map(|o| o.team);

        let mut chaser = [None::<usize>; 2];
        for t in 0..2 {
            let mut best: Option<(usize, f32)> = None;
            let defending_side = self.defending_goal_side(t);
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                if p.is_goalkeeper()
                    && !geometry::in_penalty_area(ball_pos, defending_side)
                {
                    continue;
                }
                let d = p.pos.distance_sq(ball_pos);
                if best.map(|(_, bd)| d < bd).unwrap_or(true) {
                    best = Some((i, d));
                }
            }
            chaser[t] = best.map(|(i, _)| i);
        }

        if let Some(owner) = self.ball.owner {
            let human_owner = self.humans.iter().any(|human| {
                human
                    .as_ref()
                    .map(|h| h.team == owner.team && h.controlled == Some(owner.player))
                    .unwrap_or(false)
            });
            if !human_owner {
                self.owner_decision(owner, dt);
            }
        }

        let owner_ref = self.ball.owner;
        for t in 0..2 {
            let count = self.teams[t].players.len();
            for i in 0..count {
                if !self.teams[t].players[i].on_pitch || self.teams[t].players[i].sent_off {
                    continue;
                }
                if let Some(o) = owner_ref {
                    if o.team == t && o.player == i {
                        continue;
                    }
                }
                let target = self.compute_target(t, i, chaser[t], possession);
                let player = &mut self.teams[t].players[i];
                player.target = target;
                player.sprint = player.pos.distance(target) > 6.0;
            }
        }

        // En una set piece, los rivales deben mantenerse a distancia.
        let set_piece_team = self.set_piece.as_ref().map(|piece| piece.team);
        if let Some(piece_team) = set_piece_team {
            let ball_pos = self.ball.pos;
            for t in 0..2 {
                if t == piece_team {
                    continue;
                }
                for player in self.teams[t].players.iter_mut() {
                    if player.on_pitch && !player.sent_off {
                        let distance = player.pos.distance(ball_pos);
                        if distance < 9.15 {
                            player.target = geometry::clamp_to_pitch(
                                ball_pos
                                    + (player.pos - ball_pos).normalized_or(Vec2::X) * 11.0,
                            );
                        }
                    }
                }
            }
        }

        if self.set_piece.is_none() {
            for t in 0..2 {
                if let (Some(ci), Some(owner)) = (chaser[t], self.ball.owner) {
                    if owner.team != t {
                        let rival_pos = self.teams[owner.team].players[owner.player].pos;
                        let distance = self.teams[t].players[ci].pos.distance(rival_pos);
                        if distance < self.config.physics.tackle_radius {
                            self.try_tackle(t, ci, owner);
                        } else if distance < 4.0
                            && self.teams[t].players[ci].slide_timer <= 0.0
                            && self.rng.chance(0.06 * dt * 60.0)
                        {
                            // Barrida de la IA cuando está cerca pero no llega.
                            let direction = (rival_pos - self.teams[t].players[ci].pos)
                                .normalized_or(Vec2::X);
                            self.teams[t].players[ci].slide_timer = 0.6;
                            self.teams[t].players[ci].slide_dir = direction;
                        }
                    }
                }
            }
        }

        self.apply_human(dt);
    }

    fn compute_target(
        &self,
        team: usize,
        index: usize,
        chaser: Option<usize>,
        possession: Option<usize>,
    ) -> Vec2 {
        let p = &self.teams[team].players[index];
        let dir = self.teams[team].attacking_dir;
        let ball = self.ball.pos;

        if p.is_goalkeeper() {
            let side = self.defending_goal_side(team);
            let goal = geometry::goal_center(side);
            let in_box = geometry::in_penalty_area(ball, side);
            // Sale a cortar el balón suelto si llega antes que el rival.
            let rival_distance = self.nearest_opponent_distance(team, ball);
            let loose = self.ball.owner.is_none();
            let can_reach = p.pos.distance(ball) <= rival_distance + 2.0;
            if in_box && (p.pos.distance(ball) < 8.0 || (loose && can_reach)) {
                return geometry::clamp_to_pitch(ball);
            }
            // Se para sobre la línea pelota-arco, saliendo según la distancia.
            let distance = ball.distance(goal);
            let depth = (2.0 + (40.0 - distance.min(40.0)) * 0.08).clamp(1.5, 5.0);
            let t = (depth / distance.max(1.0)).clamp(0.02, 0.35);
            let mut pos = goal.lerp(ball, t);
            pos.y = pos.y.clamp(goal.y - 5.0, goal.y + 5.0);
            return geometry::clamp_to_pitch(pos);
        }

        let has_possession = possession == Some(team);
        let mut base = self.tactical_base(team, p, has_possession);
        // Con el rival en su propio campo, la línea se adelanta y comprime.
        if !has_possession && possession.is_some() {
            let opponent_half = (ball.x - geometry::CENTER.x) * dir > 0.0;
            if opponent_half && p.role != crate::ai::AiRole::Attacker {
                base += Vec2::new(dir * 4.0, 0.0);
            }
        }

        if Some(index) == chaser {
            if has_possession {
                return geometry::clamp_to_pitch(ball - Vec2::new(dir * 4.0, 0.0));
            }
            return self.intercept_point(p.pos, p.effective_speed());
        }

        if has_possession {
            let ball_shift = Vec2::new(
                (ball.x - geometry::CENTER.x) * 0.30,
                (ball.y - geometry::CENTER.y) * 0.25,
            );
            let mut target = base + ball_shift + Vec2::new(dir * 6.0, 0.0);
            if p.role == crate::ai::AiRole::Attacker {
                let run = if p.run_timer > 0.0 { 12.0 } else { 5.0 };
                let line = self.opponent_offside_line(team);
                let desired_x = if dir > 0.0 {
                    (line - 1.5)
                        .clamp(2.0, geometry::PITCH_LENGTH - 2.0)
                        .min(base.x + run)
                } else {
                    (line + 1.5)
                        .clamp(2.0, geometry::PITCH_LENGTH - 2.0)
                        .max(base.x - run)
                };
                target.x = desired_x;
                // Buscar canal si está marcado.
                if let Some(mark) = self.nearest_opponent(team, p.pos) {
                    if mark.pos.distance(p.pos) < 4.0 {
                        let side = if p.pos.y > mark.pos.y { 1.0 } else { -1.0 };
                        target.y += side * 6.0;
                    }
                }
            } else if p.run_timer > 0.0 {
                // Un mediocampista que pasó sigue de largo.
                target += Vec2::new(dir * 8.0, 0.0);
            }
            let advanced = (ball.x - geometry::CENTER.x) * dir > 12.0;
            if advanced {
                // Laterales que se suman al ataque por su banda.
                if matches!(
                    p.position,
                    rb_data::Position::Lb | rb_data::Position::Rb
                ) {
                    let same_side = (p.pos.y - geometry::CENTER.y)
                        * (ball.y - geometry::CENTER.y)
                        > 0.0;
                    if same_side {
                        target += Vec2::new(dir * 9.0, 0.0);
                    }
                }
                // Un volante llega al área como segunda línea.
                if p.role == crate::ai::AiRole::Midfielder {
                    target += Vec2::new(dir * 5.0, 0.0);
                }
            }
            return geometry::clamp_to_pitch(target);
        }

        if possession.is_some() {
            // Cobertura: el segundo defensor más cercano se ubica entre la
            // pelota y el arco propio.
            if p.position.is_defender() && self.is_second_closest_defender(team, index) {
                let own_goal = geometry::goal_center(self.defending_goal_side(team));
                let cover =
                    ball + (own_goal - ball).normalized_or(Vec2::new(-dir, 0.0)) * 8.0;
                return geometry::clamp_to_pitch(cover);
            }
            // Defender: marcar al rival más cercano, quedando del lado del arco.
            if let Some(mark) = self.marking_target(team, base) {
                let own_goal = geometry::goal_center(self.defending_goal_side(team));
                let goal_side =
                    mark.pos + (own_goal - mark.pos).normalized_or(Vec2::new(-dir, 0.0)) * 2.0;
                let pressing = self.teams[team].tactics.pressing as f32;
                let weight = (0.30 + pressing / 250.0).clamp(0.25, 0.65);
                let target = base.lerp(goal_side, weight);
                return geometry::clamp_to_pitch(target);
            }
        }

        base
    }

    /// Punto estimado donde un jugador puede interceptar el balón.
    ///
    /// Itera unas pocas veces: con la distancia al balón en el tiempo `t` se
    /// estima la posición futura (el balón frena por fricción) y se recalcula
    /// el tiempo que tardaría el jugador en llegar ahí.
    fn intercept_point(&self, player_pos: Vec2, speed: f32) -> Vec2 {
        let ball = self.ball.pos;
        let velocity = self.ball.velocity;
        if velocity.length_sq() < 0.01 || speed <= 0.1 {
            return ball;
        }
        let friction =
            self.config.physics.ball_friction * self.weather.ball_friction_factor();
        let mut t = player_pos.distance(ball) / speed;
        for _ in 0..4 {
            let decay = (1.0 - friction * t * 0.5).clamp(0.15, 1.0);
            let future = ball + velocity * (t * decay);
            t = player_pos.distance(future) / speed;
        }
        let decay = (1.0 - friction * t * 0.5).clamp(0.15, 1.0);
        geometry::clamp_to_pitch(ball + velocity * (t * decay))
    }

    /// Objetivo de marcación: prioriza rivales que se están desmarcando.
    fn marking_target(&self, team: usize, point: Vec2) -> Option<&MatchPlayer> {
        let other = 1 - team;
        self.teams[other]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
            .min_by(|a, b| {
                let score = |p: &MatchPlayer| {
                    p.pos.distance(point) - p.run_timer.min(1.0) * 4.0
                };
                score(a)
                    .partial_cmp(&score(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    fn nearest_opponent(&self, team: usize, point: Vec2) -> Option<&MatchPlayer> {
        let other = 1 - team;
        self.teams[other]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
            .min_by(|a, b| {
                a.pos
                    .distance_sq(point)
                    .partial_cmp(&b.pos.distance_sq(point))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    fn nearest_opponent_distance(&self, team: usize, point: Vec2) -> f32 {
        self.nearest_opponent(team, point)
            .map(|p| p.pos.distance(point))
            .unwrap_or(30.0)
    }

    /// Si el defensor es el segundo más cercano a la pelota (el que cubre).
    fn is_second_closest_defender(&self, team: usize, index: usize) -> bool {
        let mut defenders: Vec<(usize, f32)> = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && p.position.is_defender())
            .map(|(i, p)| (i, p.pos.distance_sq(self.ball.pos)))
            .collect();
        defenders.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        defenders
            .get(1)
            .map(|(i, _)| *i == index)
            .unwrap_or(false)
    }

    /// Posición base ajustada por táctica: amplitud, altura de línea, presión y
    /// trampa de offside.
    fn tactical_base(&self, team: usize, player: &MatchPlayer, has_possession: bool) -> Vec2 {
        let tactics = &self.teams[team].tactics;
        let dir = self.teams[team].attacking_dir;
        let mut base = self.teams[team].formation_base(player);
        base.y = geometry::PITCH_WIDTH / 2.0
            + (base.y - geometry::PITCH_WIDTH / 2.0)
                * (0.75 + tactics.width as f32 / 100.0 * 0.5);
        let attack_shift = (tactics.attacking as f32 - 50.0) / 50.0 * 6.0;
        let line_shift = (tactics.defensive_line as f32 - 50.0) / 50.0 * 5.0;
        let trap_shift = if tactics.offside_trap && !has_possession {
            3.0
        } else {
            0.0
        };
        // Actitud según marcador y tiempo: el que necesita el gol se adelanta y
        // el que va ganando sobre el final se repliega.
        let urgency = self.urgency(team);
        base.x += dir * urgency * 7.0;
        base.x += dir
            * if has_possession {
                attack_shift + line_shift * 0.5
            } else {
                line_shift * 0.8 + trap_shift
            };
        geometry::clamp_to_pitch(base)
    }

    /// Necesidad de gol del equipo (-1 va cómodo .. 1 urgido), según resultado
    /// y minuto del partido.
    pub fn urgency(&self, team: usize) -> f32 {
        let own = self.teams[team].score as f32;
        let rival = self.teams[1 - team].score as f32;
        let total = self.config.rules.match_minutes.max(10) as f32;
        let progress = (self.clock.minute() / total).clamp(0.0, 1.0);
        let diff = rival - own;
        (diff * (0.25 + progress * 0.6)).clamp(-1.0, 1.0)
    }

    fn pick_player(
        &self,
        team: usize,
        filter: impl Fn(&MatchPlayer) -> bool,
    ) -> Option<usize> {
        let mut best: Option<(usize, u8)> = None;
        for (i, p) in self.teams[team].players.iter().enumerate() {
            if !p.on_pitch || p.sent_off || !filter(p) {
                continue;
            }
            let ov = p.overall();
            if best.map(|(_, b)| ov > b).unwrap_or(true) {
                best = Some((i, ov));
            }
        }
        best.map(|(i, _)| i)
    }

    fn nearest_player(&self, team: usize, point: Vec2) -> Option<usize> {
        self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off)
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance_sq(point)
                    .partial_cmp(&b.pos.distance_sq(point))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
    }

    fn owner_decision(&mut self, owner: PlayerRef, dt: f32) {
        let (pos, cooldown, is_gk, team, index) = {
            let p = &self.teams[owner.team].players[owner.player];
            (p.pos, p.action_cooldown, p.is_goalkeeper(), owner.team, owner.player)
        };
        if cooldown > 0.0 {
            return;
        }
        let goal = self.attacking_goal(team);
        let own_goal = geometry::goal_center(self.defending_goal_side(team));
        let distance = pos.distance(goal);
        let own_third = pos.distance(own_goal) < 35.0;
        let pressure = self.nearest_opponent_distance(team, pos);
        let dir = self.teams[team].attacking_dir;

        // Encerrado en el propio tercio: despejar largo.
        if own_third && pressure < 2.5 && self.rng.chance(2.0 * dt) {
            let target = Vec2::new(
                geometry::CENTER.x + dir * 30.0,
                self.rng.range_f32(8.0, geometry::PITCH_WIDTH - 8.0),
            );
            self.kick_ball(owner, target, 30.0, 6.0, false, None);
            self.teams[team].players[index].action_cooldown = 0.5;
            return;
        }

        if is_gk {
            // El arquero despeja o pasa rápido.
            if let Some(receiver) = self.best_pass_option(team, index, true) {
                let target = self.teams[team].players[receiver].pos;
                self.kick_ball(owner, target, 18.0, 2.0, true, Some(receiver));
            } else {
                let target = Vec2::new(
                    (geometry::PITCH_LENGTH / 2.0) + dir * 20.0,
                    self.rng.range_f32(10.0, geometry::PITCH_WIDTH - 10.0),
                );
                self.kick_ball(owner, target, 28.0, 6.0, false, None);
            }
            self.teams[team].players[index].action_cooldown = 0.8;
            return;
        }

        // Remate: dentro del área se remata casi de inmediato; cerca del arco
        // con espacios también se intenta. Lejos, se prioriza jugar.
        let in_box = geometry::in_penalty_area(
            pos,
            geometry::attacking_goal(self.teams[team].attacking_dir),
        );
        if distance < 30.0 {
            let finishing = self.teams[team].players[index].attributes.finishing as f32;
            let attacking = self.teams[team].tactics.attacking as f32;
            let attack_factor = 0.8 + attacking / 100.0 * 0.4;
            // Desde ángulos malos conviene más centrar o pasar.
            let angle = self.shot_angle_quality(team, pos);
            let shoot_rate = (if in_box {
                2.0
            } else if distance < 24.0 && pressure > 0.8 {
                0.5 + (finishing / 99.0) * 0.8
            } else {
                0.1
            }) * attack_factor
                * (0.25 + angle * 0.9)
                * (1.0 + self.urgency(team).max(0.0) * 0.8);
            if self.rng.chance(shoot_rate * dt) {
                self.shoot(owner, distance);
                return;
            }
        }

        // Centro desde la banda en el tercio ofensivo.
        let in_final_third = (pos.x - geometry::CENTER.x) * dir > 20.0;
        let wide = (pos.y - geometry::CENTER.y).abs() > 16.0;
        if in_final_third && wide && distance < 38.0 && self.rng.chance(1.5 * dt) {
            self.cross(owner);
            return;
        }

        // Centro raso atrás desde la línea de fondo.
        let byline = if dir > 0.0 {
            pos.x > geometry::PITCH_LENGTH - 12.0
        } else {
            pos.x < 12.0
        };
        if byline && wide && self.rng.chance(2.0 * dt) {
            self.cutback(owner);
            return;
        }

        // Pase.
        let tempo_factor =
            0.75 + self.teams[team].tactics.tempo as f32 / 100.0 * 0.5;
        let pass_rate = if pressure < 2.0 {
            1.2 * tempo_factor
        } else {
            0.25 * tempo_factor
        };
        if self.rng.chance(pass_rate * dt) {
            if let Some(receiver) = self.best_pass_option(team, index, false) {
                let mate_pos = self.teams[team].players[receiver].pos;
                let d = pos.distance(mate_pos);
                let power = (d * 0.75).clamp(9.0, 26.0);
                let lift = if d > 24.0 { 4.0 } else { 0.6 };
                self.kick_ball(owner, mate_pos, power, lift, true, Some(receiver));
                return;
            }
        }

        // Cambio de banda si el otro sector queda libre.
        if self.rng.chance(0.30 * dt) && self.switch_play(owner) {
            return;
        }

        // Pase filtrado ocasional si hay un compañero que rompe líneas.
        if self.rng.chance(0.35 * dt) {
            self.through_pass(owner);
            return;
        }

        // Toque de gambeta ocasional para salir de la marca.
        if pressure < 2.2 && self.rng.chance(0.4 * dt) {
            self.knock_on(owner, Vec2::ZERO);
            return;
        }

        // Regate: avanzar hacia el arco esquivando la presión.
        let mut desired = (goal - pos).normalized_or(Vec2::new(dir, 0.0));
        if pressure < 2.5 {
            let avoid = (pos - self.nearest_opponent_pos(team, pos))
                .normalized_or(Vec2::Y);
            desired = (desired + avoid * 0.8).normalized_or(desired);
        }
        let target = geometry::clamp_to_pitch(pos + desired * 5.0);
        self.teams[team].players[index].target = target;
        self.teams[team].players[index].action_cooldown = 0.15;
    }

    fn nearest_opponent_pos(&self, team: usize, point: Vec2) -> Vec2 {
        self.nearest_opponent(team, point)
            .map(|p| p.pos)
            .unwrap_or(point + Vec2::X)
    }

    fn best_pass_option(&self, team: usize, passer: usize, include_backward: bool) -> Option<usize> {
        let p = &self.teams[team].players[passer];
        let dir = self.teams[team].attacking_dir;
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == passer || !mate.on_pitch || mate.sent_off || mate.must_leave() {
                continue;
            }
            let delta = mate.pos - p.pos;
            let dist = delta.length();
            if dist < 3.0 || dist > 48.0 {
                continue;
            }
            let forward = delta.x * dir;
            if !include_backward && forward < -10.0 {
                continue;
            }
            let openness = self.nearest_opponent_distance(team, mate.pos).min(14.0);
            let lane = self.pass_lane_clear(team, p.pos, mate.pos);
            let progress = (mate.pos.x - p.pos.x) * dir;
            let mut score = forward * 0.6 + openness * 1.0 - dist * 0.08 + progress * 0.2;
            if mate.position.is_forward() {
                score += 2.0;
            }
            if !lane {
                score -= 12.0;
            }
            // Uno-dos: si el compañero acaba de pasar y sigue de largo, devolverle.
            if lane && forward > 2.0 && mate.run_timer > 0.0 {
                score += 8.0;
            }
            if self.is_offside_position(team, i) {
                score -= 6.0;
            }
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        best.filter(|(_, s)| *s > 0.0).map(|(i, _)| i)
    }

    /// Como [`Self::best_pass_option`], pero prioriza compañeros en la
    /// dirección que está mirando el jugador.
    fn best_pass_option_towards(
        &self,
        team: usize,
        passer: usize,
        direction: Vec2,
        include_backward: bool,
    ) -> Option<usize> {
        let from = self.teams[team].players[passer].pos;
        let aim = direction.normalized_or(Vec2::X);
        let dir = self.teams[team].attacking_dir;
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == passer || !mate.on_pitch || mate.sent_off || mate.must_leave() {
                continue;
            }
            let delta = mate.pos - from;
            let dist = delta.length();
            if dist < 3.0 || dist > 48.0 {
                continue;
            }
            let alignment = delta.normalized_or(aim).dot(aim);
            if alignment < 0.25 {
                continue;
            }
            let forward = delta.x * dir;
            if !include_backward && forward < -10.0 {
                continue;
            }
            let openness = self.nearest_opponent_distance(team, mate.pos).min(14.0);
            let lane = self.pass_lane_clear(team, from, mate.pos);
            let mut score = alignment * 25.0 + openness * 0.8 - dist * 0.08 + forward * 0.2;
            if !lane {
                score -= 12.0;
            }
            if self.is_offside_position(team, i) {
                score -= 10.0;
            }
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        best.map(|(i, _)| i)
            .or_else(|| self.best_pass_option(team, passer, include_backward))
    }

    fn pass_lane_clear(&self, team: usize, from: Vec2, to: Vec2) -> bool {
        let other = 1 - team;
        for p in &self.teams[other].players {
            if !p.on_pitch || p.sent_off {
                continue;
            }
            if geometry::point_segment_distance(p.pos, from, to) < 1.4 {
                return false;
            }
        }
        true
    }

    fn kick_ball(
        &mut self,
        owner: PlayerRef,
        target: Vec2,
        power: f32,
        lift: f32,
        is_pass: bool,
        receiver: Option<usize>,
    ) {
        let from = self.teams[owner.team].players[owner.player].pos;
        let dir = (target - from).normalized_or(Vec2::X);
        // Error de puntería según el atributo de pase.
        let passing = self.teams[owner.team].players[owner.player].attributes.passing as f32;
        let error = (1.0 - passing / 99.0)
            * 0.18
            * (1.2 - self.ai_skill(owner.team) * 0.5)
            * self.weather.pass_error_factor()
            * (1.0 - self.momentum(owner.team) * 0.12);
        let angle_error = self.rng.range_f32(-error, error);
        let velocity = dir.rotate(angle_error) * power;
        self.ball.kick(velocity, lift, owner);
        {
            let kicker = &mut self.teams[owner.team].players[owner.player];
            kicker.touches += 1;
            kicker.kick_timer = 0.3;
        }
        if is_pass {
            self.stats.passes[owner.team] += 1;
            self.teams[owner.team].players[owner.player].passes += 1;
            self.teams[owner.team].players[owner.player].run_timer = 1.2;
            self.last_passer = Some((owner, self.clock.elapsed));
            if let Some(r) = receiver {
                if self.is_offside_position(owner.team, r) {
                    self.offside_pending = Some((owner.team, r));
                } else {
                    self.offside_pending = None;
                }
            }
        } else {
            self.last_passer = None;
            self.offside_pending = None;
        }
    }

    fn shoot(&mut self, owner: PlayerRef, distance: f32) {
        let shooting = self.teams[owner.team].players[owner.player].attributes.shooting as f32;
        let power = (0.55 + shooting / 400.0).clamp(0.4, 0.9);
        self.shoot_aimed(owner, distance, power, 0.0);
    }

    /// Remate con potencia (0..1) y dirección lateral (-1..1).
    fn shoot_aimed(&mut self, owner: PlayerRef, distance: f32, power: f32, aim_offset: f32) {
        self.shoot_aimed_kind(owner, distance, power, aim_offset, ShotKind::Normal);
    }

    fn shoot_aimed_kind(
        &mut self,
        owner: PlayerRef,
        distance: f32,
        power: f32,
        aim_offset: f32,
        kind: ShotKind,
    ) {
        let team = owner.team;
        let goal = self.attacking_goal(team);
        let finishing = self.teams[team].players[owner.player].attributes.finishing as f32;
        let shooting = self.teams[team].players[owner.player].attributes.shooting as f32;
        let power = power.clamp(0.1, 1.0);
        let (lift, speed_mult, aim_scale) = match kind {
            ShotKind::Normal => (
                if distance > 16.0 {
                    0.8 + power * 1.2
                } else {
                    0.2 + power * 0.4
                },
                1.0,
                1.0,
            ),
            ShotKind::Low => (0.05, 1.12, 0.8),
            ShotKind::Chip => (4.5, 0.7, 0.9),
        };
        let spread = ((1.0 - (finishing + shooting) / 198.0) * 7.0 + distance * 0.08)
            * (1.25 - power * 0.5)
            * (1.15 - self.ai_skill(team) * 0.3)
            * (1.0 - self.momentum(team) * 0.12);
        let aim_y = (goal.y
            + aim_offset.clamp(-1.0, 1.0) * (geometry::GOAL_WIDTH / 2.0 - 0.25) * aim_scale
            + self.rng.range_f32(-spread, spread))
            .clamp(goal.y - 14.0, goal.y + 14.0);
        let aim = Vec2::new(goal.x, aim_y);
        let speed = (16.0 + power * 18.0) * speed_mult;
        let spin = -aim_offset * (4.0 + power * 6.0) + self.rng.range_f32(-1.0, 1.0);
        let on_target = (aim_y - goal.y).abs() <= geometry::GOAL_WIDTH / 2.0;
        self.last_shot = Some(ShotInfo { team });
        self.stats.shots[team] += 1;
        self.teams[team].players[owner.player].shots += 1;
        if on_target {
            self.stats.shots_on_target[team] += 1;
        }
        let player_id = self.player_id(team, owner.player);
        self.event(MatchEventKind::Shot {
            team: self.team_id(team),
            player: player_id,
            on_target,
        });
        self.kick_ball(owner, aim, speed, lift, false, None);
        self.ball.spin = spin;
    }

    /// Calidad del ángulo de remate al arco (0..1).
    fn shot_angle_quality(&self, team: usize, pos: Vec2) -> f32 {
        let goal = self.attacking_goal(team);
        let (min_y, max_y) = geometry::goal_mouth_y();
        let left = (Vec2::new(goal.x, min_y) - pos).normalized_or(Vec2::X);
        let right = (Vec2::new(goal.x, max_y) - pos).normalized_or(Vec2::X);
        let angle = left.dot(right).clamp(-1.0, 1.0).acos();
        (angle / 0.55).clamp(0.0, 1.0)
    }

    /// Pase raso al borde del área desde la línea de fondo.
    fn cutback(&mut self, owner: PlayerRef) {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        let target = Vec2::new(
            match side {
                GoalSide::Left => 15.0,
                GoalSide::Right => geometry::PITCH_LENGTH - 15.0,
            },
            geometry::PITCH_WIDTH / 2.0,
        );
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == owner.player || !mate.on_pitch || mate.sent_off || mate.is_goalkeeper() {
                continue;
            }
            let distance_to_target = mate.pos.distance(target);
            if distance_to_target < 12.0 {
                let score = -distance_to_target + mate.attributes.finishing as f32 * 0.1;
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((i, score));
                }
            }
        }
        let (aim, receiver) = match best {
            Some((i, _)) => (self.teams[team].players[i].pos, Some(i)),
            None => (target, None),
        };
        let distance = pos.distance(aim);
        self.kick_ball(
            owner,
            aim,
            (distance * 0.7).clamp(8.0, 18.0),
            0.5,
            true,
            receiver,
        );
    }

    /// Toque de gambeta: empuja la pelota al espacio y acelera al jugador.
    fn knock_on(&mut self, owner: PlayerRef, direction: Vec2) {
        let pos = self.teams[owner.team].players[owner.player].pos;
        let facing = self.teams[owner.team].players[owner.player].facing;
        let dir = if direction.length_sq() > 0.01 {
            direction.normalized_or(facing)
        } else {
            facing.normalized_or(Vec2::X)
        };
        let dribbling =
            self.teams[owner.team].players[owner.player].attributes.dribbling as f32;
        let power = 8.0 + dribbling / 12.0;
        self.ball.kick(dir * power, 0.0, owner);
        let player = &mut self.teams[owner.team].players[owner.player];
        player.burst_timer = 0.45;
        player.run_timer = 0.5;
        player.target = geometry::clamp_to_pitch(pos + dir * 7.0);
    }

    /// Centro al área buscando un compañero.
    fn cross(&mut self, owner: PlayerRef) {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);

        // Mejor receptor dentro del área: cerca del punto penal y con buen remate.
        let box_center = Vec2::new(
            match side {
                GoalSide::Left => geometry::PENALTY_SPOT_DISTANCE,
                GoalSide::Right => geometry::PITCH_LENGTH - geometry::PENALTY_SPOT_DISTANCE,
            },
            geometry::PITCH_WIDTH / 2.0,
        );
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == owner.player || !mate.on_pitch || mate.sent_off || mate.is_goalkeeper() {
                continue;
            }
            if !geometry::in_penalty_area(mate.pos, side) {
                continue;
            }
            let proximity = mate.pos.distance(box_center);
            let aerial = mate.attributes.physical as f32 + mate.attributes.finishing as f32 * 0.5;
            let score = aerial - proximity * 0.8;
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }

        let target = match best {
            Some((receiver, _)) => {
                let mate = &self.teams[team].players[receiver];
                mate.pos + mate.vel * 0.3 + Vec2::new(0.0, 0.0)
            }
            None => box_center,
        };
        let distance = pos.distance(target);
        let power = (distance * 0.55).clamp(13.0, 24.0);
        let receiver = best.map(|(i, _)| i);
        self.kick_ball(owner, target, power, 7.0, true, receiver);
    }

    /// Duelo aéreo: cabezazo de ataque al arco o despeje defensivo.
    fn try_header(&mut self) {
        if self.ball.height > 2.8 || self.ball.speed() > 30.0 {
            return;
        }
        let ball_pos = self.ball.pos;
        let mut best: Option<(usize, usize, f32)> = None;
        for t in 0..2 {
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                let d = p.pos.distance(ball_pos);
                if d < 1.5 && best.map(|(_, _, bd)| d < bd).unwrap_or(true) {
                    best = Some((t, i, d));
                }
            }
        }
        let Some((team, index, _)) = best else {
            return;
        };
        let physical = self.teams[team].players[index].attributes.physical as f32;
        let chance = (0.30 + physical / 250.0).clamp(0.3, 0.8);
        if !self.rng.chance(chance) {
            return;
        }

        let dir = self.teams[team].attacking_dir;
        let goal = self.attacking_goal(team);
        let own_goal = geometry::goal_center(self.defending_goal_side(team));
        let attacking = (ball_pos.x - geometry::CENTER.x) * dir > 0.0;

        let (target, power, lift, is_shot) = if attacking {
            (
                Vec2::new(
                    goal.x,
                    goal.y + self.rng.range_f32(
                        -geometry::GOAL_WIDTH / 2.0,
                        geometry::GOAL_WIDTH / 2.0,
                    ),
                ),
                16.0 + physical / 6.0,
                0.5,
                true,
            )
        } else {
            let away = (ball_pos - own_goal).normalized_or(Vec2::X);
            (
                geometry::clamp_to_pitch(
                    ball_pos
                        + away * 30.0
                        + Vec2::new(0.0, self.rng.range_f32(-15.0, 15.0)),
                ),
                18.0 + physical / 8.0,
                4.0,
                false,
            )
        };

        let owner = PlayerRef { team, player: index };
        let direction = (target - ball_pos).normalized_or(Vec2::new(dir, 0.0));
        self.ball.kick(direction * power, lift, owner);
        self.ball.height = 1.5;
        self.teams[team].players[index].touches += 1;
        self.teams[team].players[index].jump_timer = 0.35;

        if is_shot {
            self.last_shot = Some(ShotInfo { team });
            self.stats.shots[team] += 1;
            self.stats.shots_on_target[team] += 1;
            let player_id = self.player_id(team, index);
            self.event(MatchEventKind::Shot {
                team: self.team_id(team),
                player: player_id,
                on_target: true,
            });
        }
    }
    /// Cambia de banda con un pase largo si el compañero lejano está libre.
    fn switch_play(&mut self, owner: PlayerRef) -> bool {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        let dir = self.teams[team].attacking_dir;
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == owner.player || !mate.on_pitch || mate.sent_off || mate.is_goalkeeper() {
                continue;
            }
            let opposite_side =
                (mate.pos.y - geometry::CENTER.y) * (pos.y - geometry::CENTER.y) < 0.0;
            if !opposite_side {
                continue;
            }
            let openness = self.nearest_opponent_distance(team, mate.pos).min(20.0);
            if openness < 7.0 {
                continue;
            }
            let forward = (mate.pos.x - pos.x) * dir;
            if forward < -10.0 {
                continue;
            }
            let distance = pos.distance(mate.pos);
            if distance < 18.0 {
                continue;
            }
            let score = openness + forward * 0.3 - distance * 0.05;
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        let Some((receiver, _)) = best else {
            return false;
        };
        let mate_pos = self.teams[team].players[receiver].pos;
        let distance = pos.distance(mate_pos);
        let power = (distance * 0.55).clamp(16.0, 30.0);
        self.kick_ball(owner, mate_pos, power, 5.0, true, Some(receiver));
        true
    }

    fn through_pass(&mut self, owner: PlayerRef) {
        self.through_pass_aimed(owner, None);
    }

    fn through_pass_aimed(&mut self, owner: PlayerRef, aim: Option<Vec2>) {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        let dir = self.teams[team].attacking_dir;
        let aim_dir = aim.map(|direction| direction.normalized_or(Vec2::new(dir, 0.0)));

        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == owner.player || !mate.on_pitch || mate.sent_off {
                continue;
            }
            let ahead = (mate.pos.x - pos.x) * dir;
            if ahead < 2.0 {
                continue;
            }
            let dist = mate.pos.distance(pos);
            if dist > 52.0 {
                continue;
            }
            let openness = self.nearest_opponent_distance(team, mate.pos).min(15.0);
            let lane = self.pass_lane_clear(team, pos, mate.pos);
            let mut score = ahead * 0.8 + openness * 0.9 - dist * 0.05;
            if let Some(aim_dir) = aim_dir {
                let alignment = (mate.pos - pos).normalized_or(aim_dir).dot(aim_dir);
                if alignment < 0.1 {
                    continue;
                }
                score += alignment * 15.0;
            }
            if mate.role == crate::ai::AiRole::Attacker {
                score += 3.0;
            }
            if !lane {
                score -= 15.0;
            }
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }

        if let Some((receiver, _)) = best {
            let mate = &self.teams[team].players[receiver];
            let lead = mate.vel * 0.5 + Vec2::new(dir * 6.0, 0.0);
            let target = geometry::clamp_to_pitch(mate.pos + lead);
            let distance = pos.distance(target);
            let power = (10.0 + distance * 0.55).clamp(10.0, 26.0);
            let lane = self.pass_lane_clear(team, pos, mate.pos);
            let lift = if lane { 0.8 } else { 5.0 };
            self.kick_ball(owner, target, power, lift, true, Some(receiver));
        } else if let Some(receiver) = self.best_pass_option(team, owner.player, true) {
            let mate_pos = self.teams[team].players[receiver].pos;
            let distance = pos.distance(mate_pos);
            let power = (distance * 0.75).clamp(9.0, 26.0);
            let lift = if distance > 24.0 { 4.0 } else { 0.6 };
            self.kick_ball(owner, mate_pos, power, lift, true, Some(receiver));
        }
    }

    fn try_tackle(&mut self, team: usize, tackler: usize, owner: PlayerRef) {
        self.try_tackle_committed(team, tackler, owner, false);
    }

    fn try_tackle_committed(
        &mut self,
        team: usize,
        tackler: usize,
        owner: PlayerRef,
        committed: bool,
    ) {
        if self.teams[team].players[tackler].tackle_cooldown > 0.0 {
            return;
        }
        self.teams[team].players[tackler].tackle_cooldown = if committed { 0.8 } else { 1.2 };
        // En el área propia se jockeya: entrar a robar genera penales.
        let owner_pos = self.teams[owner.team].players[owner.player].pos;
        let owner_in_box =
            geometry::in_penalty_area(owner_pos, self.defending_goal_side(team));
        if owner_in_box && !self.rng.chance(if committed { 0.5 } else { 0.06 }) {
            return;
        }
        let tackler_def = self.teams[team].players[tackler].attributes.tackling as f32
            + self.teams[team].players[tackler].attributes.defending as f32 * 0.5;
        let dribbler = self.teams[owner.team].players[owner.player].attributes.dribbling as f32
            + self.teams[owner.team].players[owner.player].attributes.ball_control as f32 * 0.5;
        let success_p = (0.45 + (tackler_def - dribbler) / 200.0
            + if committed { 0.10 } else { 0.0 }
            + (self.ai_skill(team) - 0.5) * 0.1)
            .clamp(0.12, 0.85);
        if self.rng.chance(success_p) {
            self.stats.tackles[team] += 1;
            self.teams[team].players[tackler].tackles += 1;
            self.ball.owner = Some(PlayerRef {
                team,
                player: tackler,
            });
            self.ball.last_touch = Some(PlayerRef {
                team,
                player: tackler,
            });
            self.offside_pending = None;
            self.teams[team].players[tackler].action_cooldown = 0.2;
        } else {
            let mut foul_p = 0.10 + (99.0 - tackler_def.min(99.0)) / 900.0;
            if owner_in_box {
                foul_p *= 0.4;
            }
            if committed {
                foul_p *= 1.8;
            }
            if self.rng.chance(foul_p) {
                self.commit_foul(team, tackler);
            }
        }
    }

    /// Ley de la ventaja: se deja seguir si el agredido conserva el balón
    /// fuera del área y el ritmo del equipo lo justifica.
    fn advantage_applies(&self, fouling_team: usize, in_box: bool, roll: f32) -> bool {
        if in_box {
            return false;
        }
        let victim_has_ball = self.ball.owner.map(|o| o.team != fouling_team).unwrap_or(false);
        victim_has_ball && roll < self.teams[1 - fouling_team].tactics.tempo as f32 / 250.0
    }

    fn commit_foul(&mut self, team: usize, player: usize) {
        self.stats.fouls[team] += 1;
        let player_id = self.player_id(team, player);
        self.event(MatchEventKind::Foul {
            team: self.team_id(team),
            player: player_id,
        });

        // Lesión del rival que recibió la falta (no del que la cometió).
        if let Some(victim) = self.ball.owner {
            if victim.team != team {
                let roll = self.rng.next_f32();
                let chance = 0.045;
                if roll < chance {
                    let severe = roll < chance * 0.35;
                    let injury = if severe { 2 } else { 1 };
                    let current = self.teams[victim.team].players[victim.player].injury;
                    self.teams[victim.team].players[victim.player].injury =
                        current.max(injury);
                    self.stats.injuries[victim.team] += 1;
                    let pid = self.player_id(victim.team, victim.player);
                    self.event(MatchEventKind::Injury {
                        team: self.team_id(victim.team),
                        player: pid,
                        severe,
                    });
                    if severe && self.ball.owner == Some(victim) {
                        self.ball.owner = None;
                    }
                }
            }
        }

        // Tarjetas.
        let card_roll = self.rng.next_f32();
        if card_roll < 0.006 {
            self.send_off(team, player, true);
        } else if card_roll < 0.08 {
            self.teams[team].players[player].yellow_cards += 1;
            self.stats.yellow_cards[team] += 1;
            let pid = self.player_id(team, player);
            self.event(MatchEventKind::YellowCard {
                team: self.team_id(team),
                player: pid,
            });
            if self.teams[team].players[player].yellow_cards >= 2 {
                self.send_off(team, player, false);
            }
        }

        // Penal o tiro libre.
        let defending_side = self.defending_goal_side(team);
        let in_box = geometry::in_penalty_area(self.ball.pos, defending_side);
        let roll = self.rng.next_f32();
        if self.advantage_applies(team, in_box, roll) {
            return;
        }
        if geometry::in_penalty_area(self.ball.pos, defending_side) {
            self.stats.penalties_awarded[1 - team] += 1;
            self.event(MatchEventKind::PenaltyAwarded {
                team: self.team_id(1 - team),
            });
            self.begin_restart(RestartKind::Penalty, 1 - team, self.ball.pos);
        } else {
            self.begin_restart(RestartKind::FreeKick, 1 - team, self.ball.pos);
        }
    }

    fn send_off(&mut self, team: usize, player: usize, direct: bool) {
        if self.teams[team].players[player].sent_off {
            return;
        }
        self.teams[team].players[player].sent_off = true;
        self.teams[team].players[player].on_pitch = false;
        self.stats.red_cards[team] += 1;
        let pid = self.player_id(team, player);
        self.event(MatchEventKind::RedCard {
            team: self.team_id(team),
            player: pid,
        });
        if self.ball.owner == Some(PlayerRef { team, player }) {
            self.ball.owner = None;
        }
        // Cubrir el hueco: el compañero más cercano toma el slot del expulsado.
        let slot = self.teams[team].players[player].formation_slot;
        let where_left = self.teams[team].players[player].pos;
        if let Some(cover) = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(i, p)| *i != player && p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|(i, p)| (i, p.pos.distance_sq(where_left)))
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
        {
            self.teams[team].players[cover].formation_slot = slot;
        }
        let _ = direct;
    }

    // ---------------------------------------------------------------------
    // Movimiento y posesión
    // ---------------------------------------------------------------------

    fn move_players(&mut self, dt: f32, game_dt: f32) {
        let weather_speed = self.weather.player_speed_factor();
        let momentum = [self.momentum(0), self.momentum(1)];
        for t in 0..2 {
            let len = self.teams[t].players.len();
            for i in 0..len {
                let p = &mut self.teams[t].players[i];
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                // Barrida: se desliza en la dirección inicial, frenando.
                if p.slide_timer > 0.0 {
                    let slide_speed = 12.0 * (p.slide_timer / 0.6).clamp(0.25, 1.0);
                    p.vel = p.slide_dir * slide_speed;
                    p.pos = geometry::clamp_to_pitch(p.pos + p.vel * dt);
                    p.facing = p.slide_dir;
                    p.stamina = (p.stamina - 0.0005 * game_dt).clamp(0.0, 1.0);
                    continue;
                }
                let delta = p.target - p.pos;
                let dist = delta.length();
                let speed_cap = p.effective_speed()
                    * if p.sprint { 1.12 } else { 1.0 }
                    * if p.burst_timer > 0.0 { 1.25 } else { 1.0 }
                    * weather_speed
                    * (1.0 + momentum[t] * 0.02);
                let desired = if dist > 0.2 {
                    delta.normalized_or_zero() * speed_cap.min(dist * 5.0)
                } else {
                    Vec2::ZERO
                };
                let accel = p.acceleration();
                let dv = desired - p.vel;
                p.vel += dv.clamp_length(accel * dt);
                p.pos += p.vel * dt;
                p.pos = geometry::clamp_to_pitch(p.pos);
                if p.vel.length() > 0.15 {
                    p.facing = p.vel.normalized_or(p.facing);
                }
                let effort = (p.vel.length() / p.max_speed().max(0.1)).clamp(0.0, 1.0);
                p.stamina = (p.stamina - effort * effort * 0.00016 * game_dt).clamp(0.0, 1.0);
                p.minutes_played += game_dt / 60.0;
            }
        }

        // Colisiones simples entre jugadores en cancha.
        let mut positions: Vec<(usize, usize, Vec2)> = Vec::new();
        for t in 0..2 {
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if p.on_pitch && !p.sent_off {
                    positions.push((t, i, p.pos));
                }
            }
        }
        let mut pushes = vec![Vec2::ZERO; positions.len()];
        for a in 0..positions.len() {
            for b in (a + 1)..positions.len() {
                let delta = positions[a].2 - positions[b].2;
                let dist = delta.length();
                if dist < 1.05 && dist > 0.001 {
                    let push = delta.normalized_or(Vec2::X) * (1.05 - dist) * 0.5;
                    pushes[a] += push;
                    pushes[b] -= push;
                }
            }
        }
        for (k, (t, i, _)) in positions.iter().enumerate() {
            self.teams[*t].players[*i].pos =
                geometry::clamp_to_pitch(self.teams[*t].players[*i].pos + pushes[k]);
        }

        // El árbitro también ocupa espacio: los jugadores lo esquivan.
        let referee = self.referee;
        for t in 0..2 {
            for p in self.teams[t].players.iter_mut() {
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                let delta = p.pos - referee;
                let distance = delta.length();
                if distance > 0.001 && distance < 1.2 {
                    p.pos = geometry::clamp_to_pitch(
                        p.pos + delta.normalized_or(Vec2::Y) * (1.2 - distance),
                    );
                }
            }
        }
    }

    fn update_possession(&mut self) {
        if let Some(owner) = self.ball.owner {
            if !self.teams[owner.team].players[owner.player].on_pitch
                || self.teams[owner.team].players[owner.player].sent_off
            {
                self.ball.owner = None;
                return;
            }
            let p = &self.teams[owner.team].players[owner.player];
            self.ball.pos = p.pos + p.facing * 0.5;
            self.ball.velocity = p.vel;
            self.ball.height = 0.0;
            self.ball.vertical_velocity = 0.0;
            return;
        }
        if self.ball.height > 1.2 {
            self.try_header();
            return;
        }
        if self.ball.speed() > 22.0 {
            return;
        }
        let mut best: Option<(usize, usize, f32)> = None;
        for t in 0..2 {
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if !p.on_pitch || p.sent_off {
                    continue;
                }
                let d = p.pos.distance(self.ball.pos);
                if d <= p.control_radius() && best.map(|(_, _, bd)| d < bd).unwrap_or(true) {
                    best = Some((t, i, d));
                }
            }
        }
        if let Some((t, i, _)) = best {
            // Primer toque: una pelota rápida puede rebotar.
            let speed = self.ball.speed();
            if speed > 17.0 {
                let control = self.teams[t].players[i].attributes.ball_control as f32;
                let keep = (0.35 + control / 160.0).clamp(0.3, 0.9);
                if !self.rng.chance(keep) {
                    let away = self.ball.velocity.normalized_or(Vec2::X);
                    self.ball.velocity = away * speed * 0.3
                        + Vec2::new(
                            self.rng.range_f32(-4.0, 4.0),
                            self.rng.range_f32(-4.0, 4.0),
                        );
                    self.ball.last_touch = Some(PlayerRef { team: t, player: i });
                    return;
                }
            }
            self.ball.owner = Some(PlayerRef { team: t, player: i });
            self.ball.last_touch = Some(PlayerRef { team: t, player: i });
            self.last_shot = None;
            if let Some((ot, oi)) = self.offside_pending {
                if ot == t && oi == i {
                    self.call_offside(t, i);
                }
            }
        }
    }

    fn update_possession_stats(&mut self, game_dt: f32) {
        match self.ball.owner {
            Some(owner) => {
                self.stats.possession[owner.team] += game_dt;
                let dir = self.teams[owner.team].attacking_dir;
                let relative_x = if dir > 0.0 {
                    self.ball.pos.x
                } else {
                    geometry::PITCH_LENGTH - self.ball.pos.x
                };
                let third = if relative_x < geometry::PITCH_LENGTH / 3.0 {
                    0
                } else if relative_x < geometry::PITCH_LENGTH * 2.0 / 3.0 {
                    1
                } else {
                    2
                };
                self.stats.third_time[owner.team][third] += game_dt;
            }
            None => {
                self.stats.possession[0] += game_dt * 0.5;
                self.stats.possession[1] += game_dt * 0.5;
            }
        }
    }

    fn is_offside_position(&self, team: usize, player: usize) -> bool {
        let p = &self.teams[team].players[player];
        let dir = self.teams[team].attacking_dir;
        // Solo en campo rival.
        if (p.pos.x - geometry::CENTER.x) * dir <= 0.0 {
            return false;
        }
        let second_last = self.opponent_offside_line(team);
        let line = if dir > 0.0 {
            second_last.max(self.ball.pos.x)
        } else {
            second_last.min(self.ball.pos.x)
        };
        if dir > 0.0 {
            p.pos.x > line + 0.2
        } else {
            p.pos.x < line - 0.2
        }
    }

    /// Línea del segundo último defensor rival en la dirección de ataque.
    fn opponent_offside_line(&self, team: usize) -> f32 {
        let dir = self.teams[team].attacking_dir;
        let other = 1 - team;
        let mut xs: Vec<f32> = self.teams[other]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
            .map(|p| p.pos.x)
            .collect();
        if xs.len() < 2 {
            return geometry::CENTER.x;
        }
        xs.sort_by(|a, b| {
            let ord = a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal);
            if dir > 0.0 {
                ord.reverse()
            } else {
                ord
            }
        });
        xs[1]
    }

    fn call_offside(&mut self, team: usize, player: usize) {
        self.stats.offsides[team] += 1;
        let pid = self.player_id(team, player);
        self.event(MatchEventKind::Offside {
            team: self.team_id(team),
            player: pid,
        });
        let spot = self.ball.pos;
        self.begin_restart(RestartKind::FreeKick, 1 - team, spot);
    }

    // ---------------------------------------------------------------------
    // Reglas del balón
    // ---------------------------------------------------------------------

    fn check_goalkeeper_save(&mut self, dt: f32) {
        // El arquero puede embolsar si un rival entra al área con la pelota.
        if let Some(owner) = self.ball.owner {
            let t = 1 - owner.team;
            if let Some(gk) = self.teams[t].goalkeeper_index() {
                let gk_pos = self.teams[t].players[gk].pos;
                let rival_pos = self.teams[owner.team].players[owner.player].pos;
                let in_box = geometry::in_penalty_area(rival_pos, self.defending_goal_side(t));
                if in_box && gk_pos.distance(rival_pos) < 2.2 {
                    let reflexes = self.teams[t].players[gk].attributes.gk_reflexes as f32;
                    let claim_p = ((0.30 + reflexes / 300.0) * dt * 2.0).clamp(0.0, 0.5);
                    if self.rng.chance(claim_p) {
                        self.ball.owner = Some(PlayerRef { team: t, player: gk });
                        self.ball.last_touch = Some(PlayerRef { team: t, player: gk });
                        self.teams[t].players[gk].touches += 1;
                        return;
                    }
                }
            }
            return;
        }
        if self.ball.height > 2.4 {
            return;
        }
        let speed = self.ball.speed();
        if speed < 6.0 {
            return;
        }
        for t in 0..2 {
            let Some(gk) = self.teams[t].goalkeeper_index() else {
                continue;
            };
            let gk_pos = self.teams[t].players[gk].pos;
            let goal = geometry::goal_center(self.defending_goal_side(t));
            let toward_goal = (goal - self.ball.pos).dot(self.ball.velocity) > 0.0;
            if !toward_goal || gk_pos.distance(self.ball.pos) > 1.8 {
                continue;
            }
            let reflexes = self.teams[t].players[gk].attributes.gk_reflexes as f32;
            let save_p = (0.45 + reflexes / 220.0) * (dt * 60.0).min(1.0);
            if self.rng.chance(save_p.clamp(0.0, 0.92)) {
                self.stats.saves[t] += 1;
                self.teams[t].players[gk].saves += 1;
                self.teams[t].players[gk].dive_timer = 0.4;
                let gk_id = self.player_id(t, gk);
                self.event(MatchEventKind::Save {
                    team: self.team_id(t),
                    goalkeeper: gk_id,
                });
                // Una parte de los despejes sale por la línea de fondo: córner.
                if self.rng.chance(0.25) {
                    let corner_team = 1 - t;
                    self.stats.corners[corner_team] += 1;
                    let corner_team_id = self.team_id(corner_team);
                    self.event(MatchEventKind::Corner {
                        team: corner_team_id,
                    });
                    let side = self.defending_goal_side(t);
                    let corner = Vec2::new(
                        side.x(),
                        if self.ball.pos.y < geometry::PITCH_WIDTH / 2.0 {
                            0.0
                        } else {
                            geometry::PITCH_WIDTH
                        },
                    );
                    self.begin_restart(RestartKind::Corner, corner_team, corner);
                    return;
                }
                // Desviar el balón lejos del arco.
                let away = (self.ball.pos - goal).normalized_or(Vec2::X);
                self.ball.velocity = away * speed * 0.45 + Vec2::new(0.0, self.rng.range_f32(-6.0, 6.0));
                self.ball.vertical_velocity = 3.0;
                self.ball.height = 0.4;
                self.ball.last_touch = Some(PlayerRef { team: t, player: gk });
                return;
            }
        }
    }

    /// Devuelve true si hubo gol o salida (se reinició el juego).
    fn check_ball_rules(&mut self) -> bool {
        let pos = self.ball.pos;

        // Gol.
        if pos.x <= 0.0 || pos.x >= geometry::PITCH_LENGTH {
            let side = if pos.x <= 0.0 {
                GoalSide::Left
            } else {
                GoalSide::Right
            };
            if self.ball.owner.is_none()
                && geometry::in_goal_mouth(pos.y)
                && self.ball.height <= geometry::GOAL_HEIGHT
            {
                // Palo o travesaño: rebote en vez de gol.
                let (mouth_min, mouth_max) = geometry::goal_mouth_y();
                let near_post =
                    (pos.y - mouth_min).abs() < 0.25 || (pos.y - mouth_max).abs() < 0.25;
                let near_bar =
                    (self.ball.height - geometry::GOAL_HEIGHT).abs() < 0.25;
                if near_post || near_bar {
                    if near_bar {
                        self.ball.height = geometry::GOAL_HEIGHT - 0.15;
                        self.ball.vertical_velocity =
                            -self.ball.vertical_velocity.abs() * 0.4;
                    }
                    self.ball.pos.x = if pos.x <= 0.0 {
                        0.6
                    } else {
                        geometry::PITCH_LENGTH - 0.6
                    };
                    self.ball.velocity.x *= -0.55;
                    self.ball.velocity.y += self.rng.range_f32(-3.0, 3.0);
                    let team = self.ball.last_touch.map(|t| t.team).unwrap_or(0);
                    let team_id = self.team_id(team);
                    self.event(MatchEventKind::Woodwork { team: team_id });
                    return true;
                }
                if self.try_save_shot(side) {
                    return true;
                }
                self.score_goal(side);
                return true;
            }
            // Salida por la línea de fondo.
            let defending = self.team_defending(side);
            let attacking = 1 - defending;
            let last = self.ball.last_touch.map(|t| t.team);
            if last == Some(attacking) || last.is_none() {
                self.event(MatchEventKind::GoalKick {
                    team: self.team_id(defending),
                });
                let spot = Vec2::new(
                    side.x() + if side == GoalSide::Left { 5.5 } else { -5.5 },
                    geometry::PITCH_WIDTH / 2.0,
                );
                self.begin_restart(RestartKind::GoalKick, defending, spot);
            } else {
                self.stats.corners[attacking] += 1;
                self.event(MatchEventKind::Corner {
                    team: self.team_id(attacking),
                });
                let corner = Vec2::new(
                    side.x(),
                    if pos.y < geometry::PITCH_WIDTH / 2.0 { 0.0 } else { geometry::PITCH_WIDTH },
                );
                self.begin_restart(RestartKind::Corner, attacking, corner);
            }
            return true;
        }

        // Salida por la banda.
        if pos.y < 0.0 || pos.y > geometry::PITCH_WIDTH {
            let team = match self.ball.last_touch {
                Some(t) => 1 - t.team,
                None => self.rng.range_u32(0, 1) as usize,
            };
            self.event(MatchEventKind::ThrowIn {
                team: self.team_id(team),
            });
            let spot = Vec2::new(
                pos.x.clamp(1.0, geometry::PITCH_LENGTH - 1.0),
                if pos.y < 0.0 { 0.0 } else { geometry::PITCH_WIDTH },
            );
            self.begin_restart(RestartKind::ThrowIn, team, spot);
            return true;
        }

        false
    }

    fn team_defending(&self, side: GoalSide) -> usize {
        // El equipo que ataca hacia el lado opuesto defiende este arco.
        if geometry::attacking_goal(self.teams[0].attacking_dir) == side {
            1
        } else {
            0
        }
    }

    /// Intenta atajar un remate que va al arco. Devuelve true si hubo atajada.
    fn try_save_shot(&mut self, side: GoalSide) -> bool {
        let defending = self.team_defending(side);
        let Some(gk) = self.teams[defending].goalkeeper_index() else {
            return false;
        };
        match self.last_shot {
            Some(shot) if shot.team == 1 - defending => {}
            _ => return false,
        }
        let goal_y = geometry::PITCH_WIDTH / 2.0;
        let placement =
            ((self.ball.pos.y - goal_y).abs() / (geometry::GOAL_WIDTH / 2.0)).clamp(0.0, 1.2);
        let reflexes = self.teams[defending].players[gk].attributes.gk_reflexes as f32;
        let speed = self.ball.speed();
        let save_p = (0.62 + reflexes / 500.0
            - placement * 0.38
            - (speed - 18.0).max(0.0) / 120.0)
            .clamp(0.05, 0.88);
        if !self.rng.chance(save_p) {
            return false;
        }

        self.stats.saves[defending] += 1;
        self.teams[defending].players[gk].saves += 1;
        self.teams[defending].players[gk].dive_timer = 0.4;
        let gk_id = self.player_id(defending, gk);
        self.event(MatchEventKind::Save {
            team: self.team_id(defending),
            goalkeeper: gk_id,
        });

        if self.rng.chance(0.72) {
            // Ataja y se queda con la pelota.
            let gk_pos = self.teams[defending].players[gk].pos;
            self.give_ball_to(defending, gk);
            self.ball.pos = gk_pos;
        } else {
            // Despeje al córner.
            let attacking = 1 - defending;
            self.stats.corners[attacking] += 1;
            let attacking_id = self.team_id(attacking);
            self.event(MatchEventKind::Corner {
                team: attacking_id,
            });
            let corner = Vec2::new(
                side.x(),
                if self.ball.pos.y < goal_y {
                    0.0
                } else {
                    geometry::PITCH_WIDTH
                },
            );
            self.begin_restart(RestartKind::Corner, attacking, corner);
        }
        true
    }

    fn score_goal(&mut self, side: GoalSide) {
        let defending = self.team_defending(side);
        let scoring = 1 - defending;
        let own_goal = self.ball.last_touch.map(|t| t.team == defending).unwrap_or(false);
        let scorer = self.ball.last_touch.map(|t| PlayerRef {
            team: t.team,
            player: t.player,
        });
        self.teams[scoring].score += 1;
        self.bump_momentum(scoring, 0.35);
        if own_goal {
            self.stats.own_goals[scoring] += 1;
        } else if let Some(scorer) = scorer {
            self.teams[scorer.team].players[scorer.player].goals += 1;
        }
        // Asistencia: último pase del mismo equipo, reciente y a otro jugador.
        if let Some((passer, when)) = self.last_passer.take() {
            let recent = self.clock.elapsed - when <= 12.0;
            let different = scorer.map(|s| s != passer).unwrap_or(false);
            if recent && different && !own_goal && passer.team == scoring {
                self.teams[passer.team].players[passer.player].assists += 1;
            }
        }
        self.score.home_goals = self.teams[0].score;
        self.score.away_goals = self.teams[1].score;
        let scorer_id = scorer.map(|s| self.player_id(s.team, s.player));
        self.event(MatchEventKind::Goal {
            team: self.team_id(scoring),
            scorer: scorer_id,
            own_goal,
        });
        self.begin_restart(RestartKind::Kickoff, defending, geometry::CENTER);
    }

    // ---------------------------------------------------------------------
    // Sustituciones
    // ---------------------------------------------------------------------

    pub fn referee_position(&self) -> (Vec2, Vec2) {
        (self.referee, self.referee_facing)
    }

    /// Confianza actual de un equipo (-1..1). Positiva si viene de convertir.
    pub fn momentum(&self, team: usize) -> f32 {
        self.momentum.get(team).copied().unwrap_or(0.0)
    }

    /// Ajusta el momentum tras un gol y lo decae con el tiempo.
    fn update_momentum(&mut self, dt: f32) {
        for value in self.momentum.iter_mut() {
            *value *= (1.0 - 0.08 * dt).clamp(0.0, 1.0);
            if value.abs() < 0.001 {
                *value = 0.0;
            }
        }
    }

    fn bump_momentum(&mut self, scoring: usize, amount: f32) {
        let conceding = 1 - scoring;
        self.momentum[scoring] = (self.momentum[scoring] + amount).clamp(-1.0, 1.0);
        self.momentum[conceding] = (self.momentum[conceding] - amount).clamp(-1.0, 1.0);
    }

    /// El árbitro acompaña la jugada: corre por detrás y a un costado del balón,
    /// sin meterse en la trayectoria.
    fn update_referee(&mut self, dt: f32) {
        let ball = self.ball.pos;
        let toward = self.teams[0].attacking_dir;
        let target = geometry::clamp_to_pitch(
            ball - Vec2::new(toward * 7.0, 0.0)
                + Vec2::new(0.0, if ball.y > geometry::CENTER.y { -10.0 } else { 10.0 }),
        );
        let delta = target - self.referee;
        let distance = delta.length();
        let speed = 6.2f32;
        if distance > 0.5 {
            let step = delta.normalized_or_zero() * speed.min(distance * 2.0) * dt;
            self.referee = geometry::clamp_to_pitch(self.referee + step);
            self.referee_facing = delta.normalized_or(self.referee_facing);
        }
        // Nunca encima del balón.
        if self.referee.distance(ball) < 2.5 {
            let away = (self.referee - ball).normalized_or(Vec2::Y);
            self.referee = geometry::clamp_to_pitch(ball + away * 2.5);
        }
    }

    fn update_substitutions(&mut self, game_dt: f32) {
        self.sub_check_timer -= game_dt;
        if self.sub_check_timer > 0.0 {
            return;
        }
        self.sub_check_timer = 20.0;

        for t in 0..2 {
            if self.teams[t].subs_used >= self.teams[t].max_subs {
                continue;
            }
            let bench = self.teams[t].bench_indices();
            if bench.is_empty() {
                continue;
            }
            // Un lesionado grave sale antes que cualquier cansado.
            let hurt = self.teams[t]
                .players
                .iter()
                .enumerate()
                .find(|(_, p)| p.on_pitch && !p.sent_off && p.must_leave())
                .map(|(i, p)| (i, p.stamina, p.overall()));
            let tired = hurt.or_else(|| {
                self.teams[t]
                    .players
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        p.on_pitch && !p.sent_off && !p.is_goalkeeper() && !p.must_leave()
                    })
                    .min_by(|(_, a), (_, b)| {
                        a.stamina
                            .partial_cmp(&b.stamina)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(i, p)| (i, p.stamina, p.overall()))
            });
            let Some((out, stamina, out_overall)) = tired else {
                continue;
            };
            let forced = self.teams[t].players[out].must_leave();
            let best_bench = bench
                .iter()
                .copied()
                .max_by_key(|i| self.teams[t].players[*i].overall());
            let Some(incoming) = best_bench else {
                continue;
            };
            let in_overall = self.teams[t].players[incoming].overall();
            if forced || stamina < 0.45 || in_overall > out_overall + 2 {
                self.do_substitution(t, out, incoming);
            }
        }
    }

    fn do_substitution(&mut self, team: usize, out: usize, incoming: usize) {
        if self.teams[team].subs_used >= self.teams[team].max_subs {
            return;
        }
        if !self.teams[team].players[out].on_pitch
            || self.teams[team].players[incoming].on_pitch
            || self.teams[team].players[incoming].sent_off
        {
            return;
        }
        let pos = self.teams[team].players[out].pos;
        let slot = self.teams[team].players[out].formation_slot;
        let out_id = self.teams[team].players[out].player_id;
        let in_id = self.teams[team].players[incoming].player_id;
        self.teams[team].players[out].on_pitch = false;
        self.teams[team].players[incoming].on_pitch = true;
        self.teams[team].players[incoming].pos = pos;
        self.teams[team].players[incoming].target = pos;
        self.teams[team].players[incoming].formation_slot = slot;
        self.teams[team].players[incoming].vel = Vec2::ZERO;
        self.teams[team].subs_used += 1;
        self.event(MatchEventKind::Substitution {
            team: self.team_id(team),
            out: out_id,
            in_player: in_id,
        });
    }

    // ---------------------------------------------------------------------
    // Reloj y final
    // ---------------------------------------------------------------------

    fn check_clock(&mut self) {
        if matches!(
            self.phase,
            MatchPhase::Finished
                | MatchPhase::HalfTime
                | MatchPhase::ExtraTimeBreak
                | MatchPhase::Shootout
        ) {
            return;
        }
        let half = self.clock.half;
        let end = self.half_end(half) + self.added_time();
        if self.clock.elapsed < end {
            return;
        }

        match half {
            1 => {
                self.clock.half = 2;
                self.phase = MatchPhase::HalfTime;
                self.half_time_timer = 1.2;
                self.event(MatchEventKind::HalfTime);
                for t in 0..2 {
                    self.teams[t].attacking_dir *= -1.0;
                    // Descanso: los jugadores recuperan parte de la energía.
                    for player in self.teams[t].players.iter_mut() {
                        player.stamina = (player.stamina + 0.18).min(1.0);
                    }
                }
            }
            2 => {
                let tied = self.teams[0].score == self.teams[1].score;
                if tied && (self.config.rules.extra_time || self.config.rules.penalties) {
                    self.clock.half = 3;
                    self.phase = MatchPhase::ExtraTimeBreak;
                    self.extra_break_timer = 1.2;
                    self.event(MatchEventKind::ExtraTime);
                    for t in 0..2 {
                        self.teams[t].attacking_dir *= -1.0;
                    }
                } else {
                    self.finish_match();
                }
            }
            3 => {
                self.clock.half = 4;
                self.phase = MatchPhase::ExtraTimeBreak;
                self.extra_break_timer = 1.2;
                for t in 0..2 {
                    self.teams[t].attacking_dir *= -1.0;
                }
            }
            _ => {
                let tied = self.teams[0].score == self.teams[1].score;
                if tied && self.config.rules.penalties {
                    self.start_shootout();
                } else {
                    self.finish_match();
                }
            }
        }
    }

    fn finish_match(&mut self) {
        if self.finished {
            return;
        }
        self.score.home_goals = self.teams[0].score;
        self.score.away_goals = self.teams[1].score;
        self.score.home_penalties = self.teams[0].penalty_score;
        self.score.away_penalties = self.teams[1].penalty_score;
        self.phase = MatchPhase::Finished;
        self.finished = true;
        self.event(MatchEventKind::FullTime);
    }

    // ---------------------------------------------------------------------
    // Penales
    // ---------------------------------------------------------------------

    fn take_penalty(&mut self, team: usize) {
        let shooter = self
            .pick_player(team, |p| !p.is_goalkeeper())
            .unwrap_or(0);
        let keeper = self
            .teams
            .get(1 - team)
            .and_then(|t| t.goalkeeper_index())
            .unwrap_or(0);
        let finishing = self.teams[team].players[shooter].attributes.finishing as f32;
        let shooting = self.teams[team].players[shooter].attributes.shooting as f32;
        let reflexes = self.teams[1 - team].players[keeper].attributes.gk_reflexes as f32;
        let p_goal = (0.76 + (finishing + shooting - reflexes * 1.5) / 500.0)
            .clamp(0.55, 0.93);
        if self.rng.chance(p_goal) {
            self.teams[team].score += 1;
            self.score.home_goals = self.teams[0].score;
            self.score.away_goals = self.teams[1].score;
            self.event(MatchEventKind::PenaltyGoal {
                team: self.team_id(team),
            });
            self.begin_restart(RestartKind::Kickoff, 1 - team, geometry::CENTER);
        } else {
            self.event(MatchEventKind::PenaltyMiss {
                team: self.team_id(team),
            });
            let side = geometry::defending_goal(self.teams[1 - team].attacking_dir);
            let spot = Vec2::new(
                side.x() + if side == GoalSide::Left { 5.5 } else { -5.5 },
                geometry::PITCH_WIDTH / 2.0,
            );
            self.begin_restart(RestartKind::GoalKick, 1 - team, spot);
        }
    }

    /// Arranca la tanda de penales (también se dispara sola al terminar un
    /// partido empatado de copa). Es pública para demos y tests.
    pub fn start_shootout(&mut self) {
        self.phase = MatchPhase::Shootout;
        self.shootout = Some(Shootout {
            team_turn: 0,
            attempts: [0; 2],
            goals: [0; 2],
            timer: 0.4,
            waiting_human: false,
            idle_timer: 0.0,
            aim: Vec2::ZERO,
            power: 0.0,
            result: None,
            result_timer: 0.0,
            dive: None,
        });
        self.ball.owner = None;
        self.ball.pos = geometry::CENTER;
        self.ball.velocity = Vec2::ZERO;
        self.event(MatchEventKind::ExtraTime);
    }

    /// Datos de la tanda en curso, listos para dibujar.
    pub fn shootout_info(&self) -> Option<ShootoutInfo> {
        let s = self.shootout.as_ref()?;
        let turn = s.team_turn;
        let shooter_name = self.teams[turn]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .max_by_key(|p| p.attributes.finishing)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let goalkeeper_name = self.teams[1 - turn]
            .goalkeeper_index()
            .map(|i| self.teams[1 - turn].players[i].name.clone())
            .unwrap_or_default();
        let human_shooting = self.humans.iter().flatten().any(|h| h.team == turn);
        Some(ShootoutInfo {
            team_turn: turn,
            team: self.teams[turn].team_id,
            attempts: s.attempts,
            goals: s.goals,
            human_shooting,
            waiting_human: s.waiting_human,
            shooter_name,
            goalkeeper_name,
            aim: s.aim,
            power: s.power,
            result: s.result,
            round: s.attempts[0].max(s.attempts[1]).saturating_add(1),
        })
    }

    /// El humano elige el palo de la estirada del arquero. Devuelve true si
    /// aplica (patea la IA y el arquero es humano).
    pub fn set_shootout_dive(&mut self, dive: Vec2) -> bool {
        let Some(s) = self.shootout.as_mut() else {
            return false;
        };
        if s.result.is_some() {
            return false;
        }
        let attacker_human = self.humans.iter().flatten().any(|h| h.team == s.team_turn);
        let keeper_human = self
            .humans
            .iter()
            .flatten()
            .any(|h| h.team == 1 - s.team_turn);
        if attacker_human || !keeper_human {
            return false;
        }
        s.dive = Some(Vec2::new(dive.x.clamp(-1.0, 1.0), dive.y.clamp(-1.0, 1.0)));
        true
    }

    /// El humano define su penal: apuntado (-1..1) y potencia (0..1).
    pub fn submit_shootout(&mut self, aim: Vec2, power: f32) -> bool {
        let Some(mut s) = self.shootout.take() else {
            return false;
        };
        if !s.waiting_human || s.result.is_some() {
            self.shootout = Some(s);
            return false;
        }
        self.resolve_shootout(&mut s, aim, power.clamp(0.1, 1.0));
        self.shootout = Some(s);
        true
    }

    fn step_shootout(&mut self, dt: f32) {
        let Some(mut s) = self.shootout.take() else {
            return;
        };

        if s.result.is_some() {
            s.result_timer -= dt;
            if s.result_timer > 0.0 {
                self.shootout = Some(s);
                return;
            }
            if shootout_winner(s.attempts, s.goals).is_some() {
                self.teams[0].penalty_score = Some(s.goals[0]);
                self.teams[1].penalty_score = Some(s.goals[1]);
                self.shootout = None;
                self.finish_match();
                return;
            }
            s.team_turn = 1 - s.team_turn;
            s.result = None;
            s.waiting_human = false;
            s.idle_timer = 0.0;
            s.aim = Vec2::ZERO;
            s.power = 0.0;
            s.dive = None;
            // Más tiempo para que el arquero humano elija el palo.
            let keeper_human = self
                .humans
                .iter()
                .flatten()
                .any(|h| h.team == 1 - s.team_turn);
            s.timer = if keeper_human { 1.8 } else { 0.7 };
            self.shootout = Some(s);
            return;
        }

        let human_turn = self.humans.iter().flatten().any(|h| h.team == s.team_turn);
        if human_turn {
            s.waiting_human = true;
            s.idle_timer += dt;
            if s.idle_timer > 12.0 {
                let aim =
                    Vec2::new(self.rng.range_f32(-0.5, 0.5), self.rng.range_f32(-0.5, 0.5));
                self.resolve_shootout(&mut s, aim, 0.6);
            }
            self.shootout = Some(s);
            return;
        }

        s.timer -= dt;
        if s.timer <= 0.0 {
            let aim = Vec2::new(self.rng.range_f32(-0.6, 0.6), self.rng.range_f32(-0.7, 0.7));
            let power = self.rng.range_f32(0.4, 0.9);
            self.resolve_shootout(&mut s, aim, power);
        }
        self.shootout = Some(s);
    }

    fn resolve_shootout(&mut self, s: &mut Shootout, aim: Vec2, power: f32) {
        let turn = s.team_turn;
        let shooter_skill = self.team_finishing(turn);
        let keeper_skill = self.team_goalkeeping(1 - turn);
        let placement = aim.length().clamp(0.0, 1.5);
        let on_target_chance =
            (0.78 + power * 0.12 + (shooter_skill - 60.0) / 500.0).clamp(0.5, 0.97);
        let on_target = placement <= 1.05 && self.rng.chance(on_target_chance);
        let mut save_p = (0.30 + keeper_skill / 350.0
            - placement * 0.15
            - power * 0.08
            - (shooter_skill - 60.0) / 800.0)
            .clamp(0.08, 0.7);
        if let Some(dive) = s.dive {
            save_p = (save_p + shootout_dive_bonus(dive, aim)).clamp(0.08, 0.9);
        }
        let result = if !on_target {
            ShootoutResult::Missed
        } else if self.rng.chance(save_p) {
            ShootoutResult::Saved
        } else {
            ShootoutResult::Goal
        };

        s.attempts[turn] += 1;
        if result == ShootoutResult::Goal {
            s.goals[turn] += 1;
            let team_id = self.team_id(turn);
            self.event(MatchEventKind::PenaltyGoal { team: team_id });
        } else {
            let team_id = self.team_id(turn);
            self.event(MatchEventKind::PenaltyMiss { team: team_id });
        }
        s.result = Some(result);
        s.result_timer = 1.1;
        s.aim = aim;
        s.power = power;
    }

    fn team_finishing(&self, team: usize) -> f32 {
        let mut vals: Vec<f32> = self.teams[team]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .map(|p| (p.attributes.finishing as f32 + p.attributes.shooting as f32) / 2.0)
            .collect();
        vals.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        if vals.is_empty() {
            60.0
        } else {
            vals.iter().take(5).sum::<f32>() / vals.len().min(5) as f32
        }
    }

    fn team_goalkeeping(&self, team: usize) -> f32 {
        self.teams[team]
            .goalkeeper_index()
            .map(|i| self.teams[team].players[i].attributes.gk_reflexes as f32)
            .unwrap_or(60.0)
    }
}

/// Bonus de atajada según qué tan alineada está la estirada con el remate.
pub fn shootout_dive_bonus(dive: Vec2, aim: Vec2) -> f32 {
    let distance = (dive.y - aim.y).abs().min(2.0);
    (1.0 - distance / 2.0).clamp(0.0, 1.0) * 0.35
}

/// Ganador de una tanda de penales, si ya está definida.
pub fn shootout_winner(attempts: [u8; 2], goals: [u8; 2]) -> Option<usize> {
    let remaining = |t: usize| 5u8.saturating_sub(attempts[t]);
    if goals[0] > goals[1] + remaining(1) {
        return Some(0);
    }
    if goals[1] > goals[0] + remaining(0) {
        return Some(1);
    }
    if attempts[0] >= 5 && attempts[1] >= 5 && attempts[0] == attempts[1] && goals[0] != goals[1] {
        return Some(if goals[0] > goals[1] { 0 } else { 1 });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::World;

    fn engine(rules: CompetitionRules, seed: u64) -> MatchEngine {
        let world = World::sample();
        let home = *world.teams.keys().next().unwrap();
        let away = *world.teams.keys().nth(1).unwrap();
        let config = MatchConfig {
            home,
            away,
            rules,
            physics: world.physics,
            seed,
        };
        let mut engine = MatchEngine::new(&world, config);
        engine.set_time_scale(120.0);
        engine
    }

    #[test]
    fn friendly_match_finishes_with_valid_score() {
        let mut e = engine(CompetitionRules::standard(), 1);
        e.simulate_to_end();
        assert!(e.finished());
        let result = e.result().unwrap();
        assert!(result.home_goals <= 20 && result.away_goals <= 20);
        assert_eq!(result.home_goals, e.teams[0].score);
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::FullTime)));
    }

    #[test]
    fn same_seed_same_result() {
        let mut a = engine(CompetitionRules::standard(), 99);
        let mut b = engine(CompetitionRules::standard(), 99);
        a.simulate_to_end();
        b.simulate_to_end();
        assert_eq!(a.result(), b.result());
        assert_eq!(a.events().len(), b.events().len());
    }

    #[test]
    fn substitution_limit_is_respected() {
        let mut rules = CompetitionRules::standard();
        rules.substitutions = 1;
        rules.bench_size = 7;
        let mut e = engine(rules, 5);
        e.simulate_to_end();
        assert!(e.teams[0].subs_used <= 1);
        assert!(e.teams[1].subs_used <= 1);
    }

    #[test]
    fn zero_substitutions_means_no_subs() {
        let mut rules = CompetitionRules::standard();
        rules.substitutions = 0;
        let mut e = engine(rules, 7);
        e.simulate_to_end();
        assert_eq!(e.teams[0].subs_used, 0);
        assert_eq!(e.teams[1].subs_used, 0);
    }

    #[test]
    fn knockout_draw_goes_to_penalties() {
        // Con alargue y penales, un empate debe terminar definido por penales.
        let mut rules = CompetitionRules::cup();
        rules.match_minutes = 90;
        let mut e = engine(rules, 3);
        e.simulate_to_end();
        let result = e.result().unwrap();
        assert!(e.finished());
        if result.home_goals == result.away_goals {
            assert!(result.home_penalties.is_some() && result.away_penalties.is_some());
            assert_ne!(result.home_penalties, result.away_penalties);
        }
    }

    #[test]
    fn offside_position_detection() {
        let world = World::sample();
        let home = *world.teams.keys().next().unwrap();
        let away = *world.teams.keys().nth(1).unwrap();
        let config = MatchConfig::friendly(&world, home, away, 1);
        let mut e = MatchEngine::new(&world, config);
        // Equipo 0 ataca +x: poner al arquero rival en x=100 y un defensor en x=60.
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(100.0, 34.0);
        e.teams[1].players[0].position = rb_data::Position::Gk;
        e.teams[1].players[1].on_pitch = true;
        e.teams[1].players[1].pos = Vec2::new(60.0, 34.0);
        e.teams[1].players[1].position = rb_data::Position::Cb;
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(70.0, 34.0);
        e.ball.pos = Vec2::new(50.0, 34.0);
        assert!(e.is_offside_position(0, 0));
        e.teams[0].players[0].pos = Vec2::new(55.0, 34.0);
        assert!(!e.is_offside_position(0, 0));
    }

    #[test]
    fn shootout_winner_rules() {
        assert_eq!(shootout_winner([5, 5], [4, 2]), Some(0));
        assert_eq!(shootout_winner([5, 5], [4, 5]), Some(1));
        assert_eq!(shootout_winner([1, 1], [1, 0]), None);
        // Muerte súbita.
        assert_eq!(shootout_winner([6, 6], [5, 4]), Some(0));
        assert_eq!(shootout_winner([6, 6], [5, 5]), None);
    }

    #[test]
    fn human_can_move_controlled_player() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 21);
        assert!(e.set_human_team(Some(0)));
        e.step(1.0 / 60.0);
        let ci = e.controlled_index().expect("hay jugador controlado");
        let before = e.teams[0].players[ci].pos;
        e.apply_input(PlayerInput::move_towards(Vec2::new(1.0, 0.0)));
        for _ in 0..20 {
            e.step(1.0 / 60.0);
        }
        let after = e.teams[0].players[ci].pos;
        assert!(after.distance(before) > 0.1, "no se movió: {before:?} -> {after:?}");
    }

    #[test]
    fn switch_changes_controlled_player_without_possession() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 22);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        let first = e.controlled_index();
        e.apply_input(PlayerInput {
            switch: true,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert_ne!(e.controlled_index(), first);
    }

    #[test]
    fn human_shoot_registers_shot() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 23);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let ci = e.controlled_index().unwrap_or(0);
        e.teams[0].players[ci].pos = Vec2::new(80.0, 34.0);
        e.ball.pos = e.teams[0].players[ci].pos;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: ci,
        });
        let before = e.stats.shots[0];
        e.apply_input(PlayerInput {
            shoot: true,
            ..Default::default()
        });
        e.step(1.0 / 60.0);
        assert!(e.stats.shots[0] > before);
    }

    #[test]
    fn no_human_means_no_control() {
        let mut e = engine(CompetitionRules::standard(), 24);
        assert!(e.human_team().is_none());
        assert!(e.controlled_player().is_none());
        assert!(!e.set_human_team(Some(2)));
        assert!(e.set_human_team(Some(1)));
        assert_eq!(e.human_team(), Some(1));
        assert!(!e.set_human_team(None));
        assert!(e.human_team().is_none());
    }

    #[test]
    fn shot_power_changes_ball_speed() {
        let mut low = engine(CompetitionRules::standard(), 31);
        let mut high = engine(CompetitionRules::standard(), 31);
        for e in [&mut low, &mut high] {
            e.set_human_team(Some(0));
            e.phase = MatchPhase::Playing;
        }
        let ci = low.controlled_index().unwrap();
        for e in [&mut low, &mut high] {
            e.teams[0].players[ci].pos = Vec2::new(80.0, 34.0);
            e.ball.owner = Some(PlayerRef { team: 0, player: ci });
        }
        low.apply_input(PlayerInput { shoot: true, shot_power: 0.15, ..Default::default() });
        low.apply_human(0.0);
        high.apply_input(PlayerInput { shoot: true, shot_power: 1.0, ..Default::default() });
        high.apply_human(0.0);
        assert!(high.ball.velocity.length() > low.ball.velocity.length() + 3.0);
    }

    #[test]
    fn through_pass_sends_ball_forward() {
        let mut e = engine(CompetitionRules::standard(), 32);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let ci = e.controlled_index().unwrap();
        e.teams[0].players[ci].pos = Vec2::new(40.0, 34.0);
        e.ball.owner = Some(PlayerRef { team: 0, player: ci });
        // Asegurar un compañero adelantado.
        let mate = (0..e.teams[0].players.len())
            .find(|i| *i != ci)
            .unwrap();
        e.teams[0].players[mate].on_pitch = true;
        e.teams[0].players[mate].sent_off = false;
        e.teams[0].players[mate].pos = Vec2::new(62.0, 30.0);
        e.apply_input(PlayerInput { through: true, ..Default::default() });
        e.apply_human(0.0);
        assert!(e.ball.owner.is_none());
        assert!(e.ball.velocity.x > 0.0, "el pase filtrado debe ir adelante");
    }

    #[test]
    fn committed_tackle_can_win_the_ball() {
        let mut e = engine(CompetitionRules::standard(), 33);
        e.phase = MatchPhase::Playing;
        let tackler = e.teams[0].on_pitch_indices()[0];
        let rival = e.teams[1].on_pitch_indices()[0];
        e.teams[0].players[tackler].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[tackler].attributes.tackling = 99;
        e.teams[0].players[tackler].attributes.defending = 99;
        e.teams[1].players[rival].pos = Vec2::new(50.5, 34.0);
        e.teams[1].players[rival].attributes.dribbling = 1;
        e.teams[1].players[rival].attributes.ball_control = 1;
        e.ball.pos = e.teams[1].players[rival].pos;
        e.ball.owner = Some(PlayerRef { team: 1, player: rival });

        let mut wins = 0;
        for _ in 0..10 {
            e.teams[0].players[tackler].tackle_cooldown = 0.0;
            e.ball.owner = Some(PlayerRef { team: 1, player: rival });
            let owner = PlayerRef { team: 1, player: rival };
            e.try_tackle_committed(0, tackler, owner, true);
            if e.ball.owner.map(|o| o.team) == Some(0) {
                wins += 1;
            }
            // Reponer la posesión rival para el siguiente intento.
            e.ball.owner = Some(owner);
        }
        assert!(wins > 0, "con atributos 99 vs 1 debería ganar alguna vez");
    }

    #[test]
    fn tactics_shift_the_formation() {
        let mut defensive = engine(CompetitionRules::standard(), 34);
        let mut offensive = engine(CompetitionRules::standard(), 34);
        defensive.teams[0].tactics.attacking = 0;
        offensive.teams[0].tactics.attacking = 100;
        let player = &defensive.teams[0].players[0];
        let d = defensive.tactical_base(0, player, true).x;
        let player = &offensive.teams[0].players[0];
        let o = offensive.tactical_base(0, player, true).x;
        assert!(o > d + 3.0, "ataque 100 ({o}) debería estar más adelante que 0 ({d})");
    }

    #[test]
    fn difficulty_scales_ai_skill() {
        let mut e = engine(CompetitionRules::standard(), 35);
        e.set_human_team(Some(0));
        e.set_difficulty(Difficulty::Beginner);
        let beginner = e.ai_skill(1);
        e.set_difficulty(Difficulty::Superstar);
        let superstar = e.ai_skill(1);
        assert!(superstar > beginner);
        // El equipo humano no cambia con la dificultad.
        assert_eq!(e.ai_skill(0), 0.5);
    }

    #[test]
    fn auto_switches_on_possession_change() {        let mut e = engine(CompetitionRules::standard(), 36);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.apply_human(0.0);

        // Controlado forzado lejos del balón.
        let far = e.teams[0]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.is_goalkeeper())
            .max_by(|(_, a), (_, b)| {
                a.pos
                    .distance(e.ball.pos)
                    .partial_cmp(&b.pos.distance(e.ball.pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
            .unwrap();
        if let Some(human) = e.humans[0].as_mut() {
            human.controlled = Some(far);
        }

        // El rival toma la pelota en una zona lejana.
        let rival = e.teams[1].on_pitch_indices()[0];
        e.teams[1].players[rival].pos = Vec2::new(20.0, 34.0);
        e.ball.pos = Vec2::new(20.0, 34.0);
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: rival,
        });
        e.apply_human(0.0);

        let controlled = e.controlled_index().unwrap();
        let nearest = e.teams[0]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.is_goalkeeper())
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance(e.ball.pos)
                    .partial_cmp(&b.pos.distance(e.ball.pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
            .unwrap();
        assert_eq!(controlled, nearest);
    }

    #[test]
    fn quick_substitution_respects_the_limit() {
        let mut e = engine(CompetitionRules::standard(), 37);
        let mut count = 0;
        while e.quick_substitution(0).is_some() {
            count += 1;
        }
        assert_eq!(count, 3);
        assert_eq!(e.teams[0].subs_used, 3);
        assert!(e.quick_substitution(0).is_none());
        assert_eq!(e.remaining_substitutions(0), 0);
    }

    #[test]
    fn manual_substitution_swaps_players() {
        let mut e = engine(CompetitionRules::standard(), 38);
        let out = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        let incoming = e.teams[0].bench_indices()[0];
        let out_id = e.teams[0].players[out].player_id;
        let in_id = e.teams[0].players[incoming].player_id;
        e.substitute(0, out_id, in_id).unwrap();
        assert!(!e.teams[0].players[out].on_pitch);
        assert!(e.teams[0].players[incoming].on_pitch);
        assert_eq!(e.teams[0].subs_used, 1);
        // No se puede volver a meter a un jugador que ya salió en el mismo partido.
        assert!(e.substitute(0, out_id, in_id).is_err());
    }

    #[test]
    fn human_free_kick_waits_for_input() {
        let mut e = engine(CompetitionRules::standard(), 41);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(60.0, 34.0));
        e.execute_restart();
        assert!(matches!(e.phase, MatchPhase::SetPiece { .. }));
        assert!(e.set_piece_state().is_some());
        assert_eq!(e.set_piece_kind(), Some(RestartKind::FreeKick));

        e.apply_input(PlayerInput {
            shoot: true,
            shot_power: 0.9,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.set_piece_state().is_none());
        assert_eq!(e.phase, MatchPhase::Playing);
        assert!(e.ball.owner.is_none());
    }

    #[test]
    fn ai_free_kick_is_taken_automatically() {
        let mut e = engine(CompetitionRules::standard(), 42);
        e.begin_restart(RestartKind::FreeKick, 1, Vec2::new(40.0, 34.0));
        e.execute_restart();
        assert_eq!(e.phase, MatchPhase::Playing);
        assert!(e.ball.owner.is_some());
        assert!(e.set_piece_state().is_none());
    }

    #[test]
    fn human_penalty_enters_set_piece() {
        let mut e = engine(CompetitionRules::standard(), 43);
        e.set_human_team(Some(0));
        e.begin_restart(
            RestartKind::Penalty,
            0,
            geometry::penalty_spot(GoalSide::Right),
        );
        e.execute_restart();
        assert!(matches!(
            e.phase,
            MatchPhase::SetPiece {
                kind: RestartKind::Penalty,
                ..
            }
        ));
        assert!(e.set_piece_state().is_some());
    }

    #[test]
    fn human_set_piece_taker_is_an_outfield_player() {
        let mut e = engine(CompetitionRules::standard(), 45);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(0.0, 0.0));
        e.execute_restart();
        let controlled = e.controlled_index().expect("hay jugador controlado");
        assert!(
            !e.teams[0].players[controlled].is_goalkeeper(),
            "el ejecutante no debe ser arquero"
        );
        assert!(
            e.teams[0].players[controlled].pos.distance(e.ball.pos) < 3.0,
            "el ejecutante debe estar junto al balón"
        );
    }

    #[test]
    fn shot_to_the_post_bounces_out() {        let mut e = engine(CompetitionRules::standard(), 51);
        e.phase = MatchPhase::Playing;
        let (mouth_min, _) = geometry::goal_mouth_y();
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.1, mouth_min + 0.05);
        e.ball.velocity = Vec2::new(15.0, 0.0);
        e.ball.height = 0.5;
        e.ball.last_touch = Some(PlayerRef {
            team: 0,
            player: 0,
        });
        let restarted = e.check_ball_rules();
        assert!(restarted);
        assert!(e.ball.velocity.x < 0.0, "el balón debe rebotar");
        assert!(e
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Woodwork { .. })));
        assert_eq!(e.teams[0].score + e.teams[1].score, 0);
    }

    #[test]
    fn shot_kind_changes_trajectory() {
        use crate::input::{PlayerInput, ShotKind};
        let mut vertical = Vec::new();
        for kind in [ShotKind::Low, ShotKind::Normal, ShotKind::Chip] {
            let mut e = engine(CompetitionRules::standard(), 50);
            e.set_human_team(Some(0));
            e.phase = MatchPhase::Playing;
            let ci = e.controlled_index().unwrap();
            e.teams[0].players[ci].pos = Vec2::new(80.0, 34.0);
            e.ball.owner = Some(PlayerRef {
                team: 0,
                player: ci,
            });
            e.apply_input(PlayerInput {
                shoot: true,
                shot_power: 0.6,
                shot_kind: kind,
                ..Default::default()
            });
            e.apply_human(0.0);
            vertical.push(e.ball.vertical_velocity);
            assert!(e.ball.spin.abs() <= 24.0);
        }
        assert!(vertical[0] < vertical[1], "bajo < normal: {vertical:?}");
        assert!(vertical[1] < vertical[2], "normal < bombeado: {vertical:?}");
    }

    #[test]
    fn set_piece_auto_takes_after_timeout() {
        let mut e = engine(CompetitionRules::standard(), 44);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::Corner, 0, Vec2::new(0.0, 0.0));
        e.execute_restart();
        assert!(e.set_piece_state().is_some());
        // time_scale 120: 8 segundos de juego son 4 pasos fijos.
        for _ in 0..8 {
            e.step(1.0 / 60.0);
        }
        assert!(e.set_piece_state().is_none());
        assert_eq!(e.phase, MatchPhase::Playing);
    }

    #[test]
    fn cross_sends_ball_toward_the_box() {
        let mut e = engine(CompetitionRules::standard(), 46);
        e.phase = MatchPhase::Playing;
        let owner = PlayerRef { team: 0, player: 0 };
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].sent_off = false;
        e.teams[0].players[0].pos = Vec2::new(80.0, 10.0);
        let receiver = 1;
        e.teams[0].players[receiver].on_pitch = true;
        e.teams[0].players[receiver].sent_off = false;
        e.teams[0].players[receiver].pos = Vec2::new(95.0, 34.0);
        e.ball.pos = e.teams[0].players[0].pos;
        e.ball.owner = Some(owner);
        e.cross(owner);
        assert!(e.ball.owner.is_none());
        assert!(
            e.ball.velocity.x > 0.0,
            "el centro debe ir hacia el arco rival: {:?}",
            e.ball.velocity
        );
        assert!(e.ball.vertical_velocity > 0.0, "el centro debe ser aéreo");
    }

    #[test]
    fn aerial_ball_can_be_headed() {
        let mut e = engine(CompetitionRules::standard(), 47);
        e.phase = MatchPhase::Playing;
        let p = e.teams[0].on_pitch_indices()[0];
        e.teams[0].players[p].pos = Vec2::new(60.0, 34.0);
        let mut headed = false;
        for _ in 0..100 {
            e.ball.pos = Vec2::new(60.2, 34.0);
            e.ball.height = 1.8;
            e.ball.velocity = Vec2::new(1.0, 0.0);
            e.ball.last_touch = None;
            e.try_header();
            if e.ball.last_touch.is_some() && e.ball.speed() > 5.0 {
                headed = true;
                break;
            }
        }
        assert!(headed, "algún jugador debería cabecear");
    }

    #[test]
    fn attacker_target_stays_onside() {
        let mut e = engine(CompetitionRules::standard(), 48);
        e.phase = MatchPhase::Playing;
        for p in e.teams[1].players.iter_mut() {
            if p.on_pitch {
                p.pos = Vec2::new(70.0, p.pos.y.clamp(5.0, 63.0));
            }
        }
        if let Some(gk) = e.teams[1].goalkeeper_index() {
            e.teams[1].players[gk].pos = Vec2::new(100.0, 34.0);
        }
        let attacker = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| p.on_pitch && p.role == crate::ai::AiRole::Attacker)
            .map(|(i, _)| i)
            .expect("hay atacante");
        let target = e.compute_target(0, attacker, None, Some(0));
        assert!(
            target.x <= 70.0 - 1.5 + 0.01,
            "el atacante quedaría offside: {target:?}"
        );
    }

    #[test]
    fn first_touch_can_be_kept_or_lost() {
        let mut e = engine(CompetitionRules::standard(), 49);
        e.phase = MatchPhase::Playing;
        let p = e.teams[0].on_pitch_indices()[0];
        e.teams[0].players[p].pos = Vec2::new(10.0, 10.0);
        let mut kept = false;
        let mut lost = false;
        for _ in 0..200 {
            e.ball.owner = None;
            e.ball.pos = e.teams[0].players[p].pos;
            e.ball.velocity = Vec2::new(20.0, 0.0);
            e.ball.height = 0.0;
            e.update_possession();
            if e.ball.owner.is_some() {
                kept = true;
            } else {
                lost = true;
            }
        }
        assert!(kept && lost, "kept={kept} lost={lost}");
    }

    #[test]
    fn one_two_return_is_preferred() {
        let mut e = engine(CompetitionRules::standard(), 52);
        e.phase = MatchPhase::Playing;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: 0,
        });
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
            p.sent_off = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
            p.sent_off = false;
        }
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(40.0, 34.0);
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].pos = Vec2::new(56.0, 34.0);
        e.teams[0].players[1].position = rb_data::Position::Cmf;
        e.teams[0].players[2].on_pitch = true;
        e.teams[0].players[2].pos = Vec2::new(60.0, 34.0);
        e.teams[0].players[2].position = rb_data::Position::Cmf;
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(90.0, 34.0);
        e.teams[1].players[0].position = rb_data::Position::Gk;
        e.teams[1].players[1].on_pitch = true;
        e.teams[1].players[1].pos = Vec2::new(95.0, 34.0);
        e.ball.pos = e.teams[0].players[0].pos;

        assert_eq!(e.best_pass_option(0, 0, false), Some(2));
        e.teams[0].players[1].run_timer = 1.0;
        assert_eq!(e.best_pass_option(0, 0, false), Some(1));
    }

    #[test]
    fn fullback_overlaps_when_attacking() {
        let mut e = engine(CompetitionRules::standard(), 53);
        e.phase = MatchPhase::Playing;
        let fullback = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| {
                matches!(
                    p.position,
                    rb_data::Position::Lb | rb_data::Position::Rb
                ) && p.on_pitch
            })
            .map(|(i, _)| i)
            .expect("hay lateral en cancha");
        e.ball.pos = Vec2::new(85.0, e.teams[0].players[fullback].pos.y);
        let attacking = e.compute_target(0, fullback, None, Some(0));
        let neutral = e.compute_target(0, fullback, None, None);
        assert!(
            attacking.x > neutral.x + 4.0,
            "attacking {attacking:?} neutral {neutral:?}"
        );
    }

    #[test]
    fn two_humans_control_different_teams() {
        let mut e = engine(CompetitionRules::standard(), 54);
        assert!(e.set_human_team_slot(0, Some(0)));
        assert!(e.set_human_team_slot(1, Some(1)));
        assert_eq!(e.human_count(), 2);
        assert_eq!(e.human_team_slot(0), Some(0));
        assert_eq!(e.human_team_slot(1), Some(1));
        // No se puede repetir equipo.
        assert!(!e.set_human_team_slot(1, Some(0)));
        assert_eq!(e.human_team_slot(1), Some(1));
        // Liberar la ranura 1.
        assert!(!e.set_human_team_slot(1, None));
        assert_eq!(e.human_count(), 1);
    }

    #[test]
    fn two_humans_move_independently() {
        let mut e = engine(CompetitionRules::standard(), 55);
        e.set_human_team_slot(0, Some(0));
        e.set_human_team_slot(1, Some(1));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(200.0, 200.0); // lejos: nadie toma la pelota
        let p0 = e.controlled_index_slot(0).unwrap();
        let p1 = e.controlled_index_slot(1).unwrap();
        let start0 = e.teams[0].players[p0].pos;
        let start1 = e.teams[1].players[p1].pos;
        e.apply_input_slot(0, PlayerInput::move_towards(Vec2::new(1.0, 0.0)));
        e.apply_input_slot(1, PlayerInput::move_towards(Vec2::new(-1.0, 0.0)));
        for _ in 0..10 {
            e.apply_human(1.0 / 60.0);
            e.move_players(1.0 / 60.0, 1.0 / 60.0);
        }
        let end0 = e.teams[0].players[p0].pos;
        let end1 = e.teams[1].players[p1].pos;
        assert!(end0.x > start0.x, "jugador 0: {start0:?} -> {end0:?}");
        assert!(end1.x < start1.x, "jugador 1: {start1:?} -> {end1:?}");
    }

    #[test]
    fn fixed_human_player_ignores_ball_owner() {
        let mut e = engine(CompetitionRules::standard(), 56);
        e.set_human_team(Some(0));
        let fixed = e.lock_human_player(0).expect("hay jugador para fijar");
        let other = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| p.player_id != fixed && p.on_pitch && !p.sent_off)
            .map(|(i, _)| i)
            .unwrap();
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: other,
        });
        e.apply_human(0.0);
        let controlled = e.controlled_index().unwrap();
        assert_eq!(e.teams[0].players[controlled].player_id, fixed);
    }

    #[test]
    fn fixed_player_is_released_after_leaving_the_pitch() {
        let mut e = engine(CompetitionRules::standard(), 57);
        e.set_human_team(Some(0));
        let fixed = e.lock_human_player(0).unwrap();
        let bench = e.teams[0].bench_indices()[0];
        let incoming = e.teams[0].players[bench].player_id;
        e.substitute(0, fixed, incoming).unwrap();
        e.apply_human(0.0);
        assert!(e.fixed_human_player(0).is_none());
        assert_ne!(
            e.teams[0].players[e.controlled_index().unwrap()].player_id,
            fixed
        );
    }

    #[test]
    fn unlock_restores_normal_switching() {
        let mut e = engine(CompetitionRules::standard(), 58);
        e.set_human_team(Some(0));
        e.lock_human_player(0).unwrap();
        assert!(e.fixed_human_player(0).is_some());
        e.unlock_human_player(0);
        assert!(e.fixed_human_player(0).is_none());
    }

    #[test]
    fn shot_angle_quality_is_higher_central() {
        let e = engine(CompetitionRules::standard(), 59);
        let central = e.shot_angle_quality(0, Vec2::new(80.0, 34.0));
        let wide = e.shot_angle_quality(0, Vec2::new(100.0, 8.0));
        assert!(central > wide, "central {central} vs wide {wide}");
        assert!((0.0..=1.0).contains(&central));
    }

    #[test]
    fn goalkeeper_positions_between_ball_and_goal() {
        let mut e = engine(CompetitionRules::standard(), 60);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.ball.pos = Vec2::new(80.0, 10.0);
        let target = e.compute_target(0, gk, None, Some(1));
        assert!(target.x < 5.0, "el arquero debe estar cerca de su arco: {target:?}");
        assert!(
            target.y > 10.0 && target.y <= 34.0 + 0.01,
            "el arquero debe cubrir el ángulo: {target:?}"
        );
    }

    #[test]
    fn second_defender_covers_goal_side() {
        let mut e = engine(CompetitionRules::standard(), 61);
        e.ball.pos = Vec2::new(70.0, 34.0);
        let defenders: Vec<usize> = e.teams[0]
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.position.is_defender())
            .map(|(i, _)| i)
            .take(3)
            .collect();
        assert_eq!(defenders.len(), 3);
        for (offset, index) in defenders.iter().enumerate() {
            e.teams[0].players[*index].pos = Vec2::new(50.0 + offset as f32 * 5.0, 34.0);
            e.teams[0].players[*index].on_pitch = true;
        }
        // El segundo más cercano está a 55 m del origen, a 15 del balón.
        let cover = defenders[1];
        let target = e.compute_target(0, cover, None, Some(1));
        assert!(target.x < 70.0, "debe cubrir del lado del arco: {target:?}");
        assert!(target.x > 0.0);
    }

    #[test]
    fn cutback_goes_back_toward_the_box() {        let mut e = engine(CompetitionRules::standard(), 62);
        e.phase = MatchPhase::Playing;
        let owner_index = e.teams[0].on_pitch_indices()[0];
        e.teams[0].players[owner_index].pos = Vec2::new(103.0, 10.0);
        e.ball.pos = e.teams[0].players[owner_index].pos;
        let owner = PlayerRef {
            team: 0,
            player: owner_index,
        };
        e.ball.owner = Some(owner);
        e.cutback(owner);
        assert!(e.ball.owner.is_none());
        assert!(
            e.ball.velocity.x < 0.0,
            "el centro atrás debe ir hacia el área: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn match_rating_rewards_contributions() {
        let world = World::sample();
        let data = world.players.values().next().unwrap();
        let mut player = MatchPlayer::from_data(data, 0);
        let base = player.match_rating(false, false);
        player.goals = 2;
        let with_goals = player.match_rating(false, false);
        assert!(with_goals > base + 1.5);
        player.yellow_cards = 1;
        assert!(player.match_rating(false, false) < with_goals);
        assert!(player.match_rating(true, false) > player.match_rating(false, true));
        assert!((3.0..=10.0).contains(&player.match_rating(false, false)));
    }

    #[test]
    fn full_match_has_ratings_and_mvp() {
        let mut e = engine(CompetitionRules::standard(), 64);
        e.simulate_to_end();
        let ratings = e.player_ratings();
        assert!(!ratings.is_empty());
        assert!(ratings.iter().all(|r| (3.0..=10.0).contains(&r.rating)));
        let mvp = e.man_of_the_match().unwrap();
        assert_eq!(mvp, ratings[0]);
        let goals: u32 = ratings.iter().map(|r| r.goals as u32).sum();
        let assists: u32 = ratings.iter().map(|r| r.assists as u32).sum();
        assert!(assists <= goals, "asistencias {assists} > goles {goals}");
    }

    #[test]
    fn shootout_waits_for_human_shot() {
        let mut e = engine(CompetitionRules::cup(), 65);
        e.set_human_team(Some(0));
        e.start_shootout();
        e.step(1.0 / 60.0);
        let info = e.shootout_info().expect("hay tanda");
        assert!(info.waiting_human);
        assert!(info.human_shooting);
        let attempts = info.attempts;
        assert!(e.submit_shootout(Vec2::new(0.2, 0.1), 0.8));
        let info = e.shootout_info().unwrap();
        assert!(info.result.is_some());
        assert_eq!(info.attempts[0], attempts[0] + 1);
    }

    #[test]
    fn shootout_ai_advances_alone() {
        let mut e = engine(CompetitionRules::cup(), 66);
        e.start_shootout();
        for _ in 0..600 {
            e.step(1.0 / 60.0);
        }
        if let Some(info) = e.shootout_info() {
            assert!(info.attempts[0] + info.attempts[1] > 0);
        } else {
            assert!(e.finished());
        }
    }

    #[test]
    fn shootout_ends_with_a_winner() {
        let mut e = engine(CompetitionRules::cup(), 67);
        e.start_shootout();
        e.simulate_to_end();
        assert!(e.finished());
        let result = e.result().unwrap();
        assert!(result.home_penalties.is_some() && result.away_penalties.is_some());
        assert_ne!(result.home_penalties, result.away_penalties);
    }

    #[test]
    fn shootout_does_not_deadlock_with_human() {
        let mut e = engine(CompetitionRules::cup(), 68);
        e.set_human_team(Some(0));
        e.start_shootout();
        e.simulate_to_end();
        assert!(e.finished());
    }

    #[test]
    fn dive_bonus_rewards_alignment() {
        let aim = Vec2::new(0.0, 0.8);
        let aligned = shootout_dive_bonus(Vec2::new(0.0, 0.8), aim);
        let opposite = shootout_dive_bonus(Vec2::new(0.0, -0.8), aim);
        let middle = shootout_dive_bonus(Vec2::new(0.0, 0.0), aim);
        assert!(aligned > middle && middle > opposite);
        assert!(aligned <= 0.35);
    }

    #[test]
    fn dive_only_applies_when_the_human_defends() {
        let mut e = engine(CompetitionRules::cup(), 69);
        e.set_human_team(Some(0));
        e.start_shootout();
        // Turno 0: patea el humano, no puede estirarse.
        assert!(!e.set_shootout_dive(Vec2::new(0.0, 1.0)));
        e.step(1.0 / 60.0);
        assert!(e.submit_shootout(Vec2::ZERO, 0.7));
        // Esperar a que pase el resultado y cambie el turno.
        for _ in 0..80 {
            e.step(1.0 / 60.0);
        }
        let info = e.shootout_info().unwrap();
        assert_eq!(info.team_turn, 1);
        assert!(e.set_shootout_dive(Vec2::new(0.0, 1.0)));
    }

    #[test]
    fn knock_on_pushes_ball_and_boosts() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 70);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let ci = e.controlled_index().unwrap();
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: ci,
        });
        e.ball.pos = e.teams[0].players[ci].pos;
        e.teams[0].players[ci].facing = Vec2::X;
        e.apply_input(PlayerInput {
            skill: true,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.ball.owner.is_none());
        assert!(e.ball.velocity.x > 5.0, "{:?}", e.ball.velocity);
        assert!(e.teams[0].players[ci].burst_timer > 0.0);
    }

    #[test]
    fn skill_without_ball_gives_burst_only() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 71);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(200.0, 200.0);
        let ci = e.controlled_index().unwrap();
        e.apply_input(PlayerInput {
            skill: true,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.teams[0].players[ci].burst_timer > 0.0);
        assert_eq!(e.ball.pos, Vec2::new(200.0, 200.0));
    }

    #[test]
    fn switch_play_finds_the_far_side() {
        let mut e = engine(CompetitionRules::standard(), 72);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(50.0, 10.0);
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].pos = Vec2::new(60.0, 55.0);
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(95.0, 34.0);
        e.ball.pos = e.teams[0].players[0].pos;
        let owner = PlayerRef {
            team: 0,
            player: 0,
        };
        e.ball.owner = Some(owner);
        assert!(e.switch_play(owner));
        assert!(e.ball.owner.is_none());
        assert!(
            e.ball.velocity.y > 0.0,
            "debe ir hacia la banda lejana: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn defensive_line_steps_up_when_opponent_is_deep() {
        let mut e = engine(CompetitionRules::standard(), 73);
        e.phase = MatchPhase::Playing;
        let midfielder = e.teams[0]
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| p.on_pitch && p.role == crate::ai::AiRole::Midfielder)
            .map(|(i, _)| i)
            .expect("hay volante");
        e.ball.pos = Vec2::new(20.0, 34.0);
        let deep = e.compute_target(0, midfielder, None, Some(1));
        e.ball.pos = Vec2::new(80.0, 34.0);
        let high = e.compute_target(0, midfielder, None, Some(1));
        assert!(
            high.x > deep.x + 1.5,
            "la línea debe adelantarse: deep {deep:?} high {high:?}"
        );
    }

    #[test]
    fn weather_changes_ball_friction() {
        let mut e = engine(CompetitionRules::standard(), 74);
        e.set_weather(rb_core::weather::Weather::Clear);
        let clear = e.effective_physics().ball_friction;
        e.set_weather(rb_core::weather::Weather::Rain);
        let rain = e.effective_physics().ball_friction;
        e.set_weather(rb_core::weather::Weather::Snow);
        let snow = e.effective_physics().ball_friction;
        assert!(rain < clear && clear < snow, "{rain} {clear} {snow}");
        assert_eq!(e.weather(), rb_core::weather::Weather::Snow);
    }

    #[test]
    fn every_weather_completes_a_match() {
        for (index, weather) in rb_core::weather::Weather::ALL.iter().enumerate() {
            let mut e = engine(CompetitionRules::standard(), 75 + index as u64);
            e.set_weather(*weather);
            e.simulate_to_end();
            assert!(e.finished(), "{weather:?} no terminó");
        }
    }

    #[test]
    fn aimed_pass_prefers_the_pointed_teammate() {
        let mut e = engine(CompetitionRules::standard(), 76);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(40.0, 34.0);
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].pos = Vec2::new(58.0, 34.0);
        e.teams[0].players[2].on_pitch = true;
        e.teams[0].players[2].pos = Vec2::new(46.0, 52.0);
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(90.0, 34.0);
        e.teams[1].players[0].position = rb_data::Position::Gk;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: 0,
        });
        e.ball.pos = e.teams[0].players[0].pos;

        let right = e.best_pass_option_towards(0, 0, Vec2::new(1.0, 0.0), true);
        let up = e.best_pass_option_towards(0, 0, Vec2::new(0.0, 1.0), true);
        assert_eq!(right, Some(1));
        assert_eq!(up, Some(2));
    }

    #[test]
    fn aimed_through_pass_follows_direction() {
        let mut e = engine(CompetitionRules::standard(), 77);
        e.phase = MatchPhase::Playing;
        for p in e.teams[0].players.iter_mut() {
            p.on_pitch = false;
        }
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[0].players[0].on_pitch = true;
        e.teams[0].players[0].pos = Vec2::new(40.0, 34.0);
        e.teams[0].players[1].on_pitch = true;
        e.teams[0].players[1].pos = Vec2::new(60.0, 20.0);
        e.teams[0].players[2].on_pitch = true;
        e.teams[0].players[2].pos = Vec2::new(60.0, 48.0);
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(95.0, 34.0);
        e.teams[1].players[0].position = rb_data::Position::Gk;
        let owner = PlayerRef {
            team: 0,
            player: 0,
        };
        e.ball.owner = Some(owner);
        e.ball.pos = e.teams[0].players[0].pos;
        e.through_pass_aimed(owner, Some(Vec2::new(0.0, -1.0)));
        assert!(e.ball.owner.is_none());
        assert!(
            e.ball.velocity.y < 0.0,
            "debe ir hacia el compañero de arriba: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn human_throw_in_enters_set_piece() {
        let mut e = engine(CompetitionRules::standard(), 78);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::ThrowIn, 0, Vec2::new(50.0, 0.0));
        e.execute_restart();
        assert!(matches!(
            e.phase,
            MatchPhase::SetPiece {
                kind: RestartKind::ThrowIn,
                ..
            }
        ));
        e.apply_input(PlayerInput {
            shoot: true,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert_eq!(e.phase, MatchPhase::Playing);
        assert!(e.ball.owner.is_none());
    }

    #[test]
    fn human_goal_kick_is_taken_by_the_goalkeeper() {
        let mut e = engine(CompetitionRules::standard(), 79);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::GoalKick, 0, Vec2::new(5.0, 34.0));
        e.execute_restart();
        let controlled = e.controlled_index().expect("hay jugador controlado");
        assert!(e.teams[0].players[controlled].is_goalkeeper());
    }

    #[test]
    fn ai_throw_in_stays_automatic() {
        let mut e = engine(CompetitionRules::standard(), 80);
        e.begin_restart(RestartKind::ThrowIn, 1, Vec2::new(50.0, 0.0));
        e.execute_restart();
        assert_eq!(e.phase, MatchPhase::Playing);
        assert!(e.ball.owner.is_some());
    }

    #[test]
    fn injury_slows_the_player() {
        let world = World::sample();
        let data = world.players.values().next().unwrap();
        let mut player = MatchPlayer::from_data(data, 0);
        let healthy = player.effective_speed();
        player.injury = 1;
        let mild = player.effective_speed();
        player.injury = 2;
        let severe = player.effective_speed();
        assert!(mild < healthy && severe < mild, "{healthy} {mild} {severe}");
        assert!(player.must_leave());
        player.injury = 1;
        assert!(!player.must_leave() && player.is_injured());
    }

    #[test]
    fn severely_injured_player_is_substituted_first() {
        let mut e = engine(CompetitionRules::standard(), 81);
        e.phase = MatchPhase::Playing;
        let index = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        // Sano pero cansado: normalmente saldría este.
        for p in e.teams[0].players.iter_mut() {
            if p.on_pitch && !p.is_goalkeeper() {
                p.stamina = 0.95;
            }
        }
        e.teams[0].players[index].injury = 2;
        let subs_before = e.teams[0].subs_used;
        e.sub_check_timer = 0.0;
        e.update_substitutions(1.0);
        assert_eq!(e.teams[0].subs_used, subs_before + 1);
        assert!(!e.teams[0].players[index].on_pitch, "el lesionado debía salir");
    }

    #[test]
    fn referee_follows_play_and_stays_legal() {
        let mut e = engine(CompetitionRules::standard(), 82);
        for _ in 0..600 {
            e.step(1.0 / 60.0);
            let (position, _) = e.referee_position();
            assert!(position.x >= 0.0 && position.x <= geometry::PITCH_LENGTH);
            assert!(position.y >= 0.0 && position.y <= geometry::PITCH_WIDTH);
            assert!(
                position.distance(e.ball.pos) >= 2.4,
                "el árbitro no debe estar encima del balón"
            );
        }
        let (position, _) = e.referee_position();
        assert!(
            position.distance(e.ball.pos) < 25.0,
            "el árbitro debe acompañar la jugada: {:?} vs {:?}",
            position,
            e.ball.pos
        );
    }

    #[test]
    fn referee_moves_toward_the_ball_side() {
        let mut e = engine(CompetitionRules::standard(), 83);
        e.phase = MatchPhase::Playing;
        e.referee = Vec2::new(52.5, 34.0);
        e.ball.pos = Vec2::new(90.0, 60.0);
        let before = e.referee_position().0;
        e.update_referee(0.5);
        let after = e.referee_position().0;
        assert!(after.x > before.x, "{before:?} -> {after:?}");
    }

    #[test]
    fn momentum_rises_on_goal_and_decays() {
        let mut e = engine(CompetitionRules::standard(), 84);
        assert_eq!(e.momentum(0), 0.0);
        e.bump_momentum(0, 0.35);
        assert!((e.momentum(0) - 0.35).abs() < 1e-5);
        assert!((e.momentum(1) + 0.35).abs() < 1e-5);
        for _ in 0..600 {
            e.update_momentum(1.0 / 60.0);
        }
        assert!(e.momentum(0) < 0.35 && e.momentum(0) > 0.0);
    }

    #[test]
    fn momentum_is_clamped() {
        let mut e = engine(CompetitionRules::standard(), 85);
        for _ in 0..20 {
            e.bump_momentum(1, 0.5);
        }
        assert_eq!(e.momentum(1), 1.0);
        assert_eq!(e.momentum(0), -1.0);
    }

    #[test]
    fn momentum_tightens_shot_accuracy() {
        let shoot = |momentum: bool| {
            let mut e = engine(CompetitionRules::standard(), 86);
            e.phase = MatchPhase::Playing;
            if momentum {
                e.bump_momentum(0, 1.0);
            }
            let owner = PlayerRef {
                team: 0,
                player: 0,
            };
            e.teams[0].players[0].on_pitch = true;
            e.teams[0].players[0].pos = Vec2::new(80.0, 34.0);
            e.shoot(owner, 25.0);
            e.ball.velocity
        };
        let calm = shoot(false);
        let confident = shoot(true);
        assert_ne!(calm, confident, "el momentum debe cambiar el remate");
    }

    #[test]
    fn goal_updates_momentum_in_a_match() {
        let mut e = engine(CompetitionRules::standard(), 87);
        e.phase = MatchPhase::Playing;
        let side = GoalSide::Right;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(geometry::PITCH_LENGTH + 0.1, 34.0);
        e.ball.height = 0.5;
        e.ball.velocity = Vec2::new(10.0, 0.0);
        e.check_ball_rules();
        let defending = e.team_defending(side);
        let scoring = 1 - defending;
        assert!(e.momentum(scoring) > 0.0);
        assert!(e.momentum(defending) < 0.0);
    }

    #[test]
    fn urgency_grows_when_losing_late() {
        let mut e = engine(CompetitionRules::standard(), 88);
        e.teams[1].score = 1;
        e.clock.elapsed = 0.0;
        let early = e.urgency(0);
        e.clock.elapsed = 90.0 * 60.0;
        let late = e.urgency(0);
        assert!(early > 0.0, "perdiendo ya hay urgencia: {early}");
        assert!(late > early, "y crece con el tiempo: {late}");
        assert!(e.urgency(1) < 0.0, "el que gana va cómodo");
        assert!((-1.0..=1.0).contains(&late));
        let mut calm = engine(CompetitionRules::standard(), 88);
        calm.clock.elapsed = 90.0 * 60.0;
        assert_eq!(calm.urgency(0), 0.0, "empatado no hay urgencia");
    }

    #[test]
    fn chasing_team_pushes_higher() {
        let mut e = engine(CompetitionRules::standard(), 89);
        let index = e.teams[0].on_pitch_indices()[0];
        e.teams[1].score = 1;
        e.clock.elapsed = 85.0 * 60.0;
        let chasing = {
            let player = &e.teams[0].players[index];
            e.tactical_base(0, player, true)
        };
        e.teams[1].score = 0;
        let level = {
            let player = &e.teams[0].players[index];
            e.tactical_base(0, player, true)
        };
        assert!(
            chasing.x > level.x + 2.0,
            "el que va perdiendo debe adelantarse: {chasing:?} vs {level:?}"
        );
    }

    #[test]
    fn slide_moves_the_player_and_ends() {
        let mut e = engine(CompetitionRules::standard(), 90);
        e.phase = MatchPhase::Playing;
        let index = e.teams[0].on_pitch_indices()[0];
        e.teams[0].players[index].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[index].slide_timer = 0.6;
        e.teams[0].players[index].slide_dir = Vec2::X;
        let start = e.teams[0].players[index].pos;
        for _ in 0..10 {
            e.move_players(1.0 / 60.0, 1.0 / 60.0);
        }
        let middle = e.teams[0].players[index].pos;
        assert!(middle.x > start.x, "la barrida avanza: {start:?} -> {middle:?}");
        // No puede cambiar de dirección mientras se desliza.
        e.teams[0].players[index].target = Vec2::new(50.0, 10.0);
        e.move_players(1.0 / 60.0, 1.0 / 60.0);
        assert!(e.teams[0].players[index].pos.y - middle.y < 0.5);
        // Al terminar la barrida vuelve a responder al objetivo.
        e.teams[0].players[index].slide_timer = 0.0;
        let before = e.teams[0].players[index].pos;
        for _ in 0..10 {
            e.move_players(1.0 / 60.0, 1.0 / 60.0);
        }
        assert!(
            e.teams[0].players[index].pos.y < before.y,
            "debe ir al objetivo"
        );
    }

    #[test]
    fn slide_timer_is_decremented_by_the_engine() {
        let mut e = engine(CompetitionRules::standard(), 92);
        e.phase = MatchPhase::Playing;
        let index = e.teams[0].on_pitch_indices()[0];
        e.teams[0].players[index].slide_timer = 0.3;
        e.step(1.0 / 60.0);
        assert!(e.teams[0].players[index].slide_timer < 0.3);
    }

    #[test]
    fn human_tackle_starts_a_slide() {
        use crate::input::PlayerInput;
        let mut e = engine(CompetitionRules::standard(), 91);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        e.ball.owner = None;
        let ci = e.controlled_index().unwrap();
        e.apply_input(PlayerInput {
            tackle: true,
            move_dir: Vec2::new(1.0, 0.0),
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.teams[0].players[ci].slide_timer > 0.0);
        assert_eq!(e.teams[0].players[ci].slide_dir, Vec2::X);
    }

    #[test]
    fn goalkeeper_rushes_out_for_a_loose_ball() {
        let mut e = engine(CompetitionRules::standard(), 93);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.ball.owner = None;
        e.ball.pos = Vec2::new(8.0, 34.0);
        e.ball.velocity = Vec2::ZERO;
        e.teams[0].players[gk].pos = Vec2::new(3.0, 34.0);
        for rival in e.teams[1].players.iter_mut() {
            rival.pos = Vec2::new(80.0, 34.0);
        }
        let target = e.compute_target(0, gk, None, None);
        assert!(
            target.distance(e.ball.pos) < 1.0,
            "el arquero debe salir al balón suelto: {target:?} vs {:?}",
            e.ball.pos
        );
    }

    #[test]
    fn goalkeeper_holds_position_when_a_rival_is_much_closer() {
        let mut e = engine(CompetitionRules::standard(), 94);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        e.ball.owner = None;
        e.ball.pos = Vec2::new(14.0, 34.0);
        e.ball.velocity = Vec2::ZERO;
        e.teams[0].players[gk].pos = Vec2::new(2.0, 34.0);
        // Un rival justo al lado del balón.
        e.teams[1].players[0].pos = Vec2::new(14.5, 34.0);
        let target = e.compute_target(0, gk, None, None);
        assert!(
            target.distance(e.ball.pos) > 2.0,
            "no debe regalar el arco: {target:?}"
        );
    }

    #[test]
    fn intercept_point_leads_a_moving_ball() {
        let mut e = engine(CompetitionRules::standard(), 95);
        e.phase = MatchPhase::Playing;
        e.ball.pos = Vec2::new(40.0, 34.0);
        e.ball.velocity = Vec2::new(15.0, 0.0);
        let chaser = Vec2::new(30.0, 34.0);
        let point = e.intercept_point(chaser, 7.0);
        assert!(
            point.x > e.ball.pos.x,
            "debe adelantarse al balón: {point:?} vs {:?}",
            e.ball.pos
        );
        // Un jugador rápido intercepta más cerca del balón que uno muy lento.
        let slow = e.intercept_point(chaser, 1.0);
        let fast = e.intercept_point(chaser, 9.0);
        assert!(
            fast.distance(e.ball.pos) <= slow.distance(e.ball.pos),
            "fast {fast:?} slow {slow:?}"
        );
    }

    #[test]
    fn intercept_point_with_still_ball_is_the_ball() {
        let mut e = engine(CompetitionRules::standard(), 96);
        e.ball.pos = Vec2::new(60.0, 20.0);
        e.ball.velocity = Vec2::ZERO;
        assert_eq!(e.intercept_point(Vec2::new(50.0, 20.0), 7.0), e.ball.pos);
    }

    #[test]
    fn substitution_keeps_the_tactical_slot() {
        let mut e = engine(CompetitionRules::standard(), 97);
        let out = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[0].players[*i].is_goalkeeper())
            .unwrap();
        let incoming = e.teams[0].bench_indices()[0];
        let expected_slot = e.teams[0].players[out].formation_slot;
        let out_id = e.teams[0].players[out].player_id;
        let in_id = e.teams[0].players[incoming].player_id;
        e.substitute(0, out_id, in_id).unwrap();
        assert_eq!(e.teams[0].players[incoming].formation_slot, expected_slot);
        // El que entró ocupa el mismo puesto en la cancha, no el del arquero.
        let base_in = {
            let player = &e.teams[0].players[incoming];
            e.teams[0].formation_base(player)
        };
        let base_out = Vec2::new(
            e.teams[0].formation.slots[expected_slot].x * geometry::PITCH_LENGTH,
            e.teams[0].formation.slots[expected_slot].y * geometry::PITCH_WIDTH,
        );
        assert!((base_in.x - base_out.x).abs() < 1e-3);
    }

    #[test]
    fn red_card_is_covered_by_a_teammate() {
        let mut e = engine(CompetitionRules::standard(), 98);
        e.phase = MatchPhase::Playing;
        let defender = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| e.teams[0].players[*i].position.is_defender())
            .expect("hay defensor en cancha");
        let slot = e.teams[0].players[defender].formation_slot;
        e.send_off(0, defender, true);
        assert!(e.teams[0].players[defender].sent_off);
        let covered = e.teams[0]
            .players
            .iter()
            .any(|p| p.on_pitch && !p.sent_off && p.formation_slot == slot);
        assert!(covered, "el slot del expulsado debe quedar cubierto");
    }

    #[test]
    fn half_time_recovers_stamina() {
        let mut e = engine(CompetitionRules::standard(), 100);
        e.set_time_scale(500.0);
        for player in e.teams[0].players.iter_mut() {
            player.stamina = 0.05;
        }
        // Avanzar hasta el entretiempo.
        let mut guard = 0;
        while e.clock.half == 1 && guard < 200_000 {
            e.step(1.0 / 60.0);
            guard += 1;
        }
        assert_eq!(e.clock.half, 2, "debe haber pasado el entretiempo");
        assert!(
            e.teams[0].players.iter().all(|p| p.stamina >= 0.15),
            "el descanso debe recuperar energía"
        );
    }
    #[test]
    fn free_kick_forms_a_wall() {
        let mut e = engine(CompetitionRules::standard(), 101);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::FreeKick, 0, Vec2::new(70.0, 34.0));
        e.execute_restart();
        let ball = e.ball.pos;
        let goal = geometry::goal_center(GoalSide::Right);
        let to_goal = (goal - ball).normalized_or(Vec2::X);
        let wall = e.teams[1]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            .filter(|p| {
                let along = (p.pos - ball).dot(to_goal);
                along > 7.0 && along < 11.0
            })
            .count();
        assert!(wall >= 3, "la barrera debe tener al menos 3 jugadores, hay {wall}");
    }

    #[test]
    fn advantage_keeps_play_for_the_fouled_team() {
        let mut e = engine(CompetitionRules::standard(), 102);
        e.teams[1].tactics.tempo = 100;
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        assert!(e.advantage_applies(0, false, 0.1));
        assert!(!e.advantage_applies(0, true, 0.1), "en el área no hay ventaja");
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        assert!(!e.advantage_applies(0, false, 0.1), "si el infractor tiene el balón no hay ventaja");
        e.teams[1].tactics.tempo = 0;
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        assert!(!e.advantage_applies(0, false, 0.1), "sin ritmo no se arriesga");
    }

    #[test]
    fn marking_prefers_a_runner() {
        let mut e = engine(CompetitionRules::standard(), 103);
        e.phase = MatchPhase::Playing;
        let base = Vec2::new(50.0, 34.0);
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(51.0, 34.0);
        e.teams[1].players[0].run_timer = 0.0;
        e.teams[1].players[1].on_pitch = true;
        e.teams[1].players[1].pos = Vec2::new(54.0, 34.0);
        e.teams[1].players[1].run_timer = 1.0;
        let runner_id = e.teams[1].players[1].player_id;
        let target = e.marking_target(0, base).expect("hay objetivo");
        assert_eq!(target.player_id, runner_id, "debe marcar al que se desmarca");
    }

}
