//! Mide el balance del motor: goles, tiros, posesión y eventos promedio.
//!
//! Uso: cargo run -p rb-sim --example match_stats -- [cantidad]

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine};

fn main() {
    let n: u32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(30);
    let time_scale: f32 = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(9.0);
    let world = World::sample();
    let ids: Vec<_> = world.teams.keys().copied().collect();

    let mut total_goals = 0u32;
    let mut home_goals = 0u32;
    let mut away_goals = 0u32;
    let mut shots = 0u32;
    let mut corners = 0u32;
    let mut fouls = 0u32;
    let mut cards = 0u32;
    let mut subs = 0u32;
    let mut possession = [0f32; 2];
    let mut penalties = 0u32;
    let mut penalty_goals = 0u32;
    let mut own_goals = 0u32;
    let mut goal_events = 0u32;
    let mut duels = 0u32;
    let mut duels_won = 0u32;
    let mut duels_lost = 0u32;
    let mut keeper_challenges = 0u32;
    let mut central_advance = [0f32; 2];

    for seed in 0..n {
        let home = ids[(seed as usize) % ids.len()];
        let away = ids[(seed as usize + 1) % ids.len()];
        let config = MatchConfig {
            home,
            away,
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed: seed as u64,
        };
        let mut engine = MatchEngine::new(&world, config);
        engine.set_time_scale(time_scale);
        engine.simulate_to_end();
        let r = engine.result().expect("el partido debería terminar");
        total_goals += r.home_goals as u32 + r.away_goals as u32;
        home_goals += r.home_goals as u32;
        away_goals += r.away_goals as u32;
        let s = engine.stats();
        shots += s.shots[0] + s.shots[1];
        corners += s.corners[0] + s.corners[1];
        fouls += s.fouls[0] + s.fouls[1];
        cards += s.yellow_cards[0] + s.yellow_cards[1] + s.red_cards[0] + s.red_cards[1];
        subs += engine.teams[0].subs_used as u32 + engine.teams[1].subs_used as u32;
        let p = s.possession_percent();
        possession[0] += p[0];
        possession[1] += p[1];
        if r.home_penalties.is_some() {
            penalties += 1;
        }
        penalties += s.penalties_awarded[0] + s.penalties_awarded[1];
        own_goals += s.own_goals[0] + s.own_goals[1];
        duels += s.duels[0] + s.duels[1];
        duels_won += s.duels_won[0] + s.duels_won[1];
        duels_lost += s.duels_lost[0] + s.duels_lost[1];
        keeper_challenges += s.keeper_challenges[0] + s.keeper_challenges[1];
        central_advance[0] += s.central_advance[0];
        central_advance[1] += s.central_advance[1];
        for ev in engine.events() {
            match &ev.kind {
                rb_sim::MatchEventKind::Goal { .. } => goal_events += 1,
                rb_sim::MatchEventKind::PenaltyGoal { .. } => penalty_goals += 1,
                _ => {}
            }
        }
    }

    let n = n as f32;
    println!("Partidos: {}", n as u32);
    println!("Goles/partido: {:.2} (local {:.2}, visitante {:.2})", total_goals as f32 / n, home_goals as f32 / n, away_goals as f32 / n);
    println!("Tiros/partido: {:.1}", shots as f32 / n);
    println!("Córners/partido: {:.1}", corners as f32 / n);
    println!("Faltas/partido: {:.1}", fouls as f32 / n);
    println!("Tarjetas/partido: {:.2}", cards as f32 / n);
    println!("Cambios/partido: {:.2}", subs as f32 / n);
    println!("Posesión: {:.1}% / {:.1}%", possession[0] / n, possession[1] / n);
    println!("Definiciones por penales: {}", penalties);
    println!(
        "Duelos 1v1/partido: {:.1} (ganados {:.1}, perdidos {:.1}, {:.0}% ganados) · cargas al arquero: {:.1}",
        duels as f32 / n,
        duels_won as f32 / n,
        duels_lost as f32 / n,
        if duels == 0 {
            0.0
        } else {
            duels_won as f32 / duels as f32 * 100.0
        },
        keeper_challenges as f32 / n
    );
    println!(
        "Avance por el centro/partido: {:.1} m + {:.1} m",
        central_advance[0] / n,
        central_advance[1] / n
    );
    println!(
        "Penales en juego: {:.2}/partido · goles de penal: {:.2} · goles en juego: {:.2} · en propia puerta: {:.2}",
        penalties as f32 / n,
        penalty_goals as f32 / n,
        goal_events as f32 / n,
        own_goals as f32 / n
    );
}
