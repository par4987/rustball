//! Detalle de los cambios para el resumen final del partido.
//!
//! El motor registra cada sustitución como un evento con ids; este módulo los
//! resuelve contra el plantel y clasifica el motivo cuando se conoce, para que
//! el resumen muestre minuto, quién sale, quién entra y por qué.

use rb_data::PlayerId;
use rb_sim::{MatchEngine, MatchEventKind, MatchPlayer};

/// Motivo conocido de una sustitución.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubstitutionReason {
    /// Rotación, cansancio o decisión del banco.
    Tactical,
    /// El jugador que salió no podía seguir por lesión.
    Injury,
    /// Entra un arquero porque el arquero titular había sido expulsado.
    KeeperSentOff,
}

impl SubstitutionReason {
    /// Texto corto del motivo que muestra el resumen.
    pub fn label(self) -> &'static str {
        match self {
            SubstitutionReason::Tactical => "táctico",
            SubstitutionReason::Injury => "lesión",
            SubstitutionReason::KeeperSentOff => "arquero expulsado",
        }
    }
}

/// Un cambio individual con todo lo que muestra el resumen final.
#[derive(Debug, Clone, PartialEq)]
pub struct SummarySubstitution {
    /// Minuto de juego (puede ser fraccionario, como el evento del motor).
    pub minute: f32,
    /// Índice del equipo en el motor: 0 local, 1 visitante.
    pub team: usize,
    pub out_number: u8,
    pub out_name: String,
    pub in_number: u8,
    pub in_name: String,
    pub reason: SubstitutionReason,
}

impl SummarySubstitution {
    /// Minuto redondeado para mostrar (`63'`).
    pub fn minute_label(&self) -> String {
        format!("{:.0}'", self.minute.max(0.0))
    }

    /// ¿Fue un cambio forzado (lesión o arquero expulsado)?
    pub fn forced(&self) -> bool {
        self.reason != SubstitutionReason::Tactical
    }
}

/// Cantidad de cambios de un equipo y cuántos fueron forzados.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubstitutionTally {
    pub total: usize,
    pub forced: usize,
}

/// Cambios de los dos equipos en orden cronológico, con dorsal, nombre y motivo
/// cuando se conoce.
///
/// El evento del motor sólo trae ids: acá se resuelven contra el plantel y se
/// clasifica el motivo. Una lesión grave (el jugador no podía seguir) manda
/// sobre el resto; si no, un arquero que entra después de la roja del arquero
/// es "arquero expulsado"; todo lo demás es táctico.
pub fn summary_substitutions(engine: &MatchEngine) -> Vec<SummarySubstitution> {
    let mut changes = Vec::new();
    let mut keeper_sent_off = [false; 2];
    for event in engine.events() {
        match &event.kind {
            MatchEventKind::RedCard { team, player } => {
                if let Some(index) = engine.team_index(*team) {
                    if player_of(engine, index, *player).is_some_and(|p| p.is_goalkeeper()) {
                        keeper_sent_off[index] = true;
                    }
                }
            }
            MatchEventKind::Substitution {
                team,
                out,
                in_player,
            } => {
                let Some(index) = engine.team_index(*team) else {
                    continue;
                };
                let Some(player_out) = player_of(engine, index, *out) else {
                    continue;
                };
                let Some(player_in) = player_of(engine, index, *in_player) else {
                    continue;
                };
                let reason = if player_out.injury >= 2 {
                    SubstitutionReason::Injury
                } else if player_in.is_goalkeeper() && keeper_sent_off[index] {
                    SubstitutionReason::KeeperSentOff
                } else {
                    SubstitutionReason::Tactical
                };
                changes.push(SummarySubstitution {
                    minute: event.minute,
                    team: index,
                    out_number: player_out.number,
                    out_name: player_out.name.clone(),
                    in_number: player_in.number,
                    in_name: player_in.name.clone(),
                    reason,
                });
            }
            _ => {}
        }
    }
    changes
}

/// Cantidad total y forzada de cambios por equipo (local, visitante).
pub fn substitution_tallies(changes: &[SummarySubstitution]) -> [SubstitutionTally; 2] {
    let mut tallies = [SubstitutionTally::default(); 2];
    for change in changes {
        let tally = &mut tallies[change.team.min(1)];
        tally.total += 1;
        if change.forced() {
            tally.forced += 1;
        }
    }
    tallies
}

/// Texto compacto de los cambios de un equipo para la pestaña General: el
/// total y, si hubo, cuántos fueron forzados.
pub fn compact_tally(tally: SubstitutionTally) -> String {
    match tally.forced {
        0 => tally.total.to_string(),
        1 => format!("{} (1 forzado)", tally.total),
        forced => format!("{} ({forced} forzados)", tally.total),
    }
}

/// Jugador del plantel de `team` con ese id (titulares y suplentes).
fn player_of(engine: &MatchEngine, team: usize, id: PlayerId) -> Option<&MatchPlayer> {
    engine
        .teams
        .get(team)?
        .players
        .iter()
        .find(|player| player.player_id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{CompetitionRules, TeamId, World};
    use rb_sim::{MatchConfig, MatchEvent};

    fn engine() -> MatchEngine {
        let world = World::sample();
        let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
        ids.sort();
        MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 9,
            },
        )
    }

    fn starter(engine: &MatchEngine, team: usize, goalkeeper: bool) -> PlayerId {
        engine.teams[team]
            .players
            .iter()
            .find(|p| p.on_pitch && !p.sent_off && p.is_goalkeeper() == goalkeeper)
            .expect("titular")
            .player_id
    }

    fn bench(engine: &MatchEngine, team: usize, goalkeeper: bool) -> PlayerId {
        engine.teams[team]
            .players
            .iter()
            .find(|p| {
                !p.on_pitch && !p.has_played && !p.sent_off && p.is_goalkeeper() == goalkeeper
            })
            .expect("suplente")
            .player_id
    }

    #[test]
    fn substitutions_are_detailed_with_names_and_reasons() {
        let mut engine = engine();
        // Local: sale un jugador lesionado de gravedad.
        let hurt = starter(&engine, 0, false);
        let hurt_index = engine.teams[0]
            .players
            .iter()
            .position(|p| p.player_id == hurt)
            .unwrap();
        engine.teams[0].players[hurt_index].injury = 2;
        engine
            .substitute(0, hurt, bench(&engine, 0, false))
            .expect("cambio por lesión");
        // Visitante: cambio normal.
        engine
            .substitute(1, starter(&engine, 1, false), bench(&engine, 1, false))
            .expect("cambio táctico");

        let changes = summary_substitutions(&engine);
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].team, 0);
        assert_eq!(changes[0].reason, SubstitutionReason::Injury);
        assert_eq!(changes[0].reason.label(), "lesión");
        assert!(changes[0].forced());
        assert!(!changes[0].out_name.is_empty());
        assert!(!changes[0].in_name.is_empty());
        assert_eq!(changes[1].team, 1);
        assert_eq!(changes[1].reason, SubstitutionReason::Tactical);
        assert_eq!(changes[1].reason.label(), "táctico");
        assert!(!changes[1].forced());

        let tallies = substitution_tallies(&changes);
        assert_eq!(
            tallies[0],
            SubstitutionTally {
                total: 1,
                forced: 1
            }
        );
        assert_eq!(
            tallies[1],
            SubstitutionTally {
                total: 1,
                forced: 0
            }
        );
    }

    #[test]
    fn keeper_sent_off_substitution_is_labelled() {
        let mut engine = engine();
        let keeper = starter(&engine, 0, true);
        let keeper_index = engine.teams[0]
            .players
            .iter()
            .position(|p| p.player_id == keeper)
            .unwrap();
        // Como lo deja el motor tras la roja: fuera de la cancha y expulsado.
        engine.teams[0].players[keeper_index].sent_off = true;
        engine.teams[0].players[keeper_index].on_pitch = false;
        engine.events.push(MatchEvent {
            minute: 30.0,
            kind: MatchEventKind::RedCard {
                team: engine.teams[0].team_id,
                player: keeper,
            },
        });
        engine
            .substitute(0, starter(&engine, 0, false), bench(&engine, 0, true))
            .expect("entra el arquero suplente");

        let changes = summary_substitutions(&engine);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].reason, SubstitutionReason::KeeperSentOff);
        assert_eq!(changes[0].reason.label(), "arquero expulsado");
        assert_eq!(changes[0].minute_label(), "0'");
    }

    #[test]
    fn compact_tally_shows_forced_changes_only_when_there_are_some() {
        assert_eq!(compact_tally(SubstitutionTally::default()), "0");
        assert_eq!(compact_tally(SubstitutionTally { total: 2, forced: 0 }), "2");
        assert_eq!(
            compact_tally(SubstitutionTally { total: 3, forced: 1 }),
            "3 (1 forzado)"
        );
        assert_eq!(
            compact_tally(SubstitutionTally { total: 4, forced: 2 }),
            "4 (2 forzados)"
        );
    }

    #[test]
    fn no_substitutions_means_an_empty_detail() {
        let engine = engine();
        assert!(summary_substitutions(&engine).is_empty());
        assert_eq!(substitution_tallies(&[]), [SubstitutionTally::default(); 2]);
    }
}
