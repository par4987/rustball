//! Ejecutor de una pelota parada: quién puede sacarla y con qué habilidad.
//!
//! El motor arma la pelota parada con un ejecutor por defecto (el mejor
//! asignado, el arquero en el saque de arco, el más cercano en el penal) pero
//! durante la ventana de decisión el humano puede cambiarlo. Este módulo define
//! la habilidad relevante de cada tipo de reinicio y la ficha del ejecutor que
//! consume la app para dibujar la lista.

use rb_data::{Attributes, PlayerId};

use crate::engine::RestartKind;

/// Habilidad relevante para ejecutar cada tipo de pelota parada.
///
/// Coincide con lo que el jugador siente al sacar: un lateral es un pase, un
/// tiro libre un remate, un córner un centro, el saque de arco la distribución
/// del arquero y el penal la definición.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetPieceSkill {
    /// Lateral: pase.
    Pass,
    /// Tiro libre: remate.
    Shot,
    /// Córner: centro.
    Corner,
    /// Saque de arco: distribución.
    GoalKick,
    /// Penal: definición.
    Penalty,
}

impl SetPieceSkill {
    /// Todas las habilidades, en el orden de los tipos de reinicio.
    pub const ALL: [SetPieceSkill; 5] = [
        SetPieceSkill::Pass,
        SetPieceSkill::Shot,
        SetPieceSkill::Corner,
        SetPieceSkill::GoalKick,
        SetPieceSkill::Penalty,
    ];

    /// Habilidad que importa para ejecutar `kind`. `None` en el saque inicial,
    /// que no es una pelota parada con ejecutor elegible.
    pub fn for_restart(kind: RestartKind) -> Option<SetPieceSkill> {
        match kind {
            RestartKind::ThrowIn => Some(SetPieceSkill::Pass),
            RestartKind::FreeKick => Some(SetPieceSkill::Shot),
            RestartKind::Corner => Some(SetPieceSkill::Corner),
            RestartKind::GoalKick => Some(SetPieceSkill::GoalKick),
            RestartKind::Penalty => Some(SetPieceSkill::Penalty),
            RestartKind::Kickoff => None,
        }
    }

    /// Nombre corto en español para el HUD.
    pub fn label(self) -> &'static str {
        match self {
            SetPieceSkill::Pass => "pase",
            SetPieceSkill::Shot => "remate",
            SetPieceSkill::Corner => "córner",
            SetPieceSkill::GoalKick => "saque de arco",
            SetPieceSkill::Penalty => "penal",
        }
    }

    /// Código estable (guardado o para claves de UI).
    pub fn code(self) -> &'static str {
        match self {
            SetPieceSkill::Pass => "pass",
            SetPieceSkill::Shot => "shot",
            SetPieceSkill::Corner => "corner",
            SetPieceSkill::GoalKick => "goal-kick",
            SetPieceSkill::Penalty => "penalty",
        }
    }

    /// Puntaje 1..99 de la habilidad relevante del jugador.
    ///
    /// El saque de arco pesa distinto en el arquero (su manejo) que en un
    /// jugador de campo (su pase), porque el gesto es distinto.
    pub fn rating(self, attributes: &Attributes, is_goalkeeper: bool) -> u8 {
        let a = attributes;
        let v = |x: u8| x as f32;
        let score = match self {
            SetPieceSkill::Pass => v(a.passing) * 0.60 + v(a.vision) * 0.30 + v(a.ball_control) * 0.10,
            SetPieceSkill::Shot => v(a.shooting) * 0.60 + v(a.finishing) * 0.20 + v(a.vision) * 0.20,
            SetPieceSkill::Corner => {
                v(a.passing) * 0.60 + v(a.vision) * 0.25 + v(a.ball_control) * 0.15
            }
            SetPieceSkill::GoalKick => {
                if is_goalkeeper {
                    v(a.gk_handling) * 0.45 + v(a.passing) * 0.35 + v(a.vision) * 0.20
                } else {
                    v(a.passing) * 0.55 + v(a.vision) * 0.30 + v(a.ball_control) * 0.15
                }
            }
            SetPieceSkill::Penalty => {
                v(a.finishing) * 0.55 + v(a.shooting) * 0.35 + v(a.physical) * 0.10
            }
        };
        score.round().clamp(1.0, 99.0) as u8
    }
}

/// Un ejecutor elegible de la pelota parada en curso, tal como lo consume la
/// app: quién es, qué habilidad se le mide y cuánto saca.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetPieceTaker {
    /// Índice en la plantilla del equipo.
    pub index: usize,
    /// Identidad estable del jugador.
    pub player: PlayerId,
    /// Habilidad relevante del tipo de reinicio.
    pub skill: SetPieceSkill,
    /// Puntaje 1..99 en esa habilidad.
    pub rating: u8,
    /// Es el arquero (sólo aparece en saques de arco).
    pub is_goalkeeper: bool,
    /// Es el ejecutor actual.
    pub is_current: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attributes() -> Attributes {
        Attributes {
            passing: 80,
            vision: 70,
            ball_control: 60,
            shooting: 50,
            finishing: 90,
            physical: 40,
            gk_handling: 30,
            ..Attributes::default()
        }
    }

    #[test]
    fn every_restart_maps_to_its_skill() {
        assert_eq!(SetPieceSkill::for_restart(RestartKind::ThrowIn), Some(SetPieceSkill::Pass));
        assert_eq!(SetPieceSkill::for_restart(RestartKind::FreeKick), Some(SetPieceSkill::Shot));
        assert_eq!(SetPieceSkill::for_restart(RestartKind::Corner), Some(SetPieceSkill::Corner));
        assert_eq!(
            SetPieceSkill::for_restart(RestartKind::GoalKick),
            Some(SetPieceSkill::GoalKick)
        );
        assert_eq!(
            SetPieceSkill::for_restart(RestartKind::Penalty),
            Some(SetPieceSkill::Penalty)
        );
        assert_eq!(SetPieceSkill::for_restart(RestartKind::Kickoff), None);
        // Cada habilidad tiene etiqueta y código propios.
        for (i, skill) in SetPieceSkill::ALL.iter().enumerate() {
            assert!(!skill.label().is_empty());
            assert!(!skill.code().is_empty());
            for other in &SetPieceSkill::ALL[i + 1..] {
                assert_ne!(skill.code(), other.code());
            }
        }
    }

    #[test]
    fn rating_uses_the_relevant_attribute() {
        let a = attributes();
        // El penal mira la definición (90), no el pase (80).
        assert!(SetPieceSkill::Penalty.rating(&a, false) > SetPieceSkill::Shot.rating(&a, false));
        // El pase mira passing/vision: 80*0.6 + 70*0.3 + 60*0.1 = 75.
        assert_eq!(SetPieceSkill::Pass.rating(&a, false), 75);
        // En el saque de arco el arquero pesa por su manejo.
        let mut keeper = attributes();
        keeper.gk_handling = 95;
        assert!(
            SetPieceSkill::GoalKick.rating(&keeper, true)
                > SetPieceSkill::GoalKick.rating(&keeper, false)
        );
    }
}
