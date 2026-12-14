//! Reporte de jugabilidad del motor de partido.
//!
//! Uso: cargo run -p rb-sim --example gameplay_report -- [partidos] [dificultad]
//!
//! Simula N partidos con semillas fijas y resume métricas de jugabilidad:
//! goles por partido y su origen (remate, llevada, en contra, balón suelto),
//! recuperaciones de pelota, duración media de la posesión y tiempo máximo que
//! retiene el arquero. Sirve para comparar antes/después de tocar la IA, la
//! dificultad o el balance.

use rb_data::{CompetitionRules, Difficulty, World};
use rb_sim::{MatchConfig, MatchEngine, MatchEventKind, PlayerRef};

fn difficulty_from_arg(arg: Option<&str>) -> Difficulty {
    match arg.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("beginner") | Some("principiante") => Difficulty::Beginner,
        Some("amateur") => Difficulty::Amateur,
        Some("regular") | Some("normal") => Difficulty::Regular,
        Some("professional") | Some("profesional") => Difficulty::Professional,
        Some("topplayer") | Some("top") => Difficulty::TopPlayer,
        Some("superstar") => Difficulty::Superstar,
        _ => Difficulty::Professional,
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let n: u32 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let difficulty = difficulty_from_arg(args.next().as_deref());

    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    if ids.len() < 2 {
        eprintln!("el mundo de ejemplo necesita al menos 2 equipos");
        std::process::exit(1);
    }

    let dt = 1.0 / 60.0;
    let time_scale = 9.0;
    let game_dt = dt * time_scale;

    let mut total_goals = 0u32;
    let mut goals_carry = 0u32;
    let mut goals_own = 0u32;
    let mut goals_loose = 0u32;
    let mut goals_after_shot = 0u32;
    let mut goal_distance = 0f32;
    let mut goal_keeper_distance = 0f32;
    let mut total_recoveries = 0u32;
    let mut total_owner_spells = 0u32;
    let mut possession_time = 0f32;
    let mut max_gk_hold = 0f32;
    let mut total_gk_holds = 0u32;
    let mut total_gk_hold_time = 0f32;
    let mut total_tackles = 0u32;
    let mut total_saves = 0u32;
    let mut total_shots = 0u32;
    let mut total_lifted_shots = 0u32;
    let mut total_hand_saves = 0u32;
    let mut min_goals = u32::MAX;
    let mut max_goals = 0u32;

    for seed in 0..n as u64 {
        let home = ids[(seed as usize) % ids.len()];
        let away = ids[(seed as usize + 1) % ids.len()];
        let config = MatchConfig {
            home,
            away,
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed,
        };
        let mut engine = MatchEngine::new(&world, config);
        engine.set_difficulty(difficulty);
        engine.set_time_scale(time_scale);

        let mut prev_score = engine.score();
        let mut prev_team: Option<usize> = None;
        let mut recoveries = 0u32;
        let mut owner_spells = 0u32;
        let mut possession_accum = 0f32;
        let mut hold_accum = 0f32;
        let mut match_max_hold = 0f32;
        let mut match_goals = 0u32;
        let mut event_cursor = 0usize;
        let mut steps_since_shot = u32::MAX;

        while !engine.finished() {
            let before_owner: Option<PlayerRef> = engine.ball.owner;
            let before_ball = engine.ball.pos;
            engine.step(dt);
            steps_since_shot = steps_since_shot.saturating_add(1);

            // Eventos nuevos de este paso.
            while event_cursor < engine.events().len() {
                if let MatchEventKind::Shot { .. } = engine.events()[event_cursor].kind {
                    steps_since_shot = 0;
                }
                event_cursor += 1;
            }

            // Posesión: cambios de equipo con la pelota.
            let team = engine.ball.owner.map(|o| o.team);
            if team != prev_team {
                if let (Some(prev), Some(now)) = (prev_team, team) {
                    if prev != now {
                        recoveries += 1;
                    }
                }
                if prev_team.is_some() {
                    owner_spells += 1;
                }
                prev_team = team;
            }
            if engine.ball.owner.is_some() {
                possession_accum += game_dt;
            }

            // Tenencia del arquero (segundos reales de simulación).
            let gk_hold = engine.ball.owner.is_some_and(|o| {
                engine.teams[o.team]
                    .players
                    .get(o.player)
                    .is_some_and(|p| p.is_goalkeeper())
            });
            if gk_hold {
                hold_accum += dt;
                match_max_hold = match_max_hold.max(hold_accum);
            } else if hold_accum > 0.0 {
                total_gk_holds += 1;
                total_gk_hold_time += hold_accum;
                hold_accum = 0.0;
            }

            // Goles: se clasifican según quién tenía la pelota antes del paso.
            let score = engine.score();
            if score != prev_score {
                let home_delta = score.home_goals.saturating_sub(prev_score.home_goals);
                let away_delta = score.away_goals.saturating_sub(prev_score.away_goals);
                let delta = home_delta as u32 + away_delta as u32;
                if delta > 0 {
                    match_goals += delta;
                    let scoring_team = if home_delta > 0 { 0 } else { 1 };
                    match before_owner {
                        Some(owner) if owner.team == scoring_team => goals_carry += delta,
                        Some(_) => goals_own += delta,
                        None => goals_loose += delta,
                    }
                    if steps_since_shot <= 45 {
                        goals_after_shot += delta;
                    }
                    let goal = rb_sim::geometry::goal_center(
                        rb_sim::geometry::attacking_goal(engine.teams[scoring_team].attacking_dir),
                    );
                    goal_distance += before_ball.distance(goal) * delta as f32;
                    if let Some(gk) = engine.teams[1 - scoring_team].goalkeeper_index() {
                        goal_keeper_distance +=
                            engine.teams[1 - scoring_team].players[gk].pos.distance(before_ball)
                                * delta as f32;
                    }
                }
                prev_score = score;
            }
        }
        if hold_accum > 0.0 {
            total_gk_holds += 1;
            total_gk_hold_time += hold_accum;
        }

        total_goals += match_goals;
        total_recoveries += recoveries;
        total_owner_spells += owner_spells.max(1);
        possession_time += possession_accum;
        max_gk_hold = max_gk_hold.max(match_max_hold);
        min_goals = min_goals.min(match_goals);
        max_goals = max_goals.max(match_goals);
        let stats = engine.stats();
        total_tackles += stats.tackles[0] + stats.tackles[1];
        total_saves += stats.saves[0] + stats.saves[1];
        total_shots += stats.shots[0] + stats.shots[1];
        total_lifted_shots += stats.shots_lifted[0] + stats.shots_lifted[1];
        total_hand_saves += stats.keeper_hand_saves[0] + stats.keeper_hand_saves[1];
    }

    let n_f = n.max(1) as f32;
    let share = |value: u32| {
        if total_goals > 0 {
            value as f32 * 100.0 / total_goals as f32
        } else {
            0.0
        }
    };
    println!("Partidos: {} · dificultad: {:?}", n, difficulty);
    println!(
        "Goles/partido: {:.2} (min {}, max {}) · distancia media al arco {:.1} m · arquero a {:.1} m",
        total_goals as f32 / n_f,
        min_goals,
        max_goals,
        goal_distance / total_goals.max(1) as f32,
        goal_keeper_distance / total_goals.max(1) as f32
    );
    println!(
        "  Origen: llevada {:.0}% · remate/rebase {:.0}% · en contra {:.0}% · suelto {:.0}%",
        share(goals_carry),
        share(goals_after_shot),
        share(goals_own),
        share(goals_loose)
    );
    println!(
        "Tiros/partido: {:.1} · atajadas/partido: {:.1} · quites ganados/partido: {:.1}",
        total_shots as f32 / n_f,
        total_saves as f32 / n_f,
        total_tackles as f32 / n_f
    );
    println!(
        "Remates con vuelo (>0.5 m): {:.0}% ({}/{}) · atajadas con las manos/partido: {:.1}",
        if total_shots > 0 {
            total_lifted_shots as f32 * 100.0 / total_shots as f32
        } else {
            0.0
        },
        total_lifted_shots,
        total_shots,
        total_hand_saves as f32 / n_f
    );
    println!(
        "Recuperaciones/partido: {:.1} · posesiones/partido: {:.1} · duración media de posesión: {:.2} s",
        total_recoveries as f32 / n_f,
        total_owner_spells as f32 / n_f,
        if total_owner_spells > 0 {
            possession_time / total_owner_spells as f32
        } else {
            0.0
        }
    );
    println!(
        "Tenencia del arquero: máx {:.2} s · promedio {:.2} s · cantidad/partido: {:.1}",
        max_gk_hold,
        if total_gk_holds > 0 {
            total_gk_hold_time / total_gk_holds as f32
        } else {
            0.0
        },
        total_gk_holds as f32 / n_f
    );
}
