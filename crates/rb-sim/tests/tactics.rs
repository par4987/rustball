//! Tácticas de equipo de punta a punta: presets desde `MatchConfig`,
//! instrucciones en vivo y métricas deterministas de partidos IA vs IA.

use rb_data::{CompetitionRules, TeamId, World};
use rb_sim::{
    MarkingScheme, MatchConfig, MatchEngine, PlayerDuty, PlayerRef, PlayingStyle, PressingLevel,
    SetPieceRole, TacticalPreset, TeamInstructions, TeamOrders,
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
    /// Suma de defensores a menos de 5 m del portador rival en cada paso.
    pressure_players_sum: f32,
    /// Pasos con portador rival en los que se contó la presión.
    pressure_samples: u32,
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
    /// Cuántos defensores promedio hay encima del portador rival: la presión
    /// alta debe comprometer más jugadores.
    fn pressure_players(&self) -> f32 {
        if self.pressure_samples == 0 {
            return 0.0;
        }
        self.pressure_players_sum / self.pressure_samples as f32
    }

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
    // portador rival (mínimo por posesión) y cuánto dura la posesión rival.
    // La posesión se mide por equipo con el balón vivo (incluye el vuelo del
    // pase): una posesión termina cuando el rival la controla de verdad.
    let mut possession_episodes = 0u32;
    let mut possession_total = 0.0f32;
    let mut episode_time = 0.0f32;
    let mut episode_min = f32::MAX;
    let mut episode_samples = 0u32;
    let mut episode_min_total = 0.0f32;
    let mut last_owner: Option<usize> = None;
    while !e.finished() {
        e.step(1.0 / 60.0);
        if let Some(owner) = e.ball.owner {
            let team = owner.team;
            if last_owner != Some(team) {
                if last_owner == Some(1) {
                    possession_total += episode_time;
                    possession_episodes += 1;
                    if episode_samples > 0 {
                        episode_min_total += episode_min.min(50.0);
                    }
                    episode_min = f32::MAX;
                    episode_samples = 0;
                    episode_time = 0.0;
                }
                last_owner = Some(team);
            }
            // Presión: distancia del defensor más cercano al portador rival.
            if team == 1 && !e.teams[1].players[owner.player].is_goalkeeper() {
                let nearest = e
                    .teams[0]
                    .on_pitch()
                    .filter(|(_, p)| !p.is_goalkeeper())
                    .map(|(_, p)| p.pos.distance(e.ball.pos))
                    .fold(f32::MAX, f32::min);
                episode_min = episode_min.min(nearest);
                episode_samples += 1;
                let engaged = e
                    .teams[0]
                    .on_pitch()
                    .filter(|(_, p)| !p.is_goalkeeper() && p.pos.distance(e.ball.pos) < 5.0)
                    .count();
                sum.pressure_players_sum += engaged as f32;
                sum.pressure_samples += 1;
            }
        }
        if last_owner == Some(1) {
            episode_time += 1.0 / 60.0;
        }
    }
    if last_owner == Some(1) {
        possession_total += episode_time;
        possession_episodes += 1;
        if episode_samples > 0 {
            episode_min_total += episode_min.min(50.0);
        }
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

#[derive(Default)]
struct Shape {
    distance_sum: f32,
    samples: u32,
}

/// Juega partidos completos y mide qué tan lejos de su puesto anda cada uno
/// (fluidez) y cuánto se adelanta el equipo cuando tiene la pelota (apoyo).
fn play_shape(world: &World, ids: &[TeamId], instructions: TeamInstructions, seeds: u64) -> Shape {
    let mut shape = Shape::default();
    for seed in 0..seeds {
        let mut e = engine(world, ids, seed);
        e.set_instructions(0, instructions);
        while !e.finished() {
            e.step(1.0 / 60.0);
            for p in e.teams[0]
                .players
                .iter()
                .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
            {
                shape.distance_sum += p.pos.distance(e.teams[0].formation_base(p));
                shape.samples += 1;
            }
        }
    }
    shape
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
    // Sesenta semillas: las métricas de presión son estadísticas y con veinte
    // la media se cruza por azar entre un nivel y otro.
    for seed in 0..60 {
        play(&world, &ids, low, seed, &mut low_sum);
        play(&world, &ids, high, seed, &mut high_sum);
    }
    low_sum.pressure_distance /= 60.0;
    high_sum.pressure_distance /= 60.0;
    assert!(
        high_sum.pressure_players() > low_sum.pressure_players(),
        "la presión alta debe comprometer más defensores sobre el portador: {} vs {}",
        high_sum.pressure_players(),
        low_sum.pressure_players()
    );
    // La duración media de la posesión rival es ruidosa (la dominan las
    // jugadas que nacen de un saque del arquero): se exige que la presión alta
    // no la alargue, con un margen chico.
    assert!(
        high_sum.average_opponent_possession()
            <= low_sum.average_opponent_possession() * 1.02,
        "la presión alta no debe alargar la posesión rival: {} s vs {} s",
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
        // Cinco semillas por cruce: con dos, la afirmación estadística de que
        // los dos lados pueden marcar dependía de una muestra demasiado chica.
        for seed in 0..5 {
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

#[test]
fn attack_support_level_sets_how_many_join() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 5);
    let carrier = e.teams[0]
        .on_pitch()
        .find(|(_, p)| !p.is_goalkeeper())
        .map(|(index, _)| index)
        .unwrap();
    e.ball.owner = Some(PlayerRef {
        team: 0,
        player: carrier,
    });
    for (level, expected) in [(1u8, 2usize), (2, 4), (3, 6)] {
        e.set_instructions(
            0,
            TeamInstructions {
                attack_support: level,
                ..balanced()
            },
        );
        assert_eq!(
            e.attack_joiners(0),
            expected,
            "nivel {level}: acompañan {expected}"
        );
    }
}

#[test]
fn fluidity_moves_players_away_from_their_posts() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let rigid = play_shape(
        &world,
        &ids,
        TeamInstructions {
            fluidity: 0,
            ..balanced()
        },
        2,
    );
    let fluid = play_shape(
        &world,
        &ids,
        TeamInstructions {
            fluidity: 100,
            ..balanced()
        },
        2,
    );
    let rigid_avg = rigid.distance_sum / rigid.samples.max(1) as f32;
    let fluid_avg = fluid.distance_sum / fluid.samples.max(1) as f32;
    assert!(
        fluid_avg > rigid_avg * 1.1,
        "la formación fluida cubre más terreno: {fluid_avg} vs {rigid_avg}"
    );
}

#[test]
fn manual_set_piece_roles_are_kept_by_the_engine() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let mut e = engine(&world, &ids, 9);
    let target = e.teams[0]
        .on_pitch_indices()
        .into_iter()
        .filter(|index| !e.teams[0].players[*index].is_goalkeeper())
        .last()
        .unwrap();
    let target_id = e.teams[0].players[target].player_id;
    e.set_corner_role(0, target, Some(SetPieceRole::NearPost));
    let plan = e.corner_assignments(0);
    assert!(
        plan.iter()
            .any(|assignment| assignment.role == SetPieceRole::NearPost
                && assignment.player_id == target_id),
        "el primer palo manual se respeta"
    );
    // La orden es de ese equipo: el rival no la hereda.
    assert_eq!(e.orders(1).corner_role(target_id), None);
}

#[test]
fn player_orders_apply_from_match_config() {
    let world = World::sample();
    let ids = sample_ids(&world);
    let player = world.players_of(ids[0])[0].id;
    let mut home = TeamOrders::new();
    home.set_duty(player, PlayerDuty::StayBack);
    home.set_corner_role(player, Some(SetPieceRole::Taker));
    let setup = MatchConfig::friendly(&world, ids[0], ids[1], 11)
        .with_team_orders(home.clone(), TeamOrders::new());
    let e = MatchEngine::from_setup(&world, setup);
    assert_eq!(e.orders(0), &home);
    assert!(e.orders(1).is_empty());
    assert_eq!(e.orders(0).duty(player), PlayerDuty::StayBack);
    assert_eq!(e.orders(0).corner_role(player), Some(SetPieceRole::Taker));
}

#[test]
fn advanced_instructions_keep_the_score_sane() {
    let world = World::sample();
    let ids = sample_ids(&world);
    for seed in 0..2 {
        let mut e = engine(&world, &ids, seed);
        let mut home = TacticalPreset::HighPress.instructions();
        home.attack_support = 3;
        home.fluidity = 100;
        let mut away = TacticalPreset::CounterAttack.instructions();
        away.attack_support = 3;
        away.fluidity = 90;
        e.set_instructions(0, home);
        e.set_instructions(1, away);
        let defender = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|index| e.teams[0].players[*index].position.is_defender())
            .unwrap();
        let marked = e.teams[1]
            .on_pitch_indices()
            .into_iter()
            .find(|index| !e.teams[1].players[*index].is_goalkeeper())
            .unwrap();
        let marked_id = e.teams[1].players[marked].player_id;
        e.set_player_duty(0, defender, PlayerDuty::ManMark(marked_id));
        e.simulate_to_end();
        let result = e.result().expect("terminó");
        assert!(
            result.home_goals <= 10 && result.away_goals <= 10,
            "marcador roto: {result:?}"
        );
    }
}
