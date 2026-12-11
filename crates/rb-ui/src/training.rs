//! Modo entrenamiento: ejercicios cortos y deterministas para practicar.

use rb_core::rng::Rng;
use rb_data::{Player, PlayerId, Position};

/// Ejercicio disponible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainingDrill {
    Shooting,
    Passing,
    Dribbling,
    FreeKick,
    Sprint,
    Goalkeeping,
}

pub const TRAINING_DRILLS: [TrainingDrill; 6] = [
    TrainingDrill::Shooting,
    TrainingDrill::Passing,
    TrainingDrill::Dribbling,
    TrainingDrill::FreeKick,
    TrainingDrill::Sprint,
    TrainingDrill::Goalkeeping,
];

impl TrainingDrill {
    pub fn label(self) -> &'static str {
        match self {
            TrainingDrill::Shooting => "Remate",
            TrainingDrill::Passing => "Pases",
            TrainingDrill::Dribbling => "Gambeta",
            TrainingDrill::FreeKick => "Tiro libre",
            TrainingDrill::Sprint => "Velocidad",
            TrainingDrill::Goalkeeping => "Arquero",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            TrainingDrill::Shooting => "Definí al ángulo: cuenta la definición y el remate.",
            TrainingDrill::Passing => "Rondos de precisión: cuenta el pase y la visión.",
            TrainingDrill::Dribbling => "Eludí rivales: cuenta la gambeta y el control.",
            TrainingDrill::FreeKick => "Barrera y efecto: cuenta el remate y la visión.",
            TrainingDrill::Sprint => "Arranque y velocidad sostenida: ritmo y aceleración.",
            TrainingDrill::Goalkeeping => "Voladas y manos: reflejos y manos del arquero.",
        }
    }

    /// Atributo principal del ejercicio.
    pub fn primary_attribute(self) -> crate::editor::AttributeKind {
        use crate::editor::AttributeKind::*;
        match self {
            TrainingDrill::Shooting => Finishing,
            TrainingDrill::Passing => Passing,
            TrainingDrill::Dribbling => Dribbling,
            TrainingDrill::FreeKick => Shooting,
            TrainingDrill::Sprint => Pace,
            TrainingDrill::Goalkeeping => GkReflexes,
        }
    }

    /// Posición sugerida para el ejercicio.
    pub fn suggested_position(self) -> Position {
        match self {
            TrainingDrill::Shooting | TrainingDrill::FreeKick => Position::Cf,
            TrainingDrill::Passing => Position::Cmf,
            TrainingDrill::Dribbling => Position::Amf,
            TrainingDrill::Sprint => Position::Rwf,
            TrainingDrill::Goalkeeping => Position::Gk,
        }
    }
}

/// Resultado de un intento.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainingAttempt {
    pub success: bool,
    pub points: u32,
    pub text: String,
}

/// Sesión de entrenamiento con un jugador y un ejercicio.
#[derive(Debug, Clone)]
pub struct TrainingSession {
    pub drill: TrainingDrill,
    pub player: Option<PlayerId>,
    pub attempts: u32,
    pub score: u32,
    pub best: u32,
    pub last: Option<TrainingAttempt>,
    seed: u64,
}

impl Default for TrainingSession {
    fn default() -> Self {
        Self {
            drill: TrainingDrill::Shooting,
            player: None,
            attempts: 0,
            score: 0,
            best: 0,
            last: None,
            seed: 0x2017_0001,
        }
    }
}

impl TrainingSession {
    pub fn new(drill: TrainingDrill) -> Self {
        Self {
            drill,
            ..Self::default()
        }
    }

    /// Arranca (o reinicia) la sesión con otro ejercicio.
    pub fn start(&mut self, drill: TrainingDrill) {
        self.drill = drill;
        self.attempts = 0;
        self.score = 0;
        self.best = 0;
        self.last = None;
    }

    pub fn reset(&mut self) {
        self.attempts = 0;
        self.score = 0;
        self.last = None;
    }

    /// Habilidad relevante del jugador (0..99). Sin jugador usa 60.
    pub fn ability(&self, player: Option<&Player>) -> u8 {
        let Some(player) = player else {
            return 60;
        };
        let primary = self.drill.primary_attribute().get(&player.attributes) as i32;
        let position_bonus = if player.position == self.drill.suggested_position() {
            8
        } else if player.position.line() == self.drill.suggested_position().line() {
            3
        } else {
            0
        };
        (primary + position_bonus).clamp(1, 99) as u8
    }

    /// Ejecuta un intento. Determinista para el mismo seed y habilidad.
    pub fn attempt(&mut self, player: Option<&Player>) -> TrainingAttempt {
        let ability = self.ability(player) as f32;
        let mut rng = Rng::from_parts(
            self.seed,
            (self.attempts as u64 + 1) * 0x9E37_79B9 + self.drill as u64,
        );
        let chance = (0.15 + ability / 130.0).clamp(0.2, 0.9);
        let success = rng.chance(chance);
        let base = 10 + ability as u32 / 5;
        let points = if success {
            base + rng.range_u32(0, 15)
        } else {
            rng.range_u32(0, 4)
        };
        let text = if success {
            match self.drill {
                TrainingDrill::Shooting => "¡Gol al ángulo!",
                TrainingDrill::Passing => "Pase filtrado perfecto.",
                TrainingDrill::Dribbling => "Caño y salida limpia.",
                TrainingDrill::FreeKick => "¡Tiro libre al ángulo!",
                TrainingDrill::Sprint => "Arranque explosivo.",
                TrainingDrill::Goalkeeping => "¡Volada y atajada!",
            }
        } else {
            match self.drill {
                TrainingDrill::Shooting => "Remate desviado.",
                TrainingDrill::Passing => "Pase interceptado.",
                TrainingDrill::Dribbling => "Te sacaron la pelota.",
                TrainingDrill::FreeKick => "La barrera despejó.",
                TrainingDrill::Sprint => "Te ganaron la posición.",
                TrainingDrill::Goalkeeping => "La pelota se te escapó.",
            }
        }
        .to_string();
        self.attempts += 1;
        self.score += points;
        self.best = self.best.max(points);
        let attempt = TrainingAttempt {
            success,
            points,
            text,
        };
        self.last = Some(attempt.clone());
        attempt
    }
}

/// Texto de un intento para la UI.
pub fn attempt_lines(session: &TrainingSession, attempt: &TrainingAttempt) -> Vec<String> {
    vec![
        format!(
            "Ejercicio: {} · intento {}",
            session.drill.label(),
            session.attempts
        ),
        format!(
            "{} +{} pts (total {}, mejor {})",
            attempt.text, attempt.points, session.score, session.best
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::World;

    #[test]
    fn drills_have_metadata() {
        for drill in TRAINING_DRILLS {
            assert!(!drill.label().is_empty());
            assert!(!drill.description().is_empty());
            assert!(!drill.primary_attribute().label().is_empty());
        }
    }

    #[test]
    fn attempts_accumulate_and_are_deterministic() {
        let world = World::sample();
        let player = world.players.values().next().unwrap();
        let mut a = TrainingSession::new(TrainingDrill::Shooting);
        let mut b = TrainingSession::new(TrainingDrill::Shooting);
        a.player = Some(player.id);
        b.player = Some(player.id);
        for _ in 0..10 {
            let attempt_a = a.attempt(Some(player));
            let attempt_b = b.attempt(Some(player));
            assert_eq!(attempt_a, attempt_b);
        }
        assert_eq!(a.attempts, 10);
        assert!(a.score > 0);
        assert!(a.best <= a.score);
    }

    #[test]
    fn ability_rewards_matching_position() {
        let world = World::sample();
        let gk = world
            .players
            .values()
            .find(|p| p.position == Position::Gk)
            .unwrap();
        let mut session = TrainingSession::new(TrainingDrill::Goalkeeping);
        let gk_ability = session.ability(Some(gk));
        session.drill = TrainingDrill::Sprint;
        let sprint_ability = session.ability(Some(gk));
        assert!(gk_ability > sprint_ability);
        assert_eq!(session.ability(None), 60);
    }

    #[test]
    fn reset_clears_progress() {
        let mut session = TrainingSession::new(TrainingDrill::Passing);
        session.attempt(None);
        session.reset();
        assert_eq!(session.attempts, 0);
        assert_eq!(session.score, 0);
        assert!(session.last.is_none());
    }
}
