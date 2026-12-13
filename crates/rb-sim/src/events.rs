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
    /// Mano (deliberada o no) del jugador de campo o del arquero fuera de su área.
    Handball { team: TeamId, player: PlayerId },
    /// Tiempo añadido al final de la mitad, en segundos.
    AddedTime { seconds: u16 },
    /// Gol anulado por una infracción previa del mismo equipo.
    GoalDisallowed {
        team: TeamId,
        reason: GoalDisallowedReason,
    },
    /// Retoma del penal por invasión del área o adelantamiento del arquero.
    PenaltyRetake { team: TeamId },
    /// Balón a tierra: se reanuda sin infracción.
    DroppedBall { team: TeamId },
    /// Doble toque del ejecutor de un reinicio.
    DoubleTouch { team: TeamId },
}

/// Motivo por el que se anula un gol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalDisallowedReason {
    /// Mano previa del atacante.
    Handball,
    /// Falta previa del atacante.
    Foul,
    /// Gol directo de un tiro libre indirecto.
    IndirectFreeKick,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchEvent {
    /// Minuto de juego (puede ser fraccionario).
    pub minute: f32,
    pub kind: MatchEventKind,
}
