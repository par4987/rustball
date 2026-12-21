//! Reporte de realismo del motor: recepción de pases, arqueros y apoyo.
//!
//! Uso: cargo run -p rb-sim --offline --example realism_report -- [partidos] [time_scale]
//!
//! Simula N partidos IA vs IA con semillas consecutivas y mide, sólo con la API
//! pública del motor:
//! - recepciones: cuántas llegan con el receptor yendo al encuentro del balón
//!   (distancia al balón reduciéndose antes del control) y a qué velocidad,
//! - arqueros: estiradas (posen de dive), salidas fuera del arco, tiempo en el
//!   área, tomas y despejes,
//! - apoyo: distancia al portador del compañero más cercano y cuántos
//!   compañeros acompañan cerca / se escapan adelante,
//! - goles, remates, atajadas y posesión.
//!
//! El reporte corre igual antes y después de los cambios del motor: sirve para
//! comparar métricas, no para fijar valores.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine};

/// Ventana (pasos) que se mira antes de una recepción para decidir si el
/// receptor iba hacia el balón.
const APPROACH_STEPS: usize = 12;

fn main() {
    let mut args = std::env::args().skip(1);
    let n: u32 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let time_scale: f32 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(9.0);

    let world = World::sample();
    let mut ids: Vec<_> = world.teams.keys().copied().collect();
    ids.sort();
    if ids.len() < 2 {
        eprintln!("el mundo de ejemplo necesita al menos 2 equipos");
        std::process::exit(1);
    }

    let mut receptions = 0u64;
    let mut receptions_meeting = 0u64;
    let mut receptions_moving = 0u64;
    let mut receiver_speed_sum = 0f64;
    let mut reception_distance_sum = 0f64;

    let mut keeper_out_steps = 0u64;
    let mut keeper_box_steps = 0u64;
    let mut keeper_steps = 0u64;
    let mut keeper_depth_sum = 0f64;
    let mut keeper_depth_max = 0f32;

    let mut support_nearest_sum = 0f64;
    let mut support_close_sum = 0f64;
    let mut support_ahead_sum = 0f64;
    let mut support_clear_sum = 0f64;
    let mut support_clear_steps = 0u64;
    let mut support_samples = 0u64;
    let mut offside_steps = 0u64;
    let mut offside_count = 0u64;
    let mut offside_breaking = 0u64;
    let mut offside_attackers = 0u64;
    let mut offside_excess = 0f64;
    let mut offside_clear = 0u64;

    let mut goals = 0u32;
    let mut shots = 0u32;
    let mut shots_on_target = 0u32;
    let mut saves = 0u32;
    let mut keeper_dives = 0u32;
    let mut keeper_claims = 0u32;
    let mut keeper_parries = 0u32;
    let mut keeper_hand_saves = 0u32;
    let mut possession = [0f32; 2];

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
        engine.set_time_scale(time_scale);

        // Historial de distancia al balón por jugador (para ver si se acercó).
        let mut history: Vec<Vec<Vec<f32>>> = vec![Vec::new(), Vec::new()];
        for (t, entries) in history.iter_mut().enumerate() {
            *entries = vec![Vec::new(); engine.teams[t].players.len()];
        }
        let mut previous_owner = engine.ball.owner;
        let mut previous_dive = [[false; 64]; 2];
        while !engine.finished() {
            engine.step(1.0 / 60.0);
            let ball = engine.ball.pos;
            for (t, entries) in history.iter_mut().enumerate() {
                for (entry, p) in entries.iter_mut().zip(engine.teams[t].players.iter()) {
                    entry.push(p.pos.distance(ball));
                    if entry.len() > APPROACH_STEPS + 1 {
                        entry.remove(0);
                    }
                }
            }
            // Recepción: el balón pasa de suelto (o de otro) a este jugador.
            if let Some(owner) = engine.ball.owner {
                let new_owner = previous_owner.map(|o| (o.team, o.player)) != Some((owner.team, owner.player));
                if new_owner {
                    let p = &engine.teams[owner.team].players[owner.player];
                    // Los arqueros que toman la pelota con las manos no son
                    // recepciones de pase: se miden aparte.
                    if !p.is_goalkeeper() {
                        receptions += 1;
                        receiver_speed_sum += p.vel.length() as f64;
                        reception_distance_sum += p.pos.distance(ball) as f64;
                        if p.vel.length() > 1.5 {
                            receptions_moving += 1;
                        }
                        let entry = &history[owner.team][owner.player];
                        if let (Some(first), Some(last)) = (entry.first(), entry.last()) {
                            if last + 0.25 < *first {
                                receptions_meeting += 1;
                            }
                        }
                    }
                }
            }
            previous_owner = engine.ball.owner;

            // Arqueros: profundidad respecto de su arco y estiradas. En el
            // entretiempo se cambian los lados y la medida no tiene sentido.
            let measuring = !matches!(
                engine.phase,
                rb_sim::MatchPhase::HalfTime | rb_sim::MatchPhase::ExtraTimeBreak
            );
            for (t, dive_row) in previous_dive.iter_mut().enumerate() {
                if !measuring {
                    break;
                }
                let side = rb_sim::geometry::defending_goal(engine.teams[t].attacking_dir);
                let goal = rb_sim::geometry::goal_center(side);
                if let Some(gk) = engine.teams[t].goalkeeper_index() {
                    let p = &engine.teams[t].players[gk];
                    let depth = p.pos.distance(goal);
                    keeper_steps += 1;
                    keeper_depth_sum += depth as f64;
                    keeper_depth_max = keeper_depth_max.max(depth);
                    if depth > 6.0 {
                        keeper_out_steps += 1;
                    }
                    if rb_sim::geometry::in_penalty_area(p.pos, side) {
                        keeper_box_steps += 1;
                    }
                    let diving = p.dive_timer > 0.0;
                    if diving && !dive_row[gk.min(63)] {
                        keeper_dives += 1;
                    }
                    dive_row[gk.min(63)] = diving;
                }
            }

            // Apoyo: compañeros del portador.
            if let Some(owner) = engine.ball.owner {
                let carrier = engine.teams[owner.team].players[owner.player].pos;
                let dir = engine.teams[owner.team].attacking_dir;
                let mut nearest = f32::MAX;
                let mut close = 0u32;
                let mut ahead = 0u32;
                let mut clear_options = 0u32;
                for (i, mate) in engine.teams[owner.team].players.iter().enumerate() {
                    if i == owner.player || !mate.on_pitch || mate.sent_off || mate.is_goalkeeper() {
                        continue;
                    }
                    let d = mate.pos.distance(carrier);
                    nearest = nearest.min(d);
                    if d < 14.0 {
                        close += 1;
                    }
                    if (mate.pos.x - carrier.x) * dir > 8.0 {
                        ahead += 1;
                    }
                    // Opción de pase útil: cerca, en línea limpia y con espacio.
                    if d < 25.0 {
                        let lane = engine.teams[1 - owner.team].players.iter().all(|rival| {
                            !rival.on_pitch
                                || rival.sent_off
                                || rb_sim::geometry::point_segment_distance(
                                    rival.pos,
                                    carrier,
                                    mate.pos,
                                ) >= 1.4
                        });
                        let open = engine.teams[1 - owner.team]
                            .players
                            .iter()
                            .filter(|rival| rival.on_pitch && !rival.sent_off)
                            .map(|rival| rival.pos.distance(mate.pos))
                            .fold(f32::MAX, f32::min)
                            > 3.0;
                        if lane && open {
                            clear_options += 1;
                        }
                    }
                }
                if nearest.is_finite() {
                    support_nearest_sum += nearest as f64;
                    support_close_sum += close as f64;
                    support_ahead_sum += ahead as f64;
                    support_clear_sum += clear_options as f64;
                    if clear_options > 0 {
                        support_clear_steps += 1;
                    }
                    support_samples += 1;
                }
            }

            // Diagnóstico de offside: cuántos jugadores quedan adelantados y
            // por qué (arranque, delantero o apoyo).
            let attacking_team = engine
                .ball
                .owner
                .map(|owner| owner.team)
                .or_else(|| engine.ball.last_touch.map(|touch| touch.team));
            for team in 0..2 {
                // El offside sólo se juzga al equipo que juega el balón.
                if Some(team) != attacking_team {
                    continue;
                }
                let dir = engine.teams[team].attacking_dir;
                let mut xs: Vec<f32> = engine.teams[1 - team]
                    .players
                    .iter()
                    .filter(|p| p.on_pitch && !p.sent_off)
                    .map(|p| p.pos.x)
                    .collect();
                if xs.len() < 2 {
                    continue;
                }
                xs.sort_by(|a, b| {
                    let ord = a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal);
                    if dir > 0.0 { ord.reverse() } else { ord }
                });
                let second_last = xs[1];
                let line = if dir > 0.0 {
                    second_last.max(engine.ball.pos.x).max(rb_sim::geometry::CENTER.x)
                } else {
                    second_last.min(engine.ball.pos.x).min(rb_sim::geometry::CENTER.x)
                };
                let mut off = 0u32;
                for (i, p) in engine.teams[team].players.iter().enumerate() {
                    if !p.on_pitch || p.sent_off || p.is_goalkeeper() {
                        continue;
                    }
                    if engine.ball.owner.map(|o| o.team == team && o.player == i).unwrap_or(false) {
                        continue;
                    }
                    if (p.pos.x - rb_sim::geometry::CENTER.x) * dir > 0.0
                        && (p.pos.x - line) * dir > 0.2
                    {
                        let excess = (p.pos.x - line) * dir;
                        off += 1;
                        offside_excess += excess as f64;
                        if excess > 1.5 {
                            offside_clear += 1;
                        }
                        if p.break_timer > 0.0 {
                            offside_breaking += 1;
                        }
                        if p.role == rb_sim::ai::AiRole::Attacker {
                            offside_attackers += 1;
                        }
                    }
                }
                if off > 0 {
                    offside_steps += 1;
                    offside_count += off as u64;
                }
            }
        }
        let result = engine.result().unwrap_or_default();
        goals += result.home_goals as u32 + result.away_goals as u32;
        let stats = engine.stats();
        shots += stats.shots[0] + stats.shots[1];
        shots_on_target += stats.shots_on_target[0] + stats.shots_on_target[1];
        saves += stats.saves[0] + stats.saves[1];
        keeper_dives += stats.keeper_dives[0] + stats.keeper_dives[1];
        keeper_claims += stats.keeper_claims[0] + stats.keeper_claims[1];
        keeper_parries += stats.keeper_parries[0] + stats.keeper_parries[1];
        keeper_hand_saves += stats.keeper_hand_saves[0] + stats.keeper_hand_saves[1];
        let p = stats.possession_percent();
        possession[0] += p[0];
        possession[1] += p[1];
    }

    let nf = n.max(1) as f32;
    let percent = |value: u64, total: u64| {
        if total > 0 {
            value as f32 * 100.0 / total as f32
        } else {
            0.0
        }
    };
    println!("Partidos: {n} · time_scale: {time_scale}");
    println!(
        "Recepciones/partido: {:.0} · yendo al balón: {:.0}% · en movimiento: {:.0}% · vel. media {:.2} m/s · dist. media al control {:.2} m",
        receptions as f32 / nf,
        percent(receptions_meeting, receptions),
        percent(receptions_moving, receptions),
        receiver_speed_sum / receptions.max(1) as f64,
        reception_distance_sum / receptions.max(1) as f64
    );
    println!(
        "Arquero: estiradas/partido {:.1} · profundidad media {:.2} m (máx {:.1}) · fuera de 6 m {:.0}% · en el área {:.0}%",
        keeper_dives as f32 / nf,
        keeper_depth_sum / keeper_steps.max(1) as f64,
        keeper_depth_max,
        percent(keeper_out_steps, keeper_steps),
        percent(keeper_box_steps, keeper_steps)
    );
    println!(
        "Apoyo: compañero más cercano {:.2} m · compañeros a <14 m {:.2} · adelantados >8 m {:.2} · opciones de pase claras {:.2} ({:.0}% de los pasos con alguna)",
        support_nearest_sum / support_samples.max(1) as f64,
        support_close_sum / support_samples.max(1) as f64,
        support_ahead_sum / support_samples.max(1) as f64,
        support_clear_sum / support_samples.max(1) as f64,
        percent(support_clear_steps, support_samples)
    );
    println!(
        "Posiciones adelantadas: {:.2} por paso con alguno · exceso medio {:.2} m · >1.5 m {:.0}% · {:.2}% en arranque · {:.2}% delanteros",
        if offside_steps > 0 {
            offside_count as f64 / offside_steps as f64
        } else {
            0.0
        },
        if offside_count > 0 {
            offside_excess / offside_count as f64
        } else {
            0.0
        },
        if offside_count > 0 {
            offside_clear as f64 * 100.0 / offside_count as f64
        } else {
            0.0
        },
        if offside_count > 0 {
            offside_breaking as f64 * 100.0 / offside_count as f64
        } else {
            0.0
        },
        if offside_count > 0 {
            offside_attackers as f64 * 100.0 / offside_count as f64
        } else {
            0.0
        }
    );
    println!(
        "Goles/partido: {:.2} · tiros/partido: {:.1} (al arco {:.1}) · atajadas/partido: {:.1} · posesión {:.1}% / {:.1}%",
        goals as f32 / nf,
        shots as f32 / nf,
        shots_on_target as f32 / nf,
        saves as f32 / nf,
        possession[0] / nf,
        possession[1] / nf
    );
    println!(
        "Manos del arquero: estiradas {:.1} · salidas a centros {:.1} · atrapadas {:.1} · despejes {:.1} (por partido)",
        keeper_dives as f32 / nf,
        keeper_claims as f32 / nf,
        keeper_hand_saves as f32 / nf,
        keeper_parries as f32 / nf
    );
}
