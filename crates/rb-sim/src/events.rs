//! Eventos del partido.

use rb_data::{PlayerId, TeamId};

#[derive(Debug, Clone, PartialEq)]
pub enum MatchEventKind {
    Kickoff { team: TeamId },
    Goal {
        team: TeamId,
        scorer: Option<PlayerId>,
        own_goal: bool,
    },
    YellowCard { team: TeamId, player: PlayerId },
    RedCard { team: TeamId, player: PlayerId },
    Substitution {
        team: TeamId,
        out: PlayerId,
        in_player: PlayerId,
    },
    HalfTime,
    FullTime,
    ExtraTime,
    PenaltyAwarded { team: TeamId },
    PenaltyGoal { team: TeamId },
    PenaltyMiss { team: TeamId },
    Shot {
        team: TeamId,
        player: PlayerId,
        on_target: bool,
    },
    Save { team: TeamId, goalkeeper: PlayerId },
    /// Palo o travesaño.
    Woodwork { team: TeamId },
    Foul { team: TeamId, player: PlayerId },
    /// Lesión: `severe` indica que el jugador debe salir.
    Injury {
        team: TeamId,
        player: PlayerId,
        severe: bool,
    },
    Offside { team: TeamId, player: PlayerId },
    Corner { team: TeamId },
    ThrowIn { team: TeamId },
    GoalKick { team: TeamId },
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchEvent {
    /// Minuto de juego (puede ser fraccionario).
    pub minute: f32,
    pub kind: MatchEventKind,
}
