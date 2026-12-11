//! Roles de IA por jugador.

use rb_data::Position;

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
