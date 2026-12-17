//! Criterio disciplinario del árbitro (Ley 12): cuándo una falta merece
//! tarjeta y cuándo es sólo una falta leve que se acumula.
//!
//! El árbitro no amonesta por cualquier falta. Una falta ordinaria (sin
//! plancha, sin temeridad, sin negar una ocasión manifiesta de gol y sin cortar
//! un ataque prometedor) se cuenta: a la tercera del mismo jugador, o a la
//! cuarta del equipo en el mismo período, se muestra amarilla por
//! persistencia. Después de una tarjeta el conteo vuelve a cero, y también al
//! empezar cada período (mitad o descanso del alargue).

use rb_data::{PlayerId, TeamId};

/// Faltas leves del mismo jugador antes de la amarilla por persistencia.
///
/// La tercera falta del mismo jugador ya es amonestable: el reglamento pide
/// castigar la reiteración, no la falta aislada.
pub const PLAYER_PERSISTENCE_FOULS: u8 = 3;

/// Faltas leves del mismo equipo en un período antes de la amarilla.
///
/// Es más tolerante que el umbral individual: el árbitro advierte al equipo
/// entero a la cuarta falta del período, aunque ninguna sea del mismo jugador.
pub const TEAM_PERSISTENCE_FOULS: u8 = 4;

/// Qué tarjeta corresponde por persistencia de faltas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersistenceCard {
    /// Sin tarjeta: el conteo todavía no llega al umbral.
    None,
    /// Amarilla por persistencia del mismo jugador.
    Player,
    /// Amarilla por persistencia del equipo en el período.
    Team,
}

impl PersistenceCard {
    /// ¿Corresponde mostrar amarilla?
    pub fn is_card(self) -> bool {
        self != PersistenceCard::None
    }

    /// Nombre corto en español (HUD y relato).
    pub fn label(self) -> &'static str {
        match self {
            PersistenceCard::None => "",
            PersistenceCard::Player => "reiteración del jugador",
            PersistenceCard::Team => "reiteración del equipo",
        }
    }
}

/// Decide la tarjeta por persistencia con los conteos ya actualizados.
///
/// El umbral individual tiene prioridad: si la misma falta cierra ambos
/// conteos, la amarilla se explica por el jugador.
pub fn persistence_card(player_fouls: u8, team_fouls: u8) -> PersistenceCard {
    if player_fouls >= PLAYER_PERSISTENCE_FOULS {
        PersistenceCard::Player
    } else if team_fouls >= TEAM_PERSISTENCE_FOULS {
        PersistenceCard::Team
    } else {
        PersistenceCard::None
    }
}

/// Estado disciplinario de un equipo tal como lo lee el HUD.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TeamDiscipline {
    /// Amarillas mostradas al equipo.
    pub yellow_cards: u8,
    /// Expulsiones (directas o por doble amarilla).
    pub red_cards: u8,
    /// Faltas leves acumuladas hacia la próxima amarilla por persistencia.
    pub fouls_since_card: u8,
}

/// Estado disciplinario de un jugador para su indicador en el HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerDiscipline {
    pub team: TeamId,
    pub player: PlayerId,
    pub number: u8,
    /// Amarillas acumuladas en el partido (2 = expulsado).
    pub yellow_cards: u8,
    pub sent_off: bool,
    /// Faltas leves acumuladas desde la última tarjeta.
    pub fouls_since_card: u8,
}

impl PlayerDiscipline {
    /// ¿Está al borde de la segunda amarilla (ya tiene una y acumula faltas)?
    pub fn on_a_yellow(&self) -> bool {
        self.yellow_cards == 1 && !self.sent_off
    }

    /// Texto compacto para el indicador del HUD: `""`, `"A"` o `"AA"`.
    pub fn indicator(&self) -> &'static str {
        match self.yellow_cards {
            0 => "",
            1 => "A",
            _ => "AA",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_light_foul_is_not_a_card() {
        assert_eq!(persistence_card(1, 1), PersistenceCard::None);
        assert_eq!(persistence_card(2, 3), PersistenceCard::None);
        assert!(!persistence_card(2, 3).is_card());
    }

    #[test]
    fn the_third_foul_of_the_same_player_is_a_card() {
        assert_eq!(
            persistence_card(PLAYER_PERSISTENCE_FOULS, 1),
            PersistenceCard::Player
        );
        assert!(persistence_card(PLAYER_PERSISTENCE_FOULS, 1).is_card());
    }

    #[test]
    fn the_fourth_team_foul_in_the_period_is_a_card() {
        assert_eq!(
            persistence_card(1, TEAM_PERSISTENCE_FOULS),
            PersistenceCard::Team
        );
    }

    #[test]
    fn the_individual_threshold_wins_when_both_are_reached() {
        assert_eq!(
            persistence_card(PLAYER_PERSISTENCE_FOULS, TEAM_PERSISTENCE_FOULS),
            PersistenceCard::Player
        );
    }

    #[test]
    fn thresholds_are_the_expected_ones() {
        assert_eq!(PLAYER_PERSISTENCE_FOULS, 3);
        assert_eq!(TEAM_PERSISTENCE_FOULS, 4);
        assert_eq!(PersistenceCard::None.label(), "");
    }

    #[test]
    fn the_player_indicator_shows_accumulated_yellows() {
        let base = PlayerDiscipline {
            team: TeamId(0),
            player: PlayerId(0),
            number: 10,
            yellow_cards: 0,
            sent_off: false,
            fouls_since_card: 0,
        };
        assert_eq!(base.indicator(), "");
        let one = PlayerDiscipline {
            yellow_cards: 1,
            ..base
        };
        assert_eq!(one.indicator(), "A");
        assert!(one.on_a_yellow());
        let two = PlayerDiscipline {
            yellow_cards: 2,
            sent_off: true,
            ..base
        };
        assert_eq!(two.indicator(), "AA");
        assert!(!two.on_a_yellow());
    }
}
