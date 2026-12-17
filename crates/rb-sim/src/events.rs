//! Eventos del partido.

use rb_data::{PlayerId, TeamId};

use crate::engine::RestartKind;
use crate::playbook::{PlayEndReason, PlayKind};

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
    /// Detalle de la tarjeta mostrada justo antes: motivo y si fue la segunda
    /// amarilla. Acompaña a `YellowCard`/`RedCard` sin reemplazarlos, para que
    /// el HUD pueda explicar la sanción (y mostrar la secuencia en la doble
    /// amarilla) sin cambiar los carteles que ya existían.
    CardDetail {
        team: TeamId,
        player: PlayerId,
        card: CardKind,
        reason: CardReason,
        /// La tarjeta nació de la segunda amarilla del mismo jugador.
        second_yellow: bool,
    },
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
    /// Contacto físico entre dos jugadores (carga, barrida o estirada): la
    /// repetición lo usa para mostrar el choque que explica una tarjeta.
    PlayerContact {
        team: TeamId,
        player: PlayerId,
        victim_team: TeamId,
        victim: PlayerId,
        /// 0..1 según la velocidad relativa del impacto.
        intensity: f32,
        /// El contacto fue en barrida.
        sliding: bool,
    },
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
    /// Cambio manual del ejecutor de una pelota parada durante la ventana de
    /// decisión: la app puede refrescar el HUD (nombre, habilidad) al instante.
    SetPieceTakerChanged {
        team: TeamId,
        kind: RestartKind,
        /// Ejecutor que dejó el puesto.
        previous: PlayerId,
        /// Ejecutor nuevo.
        taker: PlayerId,
    },
    /// Balón a tierra: se reanuda sin infracción.
    DroppedBall { team: TeamId },
    /// Doble toque del ejecutor de un reinicio.
    DoubleTouch { team: TeamId },
    /// Se eligió una jugada preparada para un reinicio (biblioteca +
    /// asignación por contexto y botón).
    PlaySelected {
        team: TeamId,
        kind: PlayKind,
        play: u16,
        button: u8,
    },
    /// Se ejecutó el centro de una jugada preparada: empieza la fase extendida.
    PlayExecuted { team: TeamId, play: u16 },
    /// Terminó la fase extendida de una jugada preparada y se rearma la
    /// formación.
    PlayEnded {
        team: TeamId,
        play: u16,
        reason: PlayEndReason,
    },
}

/// Color de la tarjeta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    Yellow,
    Red,
}

impl CardKind {
    /// Nombre corto en español.
    pub fn label(self) -> &'static str {
        match self {
            CardKind::Yellow => "amarilla",
            CardKind::Red => "roja",
        }
    }
}

/// Motivo por el que se muestra una tarjeta (Ley 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardReason {
    /// Juego brusco grave: entrada temeraria o con fuerza excesiva.
    SeriousFoulPlay,
    /// Ocasión manifiesta de gol negada (DOGSO).
    Dogso,
    /// Segunda amarilla del mismo jugador en el partido.
    SecondYellow,
    /// Disidencia: protesta la decisión del árbitro.
    Dissent,
    /// Mano deliberada.
    Handball,
    /// Detener un ataque prometedor con falta (SPA).
    Spa,
    /// Falta común (amarilla táctica o por reiteración).
    Foul,
}

impl CardReason {
    /// Texto corto para el cartel del HUD.
    pub fn label(self) -> &'static str {
        match self {
            CardReason::SeriousFoulPlay => "juego brusco grave",
            CardReason::Dogso => "ocasión manifiesta de gol",
            CardReason::SecondYellow => "doble amarilla",
            CardReason::Dissent => "disidencia",
            CardReason::Handball => "mano",
            CardReason::Spa => "ataque prometedor",
            CardReason::Foul => "falta",
        }
    }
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
