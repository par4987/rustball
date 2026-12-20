//! Radiografía de los goles del motor: de dónde sale cada gol.
//!
//! Uso: cargo run -p rb-sim --example goal_sources --offline -- [partidos]
//!
//! Clasifica cada gol por lo que pasó en los pasos previos: ¿fue un remate
//! directo, un rebote de atajada, una jugada de córner, una llevada? Y mide la
//! distancia del balón y del arquero al arco justo antes del gol. Sirve para
//! elegir qué tocar cuando la conversión está alta.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine, MatchEventKind};

fn main() {
    let n: u32 = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(10);

    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    if ids.len() < 2 {
        eprintln!("el mundo de ejemplo necesita al menos 2 equipos");
        std::process::exit(1);
    }

    let mut total = 0u32;
    let mut direct = 0u32; // remate y gol sin atajada en el medio
    let mut rebound = 0u32; // atajada o despeje y gol del rebote
    let mut after_corner = 0u32; // jugada de córner (toque del reinicio)
    let mut carry = 0u32; // llevada sin remate previo
    let mut penalty = 0u32;
    let mut own_goal = 0u32;
    let mut dist_goal_sum = 0f32;
    let mut dist_keeper_sum = 0f32;
    let mut speed_sum = 0f32;
    let mut steps_shot_sum = 0u64;
    let mut steps_save_sum = 0u64;

    for seed in 0..n as u64 {
        let config = MatchConfig {
            home: ids[(seed as usize) % ids.len()],
            away: ids[(seed as usize + 1) % ids.len()],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed,
        };
        let mut e = MatchEngine::new(&world, config);
        e.set_time_scale(9.0);
        let mut steps_since_shot = u32::MAX;
        let mut steps_since_save = u32::MAX;
        let mut steps_since_corner = u32::MAX;
        let mut penalty_pending = false;
        let mut cursor = 0usize;
        while !e.finished() {
            let before = e.score();
            let before_ball = e.ball.pos;
            let before_speed = e.ball.speed();
            let before_owner = e.ball.owner;
            e.step(1.0 / 60.0);
            steps_since_shot = steps_since_shot.saturating_add(1);
            steps_since_save = steps_since_save.saturating_add(1);
            steps_since_corner = steps_since_corner.saturating_add(1);
            while cursor < e.events().len() {
                match e.events()[cursor].kind {
                    MatchEventKind::Shot { .. } => steps_since_shot = 0,
                    MatchEventKind::Save { .. } => steps_since_save = 0,
                    MatchEventKind::Corner { .. } => steps_since_corner = 0,
                    MatchEventKind::PenaltyGoal { .. } => penalty_pending = true,
                    _ => {}
                }
                cursor += 1;
            }
            let after = e.score();
            if after.home_goals + after.away_goals > before.home_goals + before.away_goals {
                total += 1;
                let scoring = if after.home_goals > before.home_goals { 0 } else { 1 };
                let goal = rb_sim::geometry::goal_center(rb_sim::geometry::attacking_goal(
                    e.teams[scoring].attacking_dir,
                ));
                dist_goal_sum += before_ball.distance(goal);
                speed_sum += before_speed;
                if let Some(gk) = e.teams[1 - scoring].goalkeeper_index() {
                    dist_keeper_sum += e.teams[1 - scoring].players[gk].pos.distance(before_ball);
                }
                steps_shot_sum += steps_since_shot.min(1000) as u64;
                steps_save_sum += steps_since_save.min(1000) as u64;
                if steps_since_shot <= 45 {
                    if steps_since_save <= steps_since_shot {
                        rebound += 1;
                    } else if steps_since_corner <= steps_since_shot {
                        after_corner += 1;
                    } else {
                        direct += 1;
                    }
                } else if steps_since_corner <= 90 {
                    after_corner += 1;
                } else if before_owner.is_some() {
                    carry += 1;
                } else {
                    carry += 1;
                }
                if e.stats().own_goals[0] + e.stats().own_goals[1] > own_goal {
                    own_goal += 1;
                }
                if penalty_pending {
                    penalty += 1;
                    penalty_pending = false;
                }
            }
        }
    }

    let nf = total.max(1) as f32;
    println!("Partidos: {n} · goles: {total} ({:.2}/partido)", total as f32 / n as f32);
    println!(
        "Origen: remate directo {direct} · rebote de atajada {rebound} · córner {after_corner} · \
         otro/llevada {carry} · penal {penalty} · en contra {own_goal}"
    );
    println!(
        "Antes del gol: distancia media al arco {:.2} m · arquero a {:.2} m · velocidad {:.1} m/s · \
         pasos desde el remate {:.0} · desde la atajada {:.0}",
        dist_goal_sum / nf,
        dist_keeper_sum / nf,
        speed_sum / nf,
        steps_shot_sum as f32 / nf,
        steps_save_sum as f32 / nf
    );
}
