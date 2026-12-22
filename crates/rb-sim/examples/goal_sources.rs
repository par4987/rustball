//! Radiografía de los goles del motor: de dónde sale cada gol.
//!
//! Uso: cargo run -p rb-sim --example goal_sources --offline -- [partidos]
//!
//! Clasifica cada gol por lo que pasó en los pasos previos: remate directo,
//! rebote de atajada, jugada de córner, llevada o penal, y mide la distancia
//! y la velocidad del remate (no la del balón al cruzar la línea, que siempre
//! es de unos 2 m). Sirve para elegir qué tocar cuando la conversión está alta.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine, MatchEventKind};

/// Ventana (en pasos de 1/60 s) desde la última atajada para considerar que
/// el gol es su rebote. Cubre el rebote inmediato y el que se remata de nuevo.
const REBOUND_STEPS: u32 = 180;
/// Ventana desde el último córner: un córner puede terminar en cabezazo,
/// en segundo remate o en un despeje que vuelve a entrar.
const CORNER_STEPS: u32 = 360;
/// Ventana desde el último remate para considerarlo remate directo.
const SHOT_STEPS: u32 = 45;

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
    let mut direct = 0u32; // remate y gol sin atajada ni córner previos
    let mut rebound = 0u32; // atajada y gol del rebote
    let mut after_corner = 0u32; // jugada de córner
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
        // Datos del último remate: equipo, distancia al arco, distancia del
        // arquero y velocidad del balón en ese momento.
        let mut shot_by: Option<usize> = None;
        let mut shot_distance = 0f32;
        let mut shot_keeper_distance = 0f32;
        let mut shot_speed = 0f32;
        let mut cursor = 0usize;
        while !e.finished() {
            let before = e.score();
            let before_ball = e.ball.pos;
            e.step(1.0 / 60.0);
            steps_since_shot = steps_since_shot.saturating_add(1);
            steps_since_save = steps_since_save.saturating_add(1);
            steps_since_corner = steps_since_corner.saturating_add(1);
            let mut goal_was_own = false;
            let mut goal_was_penalty = false;
            while cursor < e.events().len() {
                match &e.events()[cursor].kind {
                    MatchEventKind::Shot { team, .. } => {
                        steps_since_shot = 0;
                        if let Some(index) = e.team_index(*team) {
                            let goal = rb_sim::geometry::goal_center(
                                rb_sim::geometry::attacking_goal(e.teams[index].attacking_dir),
                            );
                            shot_by = Some(index);
                            shot_distance = e.ball.pos.distance(goal);
                            shot_speed = e.ball.speed();
                            shot_keeper_distance = e.teams[1 - index]
                                .goalkeeper_index()
                                .map(|gk| e.teams[1 - index].players[gk].pos.distance(e.ball.pos))
                                .unwrap_or(0.0);
                        }
                    }
                    MatchEventKind::Save { .. } => steps_since_save = 0,
                    MatchEventKind::Corner { .. } => steps_since_corner = 0,
                    MatchEventKind::Goal { own_goal, .. } => goal_was_own = *own_goal,
                    MatchEventKind::PenaltyGoal { .. } => goal_was_penalty = true,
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
                // La distancia del remate es la del momento del disparo del
                // equipo que convirtió. Si el gol llegó de otra forma (llevada,
                // penal, en contra), se usa la posición previa del balón.
                let same_shot = shot_by == Some(scoring) && steps_since_shot <= 120;
                if same_shot {
                    dist_goal_sum += shot_distance;
                    dist_keeper_sum += shot_keeper_distance;
                    speed_sum += shot_speed;
                } else {
                    dist_goal_sum += before_ball.distance(goal);
                    speed_sum += e.ball.speed();
                    if let Some(gk) = e.teams[1 - scoring].goalkeeper_index() {
                        dist_keeper_sum +=
                            e.teams[1 - scoring].players[gk].pos.distance(before_ball);
                    }
                }
                steps_shot_sum += steps_since_shot.min(1000) as u64;
                steps_save_sum += steps_since_save.min(1000) as u64;
                // Categorías excluyentes, en orden de prioridad: un gol tras una
                // atajada es rebote aunque el rebote se haya rematado de nuevo;
                // uno tras un córner es jugada de córner aunque termine en
                // cabezazo. Antes se comparaba `steps_since_save` con
                // `steps_since_shot`, y como el segundo remate reiniciaba el
                // contador del remate, todos los rebotes caían como directos.
                if goal_was_own {
                    own_goal += 1;
                } else if goal_was_penalty {
                    penalty += 1;
                } else if steps_since_save <= REBOUND_STEPS {
                    rebound += 1;
                } else if steps_since_corner <= CORNER_STEPS {
                    after_corner += 1;
                } else if steps_since_shot <= SHOT_STEPS {
                    direct += 1;
                } else {
                    carry += 1;
                }
            }
        }
    }

    let nf = total.max(1) as f32;
    println!("Partidos: {n} · goles: {total} ({:.2}/partido)", total as f32 / n as f32);
    println!(
        "Origen: remate directo {direct} · rebote de atajada {rebound} · córner {after_corner} · \
         penal {penalty} · en contra {own_goal} · otro/llevada {carry}"
    );
    println!(
        "Remate: distancia media al arco {:.2} m · arquero a {:.2} m · velocidad {:.1} m/s · \
         pasos desde el remate {:.0} · desde la atajada {:.0}",
        dist_goal_sum / nf,
        dist_keeper_sum / nf,
        speed_sum / nf,
        steps_shot_sum as f32 / nf,
        steps_save_sum as f32 / nf
    );
}
