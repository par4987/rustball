//! Riesgo de lesión durante el partido.
//!
//! El motor marca la lesión del jugador en cancha
//! ([`crate::player::MatchPlayer::injury`]: 0 sano, 1 leve, 2 grave) y la deja
//! constancia en el evento [`crate::events::MatchEventKind::Injury`]. Este
//! módulo reúne lo que comparten las dos capas sobre el riesgo.
//!
//! El parte médico persistente entre partidos (tipo de lesión, bajas que le
//! quedan y recuperación) vive en la capa de carrera (`rb-ui::contracts`), no
//! en la simulación del partido.

use rb_data::{PlayerId, TeamId};

/// Lesión producida durante el partido, tal como la reporta el motor.
///
/// Es el puente hacía quien persiste las lesiones entre partidos (carrera,
/// torneo): el motor sólo dice quién se lesionó, cuán grave fue y cuándo. El
/// tipo clínico y los partidos de baja los decide la capa que guarda el parte
/// médico, que es la que conoce el contexto (amistoso, carrera, torneo).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchInjury {
    pub team: TeamId,
    pub player: PlayerId,
    /// Lesión grave: el jugador tuvo que salir y suele costar varios partidos.
    pub severe: bool,
    /// Minuto del partido en que se produjo.
    pub minute: f32,
}

/// Tipo de partido: las lesiones son raras en amistoso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MatchKind {
    /// Amistoso: riesgo de lesión muy reducido.
    Friendly,
    /// Competición/carrera: riesgo normal.
    #[default]
    Competitive,
}

impl MatchKind {
    /// Factor que multiplica la probabilidad de lesión.
    pub fn injury_risk_factor(self) -> f32 {
        match self {
            MatchKind::Friendly => 0.20,
            MatchKind::Competitive => 1.0,
        }
    }
}

/// Factor de riesgo de lesión por fatiga y resistencia.
///
/// Un jugador fundido se lesiona más (el músculo no tiene margen para frenar,
/// girar o estirarse) y el de resistencia baja aguanta peor el mismo cansancio.
/// Fresco el factor es 1: no cambia el riesgo. Acotado para no romper el partido.
pub fn fatigue_injury_factor(stamina: f32, endurance: u8) -> f32 {
    let fatigue = (1.0 - stamina.clamp(0.0, 1.0)).powi(2);
    let susceptibility = 0.55 + (1.0 - crate::fitness::endurance01(endurance)) * 0.9;
    1.0 + fatigue * susceptibility
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn injuries_are_rarer_in_a_friendly() {
        let friendly = MatchKind::Friendly.injury_risk_factor();
        let competitive = MatchKind::Competitive.injury_risk_factor();
        assert!(friendly < competitive * 0.25);
        assert_eq!(MatchKind::default(), MatchKind::Competitive);
    }

    #[test]
    fn a_tired_player_is_more_injury_prone_and_endurance_helps() {
        // Fresco no cambia el riesgo.
        assert_eq!(fatigue_injury_factor(1.0, 50), 1.0);
        // Fundido el riesgo sube.
        let tired = fatigue_injury_factor(0.1, 50);
        assert!(tired > 1.3, "cansado: {tired}");
        // Misma fatiga: el de resistencia baja se lesiona más que el resistente.
        let weak = fatigue_injury_factor(0.1, 20);
        let durable = fatigue_injury_factor(0.1, 90);
        assert!(weak > durable * 1.2, "{weak} vs {durable}");
        // Acotado: no dispara el riesgo.
        assert!(fatigue_injury_factor(0.0, 1) < 3.0);
    }
}
