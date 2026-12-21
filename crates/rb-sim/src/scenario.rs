//! Escenarios de práctica: estado inicial a medida, objetivo con estrellas y
//! código corto para compartirlos.
//!
//! Un escenario arranca un partido en un minuto y marcador arbitrarios (por
//! ejemplo 0-2 a los 70') con un objetivo a cumplir y una dificultad. El estado
//! inicial se arma completo y coherente desde acá (reloj, mitad, marcador,
//! posesión, reparto de estadísticas y saque) para que la UI no tenga que mutar
//! el motor campo por campo.
//!
//! ```
//! use rb_sim::{MatchConfig, MatchEngine, ScenarioGoal, ScenarioSpec};
//!
//! # fn demo(world: &rb_data::World) {
//! let home = *world.teams.keys().next().unwrap();
//! let away = *world.teams.keys().nth(1).unwrap();
//! let spec = ScenarioSpec {
//!     minute: 70,
//!     score: (0, 2),
//!     objective: ScenarioGoal::Remontar,
//!     seed: 7,
//!     ..Default::default()
//! };
//! let setup = MatchConfig::friendly(world, home, away, 7).with_modifiers(spec.modifiers.clone());
//! let engine = MatchEngine::from_scenario(world, home, away, &spec, setup);
//! assert!((engine.minute() - 70.0).abs() < 0.01);
//! # }
//! ```
//!
//! Es un submódulo de [`crate::engine`] para poder inicializar los campos
//! privados del motor sin abrirlos al resto del crate.

use rb_data::{Difficulty, TeamId, World};

use super::*;

/// Objetivo del escenario. Se evalúa contra el marcador final (y, cuando hace
/// falta, contra los eventos del partido) para decidir si se cumplió y cuántas
/// estrellas se ganaron.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenarioGoal {
    /// El equipo de casa empieza perdiendo y tiene que dar vuelta el marcador.
    Remontar,
    /// Ganar por dos goles o más.
    GanarPorDos,
    /// Ganar por cualquier diferencia.
    Ganar,
    /// No recibir goles (mantener el arco en cero).
    MantenerArcoEnCero,
    /// Al menos un gol convertido por un jugador de campo (no en propia puerta).
    MarcarConJugador,
    /// Remontar dentro de los 90 minutos reglamentarios: el gol que da vuelta
    /// el resultado tiene que llegar antes del minuto 90.
    RemontarEnMinutos,
}

impl ScenarioGoal {
    /// Todos los objetivos, en el orden en que se muestran en los menús.
    pub const ALL: [ScenarioGoal; 6] = [
        ScenarioGoal::Remontar,
        ScenarioGoal::GanarPorDos,
        ScenarioGoal::Ganar,
        ScenarioGoal::MantenerArcoEnCero,
        ScenarioGoal::MarcarConJugador,
        ScenarioGoal::RemontarEnMinutos,
    ];

    /// Código corto y estable para el string de compartir.
    pub fn code(self) -> &'static str {
        match self {
            ScenarioGoal::Remontar => "REM",
            ScenarioGoal::GanarPorDos => "G2",
            ScenarioGoal::Ganar => "WIN",
            ScenarioGoal::MantenerArcoEnCero => "CLEAN",
            ScenarioGoal::MarcarConJugador => "PLAYER",
            ScenarioGoal::RemontarEnMinutos => "REMTIME",
        }
    }

    /// Decodifica el código corto del string de compartir.
    pub fn from_code(code: &str) -> Option<Self> {
        ScenarioGoal::ALL
            .into_iter()
            .find(|goal| goal.code().eq_ignore_ascii_case(code))
    }

    /// Texto para la HUD.
    pub fn label(self) -> &'static str {
        match self {
            ScenarioGoal::Remontar => "Remontar",
            ScenarioGoal::GanarPorDos => "Ganar por dos",
            ScenarioGoal::Ganar => "Ganar",
            ScenarioGoal::MantenerArcoEnCero => "Mantener el arco en cero",
            ScenarioGoal::MarcarConJugador => "Marcar con un jugador",
            ScenarioGoal::RemontarEnMinutos => "Remontar en los 90 minutos",
        }
    }
}

/// Especificación completa de un escenario.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioSpec {
    /// Minuto de inicio (0..=120). El reloj arranca ahí.
    pub minute: u16,
    /// Marcador inicial (local, visitante).
    pub score: (u8, u8),
    /// Posesión inicial del local, en porcentaje (0..=100).
    pub possession: u8,
    /// Punto donde arranca el balón. Sin punto se saca del centro.
    pub ball_spot: Option<Vec2>,
    /// Modificadores de reglas y de balón del escenario.
    pub modifiers: MatchModifiers,
    /// Objetivo a cumplir.
    pub objective: ScenarioGoal,
    /// Dificultad de la IA.
    pub difficulty: Difficulty,
    /// Semilla del motor (partido determinista).
    pub seed: u64,
}

impl Default for ScenarioSpec {
    fn default() -> Self {
        Self {
            minute: 0,
            score: (0, 0),
            possession: 50,
            ball_spot: None,
            modifiers: MatchModifiers::standard(),
            objective: ScenarioGoal::Ganar,
            difficulty: Difficulty::Professional,
            seed: 1,
        }
    }
}

impl ScenarioSpec {
    /// Escenario mínimo con objetivo, dificultad y semilla.
    pub fn new(objective: ScenarioGoal, difficulty: Difficulty, seed: u64) -> Self {
        Self {
            objective,
            difficulty,
            seed,
            ..Default::default()
        }
    }

    /// Minuto de inicio acotado a un partido posible (0..=120).
    pub fn minute_clamped(&self) -> u16 {
        self.minute.min(120)
    }

    /// Posesión del local acotada a 0..=100.
    pub fn possession_clamped(&self) -> u8 {
        self.possession.min(100)
    }

    /// Codifica el escenario en un string corto compartible.
    ///
    /// Formato: `RB1-<objetivo>-<dificultad>-<semilla>-<control>`, por ejemplo
    /// `RB1-REM-P-2S-1A`. El código lleva la identidad del escenario (objetivo,
    /// dificultad y semilla) y un control que detecta códigos alterados; el
    /// resto de la configuración se reconstruye con [`ScenarioSpec::default`].
    pub fn encode(&self) -> String {
        let payload = format!(
            "RB1-{}-{}-{}",
            self.objective.code(),
            difficulty_code(self.difficulty),
            to_base36(self.seed)
        );
        let check = checksum(&payload);
        format!("{payload}-{check}")
    }

    /// Alias de [`ScenarioSpec::encode`].
    pub fn share_code(&self) -> String {
        self.encode()
    }

    /// Decodifica un string corto compartible, validando prefijo, objetivo,
    /// dificultad, semilla y control.
    pub fn decode(code: &str) -> Result<Self, ScenarioCodeError> {
        let code = code.trim();
        if code.is_empty() {
            return Err(ScenarioCodeError::Empty);
        }
        let code = code.to_ascii_uppercase();
        let parts: Vec<&str> = code.split('-').collect();
        if parts[0] != "RB1" {
            return Err(ScenarioCodeError::Prefix);
        }
        if parts.len() != 5 {
            return Err(ScenarioCodeError::Parts);
        }
        let objective = ScenarioGoal::from_code(parts[1]).ok_or(ScenarioCodeError::Goal)?;
        let difficulty = difficulty_from_code(parts[2]).ok_or(ScenarioCodeError::Difficulty)?;
        let seed = from_base36(parts[3]).ok_or(ScenarioCodeError::Seed)?;
        let payload = format!(
            "RB1-{}-{}-{}",
            objective.code(),
            difficulty_code(difficulty),
            to_base36(seed)
        );
        if checksum(&payload) != parts[4] {
            return Err(ScenarioCodeError::Checksum);
        }
        Ok(Self {
            objective,
            difficulty,
            seed,
            ..Default::default()
        })
    }
}

/// Resultado de evaluar un escenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScenarioOutcome {
    /// 1 a 3 estrellas: 1 = objetivo no cumplido, 2 = cumplido, 3 = cumplido
    /// con bonus (margen amplio, arco en cero, etc.).
    pub stars: u8,
    /// El objetivo principal se cumplió.
    pub achieved: bool,
    /// Marcador final del partido.
    pub final_score: MatchScore,
}

/// Error al decodificar un código de escenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenarioCodeError {
    /// El código está vacío.
    Empty,
    /// No empieza con la versión `RB1`.
    Prefix,
    /// No tiene las cinco partes del formato.
    Parts,
    /// Objetivo desconocido.
    Goal,
    /// Dificultad desconocida.
    Difficulty,
    /// Semilla ilegible o fuera de rango.
    Seed,
    /// El control no coincide: el código fue alterado o está incompleto.
    Checksum,
}

impl std::fmt::Display for ScenarioCodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            ScenarioCodeError::Empty => "el código está vacío",
            ScenarioCodeError::Prefix => "el código no es de Rustball (falta RB1)",
            ScenarioCodeError::Parts => "el código no tiene el formato esperado",
            ScenarioCodeError::Goal => "el objetivo del código no existe",
            ScenarioCodeError::Difficulty => "la dificultad del código no existe",
            ScenarioCodeError::Seed => "la semilla del código no es válida",
            ScenarioCodeError::Checksum => "el código está alterado o incompleto",
        };
        f.write_str(text)
    }
}

impl std::error::Error for ScenarioCodeError {}

/// Código de una letra por dificultad (estable para el string de compartir).
fn difficulty_code(difficulty: Difficulty) -> &'static str {
    match difficulty {
        Difficulty::Beginner => "B",
        Difficulty::Amateur => "A",
        Difficulty::Regular => "R",
        Difficulty::Professional => "P",
        Difficulty::TopPlayer => "T",
        Difficulty::Superstar => "S",
    }
}

fn difficulty_from_code(code: &str) -> Option<Difficulty> {
    Some(match code {
        "B" => Difficulty::Beginner,
        "A" => Difficulty::Amateur,
        "R" => Difficulty::Regular,
        "P" => Difficulty::Professional,
        "T" => Difficulty::TopPlayer,
        "S" => Difficulty::Superstar,
        _ => return None,
    })
}

/// Alfabeto base 36 en mayúsculas (dígitos y letras).
const BASE36: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Semilla a base 36 (sin ceros a la izquierda).
fn to_base36(mut value: u64) -> String {
    if value == 0 {
        return "0".to_string();
    }
    let mut digits = Vec::new();
    while value > 0 {
        digits.push(BASE36[(value % 36) as usize]);
        value /= 36;
    }
    digits.reverse();
    String::from_utf8(digits).unwrap_or_default()
}

/// Base 36 a semilla; `None` si hay caracteres inválidos o desborda `u64`.
fn from_base36(text: &str) -> Option<u64> {
    if text.is_empty() || text.len() > 13 {
        return None;
    }
    let mut value: u64 = 0;
    for byte in text.bytes() {
        let digit = BASE36
            .iter()
            .position(|b| *b == byte.to_ascii_uppercase())? as u64;
        value = value.checked_mul(36)?.checked_add(digit)?;
    }
    Some(value)
}

/// Control de dos caracteres: FNV-1a de 32 bits del payload, en base 36.
fn checksum(payload: &str) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in payload.bytes() {
        hash ^= byte as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let value = (hash % 1296) as u64; // 36^2
    format!(
        "{}{}",
        BASE36[(value / 36) as usize] as char,
        BASE36[(value % 36) as usize] as char
    )
}

impl MatchEngine {
    /// Construye un partido a partir de un escenario.
    ///
    /// El motor se crea como un partido normal (con el plan y las órdenes de
    /// `setup`) y después se lleva al estado del escenario: reloj y mitad,
    /// marcador, posesión y estadísticas derivadas, y el saque inicial (o un
    /// tiro libre en `ball_spot` si el escenario fija el punto del balón).
    /// `home`/`away` mandan sobre los del `setup`.
    pub fn from_scenario(
        world: &World,
        home: TeamId,
        away: TeamId,
        spec: &ScenarioSpec,
        setup: MatchSetup,
    ) -> MatchEngine {
        let mut config = setup.config;
        config.home = home;
        config.away = away;
        config.seed = spec.seed;
        let setup = MatchSetup {
            config,
            plan: setup.plan,
            orders: setup.orders,
            modifiers: spec.modifiers.clone(),
            format: setup.format,
        };
        let mut engine = MatchEngine::from_setup(world, setup);
        engine.set_difficulty(spec.difficulty);
        engine.apply_scenario_state(spec);
        engine
    }

    /// Lleva el motor al estado inicial del escenario. Es privado: la UI arma
    /// escenarios con [`MatchEngine::from_scenario`], no mutando el motor.
    fn apply_scenario_state(&mut self, spec: &ScenarioSpec) {
        let minute = spec.minute_clamped() as f32;
        let elapsed = minute * 60.0;
        // Mitad según el minuto estándar (45 / 90 / 105). En el entretiempo se
        // cambian los lados, así que para arrancar en la mitad N se simulan
        // N-1 cambios de lado.
        let half = if minute < 45.0 {
            1
        } else if minute <= 90.0 {
            2
        } else if minute <= 105.0 {
            3
        } else {
            4
        };
        for _ in 1..half {
            for team in 0..2 {
                self.teams[team].attacking_dir *= -1.0;
            }
        }
        self.clock.half = half;
        // No arrancar exactamente en el final de la mitad: se entra a jugar.
        let ceiling = (self.half_end(half) + self.added_time() - 1.0).max(0.0);
        self.clock.elapsed = elapsed.min(ceiling);

        // Marcador: motor, equipos y métricas derivadas.
        let goals = [spec.score.0, spec.score.1];
        for (team, goal) in goals.iter().copied().enumerate() {
            self.teams[team].score = goal;
            self.stats.shots[team] = goal as u32;
            self.stats.shots_on_target[team] = goal as u32;
            self.stats.off_ball.goals[team] = goal as u32;
        }
        self.score.home_goals = goals[0];
        self.score.away_goals = goals[1];
        self.score.home_penalties = None;
        self.score.away_penalties = None;

        // Posesión: los segundos acumulados por equipo respetan el porcentaje
        // pedido sobre el tiempo ya jugado.
        let played = self.clock.elapsed.max(0.0);
        let home_share = spec.possession_clamped() as f32 / 100.0;
        self.stats.possession = [played * home_share, played * (1.0 - home_share)];
        for team in 0..2 {
            // El tiempo de posesión se reparte en el tercio medio: alcanza para
            // que el HUD y las métricas de posesión queden coherentes.
            self.stats.third_time[team] = [0.0, self.stats.possession[team], 0.0];
        }

        // Saque: centro del campo o tiro libre en el punto pedido.
        let kicking = if home_share >= 0.5 { 0 } else { 1 };
        match spec.ball_spot {
            Some(spot) => self.begin_free_kick(kicking, spot, false),
            None => self.begin_restart(RestartKind::Kickoff, kicking, self.pitch.center()),
        }
    }
}

/// Evalúa un escenario contra el estado actual (normalmente al terminar el
/// partido): objetivo cumplido y estrellas.
///
/// Estrellas: 1 si el objetivo no se cumplió; 2 si se cumplió; 3 si se cumplió
/// con bonus (margen amplio, arco en cero, etc.).
pub fn evaluate_scenario(engine: &MatchEngine, spec: &ScenarioSpec) -> ScenarioOutcome {
    let final_score = MatchScore {
        home_goals: engine.teams[0].score,
        away_goals: engine.teams[1].score,
        home_penalties: engine.score.home_penalties,
        away_penalties: engine.score.away_penalties,
    };
    let home = final_score.home_goals as i32;
    let away = final_score.away_goals as i32;
    let margin = home - away;
    let behind_at_start = (spec.score.0 as i32) < (spec.score.1 as i32);

    let achieved = match spec.objective {
        ScenarioGoal::Ganar => home > away,
        ScenarioGoal::GanarPorDos => margin >= 2,
        ScenarioGoal::MantenerArcoEnCero => away == 0,
        ScenarioGoal::Remontar => behind_at_start && home > away,
        ScenarioGoal::RemontarEnMinutos => {
                behind_at_start
                    && home > away
                    // El gol que define la remontada tiene que ser antes del 90'.
                    && last_goal_minute(engine, engine.team_id(0)).is_some_and(|m| m <= 90.0)
        }
        ScenarioGoal::MarcarConJugador => engine.teams[0].players.iter().any(|p| p.goals > 0),
    };

    let bonus = match spec.objective {
        ScenarioGoal::Ganar => margin >= 2 || away == 0,
        ScenarioGoal::GanarPorDos => margin >= 3,
        ScenarioGoal::MantenerArcoEnCero => home > away,
        ScenarioGoal::Remontar | ScenarioGoal::RemontarEnMinutos => margin >= 2,
        ScenarioGoal::MarcarConJugador => away == 0 || margin >= 2,
    };
    let stars = if !achieved {
        1
    } else if bonus {
        3
    } else {
        2
    };
    ScenarioOutcome {
        stars,
        achieved,
        final_score,
    }
}

/// Minuto del último gol del equipo `team` (propio o a favor), si hubo.
fn last_goal_minute(engine: &MatchEngine, team: TeamId) -> Option<f32> {
    engine
        .events()
        .iter()
        .rev()
        .find_map(|event| match event.kind {
            MatchEventKind::Goal { team: scorer, .. } if scorer == team => Some(event.minute),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modifiers::BallPreset;
    use rb_data::World;

    fn world_and_teams() -> (World, TeamId, TeamId) {
        let world = World::sample();
        let home = *world.teams.keys().next().unwrap();
        let away = *world.teams.keys().nth(1).unwrap();
        (world, home, away)
    }

    fn scenario_engine(spec: &ScenarioSpec) -> MatchEngine {
        let (world, home, away) = world_and_teams();
        let setup = MatchConfig::friendly(&world, home, away, spec.seed)
            .with_modifiers(spec.modifiers.clone());
        MatchEngine::from_scenario(&world, home, away, spec, setup)
    }

    #[test]
    fn scenario_initializes_clock_score_and_possession() {
        let spec = ScenarioSpec {
            minute: 63,
            score: (1, 2),
            possession: 58,
            objective: ScenarioGoal::Remontar,
            difficulty: Difficulty::TopPlayer,
            seed: 7,
            ..Default::default()
        };
        let engine = scenario_engine(&spec);
        assert!(
            (engine.minute() - 63.0).abs() < 0.01,
            "minuto: {}",
            engine.minute()
        );
        assert_eq!(engine.clock.half, 2);
        assert_eq!(engine.teams[0].score, 1);
        assert_eq!(engine.teams[1].score, 2);
        assert_eq!(engine.score.home_goals, 1);
        assert_eq!(engine.score.away_goals, 2);
        assert_eq!(engine.difficulty(), Difficulty::TopPlayer);
        assert_eq!(engine.modifiers(), &spec.modifiers);
        let possession = engine.stats().possession_percent();
        assert!(
            (possession[0] - 58.0).abs() < 1.0,
            "posesión: {possession:?}"
        );
        assert!(matches!(engine.phase, MatchPhase::Kickoff { .. }));
        // En la segunda mitad se cambiaron los lados.
        assert_eq!(engine.teams[0].attacking_dir, -1.0);
        assert_eq!(engine.teams[1].attacking_dir, 1.0);
    }

    #[test]
    fn scenario_ball_spot_starts_a_restart_there() {
        let spec = ScenarioSpec {
            minute: 70,
            ball_spot: Some(Vec2::new(80.0, 34.0)),
            ..Default::default()
        };
        let engine = scenario_engine(&spec);
        assert_eq!(engine.ball.pos, Vec2::new(80.0, 34.0));
        assert!(matches!(
            engine.phase,
            MatchPhase::Restart {
                kind: RestartKind::FreeKick,
                ..
            }
        ));
    }

    #[test]
    fn scenario_keeps_the_ball_preset_physics() {
        let spec = ScenarioSpec {
            modifiers: MatchModifiers::default().with_ball_preset(BallPreset::Heavy),
            ..Default::default()
        };
        let engine = scenario_engine(&spec);
        let base = engine.config.physics;
        let effective = engine.effective_physics();
        assert!(effective.ball_friction > base.ball_friction);
    }

    #[test]
    fn objectives_evaluate_stars() {
        // "Ganar por dos": 3-1 cumple con bonus (margen 2 no, 3 sí).
        let spec = ScenarioSpec {
            objective: ScenarioGoal::GanarPorDos,
            ..Default::default()
        };
        let mut engine = scenario_engine(&spec);
        engine.teams[0].score = 3;
        engine.teams[1].score = 0;
        let outcome = evaluate_scenario(&engine, &spec);
        assert!(outcome.achieved);
        assert_eq!(outcome.stars, 3);
        assert_eq!(outcome.final_score.home_goals, 3);

        // 2-1: gana por uno, no cumple.
        engine.teams[0].score = 2;
        engine.teams[1].score = 1;
        let outcome = evaluate_scenario(&engine, &spec);
        assert!(!outcome.achieved);
        assert_eq!(outcome.stars, 1);

        // 3-1: cumple por dos, sin bonus.
        engine.teams[0].score = 3;
        engine.teams[1].score = 1;
        let outcome = evaluate_scenario(&engine, &spec);
        assert!(outcome.achieved);
        assert_eq!(outcome.stars, 2);
    }

    #[test]
    fn remontar_requires_starting_behind() {
        let spec = ScenarioSpec {
            score: (0, 2),
            objective: ScenarioGoal::Remontar,
            ..Default::default()
        };
        let mut engine = scenario_engine(&spec);
        // Sigue perdiendo: no se cumple.
        let outcome = evaluate_scenario(&engine, &spec);
        assert!(!outcome.achieved);
        // Da vuelta el partido: 3-2.
        engine.teams[0].score = 3;
        engine.teams[1].score = 2;
        let outcome = evaluate_scenario(&engine, &spec);
        assert!(outcome.achieved);
        assert_eq!(outcome.stars, 2);
        // Margen de dos: bonus.
        engine.teams[0].score = 4;
        let outcome = evaluate_scenario(&engine, &spec);
        assert_eq!(outcome.stars, 3);

        // Si el escenario no empieza perdiendo, "remontar" no aplica.
        let level = ScenarioSpec {
            score: (1, 1),
            objective: ScenarioGoal::Remontar,
            ..Default::default()
        };
        let mut engine = scenario_engine(&level);
        engine.teams[0].score = 2;
        engine.teams[1].score = 1;
        assert!(!evaluate_scenario(&engine, &level).achieved);
    }

    #[test]
    fn marcar_con_jugador_needs_a_player_goal() {
        let spec = ScenarioSpec {
            objective: ScenarioGoal::MarcarConJugador,
            ..Default::default()
        };
        let mut engine = scenario_engine(&spec);
        engine.teams[0].score = 1;
        // Gol a favor sin autor (propia puerta del rival): no cuenta.
        assert!(!evaluate_scenario(&engine, &spec).achieved);
        engine.teams[0].players[0].goals = 1;
        let outcome = evaluate_scenario(&engine, &spec);
        assert!(outcome.achieved);
    }

    #[test]
    fn share_code_roundtrip() {
        for goal in ScenarioGoal::ALL {
            for difficulty in [
                Difficulty::Beginner,
                Difficulty::Professional,
                Difficulty::Superstar,
            ] {
                let spec = ScenarioSpec {
                    objective: goal,
                    difficulty,
                    seed: 0x00FF_1234_ABCD,
                    ..Default::default()
                };
                let code = spec.encode();
                assert_eq!(code, spec.share_code());
                // Determinista y sin ambigüedad de mayúsculas.
                assert_eq!(code, spec.encode());
                let decoded = ScenarioSpec::decode(&code).expect("código válido");
                assert_eq!(decoded.objective, spec.objective);
                assert_eq!(decoded.difficulty, spec.difficulty);
                assert_eq!(decoded.seed, spec.seed);
                // El resto vuelve a los valores por defecto.
                assert_eq!(decoded.minute, ScenarioSpec::default().minute);
                assert_eq!(decoded.modifiers, ScenarioSpec::default().modifiers);
                // Decodificar en minúsculas también funciona.
                assert_eq!(
                    ScenarioSpec::decode(&code.to_ascii_lowercase()).map(|s| s.seed),
                    Ok(spec.seed)
                );
            }
        }
    }

    #[test]
    fn invalid_share_codes_are_rejected() {
        assert_eq!(ScenarioSpec::decode(""), Err(ScenarioCodeError::Empty));
        assert_eq!(ScenarioSpec::decode("   "), Err(ScenarioCodeError::Empty));
        assert_eq!(
            ScenarioSpec::decode("XX1-WIN-P-1-00"),
            Err(ScenarioCodeError::Prefix)
        );
        assert_eq!(
            ScenarioSpec::decode("RB1-WIN-P"),
            Err(ScenarioCodeError::Parts)
        );
        assert_eq!(
            ScenarioSpec::decode("RB1-NOPE-P-1-00"),
            Err(ScenarioCodeError::Goal)
        );
        assert_eq!(
            ScenarioSpec::decode("RB1-WIN-Z-1-00"),
            Err(ScenarioCodeError::Difficulty)
        );
        assert_eq!(
            ScenarioSpec::decode("RB1-WIN-P-!!!-00"),
            Err(ScenarioCodeError::Seed)
        );
        // Código válido con el control alterado.
        let code = ScenarioSpec::new(ScenarioGoal::Ganar, Difficulty::Professional, 42).encode();
        let mut tampered = code.clone();
        let last = tampered.pop().unwrap();
        tampered.push(if last == '0' { '1' } else { '0' });
        assert_eq!(
            ScenarioSpec::decode(&tampered),
            Err(ScenarioCodeError::Checksum)
        );
        // Un código truncado tampoco pasa.
        assert_eq!(
            ScenarioSpec::decode(&code[..code.len() - 1]),
            Err(ScenarioCodeError::Checksum)
        );
    }

    /// Corre un partido IA vs IA completo (hasta el final) con los
    /// modificadores dados. El motor es determinista: semilla fija.
    fn played_match(modifiers: MatchModifiers) -> MatchEngine {
        let (world, home, away) = world_and_teams();
        let mut engine = MatchConfig::friendly(&world, home, away, 21)
            .with_modifiers(modifiers)
            .engine(&world);
        engine.set_time_scale(120.0);
        engine.simulate_to_end();
        engine
    }

    #[test]
    fn offside_disabled_reports_no_offsides() {
        let engine = played_match(MatchModifiers::default().with_offside(false));
        assert!(engine.finished());
        assert_eq!(engine.stats().offsides, [0, 0]);
        assert!(!engine
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Offside { .. })));
    }

    #[test]
    fn no_fouls_means_no_fouls_nor_foul_cards() {
        let engine = played_match(MatchModifiers::default().with_fouls(false));
        assert!(engine.finished());
        assert_eq!(engine.stats().fouls, [0, 0]);
        assert!(!engine
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::Foul { .. })));
        // Puede haber tarjetas por mano o disidencia (no dependen de la falta),
        // pero ninguna puede nacer de una falta.
        for card in engine.card_log() {
            assert!(
                !matches!(
                    card.reason,
                    CardReason::Foul
                        | CardReason::Spa
                        | CardReason::Dogso
                        | CardReason::SeriousFoulPlay
                        | CardReason::SecondYellow
                ),
                "tarjeta por falta con las faltas apagadas: {:?}",
                card
            );
        }
    }

    #[test]
    fn cards_disabled_shows_no_cards() {
        let engine = played_match(MatchModifiers::default().with_cards(false));
        assert!(engine.finished());
        assert_eq!(engine.stats().yellow_cards, [0, 0]);
        assert_eq!(engine.stats().red_cards, [0, 0]);
        assert!(engine.card_log().is_empty());
    }

    #[test]
    fn throw_ins_disabled_uses_a_kick_in() {
        let engine = played_match(MatchModifiers::default().with_throw_ins(false));
        assert!(engine.finished());
        assert_eq!(engine.stats().throw_ins, [0, 0]);
        assert!(!engine
            .events()
            .iter()
            .any(|ev| matches!(ev.kind, MatchEventKind::ThrowIn { .. })));
    }

    #[test]
    fn first_to_ends_the_match_on_the_goal() {
        let mut engine = scenario_engine(&ScenarioSpec {
            modifiers: MatchModifiers::default().with_win_condition(WinCondition::FirstTo(1)),
            ..Default::default()
        });
        assert!(!engine.finished());
        // Gol del local al arco derecho: en la 1ª mitad el equipo 0 ataca +x.
        engine.score_goal(GoalSide::Right);
        assert!(engine.finished());
        assert_eq!(engine.result().unwrap().home_goals, 1);
    }

    #[test]
    fn golden_goal_ends_with_the_goal_in_extra_time() {
        let mut engine = scenario_engine(&ScenarioSpec {
            minute: 95,
            modifiers: MatchModifiers::default().with_win_condition(WinCondition::GoldenGoal),
            ..Default::default()
        });
        assert_eq!(engine.clock.half, 3);
        assert!(!engine.finished());
        engine.score_goal(GoalSide::Right);
        assert!(engine.finished());
    }
}
