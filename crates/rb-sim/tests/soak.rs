//! Soak determinista del motor de partido: corre muchos partidos variados y
//! verifica invariantes en cada paso.
//!
//! Está pensado para cazar bugs raros: estados imposibles que sólo aparecen con
//! una combinación concreta de formato, reglas, clima, dificultad, semilla y
//! control humano. No usa la UI: todo pasa por la API pública de `rb-sim`.
//!
//! Invariantes que se verifican en cada paso:
//!
//! - el motor no entra en pánico;
//! - posiciones/velocidades del balón y de los jugadores son finitas;
//! - los jugadores en cancha están dentro de la cancha (con margen);
//! - a lo sumo `format.per_side()` jugadores por lado en cancha;
//! - exactamente un arquero por equipo (y nunca dos);
//! - los puestos de formación de los que están en cancha no se repiten;
//! - marcadores no negativos, acotados y monótonos;
//! - contadores de estadísticas monótonos;
//! - eventos con minuto e ids de equipo/jugador válidos;
//! - el partido siempre termina dentro de un presupuesto.
//!
//! Uso:
//!
//! - `soak_smoke` corre una muestra corta con cada `cargo test`.
//! - `soak_many_matches` está ignorado por defecto. El soak completo:
//!
//! ```text
//! RB_SOAK_MATCHES=200 cargo test -p rb-sim --test soak --offline -- --ignored --nocapture
//! ```
//!
//! `RB_SOAK_MATCHES` elige cuántos partidos correr (200 por defecto).

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, OnceLock};

use rb_core::math::Vec2;
use rb_core::rng::Rng;
use rb_core::weather::Weather;
use rb_data::{CompetitionRules, Difficulty, PlayerId, TeamId, World};
use rb_sim::geometry::PitchGeometry;
use rb_sim::{
    MatchConfig, MatchEngine, MatchEvent, MatchEventKind, MatchFormat, MatchModifiers, MatchPhase,
    MatchSetup, MatchStats, PlayerInput, WinCondition,
};

/// Margen (m) para aceptar a un jugador apenas fuera de la cancha: ejecutores de
/// lateral sobre la línea, arqueros sobre la línea de gol y el arrastre de un
/// reinicio. Un escape de verdad (teleport, NaN, coordenadas absurdas) lo supera
/// por mucho.
const PITCH_MARGIN: f32 = 3.0;
/// Margen (m) para el balón: vuela fuera en un lateral, un centro o un remate.
const BALL_MARGIN: f32 = 15.0;
/// Tope de cordura del marcador: un partido de fútbol no pasa de acá.
const MAX_GOALS: u8 = 60;

// ---------------------------------------------------------------------------
// Escenarios
// ---------------------------------------------------------------------------

/// Un partido a correr, con toda su configuración.
struct Scenario {
    label: String,
    home: TeamId,
    away: TeamId,
    seed: u64,
    format: MatchFormat,
    rules: CompetitionRules,
    modifiers: MatchModifiers,
    weather: Weather,
    difficulty: Difficulty,
    time_scale: f32,
    /// Ranura humana -> equipo que controla.
    human_slots: [Option<usize>; 4],
}

/// Todos los escenarios de la muestra, deterministas para una cantidad dada.
fn scenario_batch(count: usize) -> Vec<Scenario> {
    let world = World::sample();
    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    ids.sort();
    assert!(ids.len() >= 2, "el mundo de ejemplo necesita dos equipos");

    let difficulties = [
        Difficulty::Beginner,
        Difficulty::Amateur,
        Difficulty::Regular,
        Difficulty::Professional,
        Difficulty::TopPlayer,
        Difficulty::Superstar,
    ];
    let time_scales = [12.0f32, 20.0, 30.0];

    (0..count)
        .map(|i| {
            let mut rng = Rng::new(0x50A4_0000_u64 ^ i as u64);
            let home = ids[i % ids.len()];
            let away = ids[(i * 3 + 1) % ids.len()];
            let away = if away == home {
                ids[(i + 1) % ids.len()]
            } else {
                away
            };

            let format = match i % 10 {
                0 | 1 => MatchFormat::rush(),
                2 => MatchFormat::small_sided(5),
                3 => MatchFormat::small_sided(7),
                4 => MatchFormat::small_sided(2),
                5 => MatchFormat::small_sided(3),
                _ => MatchFormat::ElevenASide,
            };

            let (mut rules, rules_label) = match i % 8 {
                0 => (CompetitionRules::standard(), "estandar"),
                1 => (CompetitionRules::cup(), "copa"),
                2 => (CompetitionRules::league(), "liga"),
                3 => (CompetitionRules::friendly(), "amistoso"),
                4 => {
                    let mut rules = CompetitionRules::cup();
                    rules.match_minutes = 60;
                    (rules, "copa-60")
                }
                5 => {
                    let mut rules = CompetitionRules::standard();
                    rules.match_minutes = 45;
                    rules.extra_time = true;
                    rules.penalties = true;
                    (rules, "45-alargue")
                }
                6 => {
                    // Sin banco: las lesiones no se pueden sustituir.
                    let mut rules = CompetitionRules::standard();
                    rules.bench_size = 0;
                    (rules, "sin-banco")
                }
                _ => {
                    let mut rules = CompetitionRules::cup();
                    rules.bench_size = 4;
                    (rules, "copa-banco4")
                }
            };

            let mut modifiers = MatchModifiers::standard()
                .with_offside(rng.chance(0.75))
                .with_fouls(rng.chance(0.92))
                .with_cards(rng.chance(0.88))
                .with_throw_ins(rng.chance(0.9));
            if i % 7 == 0 {
                modifiers = modifiers.with_ball_preset(rb_sim::BallPreset::Slippery);
            } else if i % 11 == 0 {
                modifiers = modifiers.with_ball_preset(rb_sim::BallPreset::Heavy);
            }
            if i % 17 == 0 {
                modifiers = modifiers.with_win_condition(WinCondition::FirstTo(3));
            } else if i % 19 == 0 {
                // El gol de oro necesita alargue para poder decidir.
                rules.extra_time = true;
                modifiers = modifiers.with_win_condition(WinCondition::GoldenGoal);
            }

            Scenario {
                label: format!("sed{i} {} {rules_label}", format.label()),
                home,
                away,
                seed: i as u64,
                format,
                rules,
                modifiers,
                weather: Weather::ALL[i % Weather::ALL.len()],
                difficulty: difficulties[i % difficulties.len()],
                time_scale: time_scales[i % time_scales.len()],
                human_slots: human_slots(i),
            }
        })
        .collect()
}

/// Ranuras humanas simuladas según el escenario.
fn human_slots(i: usize) -> [Option<usize>; 4] {
    match i % 6 {
        0 => [None; 4],
        1 => [Some(0), None, None, None],
        2 => [Some(0), Some(1), None, None],
        3 => [Some(0), Some(0), None, None],
        4 => [Some(0), Some(1), Some(0), Some(1)],
        _ => [None; 4],
    }
}

fn build_engine(world: &World, scenario: &Scenario) -> MatchEngine {
    let modifiers = scenario
        .format
        .prepare_modifiers(scenario.modifiers.clone());
    let config = MatchConfig {
        home: scenario.home,
        away: scenario.away,
        rules: scenario.rules.clone(),
        physics: world.physics,
        seed: scenario.seed,
    };
    let mut engine = MatchSetup::new(config)
        .with_format(scenario.format)
        .with_modifiers(modifiers)
        .engine(world);
    engine.set_weather(scenario.weather);
    engine.set_difficulty(scenario.difficulty);
    engine.set_time_scale(scenario.time_scale);
    for (slot, team) in scenario.human_slots.iter().enumerate() {
        if let Some(team) = team {
            assert!(
                engine.set_human_slot(slot, *team, None),
                "[{}] no se pudo configurar la ranura humana {slot}",
                scenario.label
            );
        }
    }
    engine
}

/// Entrada determinista de las ranuras humanas: movimiento circular con
/// acciones sueltas, para que el control humano reciba la misma clase de
/// entradas raras que un jugador apurado.
fn feed_human_input(engine: &mut MatchEngine, scenario: &Scenario, step: u32) {
    for (slot, team) in scenario.human_slots.iter().enumerate() {
        if team.is_none() {
            continue;
        }
        let angle = step as f32 * 0.013 + slot as f32 * 1.7;
        let mut input = PlayerInput {
            move_dir: Vec2::new(angle.cos(), angle.sin()),
            sprint: step % 7 < 3,
            ..Default::default()
        };
        if step.is_multiple_of(23) {
            input.pass = true;
        }
        if step.is_multiple_of(41) {
            input.shoot = true;
            input.shot_power = 0.7;
        }
        if step.is_multiple_of(53) {
            input.tackle = true;
        }
        if step.is_multiple_of(97) {
            input.switch = true;
        }
        if step.is_multiple_of(131) {
            input.through = true;
        }
        if step.is_multiple_of(211) {
            input.skill = true;
            input.skill_dir = Vec2::new(0.0, 1.0);
        }
        engine.apply_input_slot(slot, input);
    }
}

// ---------------------------------------------------------------------------
// Invariantes por paso
// ---------------------------------------------------------------------------

/// Estado previo de un partido que hace falta para verificar invariantes que
/// dependen del paso anterior (monotonía de marcador y estadísticas, eventos
/// nuevos).
struct StateWatch {
    last_event_count: usize,
    last_elapsed: f32,
    last_score: [u8; 2],
    /// Estadísticas de hace unos pasos: comparar cada paso sale caro por el
    /// tamaño de `MatchStats`, así que se muestrea.
    prev_stats: Option<MatchStats>,
    steps_since_stats: u32,
}

impl StateWatch {
    fn new(engine: &MatchEngine) -> Self {
        Self {
            last_event_count: engine.events().len(),
            last_elapsed: engine.clock.elapsed,
            last_score: [engine.teams[0].score, engine.teams[1].score],
            prev_stats: Some(engine.stats().clone()),
            steps_since_stats: 0,
        }
    }

    fn check(
        &mut self,
        engine: &MatchEngine,
        scenario: &Scenario,
        step: u32,
    ) -> Result<(), String> {
        let label = &scenario.label;
        let fail = |message: String| Err(format!("[{label}] paso {step}: {message}"));

        // -- balón ---------------------------------------------------------
        let ball = &engine.ball;
        for (name, value) in [
            ("balón x", ball.pos.x),
            ("balón y", ball.pos.y),
            ("balón vx", ball.velocity.x),
            ("balón vy", ball.velocity.y),
            ("balón altura", ball.height),
            ("balón vv", ball.vertical_velocity),
            ("balón spin", ball.spin),
            ("balón rotación", ball.rotation),
        ] {
            if !value.is_finite() {
                return fail(format!("{name} no finito: {value}"));
            }
        }
        if ball.height < -0.5 {
            return fail(format!("altura del balón negativa: {}", ball.height));
        }
        if ball.pos.x < -BALL_MARGIN
            || ball.pos.x > engine.pitch.length + BALL_MARGIN
            || ball.pos.y < -BALL_MARGIN
            || ball.pos.y > engine.pitch.width + BALL_MARGIN
        {
            return fail(format!(
                "balón fuera de la cancha: {:?} (cancha {} x {})",
                ball.pos, engine.pitch.length, engine.pitch.width
            ));
        }
        if let Some(owner) = ball.owner {
            if owner.team >= 2 || owner.player >= engine.teams[owner.team].players.len() {
                return fail(format!("dueño del balón inválido: {:?}", owner));
            }
            let player = &engine.teams[owner.team].players[owner.player];
            if !player.on_pitch || player.sent_off {
                return fail(format!(
                    "dueño del balón fuera de cancha: {:?} (on_pitch {}, sent_off {}, \
                     has_played {}, puesto {}, fase {:?}, altura del balón {:.2}, reloj {:.1}s)",
                    owner,
                    player.on_pitch,
                    player.sent_off,
                    player.has_played,
                    player.formation_slot,
                    engine.phase,
                    ball.height,
                    engine.clock.elapsed
                ));
            }
        }

        // -- equipos -------------------------------------------------------
        let per_side = engine.format.per_side();
        for (team_index, team) in engine.teams.iter().enumerate() {
            let mut on_pitch = 0usize;
            let mut slots = 0u64;
            for (player_index, player) in team.players.iter().enumerate() {
                if !player.pos.x.is_finite()
                    || !player.pos.y.is_finite()
                    || !player.vel.x.is_finite()
                    || !player.vel.y.is_finite()
                    || !player.facing.x.is_finite()
                    || !player.facing.y.is_finite()
                    || !player.stamina.is_finite()
                {
                    return fail(format!(
                        "jugador {player_index} del equipo {team_index} no finito: pos {:?} vel {:?}",
                        player.pos, player.vel
                    ));
                }
                if player.sent_off && player.on_pitch {
                    return fail(format!(
                        "jugador {player_index} del equipo {team_index} expulsado y en cancha"
                    ));
                }
                if !player.on_pitch || player.sent_off {
                    continue;
                }
                on_pitch += 1;
                if player.pos.x < -PITCH_MARGIN
                    || player.pos.x > engine.pitch.length + PITCH_MARGIN
                    || player.pos.y < -PITCH_MARGIN
                    || player.pos.y > engine.pitch.width + PITCH_MARGIN
                {
                    return fail(format!(
                        "jugador {player_index} del equipo {team_index} fuera de la cancha: {:?} \
                         (cancha {} x {}), rol {:?}, objetivo {:?}, puesto {}, fase {:?}, \
                         balón {:?} (altura {:.2}), reloj {:.1}s mitad {}",
                        player.pos,
                        engine.pitch.length,
                        engine.pitch.width,
                        player.role,
                        player.target,
                        player.formation_slot,
                        engine.phase,
                        engine.ball.pos,
                        engine.ball.height,
                        engine.clock.elapsed,
                        engine.clock.half
                    ));
                }
                let slot = player.formation_slot;
                if slot >= team.formation.slots.len() {
                    return fail(format!(
                        "jugador {player_index} del equipo {team_index}: puesto {slot} >= {} slots",
                        team.formation.slots.len()
                    ));
                }
                if slot >= 64 || slots & (1u64 << slot) != 0 {
                    return fail(format!(
                        "puesto de formación duplicado {slot} en el equipo {team_index}"
                    ));
                }
                slots |= 1u64 << slot;
            }
            if on_pitch > per_side {
                return fail(format!(
                    "equipo {team_index} con {on_pitch} en cancha (máximo {per_side})"
                ));
            }
            let keepers = team.goalkeepers_on_pitch();
            if keepers > 1 {
                return fail(format!(
                    "equipo {team_index} con {keepers} arqueros en cancha"
                ));
            }
            if on_pitch > 0 && keepers != 1 {
                return fail(format!(
                    "equipo {team_index} sin arquero en cancha ({on_pitch} jugadores)"
                ));
            }
            if on_pitch > 0 && team.goalkeeper_index().is_none() {
                return fail(format!("equipo {team_index} sin arquero efectivo"));
            }
            if team.subs_used > team.max_subs {
                return fail(format!(
                    "equipo {team_index}: cambios usados {} > máximos {}",
                    team.subs_used, team.max_subs
                ));
            }
            if team.score > MAX_GOALS {
                return fail(format!(
                    "equipo {team_index}: marcador fuera de rango {}",
                    team.score
                ));
            }
            for (player_index, player) in team.players.iter().enumerate() {
                if player.yellow_cards > 2 {
                    return fail(format!(
                        "jugador {player_index} del equipo {team_index} con {} amarillas",
                        player.yellow_cards
                    ));
                }
                if player.yellow_cards >= 2 && !player.sent_off {
                    return fail(format!(
                        "jugador {player_index} del equipo {team_index} con doble amarilla sin expulsión"
                    ));
                }
            }
        }

        // -- marcador y reloj ---------------------------------------------
        let score = [engine.teams[0].score, engine.teams[1].score];
        for (team_index, goals) in score.iter().enumerate() {
            if *goals < self.last_score[team_index] {
                return fail(format!(
                    "el marcador del equipo {team_index} bajó: {} -> {}",
                    self.last_score[team_index], goals
                ));
            }
        }
        self.last_score = score;
        if !engine.clock.elapsed.is_finite() || engine.clock.elapsed < 0.0 {
            return fail(format!("reloj inválido: {}", engine.clock.elapsed));
        }
        if engine.clock.elapsed + 1e-3 < self.last_elapsed {
            return fail(format!(
                "el reloj retrocedió: {} -> {}",
                self.last_elapsed, engine.clock.elapsed
            ));
        }
        self.last_elapsed = engine.clock.elapsed;
        if engine.clock.half == 0 || engine.clock.half > 4 {
            return fail(format!("mitad inválida: {}", engine.clock.half));
        }

        // -- eventos nuevos ------------------------------------------------
        let events = engine.events();
        if events.len() < self.last_event_count {
            return fail(format!(
                "se perdieron eventos: {} -> {}",
                self.last_event_count,
                events.len()
            ));
        }
        for event in &events[self.last_event_count..] {
            check_event(engine, event, scenario, step)?;
        }
        self.last_event_count = events.len();

        // -- estadísticas monótonas ---------------------------------------
        self.steps_since_stats += 1;
        if self.steps_since_stats >= 10 {
            self.steps_since_stats = 0;
            if let Some(previous) = &self.prev_stats {
                check_stats_monotonic(previous, engine.stats(), scenario, step)?;
            }
            self.prev_stats = Some(engine.stats().clone());
        }

        Ok(())
    }

    /// Invariantes del final del partido.
    fn check_finished(
        &self,
        engine: &MatchEngine,
        scenario: &Scenario,
        step: u32,
    ) -> Result<(), String> {
        let label = &scenario.label;
        if !engine.finished() {
            return Err(format!("[{label}] paso {step}: el partido no terminó"));
        }
        if !matches!(engine.phase, MatchPhase::Finished) {
            return Err(format!(
                "[{label}] paso {step}: terminó con fase {:?}",
                engine.phase
            ));
        }
        let Some(result) = engine.result() else {
            return Err(format!("[{label}] paso {step}: terminó sin resultado"));
        };
        if result.home_goals != engine.teams[0].score || result.away_goals != engine.teams[1].score
        {
            return Err(format!(
                "[{label}] paso {step}: resultado {:?} no coincide con los equipos [{}, {}]",
                result, engine.teams[0].score, engine.teams[1].score
            ));
        }
        if engine.teams[0].penalty_score.is_some() != engine.teams[1].penalty_score.is_some() {
            return Err(format!(
                "[{label}] paso {step}: penales asimétricos {:?}/{:?}",
                engine.teams[0].penalty_score, engine.teams[1].penalty_score
            ));
        }
        Ok(())
    }
}

fn check_event(
    engine: &MatchEngine,
    event: &MatchEvent,
    scenario: &Scenario,
    step: u32,
) -> Result<(), String> {
    let label = &scenario.label;
    let fail = |message: String| Err(format!("[{label}] paso {step}: {message}"));
    if !event.minute.is_finite() || event.minute < 0.0 {
        return fail(format!("evento con minuto inválido: {}", event.minute));
    }
    let max_minute = engine.config.rules.match_minutes as f32 + 60.0;
    if event.minute > max_minute {
        return fail(format!(
            "evento en el minuto {} (máximo esperado {max_minute}): {:?}",
            event.minute, event.kind
        ));
    }
    let known_team = |team: TeamId| engine.teams.iter().any(|t| t.team_id == team);
    let known_player = |team: TeamId, player: PlayerId| {
        engine
            .teams
            .iter()
            .find(|t| t.team_id == team)
            .map(|t| t.players.iter().any(|p| p.player_id == player))
            .unwrap_or(false)
    };
    let team = |team: TeamId| {
        if known_team(team) {
            Ok(())
        } else {
            Err(format!(
                "evento con equipo inválido {team:?}: {:?}",
                event.kind
            ))
        }
    };
    let player = |team_id: TeamId, player: PlayerId| {
        if known_player(team_id, player) {
            Ok(())
        } else {
            Err(format!(
                "evento con jugador inválido {player:?} en el equipo {team_id:?}: {:?}",
                event.kind
            ))
        }
    };

    let result = match &event.kind {
        MatchEventKind::HalfTime | MatchEventKind::FullTime | MatchEventKind::ExtraTime => Ok(()),
        MatchEventKind::AddedTime { seconds } => {
            if *seconds > 600 {
                Err(format!("tiempo añadido absurdo: {seconds} s"))
            } else {
                Ok(())
            }
        }
        MatchEventKind::Kickoff { team: t }
        | MatchEventKind::Woodwork { team: t }
        | MatchEventKind::Corner { team: t }
        | MatchEventKind::ThrowIn { team: t }
        | MatchEventKind::GoalKick { team: t }
        | MatchEventKind::PenaltyAwarded { team: t }
        | MatchEventKind::PenaltyGoal { team: t }
        | MatchEventKind::PenaltyMiss { team: t }
        | MatchEventKind::PenaltyRetake { team: t }
        | MatchEventKind::DroppedBall { team: t }
        | MatchEventKind::DoubleTouch { team: t }
        | MatchEventKind::GoalDisallowed { team: t, .. }
        | MatchEventKind::PlayExecuted { team: t, .. }
        | MatchEventKind::PlayEnded { team: t, .. }
        | MatchEventKind::PlaySelected { team: t, .. } => team(*t),
        MatchEventKind::Goal {
            team: t,
            scorer,
            own_goal,
        } => team(*t).and_then(|()| match scorer {
            None => Ok(()),
            // En propia puerta el autor es del rival, no del equipo al que se
            // le acredita el gol.
            Some(scorer) if *own_goal => {
                let in_rival = engine
                    .teams
                    .iter()
                    .filter(|team| team.team_id != *t)
                    .any(|team| team.players.iter().any(|p| p.player_id == *scorer));
                if in_rival {
                    Ok(())
                } else {
                    Err(format!(
                        "gol en propia con autor {scorer:?} que no es del rival de {t:?}"
                    ))
                }
            }
            Some(scorer) => player(*t, *scorer),
        }),
        MatchEventKind::YellowCard { team: t, player: p }
        | MatchEventKind::RedCard { team: t, player: p }
        | MatchEventKind::CardDetail {
            team: t, player: p, ..
        }
        | MatchEventKind::Shot {
            team: t, player: p, ..
        }
        | MatchEventKind::Foul { team: t, player: p }
        | MatchEventKind::Injury {
            team: t, player: p, ..
        }
        | MatchEventKind::Offside { team: t, player: p }
        | MatchEventKind::Handball { team: t, player: p } => team(*t).and_then(|()| player(*t, *p)),
        MatchEventKind::Save {
            team: t,
            goalkeeper,
        } => team(*t).and_then(|()| player(*t, *goalkeeper)),
        MatchEventKind::Substitution {
            team: t,
            out,
            in_player,
        } => team(*t)
            .and_then(|()| player(*t, *out))
            .and_then(|()| player(*t, *in_player)),
        MatchEventKind::PlayerContact {
            team: t,
            player: p,
            victim_team,
            victim,
            ..
        } => team(*t)
            .and_then(|()| player(*t, *p))
            .and_then(|()| team(*victim_team))
            .and_then(|()| player(*victim_team, *victim)),
        MatchEventKind::SetPieceTakerChanged {
            team: t,
            previous,
            taker,
            ..
        } => team(*t)
            .and_then(|()| player(*t, *previous))
            .and_then(|()| player(*t, *taker)),
    };
    result.map_err(|message: String| format!("[{label}] paso {step}: {message}"))
}

/// Todos los contadores `[u32; 2]` de `MatchStats`, para verificar monotonía.
macro_rules! for_each_u32_counter {
    ($stats:expr, $body:ident) => {
        $body!(
            shots,
            shots_on_target,
            free_kick_shots,
            passes,
            passes_completed
        );
        $body!(tackles, tackle_attempts, slide_attempts, slide_contacts);
        $body!(contacts, contact_fouls, dangerous_plays, duels, duels_won);
        $body!(duels_lost, fouls, light_fouls, persistence_yellows, corners);
        $body!(offsides, recoveries, high_recoveries, trap_offsides);
        $body!(trap_breaks, counter_attacks, yellow_cards, red_cards, saves);
        $body!(
            keeper_hand_saves,
            shots_lifted,
            penalties_awarded,
            own_goals
        );
        $body!(injuries, one_twos, fake_shots, skill_moves, super_cancels);
        $body!(second_presses, keeper_hand_distributions, keeper_punts);
        $body!(keeper_rushes, low_crosses, early_crosses, passes_short);
        $body!(passes_long, passes_lofted, passes_open, passes_short_open);
        $body!(passes_long_open, passes_lofted_open, crosses);
        $body!(cross_box_attackers, cross_box_runners, keeper_holds);
        $body!(keeper_parries, keeper_dives, keeper_claims, receptions);
        $body!(receptions_meeting, offside_positions_at_kick);
        $body!(passes_to_offside, throw_ins, keeper_backpass_feet);
        $body!(keeper_backpass_chest, keeper_backpass_head);
        $body!(keeper_backpass_offences, keeper_body_blocks);
        $body!(
            aerial_duels,
            aerial_won,
            aerial_lost,
            headers,
            chest_controls
        );
        $body!(keeper_challenges, card_stoppages, lob_passes, lead_passes);
        $body!(shield_holds, shield_fouls, ballistic_reads, plays_executed);
    };
}

fn check_stats_monotonic(
    previous: &MatchStats,
    current: &MatchStats,
    scenario: &Scenario,
    step: u32,
) -> Result<(), String> {
    macro_rules! check_counter {
        ($($field:ident),+ $(,)?) => {
            $(
                for team in 0..2 {
                    if current.$field[team] < previous.$field[team] {
                        return Err(format!(
                            "[{}] paso {}: la estadística {} del equipo {} bajó: {} -> {}",
                            scenario.label,
                            step,
                            stringify!($field),
                            team,
                            previous.$field[team],
                            current.$field[team]
                        ));
                    }
                }
            )+
        };
    }
    for_each_u32_counter!(current, check_counter);

    // Acumuladores en segundos (float): no deben retroceder.
    for team in 0..2 {
        for (name, before, after) in [
            (
                "posesión",
                previous.possession[team],
                current.possession[team],
            ),
            (
                "tiempo con balón del arquero",
                previous.keeper_hold_time[team],
                current.keeper_hold_time[team],
            ),
            (
                "tiempo de jugada extendida",
                previous.play_extended_time[team],
                current.play_extended_time[team],
            ),
        ] {
            if !after.is_finite() || after + 1e-3 < before {
                return Err(format!(
                    "[{}] paso {}: la estadística {name} del equipo {team} bajó: {before} -> {after}",
                    scenario.label, step
                ));
            }
        }
        for third in 0..3 {
            let before = previous.third_time[team][third];
            let after = current.third_time[team][third];
            if !after.is_finite() || after + 1e-3 < before {
                return Err(format!(
                    "[{}] paso {}: tiempo por tercio [{team}][{third}] bajó: {before} -> {after}",
                    scenario.label, step
                ));
            }
        }
        if current.keeper_hold_max[team] + 1e-3 < previous.keeper_hold_max[team] {
            return Err(format!(
                "[{}] paso {}: retención máxima del arquero {} bajó",
                scenario.label, step, team
            ));
        }
    }
    if !current.dead_ball_time.is_finite()
        || current.dead_ball_time + 1e-3 < previous.dead_ball_time
    {
        return Err(format!(
            "[{}] paso {}: tiempo muerto bajó: {} -> {}",
            scenario.label, step, previous.dead_ball_time, current.dead_ball_time
        ));
    }
    Ok(())
}

// ---- captura de pánicos ----------------------------------------------------

/// Ubicación del último pánico por hilo, para reportarla junto al escenario.
fn panic_locations() -> &'static Mutex<HashMap<std::thread::ThreadId, String>> {
    static LOCATIONS: OnceLock<Mutex<HashMap<std::thread::ThreadId, String>>> = OnceLock::new();
    LOCATIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn install_panic_capture() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let location = info
                .location()
                .map(|location| format!("{}:{}", location.file(), location.line()))
                .unwrap_or_else(|| "desconocida".into());
            if let Ok(mut locations) = panic_locations().lock() {
                locations.insert(std::thread::current().id(), location);
            }
            default_hook(info);
        }));
    });
}

fn take_panic_location() -> Option<String> {
    panic_locations()
        .lock()
        .ok()
        .and_then(|mut locations| locations.remove(&std::thread::current().id()))
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "pánico sin mensaje".into()
    }
}

// ---------------------------------------------------------------------------
// Corrida
// ---------------------------------------------------------------------------

/// Resumen de un partido que pasó todas las verificaciones.
#[derive(Debug, Clone)]
struct MatchSummary {
    label: String,
    steps: u32,
    score: [u8; 2],
    events: usize,
    half: u8,
}

enum SoakFailure {
    /// Invariante roto o partido que no termina.
    Violation(String),
    /// El motor entró en pánico.
    Panic { message: String, location: String },
}

impl SoakFailure {
    fn describe(&self) -> String {
        match self {
            SoakFailure::Violation(message) => message.clone(),
            SoakFailure::Panic { message, location } => {
                format!("pánico en {location}: {message}")
            }
        }
    }
}

fn run_scenario(world: &World, scenario: &Scenario) -> Result<MatchSummary, SoakFailure> {
    let mut engine = build_engine(world, scenario);
    let mut watch = StateWatch::new(&engine);
    // Dos veces el presupuesto que el motor estima para el partido: si ni así
    // termina, hay un bucle.
    let budget = (engine.simulation_step_budget() as u64)
        .saturating_mul(2)
        .max(1_000);
    let mut steps = 0u32;
    while !engine.finished() {
        if steps as u64 > budget {
            return Err(SoakFailure::Violation(format!(
                "[{}] el partido no terminó en {steps} pasos (mitad {}, {:.0}s de juego)",
                scenario.label, engine.clock.half, engine.clock.elapsed
            )));
        }
        feed_human_input(&mut engine, scenario, steps);
        engine.step(1.0 / 60.0);
        steps += 1;
        watch
            .check(&engine, scenario, steps)
            .map_err(SoakFailure::Violation)?;
    }
    watch
        .check(&engine, scenario, steps)
        .map_err(SoakFailure::Violation)?;
    watch
        .check_finished(&engine, scenario, steps)
        .map_err(SoakFailure::Violation)?;
    Ok(MatchSummary {
        label: scenario.label.clone(),
        steps,
        score: [engine.teams[0].score, engine.teams[1].score],
        events: engine.events().len(),
        half: engine.clock.half,
    })
}

fn run_guarded(world: &World, scenario: &Scenario) -> Result<MatchSummary, SoakFailure> {
    match catch_unwind(AssertUnwindSafe(|| run_scenario(world, scenario))) {
        Ok(result) => result,
        Err(payload) => Err(SoakFailure::Panic {
            message: panic_message(payload.as_ref()),
            location: take_panic_location().unwrap_or_else(|| "desconocida".into()),
        }),
    }
}

/// Corre la muestra y devuelve (resúmenes, fallas). No entra en pánico: el soak
/// completo se reporta entero para ver todos los bugs de una corrida.
fn run_batch(count: usize) -> (Vec<MatchSummary>, Vec<String>) {
    install_panic_capture();
    let world = World::sample();
    let scenarios = scenario_batch(count);
    let mut summaries = Vec::new();
    let mut failures = Vec::new();
    for (index, scenario) in scenarios.iter().enumerate() {
        match run_guarded(&world, scenario) {
            Ok(summary) => {
                if index % 20 == 0 || count <= 12 {
                    println!(
                        "ok  {:>3}/{count} [{:>4} pasos] {}-{} {} ({:?}, mitad {})",
                        index + 1,
                        summary.steps,
                        summary.score[0],
                        summary.score[1],
                        summary.label,
                        summary.events,
                        summary.half
                    );
                }
                summaries.push(summary);
            }
            Err(failure) => {
                let description = failure.describe();
                println!("FALLA {:>3}/{count}: {description}", index + 1);
                failures.push(description);
            }
        }
    }
    (summaries, failures)
}

fn report(summaries: &[MatchSummary], failures: &[String], count: usize) {
    let total_steps: u64 = summaries.iter().map(|s| s.steps as u64).sum();
    let goals: u32 = summaries
        .iter()
        .map(|s| s.score[0] as u32 + s.score[1] as u32)
        .sum();
    println!(
        "\nsoak: {} partidos ({} ok, {} fallas), {} pasos, {} goles",
        count,
        summaries.len(),
        failures.len(),
        total_steps,
        goals
    );
    if !failures.is_empty() {
        println!("fallas:");
        for failure in failures {
            println!("  - {failure}");
        }
        panic!(
            "{} de {} escenarios del soak fallaron",
            failures.len(),
            count
        );
    }
}

/// Muestra corta que corre siempre: el arnés completo pero con pocos partidos.
#[test]
fn soak_smoke() {
    let (summaries, failures) = run_batch(4);
    report(&summaries, &failures, 4);
}

/// Soak largo (ignorado por defecto). Ver el encabezado del archivo.
#[test]
#[ignore]
fn soak_many_matches() {
    let count = std::env::var("RB_SOAK_MATCHES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(200);
    let started = std::time::Instant::now();
    let (summaries, failures) = run_batch(count);
    println!("tiempo: {:.1}s", started.elapsed().as_secs_f32());
    report(&summaries, &failures, count);
}

/// La cancha del formato es la que usa el motor (no una copia).
#[test]
fn soak_pitch_matches_format() {
    let world = World::sample();
    for scenario in &scenario_batch(10) {
        let engine = build_engine(&world, scenario);
        let expected: PitchGeometry = scenario.format.pitch();
        assert_eq!(engine.pitch, expected, "escenario {}", scenario.label);
        assert_eq!(engine.format, scenario.format);
    }
}

/// Diagnóstico de un escenario concreto hasta su primera falla:
/// `RB_PROBE=61,72,83 cargo test -p rb-sim --test soak --offline probe_scenarios -- --ignored --nocapture`
#[test]
#[ignore]
fn probe_scenarios() {
    let indices: Vec<usize> = std::env::var("RB_PROBE")
        .unwrap_or_default()
        .split(',')
        .filter_map(|value| value.trim().parse().ok())
        .collect();
    assert!(!indices.is_empty(), "RB_PROBE vacío: nada que diagnosticar");
    let count = indices.iter().max().map(|max| max + 1).unwrap_or(1);
    let world = World::sample();
    let scenarios = scenario_batch(count);
    for index in indices {
        let scenario = &scenarios[index];
        let mut engine = build_engine(&world, scenario);
        let mut watch = StateWatch::new(&engine);
        let mut history: Vec<(u32, MatchPhase)> = Vec::new();
        let mut failure: Option<String> = None;
        for step in 0..200_000u32 {
            if engine.finished() {
                break;
            }
            feed_human_input(&mut engine, scenario, step);
            engine.step(1.0 / 60.0);
            history.push((step + 1, engine.phase));
            if history.len() > 10 {
                history.remove(0);
            }
            if let Err(error) = watch.check(&engine, scenario, step + 1) {
                failure = Some(error);
                break;
            }
        }
        if failure.is_none() && engine.finished() {
            failure = watch.check_finished(&engine, scenario, 0).err();
        }
        match failure {
            Some(error) => {
                println!("{error}");
                println!("  últimas fases: {history:?}");
                println!(
                    "  último evento: {:?}",
                    engine.events().last().map(|event| &event.kind)
                );
            }
            None => println!("[{}] sin fallas", scenario.label),
        }
    }
}
