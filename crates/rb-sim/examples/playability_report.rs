//! Reporte de jugabilidad fina: pases, centros, arquero y offside.
//!
//! Uso: cargo run -p rb-sim --offline --example playability_report -- [partidos] [time_scale]
//!
//! Simula N partidos IA vs IA con semillas consecutivas y resume las métricas
//! que miden el feedback del usuario:
//! - pases cortos vs pelotazos (y pases elevados),
//! - centros con atacantes dentro del área,
//! - retención del arquero (segundos y cantidad de tomas),
//! - atajadas retenidas vs despejadas,
//! - offsides cobrados vs posiciones adelantadas al toque,
//! - goles y tiros.
//!
//! Además muestrea el partido paso a paso para medir la posición de la última
//! línea defensiva: cuánto tiempo un delantero rival queda entre la línea y el
//! arquero.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine};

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

    let mut goals = 0u32;
    let mut shots = 0u32;
    let mut saves = 0u32;
    let mut passes = 0u32;
    let mut passes_completed = 0u32;
    let mut intercepted = 0u32;
    let mut pass_short = (0u32, 0u32);
    let mut pass_long = (0u32, 0u32);
    let mut pass_lost = [0u32; 3];
    let mut short = 0u32;
    let mut long = 0u32;
    let mut lofted = 0u32;
    let mut passes_open = 0u32;
    let mut short_open = 0u32;
    let mut long_open = 0u32;
    let mut lofted_open = 0u32;
    let mut crosses = 0u32;
    let mut cross_box = 0u32;
    let mut cross_runners = 0u32;
    let mut hold_time = 0f32;
    let mut hold_max = 0f32;
    let mut holds = 0u32;
    let mut parries = 0u32;
    let mut hand_saves = 0u32;
    let mut offsides = 0u32;
    let mut off_positions = 0u32;
    let mut passes_offside = 0u32;
    let mut possession = [0f32; 2];
    // Muestreo por paso: posición de la última línea defensiva.
    let mut defend_steps = 0u64;
    let mut striker_beyond_steps = 0u64;
    let mut gap_sum = 0f64;
    let mut cross_ready_steps = 0u64;
    let mut cross_ready_box_sum = 0f64;
    let mut third_steps = 0u64;
    let mut third_box_sum = 0f64;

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
        while !engine.finished() {
            engine.step(1.0 / 60.0);
            if let Some(owner) = engine.ball.owner {
                let attacking = owner.team;
                let defending = 1 - attacking;
                let dir = engine.teams[attacking].attacking_dir;
                let mut defender_xs: Vec<f32> = engine.teams[defending]
                    .players
                    .iter()
                    .filter(|p| p.on_pitch && !p.sent_off)
                    .map(|p| p.pos.x)
                    .collect();
                if defender_xs.len() >= 2 {
                    defender_xs.sort_by(|a, b| {
                        if dir > 0.0 {
                            b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal)
                        } else {
                            a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
                        }
                    });
                    let line = defender_xs[1];
                    let mut advanced: Vec<f32> = engine.teams[attacking]
                        .players
                        .iter()
                        .filter(|p| p.on_pitch && !p.sent_off && !p.is_goalkeeper())
                        .map(|p| (p.pos.x - line) * dir)
                        .collect();
                    advanced.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
                    let best = advanced.first().copied().unwrap_or(0.0);
                    defend_steps += 1;
                    gap_sum += best.max(0.0) as f64;
                    if best > 0.2 {
                        striker_beyond_steps += 1;
                    }
                }
                // Preparación del centro: equipo con balón por la banda en el
                // tercio ofensivo y gente en el área.
                let carrier = engine.teams[attacking].players[owner.player].pos;
                let wide = (carrier.y - 34.0).abs() > 16.0;
                let final_third = (carrier.x - 52.5) * dir > 20.0;
                let side = rb_sim::geometry::attacking_goal(dir);
                let in_box = engine.teams[attacking]
                    .players
                    .iter()
                    .filter(|p| {
                        p.on_pitch
                            && !p.sent_off
                            && !p.is_goalkeeper()
                            && rb_sim::geometry::in_penalty_area(p.pos, side)
                    })
                    .count();
                if final_third {
                    third_steps += 1;
                    third_box_sum += in_box as f64;
                }
                if wide && final_third {
                    cross_ready_steps += 1;
                    cross_ready_box_sum += in_box as f64;
                }
            }
        }
        let result = engine.result().unwrap_or_default();
        goals += result.home_goals as u32 + result.away_goals as u32;
        let stats = engine.stats();
        shots += stats.shots[0] + stats.shots[1];
        saves += stats.saves[0] + stats.saves[1];
        passes += stats.passes[0] + stats.passes[1];
        passes_completed += stats.passes_completed[0] + stats.passes_completed[1];
        intercepted += stats.off_ball.interceptions[0] + stats.off_ball.interceptions[1];
        let by_type = engine.pass_completion();
        pass_short.0 += by_type[0].0;
        pass_short.1 += by_type[0].1;
        pass_long.0 += by_type[1].0;
        pass_long.1 += by_type[1].1;
        let failures = engine.pass_failures();
        for (total, count) in pass_lost.iter_mut().zip(failures) {
            *total += count;
        }
        short += stats.passes_short[0] + stats.passes_short[1];
        long += stats.passes_long[0] + stats.passes_long[1];
        lofted += stats.passes_lofted[0] + stats.passes_lofted[1];
        passes_open += stats.passes_open[0] + stats.passes_open[1];
        short_open += stats.passes_short_open[0] + stats.passes_short_open[1];
        long_open += stats.passes_long_open[0] + stats.passes_long_open[1];
        lofted_open += stats.passes_lofted_open[0] + stats.passes_lofted_open[1];
        crosses += stats.crosses[0] + stats.crosses[1];
        cross_box += stats.cross_box_attackers[0] + stats.cross_box_attackers[1];
        cross_runners += stats.cross_box_runners[0] + stats.cross_box_runners[1];
        hold_time += stats.keeper_hold_time[0] + stats.keeper_hold_time[1];
        hold_max = hold_max
            .max(stats.keeper_hold_max[0])
            .max(stats.keeper_hold_max[1]);
        holds += stats.keeper_holds[0] + stats.keeper_holds[1];
        parries += stats.keeper_parries[0] + stats.keeper_parries[1];
        hand_saves += stats.keeper_hand_saves[0] + stats.keeper_hand_saves[1];
        offsides += stats.offsides[0] + stats.offsides[1];
        off_positions += stats.offside_positions_at_kick[0] + stats.offside_positions_at_kick[1];
        passes_offside += stats.passes_to_offside[0] + stats.passes_to_offside[1];
        let p = stats.possession_percent();
        possession[0] += p[0];
        possession[1] += p[1];
    }

    let nf = n.max(1) as f32;
    let percent = |value: u32, total: u32| {
        if total > 0 {
            value as f32 * 100.0 / total as f32
        } else {
            0.0
        }
    };
    println!("Partidos: {n} · time_scale: {time_scale}");
    println!(
        "Goles/partido: {:.2} · tiros/partido: {:.1} · atajadas/partido: {:.1}",
        goals as f32 / nf,
        shots as f32 / nf,
        saves as f32 / nf
    );
    println!(
        "Pases/partido: {:.0} · cortos: {:.0}% · largos: {:.0}% · elevados: {:.0}%",
        passes as f32 / nf,
        percent(short, passes),
        percent(long, passes),
        percent(lofted, passes)
    );
    println!(
        "Pases completados: {:.1}% ({} de {}) · intercepciones rivales/partido: {:.1}",
        if passes == 0 {
            0.0
        } else {
            passes_completed as f32 * 100.0 / passes as f32
        },
        passes_completed,
        passes,
        intercepted as f32 / nf
    );
    let percent_of = |(done, tries): (u32, u32)| {
        if tries == 0 {
            0.0
        } else {
            done as f32 * 100.0 / tries as f32
        }
    };
    println!(
        "  Por tipo: cortos {:.1}% ({} de {}) · largos {:.1}% ({} de {})",
        percent_of(pass_short),
        pass_short.0,
        pass_short.1,
        percent_of(pass_long),
        pass_long.0,
        pass_long.1
    );
    println!(
        "  Pases perdidos: interceptados {} · fuera {} · vencidos/cortados {}",
        pass_lost[0], pass_lost[1], pass_lost[2]
    );
    println!(
        "  Juego abierto con el pie: {:.0}/partido · cortos {:.0}% · largos {:.0}% · elevados {:.0}%",
        passes_open as f32 / nf,
        percent(short_open, passes_open),
        percent(long_open, passes_open),
        percent(lofted_open, passes_open)
    );
    println!(
        "Centros/partido: {:.1} · atacantes en el área al centro: {:.2} · máx. en vuelo: {:.2}",
        crosses as f32 / nf,
        if crosses > 0 {
            cross_box as f32 / crosses as f32
        } else {
            0.0
        },
        if crosses > 0 {
            cross_runners as f32 / crosses as f32
        } else {
            0.0
        }
    );
    println!(
        "Arquero: tomas/partido {:.1} · retención media {:.2} s · máxima {:.2} s · retenidas {:.1} vs despejadas {:.1}",
        holds as f32 / nf,
        if holds > 0 { hold_time / holds as f32 } else { 0.0 },
        hold_max,
        hand_saves as f32 / nf,
        parries as f32 / nf
    );
    println!(
        "Offsides/partido: {:.2} · pases a un adelantado/partido: {:.1} · toques con compañero adelantado/partido: {:.1}",
        offsides as f32 / nf,
        passes_offside as f32 / nf,
        off_positions as f32 / nf
    );
    println!(
        "Posesión: {:.1}% / {:.1}%",
        possession[0] / nf,
        possession[1] / nf
    );
    println!(
        "Línea defensiva: delantero rival adelantado {:.1}% de los pasos con balón · brecha media {:.2} m",
        if defend_steps > 0 {
            striker_beyond_steps as f64 * 100.0 / defend_steps as f64
        } else {
            0.0
        },
        if defend_steps > 0 {
            gap_sum / defend_steps as f64
        } else {
            0.0
        }
    );
    println!(
        "Preparación del centro: {:.2} atacantes en el área (media en banda ofensiva)",
        if cross_ready_steps > 0 {
            cross_ready_box_sum / cross_ready_steps as f64
        } else {
            0.0
        }
    );
    println!(
        "Ataque al área: {:.2} atacantes en el área con balón en el tercio ofensivo ({} pasos)",
        if third_steps > 0 {
            third_box_sum / third_steps as f64
        } else {
            0.0
        },
        third_steps
    );
    // Avisos de umbral: el reporte sigue imprimiendo las mismas métricas, pero
    // marca si la jugabilidad fina se quedó corta en algún objetivo.
    let box_attackers_per_cross = if crosses > 0 {
        cross_box as f32 / crosses as f32
    } else {
        0.0
    };
    let cross_preparation = if cross_ready_steps > 0 {
        (cross_ready_box_sum / cross_ready_steps as f64) as f32
    } else {
        0.0
    };
    let box_attack = if third_steps > 0 {
        (third_box_sum / third_steps as f64) as f32
    } else {
        0.0
    };
    let goals_per_match = goals as f32 / nf;
    let mut warnings: Vec<String> = Vec::new();
    if crosses == 0 {
        warnings.push("no se ejecutó ningún centro".into());
    } else if box_attackers_per_cross < 0.5 {
        warnings.push(format!(
            "atacantes en el área al centro {box_attackers_per_cross:.2} < 0.5 (ideal >= 1.0)"
        ));
    }
    if cross_preparation < 0.5 {
        warnings.push(format!(
            "Preparación del centro {cross_preparation:.2} < 0.5 (media en banda ofensiva)"
        ));
    }
    if box_attack < 1.0 {
        warnings.push(format!(
            "Ataque al área {box_attack:.2} < 1.0 (media con balón en el tercio ofensivo)"
        ));
    }
    if !(1.5..=5.0).contains(&goals_per_match) {
        warnings.push(format!(
            "Goles/partido {goals_per_match:.2} fuera del rango 1.5..5.0"
        ));
    }
    for warning in &warnings {
        println!("AVISO: {warning}");
    }
}
