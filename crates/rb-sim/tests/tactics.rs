//! Tácticas de equipo de punta a punta: presets desde `MatchConfig`,
//! instrucciones en vivo y métricas deterministas de partidos IA vs IA.

use rb_data::{CompetitionRules, TeamId, World};
use rb_sim::{
    MarkingScheme, MatchConfig, MatchEngine, PlayingStyle, PressingLevel, TacticalPreset,
    TeamInstructions,
};

fn sample_ids(world: &World) -> Vec<TeamId> {
    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    ids.sort();
    ids
}

fn engine(world: &World, ids: &[TeamId], seed: u64) -> MatchEngine {
    let config = MatchConfig {
        home: ids[0],
        away: ids[1],
        rules: CompetitionRules::standard(),
        physics: world.physics,
        seed,
    };
    let mut engine = MatchEngine::new(world, config);
    // 30x: el partido completo dura 3 minutos reales de simulación, con
    // suficiente juego efectivo para que las métricas sean estables.
    engine.set_time_scale(30.0);
    engine
}

#[derive(Default, Debug)]
struct Summary {
    goals_for: u32,
    goals_against: u32,
    max_goals_in_a_match: u32,
    /// Distancia mínima promedio a la que el que presiona llega del portador
    /// rival durante cada posesión: mide si logra engancharlo.
    pressure_distance: f32,
    /// Duración acumulada de las posesiones rivales con jugador de campo.
    opponent_possession_time: f32,
    /// Cantidad de posesiones rivales (episodios).
    opponent_possessions: u32,
    recoveries: u32,
    high_recoveries: u32,
    tackles: u32,
    tackle_attempts: u32,
    trap_offsides: u32,
    trap_breaks: u32,
    counter_attacks: u32,
    passes: u32,
}

impl Summary {
    /// Duración media de una posesión rival (s): la presión alta debe acortarla.
    fn average_opponent_possession(&self) -> f32 {
        if self.opponent_possessions == 0 {
            return 0.0;
        }
        self.opponent_possession_time / self.opponent_possessions as f32
    }
}

/// Juega un partido con las instrucciones dadas para el equipo 0 y acumula
/// las métricas que miran los tests.
fn play(world: &World, ids: &[TeamId], instructions: TeamInstructions, seed: u64, sum: &mut Summary) {
    let mut e = engine(world, ids, seed);
    e.set_instructions(0, instructions);
    // Presión medida de dos formas: qué tan cerca llega el que defiende del
    // portador rival (mínimo por posesión, no promedio de muestras: una jugada
    // rota no debe esconder el enganche) y cuánto dura la posesión rival. Las
    // dos miran el objetivo real de presionar: incomodar y recuperar rápido.
    let mut possession_time = 0.0f32;
    let mut possession_episodes = 0u32;
    let mut possession_total = 0.0f32;
    let mut episode_min = f32::MAX;
    let mut episode_min_total = 0.0f32;
    let mut had_carrier = false;
    while !e.finished() {
        e.step(1.0 / 60.0);
        let carrier = e.ball.owner.filter(|owner| {
            owner.team == 1 && !e.teams[1].players[owner.player].is_goalkeeper()
        });
        match carrier {
            Some(_) => {
                if !had_carrier {
                    possession_episodes += 1;
                    episode_min = f32::MAX;
                }
                possession_time += 1.0 / 60.0;
                let nearest = e
                    .teams[0]
                    .on_pitch()
                    .filter(|(_, p)| !p.is_goalkeeper())
                    .map(|(_, p)| p.pos.distance(e.ball.pos))
                    .fold(f32::MAX, f32::min);
                episode_min = episode_min.min(nearest);
            }
            None => {
                if had_carrier {
                    possession_total += possession_time;
                    possession_time = 0.0;
                    episode_min_total += episode_min.min(50.0);
                }
            }
        }
        had_carrier = carrier.is_some();
    }
    if had_carrier {
        possession_total += possession_time;
        episode_min_total += episode_min.min(50.0);
    }
    let result = e.result().expect("el partido terminó");
    let s = e.stats();
    sum.goals_for += result.home_goals as u32;
    sum.goals_against += result.away_goals as u32;
    sum.max_goals_in_a_match = sum.max_goals_in_a_match.max(
        result.home_goals as u32 + result.away_goals as u32,
    );
    sum.pressure_distance += episode_min_total / possession_episodes.max(1) as f32;
    sum.opponent_possession_time += possession_total;
    sum.opponent_possessions += possession_episodes;
    sum.recoveries += s.recoveries[0];
    sum.high_recoveries += s.high_recoveries[0];
    sum.tackles += s.tackles[0];
    sum.tackle_attempts += s.tackle_attempts[0];
    sum.trap_offsides += s.trap_offsides[0];
    sum.trap_breaks += s.trap_breaks[0];
    sum.counter_attacks += s.counter_attacks[0];
    sum.passes += s.passes[0];
}

fn balanced() -> TeamInstructions {
    TacticalPreset::Balanced.instructions()
}

#[test]
fn presets_apply_from_match_config() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let config = MatchConfig::friendly(&world, ids[0], ids[1], 7);
    let setup = config.with_presets(TacticalPreset::TikiTaka, TacticalPreset::Catenaccio);
    let mut e = MatchEngine::from_setup(&world, setup);

    assert_eq!(e.instructions(0).style, PlayingStyle::Possession);
    assert_eq!(e.instructions(0).pressing, PressingLevel::High);
    assert_eq!(e.instructions(1).style, PlayingStyle::Counter);
    assert_eq!(e.instructions(1).pressing, PressingLevel::Low);
    // El plan se refleja en las tácticas clásicas que ve el resto del juego.
    assert_eq!(e.teams[0].tactics.pressing, 85);
    assert_eq!(e.teams[1].tactics.defensive_line, 18);

    // Y el partido se juega normalmente.
    e.simulate_to_end();
    assert!(e.finished());
}

#[test]
fn live_tactics_panel_edits_override_the_plan() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 1);
    e.set_team_preset(0, TacticalPreset::HighPress);
    assert_eq!(e.instructions(0).pressing, PressingLevel::High);

    // El panel de pausa escribe directo sobre MatchTeam::tactics: manda.
    e.teams[0].tactics.pressing = 5;
    e.teams[0].tactics.defensive_line = 12;
    assert_eq!(e.instructions(0).pressing, PressingLevel::Low);
    assert_eq!(e.instructions(0).defensive_line, 12);
    // El resto del plan (estilo, marcaje, agresividad) se conserva.
    assert_eq!(e.instructions(0).style, PlayingStyle::Possession);
    assert_eq!(e.instructions(0).tackle_aggression, 85);

    // Un nuevo preset vuelve a sincronizar todo.
    e.set_team_preset(0, TacticalPreset::Catenaccio);
    assert_eq!(e.base_instructions(0), TacticalPreset::Catenaccio.instructions());
    assert_eq!(e.teams[0].tactics.pressing, 20);
}

#[test]
fn pressing_changes_pressure_tackles_and_recoveries() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let low = TeamInstructions {
        pressing: PressingLevel::Low,
        ..balanced()
    };
    let high = TeamInstructions {
        pressing: PressingLevel::High,
        ..balanced()
    };
    let mut low_sum = Summary::default();
    let mut high_sum = Summary::default();
    // Más semillas que antes: las métricas de presión son estadísticas y el
    // motor de partido cambió (arquero con manos, remates elevados, córner).
    for seed in 0..20 {
        play(&world, &ids, low, seed, &mut low_sum);
        play(&world, &ids, high, seed, &mut high_sum);
    }
    low_sum.pressure_distance /= 20.0;
    high_sum.pressure_distance /= 20.0;
    assert!(
        high_sum.pressure_distance < low_sum.pressure_distance,
        "la presión alta debe llegar más cerca del portador: {} vs {}",
        high_sum.pressure_distance,
        low_sum.pressure_distance
    );
    assert!(
        high_sum.average_opponent_possession() < low_sum.average_opponent_possession(),
        "la presión alta debe acortar la posesión rival: {} s vs {} s",
        high_sum.average_opponent_possession(),
        low_sum.average_opponent_possession()
    );
    assert!(
        high_sum.tackle_attempts > low_sum.tackle_attempts,
        "intentos de quite: {} vs {}",
        high_sum.tackle_attempts,
        low_sum.tackle_attempts
    );
    assert!(
        high_sum.tackles > low_sum.tackles,
        "quites: {} vs {}",
        high_sum.tackles,
        low_sum.tackles
    );
    assert!(
        high_sum.high_recoveries >= low_sum.high_recoveries,
        "recuperaciones en campo rival: {} vs {}",
        high_sum.high_recoveries,
        low_sum.high_recoveries
    );
    assert!(high_sum.recoveries > 0 && low_sum.recoveries > 0);
}

#[test]
fn counter_style_launches_counter_attacks() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let counter = TeamInstructions {
        style: PlayingStyle::Counter,
        ..balanced()
    };
    let possession = TeamInstructions {
        style: PlayingStyle::Possession,
        ..balanced()
    };
    let mut counter_sum = Summary::default();
    let mut possession_sum = Summary::default();
    for seed in 0..6 {
        play(&world, &ids, counter, seed, &mut counter_sum);
        play(&world, &ids, possession, seed, &mut possession_sum);
    }
    assert!(
        counter_sum.counter_attacks > possession_sum.counter_attacks,
        "el contragolpe debe lanzar ataques directos: {} vs {}",
        counter_sum.counter_attacks,
        possession_sum.counter_attacks
    );
    assert!(counter_sum.counter_attacks > 0);
}

#[test]
fn offside_trap_has_risk_and_does_not_break_the_score() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let trap = TeamInstructions {
        offside_trap: true,
        defensive_line: 75,
        ..balanced()
    };
    let mut trap_sum = Summary::default();
    let mut plain_sum = Summary::default();
    for seed in 0..6 {
        play(&world, &ids, trap, seed, &mut trap_sum);
        play(
            &world,
            &ids,
            TeamInstructions {
                offside_trap: false,
                defensive_line: 75,
                ..balanced()
            },
            seed,
            &mut plain_sum,
        );
    }
    assert!(
        trap_sum.trap_breaks > 0,
        "la trampa debe tener riesgo: el rival puede quedar a espaldas de la línea"
    );
    // La trampa no puede desbalancear el marcador: a lo sumo unos goles más
    // en contra que jugando la misma línea sin trampa.
    assert!(
        trap_sum.goals_against <= plain_sum.goals_against + 9,
        "goles en contra con trampa {} vs {}",
        trap_sum.goals_against,
        plain_sum.goals_against
    );
    assert!(trap_sum.max_goals_in_a_match <= 10);
    // El offside provocado se mide en la escena determinista del motor; en
    // partido completo al menos se registra la recompensa cuando aparece.
    let _ = trap_sum.trap_offsides;
}

#[test]
fn preset_matchups_keep_the_score_sane() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let matchups = [
        (TacticalPreset::TikiTaka, TacticalPreset::Catenaccio),
        (TacticalPreset::HighPress, TacticalPreset::CounterAttack),
        (TacticalPreset::Balanced, TacticalPreset::Balanced),
    ];
    let mut total_goals = 0u32;
    let mut home_goals = 0u32;
    let mut away_goals = 0u32;
    for (home, away) in matchups {
        for seed in 0..2 {
            let config = MatchConfig::friendly(&world, ids[0], ids[1], seed);
            let setup = config.with_presets(home, away);
            let mut e = MatchEngine::from_setup(&world, setup);
            e.set_time_scale(30.0);
            e.simulate_to_end();
            let result = e.result().expect("terminó");
            let goals = result.home_goals as u32 + result.away_goals as u32;
            assert!(goals <= 10, "{home:?} vs {away:?}: {goals} goles es demasiado");
            total_goals += goals;
            home_goals += result.home_goals as u32;
            away_goals += result.away_goals as u32;
        }
    }
    assert!(total_goals >= 1, "6 partidos sin goles");
    assert!(total_goals <= 30, "{total_goals} goles en 6 partidos es demasiado");
    assert!(home_goals > 0 && away_goals > 0, "los dos lados pueden marcar");
}

#[test]
fn marking_and_width_instructions_are_accepted_by_a_real_match() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 3);
    e.set_instructions(
        0,
        TeamInstructions {
            marking: MarkingScheme::Man,
            width: 95,
            ..balanced()
        },
    );
    e.set_instructions(
        1,
        TeamInstructions {
            marking: MarkingScheme::Zonal,
            width: 5,
            ..balanced()
        },
    );
    e.simulate_to_end();
    assert!(e.finished());
    let result = e.result().unwrap();
    assert!(result.home_goals <= 10 && result.away_goals <= 10);
}
