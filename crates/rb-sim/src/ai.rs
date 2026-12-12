//! Roles de IA por jugador y parámetros que escala la dificultad.

use rb_data::{Difficulty, Position};

/// Rol táctico que la IA asigna a cada jugador en cancha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiRole {
    Goalkeeper,
    Defender,
    Midfielder,
    Attacker,
}

impl AiRole {
    pub fn from_position(position: Position) -> Self {
        if position.is_goalkeeper() {
            AiRole::Goalkeeper
        } else if position.is_defender() {
            AiRole::Defender
        } else if position.is_midfielder() {
            AiRole::Midfielder
        } else {
            AiRole::Attacker
        }
    }
}

/// Parámetros de IA que escalan con la dificultad. Valores > 1 en las
/// habilidades (arquero, quite, anticipación) favorecen al equipo; los
/// multiplicadores de error (> 1) lo perjudican.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DifficultyParams {
    /// Segundos entre re-evaluaciones del objetivo: es la velocidad de reacción.
    pub reaction: f32,
    /// Multiplicador de error de pase (1.0 = normal).
    pub pass_error: f32,
    /// Multiplicador de error de remate.
    pub shot_error: f32,
    /// Agresividad defensiva: presión, entradas y barridas.
    pub aggression: f32,
    /// Ventaja al disputar el balón en un quite.
    pub tackle_skill: f32,
    /// Habilidad del arquero: atajadas, salidas y saques.
    pub keeper: f32,
    /// Frecuencia de malas decisiones (elegir mal el pase, dudar).
    pub mistake: f32,
    /// Inteligencia sin balón: desmarques y apoyo a los compañeros.
    pub off_ball: f32,
    /// Calidad al elegir el mejor pase disponible.
    pub vision: f32,
    /// Lectura de la jugada para cortar balones sueltos.
    pub anticipation: f32,
}

impl DifficultyParams {
    /// Parámetros del rival según la dificultad elegida.
    pub fn for_difficulty(difficulty: Difficulty) -> Self {
        match difficulty {
            Difficulty::Beginner => Self {
                reaction: 0.44,
                pass_error: 1.9,
                shot_error: 1.6,
                aggression: 0.35,
                tackle_skill: -0.10,
                keeper: 0.45,
                mistake: 0.40,
                off_ball: 0.15,
                vision: 0.35,
                anticipation: 0.55,
            },
            Difficulty::Amateur => Self {
                reaction: 0.33,
                pass_error: 1.5,
                shot_error: 1.4,
                aggression: 0.55,
                tackle_skill: -0.04,
                keeper: 0.62,
                mistake: 0.30,
                off_ball: 0.30,
                vision: 0.50,
                anticipation: 0.70,
            },
            Difficulty::Regular => Self {
                reaction: 0.23,
                pass_error: 1.2,
                shot_error: 1.18,
                aggression: 0.75,
                tackle_skill: 0.0,
                keeper: 0.80,
                mistake: 0.20,
                off_ball: 0.50,
                vision: 0.65,
                anticipation: 0.85,
            },
            Difficulty::Professional => Self {
                reaction: 0.14,
                pass_error: 1.0,
                shot_error: 1.0,
                aggression: 0.95,
                tackle_skill: 0.05,
                keeper: 1.0,
                mistake: 0.12,
                off_ball: 0.68,
                vision: 0.80,
                anticipation: 1.0,
            },
            Difficulty::TopPlayer => Self {
                reaction: 0.09,
                pass_error: 0.82,
                shot_error: 0.84,
                aggression: 1.15,
                tackle_skill: 0.10,
                keeper: 1.18,
                mistake: 0.06,
                off_ball: 0.85,
                vision: 0.92,
                anticipation: 1.12,
            },
            Difficulty::Superstar => Self {
                reaction: 0.05,
                pass_error: 0.65,
                shot_error: 0.70,
                aggression: 1.35,
                tackle_skill: 0.16,
                keeper: 1.35,
                mistake: 0.02,
                off_ball: 1.0,
                vision: 1.0,
                anticipation: 1.25,
            },
        }
    }

    /// Perfil neutro: el que usa el equipo del humano (no lo castiga ni lo
    /// ayuda con la dificultad elegida).
    pub fn neutral() -> Self {
        Self::for_difficulty(Difficulty::Regular)
    }
}

impl Default for DifficultyParams {
    fn default() -> Self {
        Self::neutral()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn difficulty_scales_reaction_precision_and_aggression() {
        let ladder = [
            Difficulty::Beginner,
            Difficulty::Amateur,
            Difficulty::Regular,
            Difficulty::Professional,
            Difficulty::TopPlayer,
            Difficulty::Superstar,
        ];
        let params: Vec<DifficultyParams> = ladder
            .iter()
            .map(|difficulty| DifficultyParams::for_difficulty(*difficulty))
            .collect();
        for pair in params.windows(2) {
            let (easy, hard) = (pair[0], pair[1]);
            assert!(hard.reaction < easy.reaction, "reacción: {easy:?} {hard:?}");
            assert!(hard.pass_error < easy.pass_error, "error de pase");
            assert!(hard.shot_error < easy.shot_error, "error de remate");
            assert!(hard.aggression > easy.aggression, "agresividad");
            assert!(hard.tackle_skill > easy.tackle_skill, "quite");
            assert!(hard.keeper > easy.keeper, "arquero");
            assert!(hard.mistake < easy.mistake, "errores");
            assert!(hard.off_ball > easy.off_ball, "apoyo");
            assert!(hard.vision > easy.vision, "visión");
            assert!(hard.anticipation > easy.anticipation, "anticipación");
        }
    }

    #[test]
    fn neutral_profile_is_the_regular_one() {
        assert_eq!(DifficultyParams::neutral(), DifficultyParams::for_difficulty(Difficulty::Regular));
        assert_eq!(DifficultyParams::default(), DifficultyParams::neutral());
    }
}
