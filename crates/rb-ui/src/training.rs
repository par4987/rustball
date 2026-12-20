//! Modo entrenamiento: ejercicios cortos y deterministas para practicar.
//!
//! El catálogo de ejercicios es único y vive en [`rb_data::training`]: este
//! módulo lo re-exporta tal cual y sólo agrega lo que es propio de la UI (el
//! atributo principal y la posición sugerida de cada ejercicio). La sesión
//! simple no juega física: simula intentos con una semilla estable derivada de
//! la clave del ejercicio, no de su posición en el enum.

use rb_core::rng::Rng;
use rb_data::{Player, PlayerId, Position};

use crate::editor::AttributeKind;

pub use rb_data::training::TrainingDrill;

/// Catálogo completo, en el orden del catálogo común.
///
/// El modo simple no filtra ejercicios: los nueve tienen metadatos de UI y la
/// sesión jugable de `rb-sim` implementa los nueve, así que mantener un
/// subconjunto aparte sólo volvería a dividir el catálogo.
pub const TRAINING_DRILLS: [TrainingDrill; 9] = TrainingDrill::ALL;

/// Atributo principal del ejercicio.
pub fn primary_attribute(drill: TrainingDrill) -> AttributeKind {
    use AttributeKind::*;
    match drill {
        TrainingDrill::Shooting => Finishing,
        TrainingDrill::FreeKick => Shooting,
        TrainingDrill::Passing => Passing,
        TrainingDrill::Dribbling => Dribbling,
        TrainingDrill::Sprint => Pace,
        TrainingDrill::Goalkeeping => GkReflexes,
        TrainingDrill::Penalty => Finishing,
        TrainingDrill::FinishingPressure => Finishing,
        TrainingDrill::FreeArena => BallControl,
    }
}

/// Posición sugerida para el ejercicio.
pub fn suggested_position(drill: TrainingDrill) -> Position {
    match drill {
        TrainingDrill::Shooting | TrainingDrill::FreeKick => Position::Cf,
        TrainingDrill::Passing => Position::Cmf,
        TrainingDrill::Dribbling => Position::Amf,
        TrainingDrill::Sprint => Position::Rwf,
        TrainingDrill::Goalkeeping => Position::Gk,
        TrainingDrill::Penalty | TrainingDrill::FinishingPressure => Position::Cf,
        TrainingDrill::FreeArena => Position::Cmf,
    }
}

/// Semilla estable del ejercicio dentro de un intento.
///
/// Sale de la clave del catálogo (FNV-1a de 64 bits), no del discriminante del
/// enum: ampliar o reordenar las variantes no cambia los resultados de una
/// sesión reproducible. Antes se usaba `drill as u64`, que se movía con el
/// orden del enum.
fn drill_seed(drill: TrainingDrill) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    drill
        .key()
        .bytes()
        .fold(OFFSET, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(PRIME))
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
        let primary = primary_attribute(self.drill).get(&player.attributes) as i32;
        let suggested = suggested_position(self.drill);
        let position_bonus = if player.position == suggested {
            8
        } else if player.position.line() == suggested.line() {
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
            (self.attempts as u64 + 1) * 0x9E37_79B9 + drill_seed(self.drill),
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
                TrainingDrill::FreeKick => "¡Tiro libre al ángulo!",
                TrainingDrill::Passing => "Pase filtrado perfecto.",
                TrainingDrill::Dribbling => "Caño y salida limpia.",
                TrainingDrill::Sprint => "Arranque explosivo.",
                TrainingDrill::Goalkeeping => "¡Volada y atajada!",
                TrainingDrill::Penalty => "¡Penal convertido!",
                TrainingDrill::FinishingPressure => "¡Definición bajo presión!",
                TrainingDrill::FreeArena => "¡Gol en la arena!",
            }
        } else {
            match self.drill {
                TrainingDrill::Shooting => "Remate desviado.",
                TrainingDrill::FreeKick => "La barrera despejó.",
                TrainingDrill::Passing => "Pase interceptado.",
                TrainingDrill::Dribbling => "Te sacaron la pelota.",
                TrainingDrill::Sprint => "Te ganaron la posición.",
                TrainingDrill::Goalkeeping => "La pelota se te escapó.",
                TrainingDrill::Penalty => "El arquero lo atajó.",
                TrainingDrill::FinishingPressure => "Te presionaron y fallaste.",
                TrainingDrill::FreeArena => "La pelota se fue.",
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

    /// FNV-1a de 64 bits, reimplementado acá como especificación: la semilla de
    /// la sesión depende de la clave del ejercicio, no de su variante.
    fn fnv1a(text: &str) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in text.bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    #[test]
    fn drills_have_metadata() {
        for drill in TRAINING_DRILLS {
            assert!(!drill.label().is_empty());
            assert!(!drill.description().is_empty());
            assert!(!primary_attribute(drill).label().is_empty());
            assert!(Position::ALL.contains(&suggested_position(drill)));
        }
    }

    #[test]
    fn ui_catalog_is_the_sim_catalog() {
        assert_eq!(TRAINING_DRILLS.len(), rb_sim::TrainingDrill::ALL.len());
        for (ui, sim) in TRAINING_DRILLS.into_iter().zip(rb_sim::TrainingDrill::ALL) {
            assert_eq!(ui.key(), sim.key());
            assert_eq!(ui.label(), sim.label());
            assert_eq!(ui.description(), sim.description());
            assert_eq!(format!("{ui:?}"), format!("{sim:?}"));
        }
    }

    #[test]
    fn attempt_seed_is_key_based_not_variant_index() {
        for drill in TrainingDrill::ALL {
            assert_eq!(drill_seed(drill), fnv1a(drill.key()));
        }
        let mut seeds: Vec<u64> = TrainingDrill::ALL
            .iter()
            .map(|drill| drill_seed(*drill))
            .collect();
        let total = seeds.len();
        seeds.sort_unstable();
        seeds.dedup();
        assert_eq!(seeds.len(), total, "claves distintas, semillas distintas");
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
