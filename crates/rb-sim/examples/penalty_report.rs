//! Reporte de conversión de penales.
//!
//! Uso: cargo run -p rb-sim --example penalty_report -- [cantidad]
//!
//! Compara tres caminos del motor:
//! - IA vs IA: resolución probabilística clásica (sin fase visible).
//! - Humano pateador: la IA ejecuta al vencer la ventana de decisión.
//! - Humano arquero: la IA patea y el humano elige la estirada.
//!
//! Sirve para chequear que el penal visible no quede desbalanceado.

use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine, MatchEventKind, MatchPhase, RestartKind};

const DT: f32 = 1.0 / 60.0;

fn engine(world: &World, ids: &[rb_data::TeamId], seed: u64) -> MatchEngine {
    let config = MatchConfig {
        home: ids[(seed as usize) % ids.len()],
        away: ids[(seed as usize + 1) % ids.len()],
        rules: CompetitionRules::standard(),
        physics: world.physics,
        seed,
    };
    let mut engine = MatchEngine::new(world, config);
    engine.set_time_scale(30.0);
    engine
}

/// Corre el penal hasta que se resuelve del todo. Devuelve (goles, errados,
/// retomas, atajadas) contados de los eventos de la jugada.
fn run_penalty(e: &mut MatchEngine) -> (u32, u32, u32, u32) {
    let start = e.events().len();
    let mut guard = 0;
    loop {
        e.step(DT);
        guard += 1;
        let pending = e.penalty_in_play();
        let waiting = matches!(
            e.phase,
            MatchPhase::Penalty { .. } | MatchPhase::SetPiece { .. }
        );
        if !pending && !waiting {
            break;
        }
        if guard > 20_000 {
            break;
        }
    }
    let (mut goals, mut misses, mut retakes, mut saves) = (0, 0, 0, 0);
    for event in &e.events()[start..] {
        match event.kind {
            MatchEventKind::PenaltyGoal { .. } => goals += 1,
            MatchEventKind::PenaltyMiss { .. } => misses += 1,
            MatchEventKind::PenaltyRetake { .. } => retakes += 1,
            MatchEventKind::Save { .. } => saves += 1,
            _ => {}
        }
    }
    (goals, misses, retakes, saves)
}

fn main() {
    let n: u32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(40);
    let world = World::sample();
    let ids: Vec<_> = world.teams.keys().copied().collect();

    let mut ai_goals = 0u32;
    let mut ai_awarded = 0u32;
    let mut shooter_goals = 0u32;
    let mut shooter_misses = 0u32;
    let mut shooter_retakes = 0u32;
    let mut shooter_saves = 0u32;
    let mut keeper_goals = 0u32;
    let mut keeper_misses = 0u32;
    let mut keeper_retakes = 0u32;
    let mut keeper_saves = 0u32;

    for seed in 0..n as u64 {
        // IA vs IA: penal clásico, sin humano.
        let mut e = engine(&world, &ids, seed);
        e.begin_penalty(0);
        let mut guard = 0;
        loop {
            e.step(DT);
            guard += 1;
            if !e.penalty_in_play() && !matches!(e.phase, MatchPhase::Penalty { .. }) {
                break;
            }
            if guard > 20_000 {
                break;
            }
        }
        for event in e.events() {
            if let MatchEventKind::PenaltyGoal { .. } = event.kind {
                ai_goals += 1;
            }
        }
        ai_awarded += 1;

        // Humano pateador: apunta al palo derecho y remata.
        let mut e = engine(&world, &ids, seed);
        e.set_human_team(Some(0));
        e.begin_penalty(0);
        while e.set_piece_kind() != Some(RestartKind::Penalty) {
            e.step(DT);
        }
        e.apply_input(rb_sim::PlayerInput {
            shoot: true,
            shot_power: 0.8,
            move_dir: rb_core::math::Vec2::new(1.0, 0.7),
            ..Default::default()
        });
        let (g, m, r, s) = run_penalty(&mut e);
        shooter_goals += g;
        shooter_misses += m;
        shooter_retakes += r;
        shooter_saves += s;

        // Humano arquero: elige el palo y espera el remate de la IA.
        let mut e = engine(&world, &ids, seed);
        e.set_human_team(Some(1));
        e.begin_penalty(0);
        while e.set_piece_kind() != Some(RestartKind::Penalty) {
            e.step(DT);
        }
        e.apply_input(rb_sim::PlayerInput::move_towards(rb_core::math::Vec2::new(
            0.0, 1.0,
        )));
        let (g, m, r, s) = run_penalty(&mut e);
        keeper_goals += g;
        keeper_misses += m;
        keeper_retakes += r;
        keeper_saves += s;
    }

    let n = n.max(1) as f32;
    println!("Penales: {} por camino", n as u32);
    println!(
        "IA vs IA (clásico): {}/{} convertidos ({:.0}%)",
        ai_goals,
        ai_awarded,
        if ai_awarded > 0 {
            ai_goals as f32 * 100.0 / ai_awarded as f32
        } else {
            0.0
        }
    );
    println!(
        "Humano pateador: goles {:.2}/penal · atajadas {:.2} · retomas {:.2}",
        shooter_goals as f32 / n,
        shooter_saves as f32 / n,
        shooter_retakes as f32 / n
    );
    println!(
        "Humano arquero: goles {:.2}/penal · atajadas {:.2} · errados {:.2} · retomas {:.2}",
        keeper_goals as f32 / n,
        keeper_saves as f32 / n,
        keeper_misses as f32 / n,
        keeper_retakes as f32 / n
    );
    let _ = (shooter_misses, keeper_goals, keeper_misses);
}
