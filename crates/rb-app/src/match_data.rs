//! Datos del partido para la pausa y el entretiempo.
//!
//! Junta en una sola instantánea lo que ya expone el motor (`engine.stats()`,
//! `engine.player_ratings()`, `engine.momentum()`, la fase y el reloj) para que
//! el panel de datos de la pausa y el resumen del entretiempo muestren lo mismo
//! sin duplicar cálculos. Es lógica pura: los tests arman un [`MatchEngine`] sin
//! ventana y verifican las filas.

use rb_sim::{MatchEngine, MatchPhase, PlayerRating};

/// Fila comparativa: etiqueta y valor de cada equipo.
#[derive(Debug, Clone, PartialEq)]
pub struct DataRow {
    pub label: &'static str,
    pub home: String,
    pub away: String,
    /// Proporción del local en la comparación (0..1), para la barra del panel.
    /// `None` cuando la fila no es una comparación numérica.
    pub share: Option<f32>,
}

/// Mejor calificación de un equipo, resumida para el panel.
#[derive(Debug, Clone, PartialEq)]
pub struct BestRating {
    pub number: u8,
    pub name: String,
    pub rating: f32,
}

/// Todo lo que muestra el panel de datos en un instante del partido.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchDataSnapshot {
    pub home_name: String,
    pub away_name: String,
    pub score: [u8; 2],
    /// Mitad en curso (1..4).
    pub half: u8,
    /// Minuto de juego formateado (`67'`, `45+2'`).
    pub minute: String,
    /// Fase del partido en palabras.
    pub phase: &'static str,
    /// Momentum de cada equipo en -1..=1.
    pub momentum: [f32; 2],
    pub rows: Vec<DataRow>,
    /// Mejor calificación de cada equipo (local, visitante).
    pub best: [Option<BestRating>; 2],
}

impl MatchDataSnapshot {
    /// Flecha del momentum: sube, baja o estable.
    pub fn arrow(value: f32) -> &'static str {
        if value > 0.08 {
            "▲"
        } else if value < -0.08 {
            "▼"
        } else {
            "-"
        }
    }

    /// Momentum como texto con signo (`+0.35`).
    pub fn momentum_label(value: f32) -> String {
        // Sin "-0.00": un valor prácticamente nulo se muestra como +0.00.
        let value = if value.abs() < 0.005 { 0.0 } else { value };
        format!("{value:+.2}")
    }

    /// Momentum en palabras para el panel: el número con signo y, después, qué
    /// significa para ese equipo (`a favor`, `parejo`, `en contra`).
    ///
    /// Antes la celda empezaba con un guion cuando el valor era neutro
    /// (`- -0.04`), que se leía como un segundo signo negativo. Ahora el número
    /// va primero y la palabra dice la dirección sin ambigüedad.
    pub fn momentum_text(value: f32) -> String {
        let value = if value.abs() < 0.005 { 0.0 } else { value };
        let state = if value > 0.08 {
            "a favor"
        } else if value < -0.08 {
            "en contra"
        } else {
            "parejo"
        };
        format!("{} {state}", MatchDataSnapshot::momentum_label(value))
    }

    /// Línea de contexto: minuto y fase del partido.
    ///
    /// El momentum va en su propia fila (y en el indicador del HUD): repetirlo
    /// acá sólo sumaba ruido al encabezado.
    pub fn context_line(&self) -> String {
        format!("{} · {}", self.minute, self.phase)
    }

    /// Marcador `LOCAL 2 - 1 VISITANTE`.
    pub fn score_line(&self) -> String {
        format!(
            "{} {} - {} {}",
            self.home_name, self.score[0], self.score[1], self.away_name
        )
    }
}

/// Etiqueta legible de la fase del motor.
pub fn phase_label(engine: &MatchEngine) -> &'static str {
    match engine.phase {
        MatchPhase::Kickoff { .. } => "Saque inicial",
        MatchPhase::Playing => "Jugando",
        MatchPhase::Restart { .. } => "Reinicio",
        MatchPhase::Penalty { .. } => "Penal",
        MatchPhase::SetPiece { .. } => "Pelota parada",
        MatchPhase::HalfTime => "Entretiempo",
        MatchPhase::ExtraTimeBreak => "Descanso del alargue",
        MatchPhase::Shootout => "Tanda de penales",
        MatchPhase::Finished => "Final",
    }
}

/// Energía media (0..1) de los jugadores en cancha de `team`.
pub fn average_stamina(engine: &MatchEngine, team: usize) -> f32 {
    let Some(side) = engine.teams.get(team) else {
        return 0.0;
    };
    let mut total = 0.0f32;
    let mut count = 0u32;
    for player in &side.players {
        if player.on_pitch && !player.sent_off {
            total += player.stamina.clamp(0.0, 1.0);
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        total / count as f32
    }
}

/// Mejor calificación de `team` según las valoraciones del motor.
fn best_rating(ratings: &[PlayerRating], engine: &MatchEngine, team: usize) -> Option<BestRating> {
    let team_id = engine.teams.get(team)?.team_id;
    ratings
        .iter()
        .filter(|rating| rating.team == team_id)
        .max_by(|a, b| {
            a.rating
                .partial_cmp(&b.rating)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.number.cmp(&b.number))
        })
        .map(|rating| BestRating {
            number: rating.number,
            name: rating.name.clone(),
            rating: rating.rating,
        })
}

/// Instantánea de datos del partido para la pausa y el entretiempo.
pub fn snapshot(engine: &MatchEngine) -> MatchDataSnapshot {
    let stats = engine.stats();
    let possession = stats.possession_percent();
    let accuracy = stats.pass_accuracy();
    let (half, seconds) = crate::hud_rules::hud_clock(engine);
    let ratings = engine.player_ratings();
    let stamina = [average_stamina(engine, 0), average_stamina(engine, 1)];
    let momentum = [engine.momentum(0), engine.momentum(1)];
    // Proporción del local para la barra comparativa de cada fila.
    let share = |home: f32, away: f32| {
        let total = home + away;
        if total > 0.0 {
            Some((home / total).clamp(0.0, 1.0))
        } else {
            None
        }
    };
    let rows = vec![
        DataRow {
            label: "Remates",
            home: stats.shots[0].to_string(),
            away: stats.shots[1].to_string(),
            share: share(stats.shots[0] as f32, stats.shots[1] as f32),
        },
        DataRow {
            label: "Al arco",
            home: stats.shots_on_target[0].to_string(),
            away: stats.shots_on_target[1].to_string(),
            share: share(
                stats.shots_on_target[0] as f32,
                stats.shots_on_target[1] as f32,
            ),
        },
        DataRow {
            label: "Posesión",
            home: format!("{:.0}%", possession[0]),
            away: format!("{:.0}%", possession[1]),
            share: Some((possession[0] / 100.0).clamp(0.0, 1.0)),
        },
        DataRow {
            label: "Precisión de pase",
            home: format!("{:.0}%", accuracy[0]),
            away: format!("{:.0}%", accuracy[1]),
            share: share(accuracy[0], accuracy[1]),
        },
        DataRow {
            label: "Quites",
            home: stats.tackles[0].to_string(),
            away: stats.tackles[1].to_string(),
            share: share(stats.tackles[0] as f32, stats.tackles[1] as f32),
        },
        DataRow {
            label: "Atajadas",
            home: stats.saves[0].to_string(),
            away: stats.saves[1].to_string(),
            share: share(stats.saves[0] as f32, stats.saves[1] as f32),
        },
        DataRow {
            label: "Faltas",
            home: stats.fouls[0].to_string(),
            away: stats.fouls[1].to_string(),
            // En faltas, más larga la barra del que menos cometió: la barra
            // siempre muestra "quién está mejor", no quién suma más.
            share: share(
                (stats.fouls[1].saturating_sub(stats.fouls[0])) as f32 + 0.5,
                (stats.fouls[0].saturating_sub(stats.fouls[1])) as f32 + 0.5,
            ),
        },
        DataRow {
            label: "Fatiga media",
            home: format!("{:.0}%", stamina[0] * 100.0),
            away: format!("{:.0}%", stamina[1] * 100.0),
            share: share(stamina[0], stamina[1]),
        },
        DataRow {
            label: "Momento",
            home: MatchDataSnapshot::momentum_text(momentum[0]),
            away: MatchDataSnapshot::momentum_text(momentum[1]),
            // El momento tiene su propio texto con dirección; la barra sería
            // engañosa (los dos valores no suman un total).
            share: None,
        },
    ];
    MatchDataSnapshot {
        home_name: engine.teams[0].short_name.clone(),
        away_name: engine.teams[1].short_name.clone(),
        score: [engine.teams[0].score, engine.teams[1].score],
        half,
        minute: rb_render::format_match_minute(seconds, half, engine.half_clock()),
        phase: phase_label(engine),
        momentum,
        rows,
        best: [
            best_rating(&ratings, engine, 0),
            best_rating(&ratings, engine, 1),
        ],
    }
}

/// Charla de entretiempo: qué le dice el técnico al plantel.
///
/// Cada opción ajusta el momentum del equipo en el motor con
/// `MatchEngine::apply_team_talk` (ver [`TeamTalk::momentum_delta`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TeamTalk {
    /// Calma: bajar el ritmo y ordenar.
    Calm,
    /// Empuje: subir la confianza sin exigir de más.
    Push,
    /// Exigencia: apretar fuerte, con más riesgo.
    Demand,
}

impl TeamTalk {
    /// Las tres opciones, en el orden en que se muestran.
    pub const ALL: [TeamTalk; 3] = [TeamTalk::Calm, TeamTalk::Push, TeamTalk::Demand];

    /// Etiqueta corta.
    pub fn label(self) -> &'static str {
        match self {
            TeamTalk::Calm => "Calma",
            TeamTalk::Push => "Empuje",
            TeamTalk::Demand => "Exigencia",
        }
    }

    /// Qué efecto busca la charla, para el panel.
    pub fn description(self) -> &'static str {
        match self {
            TeamTalk::Calm => "Bajar el ritmo, ordenar y cuidar la energía.",
            TeamTalk::Push => "Subir la confianza del equipo sin cambiar el plan.",
            TeamTalk::Demand => "Apretar arriba y arriesgar más en la presión.",
        }
    }

    /// Ajuste de momentum que aplica al motor.
    pub fn momentum_delta(self) -> f32 {
        match self {
            TeamTalk::Calm => -0.05,
            TeamTalk::Push => 0.05,
            TeamTalk::Demand => 0.10,
        }
    }

    /// Mensaje del panel cuando la charla ya se aplicó: qué eligió y cómo
    /// cambió el momentum del equipo.
    pub fn applied_message(self, before: f32, after: f32) -> String {
        format!(
            "Charla {}: momento {:+.2} → {:+.2} ({:+.2}).",
            self.label(),
            before,
            after,
            after - before
        )
    }

    /// Mensaje cuando se vuelve a elegir una charla en el mismo entretiempo.
    pub fn already_applied_message(self) -> String {
        format!(
            "La charla {} ya se aplicó en este entretiempo.",
            self.label()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{CompetitionRules, TeamId, World};
    use rb_sim::MatchConfig;

    fn engine() -> MatchEngine {
        let world = World::sample();
        let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
        ids.sort();
        let config = MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed: 9,
        };
        let mut engine = MatchEngine::new(&world, config);
        engine.set_human_team(Some(0));
        engine
    }

    fn row<'a>(snapshot: &'a MatchDataSnapshot, label: &str) -> &'a DataRow {
        snapshot
            .rows
            .iter()
            .find(|row| row.label == label)
            .unwrap_or_else(|| panic!("falta la fila {label}"))
    }

    #[test]
    fn snapshot_has_the_required_rows() {
        let snapshot = snapshot(&engine());
        for label in [
            "Remates",
            "Al arco",
            "Posesión",
            "Precisión de pase",
            "Quites",
            "Atajadas",
            "Faltas",
            "Fatiga media",
            "Momento",
        ] {
            let row = row(&snapshot, label);
            assert!(!row.home.is_empty(), "{label} local vacío");
            assert!(!row.away.is_empty(), "{label} visitante vacío");
        }
        assert_eq!(snapshot.rows.len(), 9);
    }

    #[test]
    fn snapshot_values_follow_engine_stats() {
        let mut engine = engine();
        engine.stats.shots = [4, 2];
        engine.stats.shots_on_target = [3, 1];
        engine.stats.tackles = [7, 5];
        engine.stats.saves = [2, 6];
        engine.stats.fouls = [1, 3];
        engine.stats.passes = [10, 10];
        engine.stats.passes_completed = [8, 5];
        engine.stats.possession = [30.0, 10.0];
        let snapshot = snapshot(&engine);
        assert_eq!(row(&snapshot, "Remates").home, "4");
        assert_eq!(row(&snapshot, "Remates").away, "2");
        assert_eq!(row(&snapshot, "Al arco").away, "1");
        assert_eq!(row(&snapshot, "Quites").home, "7");
        assert_eq!(row(&snapshot, "Atajadas").away, "6");
        assert_eq!(row(&snapshot, "Faltas").away, "3");
        assert_eq!(row(&snapshot, "Posesión").home, "75%");
        assert_eq!(row(&snapshot, "Precisión de pase").home, "80%");
        assert_eq!(row(&snapshot, "Precisión de pase").away, "50%");
        // La barra comparativa del local: remates 4 de 6, posesión 30 de 40.
        assert!((row(&snapshot, "Remates").share.unwrap() - 4.0 / 6.0).abs() < 1e-5);
        assert!((row(&snapshot, "Posesión").share.unwrap() - 0.75).abs() < 1e-5);
        assert_eq!(
            row(&snapshot, "Momento").share,
            None,
            "el momento no es una comparación de suma"
        );
    }

    #[test]
    fn empty_stats_are_neutral_and_do_not_divide_by_zero() {
        let snapshot = snapshot(&engine());
        assert_eq!(row(&snapshot, "Posesión").home, "50%");
        assert_eq!(row(&snapshot, "Precisión de pase").home, "0%");
        assert_eq!(row(&snapshot, "Remates").home, "0");
        assert!(snapshot.minute.ends_with('\''));
    }

    #[test]
    fn average_stamina_counts_only_players_on_pitch() {
        let mut engine = engine();
        for player in engine.teams[0].players.iter_mut() {
            player.on_pitch = false;
            player.sent_off = false;
            player.stamina = 0.1;
        }
        engine.teams[0].players[0].on_pitch = true;
        engine.teams[0].players[0].stamina = 0.8;
        engine.teams[0].players[1].on_pitch = true;
        engine.teams[0].players[1].stamina = 0.4;
        // Un expulsado en cancha no cuenta.
        engine.teams[0].players[2].on_pitch = true;
        engine.teams[0].players[2].sent_off = true;
        engine.teams[0].players[2].stamina = 0.0;
        let average = average_stamina(&engine, 0);
        assert!((average - 0.6).abs() < 1e-5, "{average}");
        // Equipo sin jugadores en cancha: cero, sin NaN.
        for player in engine.teams[1].players.iter_mut() {
            player.on_pitch = false;
        }
        assert_eq!(average_stamina(&engine, 1), 0.0);
        assert_eq!(average_stamina(&engine, 9), 0.0);
    }

    #[test]
    fn phase_label_covers_every_phase() {
        let mut engine = engine();
        let phases: [(MatchPhase, &str); 9] = [
            (MatchPhase::Kickoff { team: 0 }, "Saque inicial"),
            (MatchPhase::Playing, "Jugando"),
            (
                MatchPhase::Restart {
                    kind: rb_sim::RestartKind::ThrowIn,
                    team: 0,
                },
                "Reinicio",
            ),
            (MatchPhase::Penalty { team: 0 }, "Penal"),
            (
                MatchPhase::SetPiece {
                    team: 0,
                    kind: rb_sim::RestartKind::Corner,
                },
                "Pelota parada",
            ),
            (MatchPhase::HalfTime, "Entretiempo"),
            (MatchPhase::ExtraTimeBreak, "Descanso del alargue"),
            (MatchPhase::Shootout, "Tanda de penales"),
            (MatchPhase::Finished, "Final"),
        ];
        for (phase, label) in phases {
            engine.phase = phase;
            assert_eq!(phase_label(&engine), label);
        }
    }

    #[test]
    fn momentum_labels_match_the_sign() {
        assert_eq!(MatchDataSnapshot::arrow(0.3), "▲");
        assert_eq!(MatchDataSnapshot::arrow(-0.3), "▼");
        assert_eq!(MatchDataSnapshot::arrow(0.0), "-");
        assert_eq!(MatchDataSnapshot::arrow(0.08), "-");
        assert_eq!(MatchDataSnapshot::momentum_label(0.5), "+0.50");
        assert_eq!(MatchDataSnapshot::momentum_label(-0.25), "-0.25");
        // La celda del panel no arranca con un guion: número primero y palabra.
        assert_eq!(MatchDataSnapshot::momentum_text(0.3), "+0.30 a favor");
        assert_eq!(MatchDataSnapshot::momentum_text(-0.3), "-0.30 en contra");
        assert_eq!(MatchDataSnapshot::momentum_text(0.0), "+0.00 parejo");
        assert_eq!(MatchDataSnapshot::momentum_text(-0.04), "-0.04 parejo");
        // Un valor casi nulo no se muestra como "-0.00".
        assert_eq!(MatchDataSnapshot::momentum_text(-0.0004), "+0.00 parejo");
    }

    #[test]
    fn context_and_score_lines_are_readable() {
        let snapshot = snapshot(&engine());
        let context = snapshot.context_line();
        assert!(context.contains(&snapshot.minute));
        assert!(context.contains(snapshot.phase));
        let score = snapshot.score_line();
        assert!(score.contains(&snapshot.home_name));
        assert!(score.contains(&snapshot.away_name));
        assert!(score.contains('-'));
    }

    #[test]
    fn team_talk_options_are_distinct() {
        let mut labels = Vec::new();
        let mut deltas = Vec::new();
        for talk in TeamTalk::ALL {
            assert!(!talk.label().is_empty());
            assert!(!talk.description().is_empty());
            assert!(talk.applied_message(0.0, talk.momentum_delta()).contains(talk.label()));
            assert!(talk.already_applied_message().contains(talk.label()));
            labels.push(talk.label());
            deltas.push(talk.momentum_delta());
        }
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), TeamTalk::ALL.len());
        // Las tres buscan efectos distintos y "Exigencia" es la más fuerte.
        deltas.sort_by(|a, b| a.partial_cmp(b).unwrap());
        deltas.dedup();
        assert_eq!(deltas.len(), TeamTalk::ALL.len());
        assert_eq!(TeamTalk::Demand.momentum_delta(), deltas[2]);
        // Calma baja el momento; empuje y exigencia lo suben, y exigencia es
        // la más fuerte.
        assert_eq!(TeamTalk::Calm.momentum_delta(), -0.05);
        assert_eq!(TeamTalk::Push.momentum_delta(), 0.05);
        assert_eq!(TeamTalk::Demand.momentum_delta(), 0.10);
    }
}
