//! Equilibrio del penal jugado a mano.
//!
//! Corre una tanda fija de penales con las mismas semillas en los tres caminos
//! del motor y exige rangos plausibles:
//! - IA vs IA (resolución clásica) convierte como un penal real (~75-80%).
//! - El pateador humano no es una trampa: convierte la mayoría de las veces.
//! - El arquero humano que elige un palo ataja una fracción razonable, y
//!   bastante más cuando su estirada coincide con el lado del remate.
//!
//! Con los valores viejos el pateador humano convertía ~0.65 y el arquero
//! humano atajaba ~0.13: este test falla si se vuelve a ese desbalance.

use rb_core::math::Vec2;
use rb_data::{CompetitionRules, World};
use rb_sim::{MatchConfig, MatchEngine, MatchEventKind, MatchPhase, PlayerInput, RestartKind};

const DT: f32 = 1.0 / 60.0;
const PENALTIES: u64 = 100;
const GOAL_CENTER_Y: f32 = 34.0;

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

/// Resultado de una ejecución: (goles, atajadas, errados, retomas, última y
/// del balón antes de resolverse).
fn run_penalty(e: &mut MatchEngine) -> (u32, u32, u32, u32, f32) {
    let start = e.events().len();
    let mut last_y = e.ball.pos.y;
    let mut guard = 0;
    loop {
        e.step(DT);
        if e.penalty_in_play() {
            last_y = e.ball.pos.y;
        }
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
    (goals, saves, misses, retakes, last_y)
}

#[test]
fn penalty_conversion_is_balanced_for_ai_and_humans() {
    let world = World::sample();
    let ids: Vec<_> = world.teams.keys().copied().collect();

    let mut ai_goals = 0u32;
    let mut shooter_goals = 0u32;
    let mut shooter_saves = 0u32;
    let mut keeper_goals = 0u32;
    let mut keeper_saves = 0u32;
    let mut keeper_retakes = 0u32;
    let mut matched_attempts = 0u32;
    let mut matched_saves = 0u32;
    let mut wrong_attempts = 0u32;
    let mut wrong_saves = 0u32;

    for seed in 0..PENALTIES {
        // IA vs IA: resolución clásica sin fase visible.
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

        // Humano pateador: apunta al palo derecho y remata.
        let mut e = engine(&world, &ids, seed);
        e.set_human_team(Some(0));
        e.begin_penalty(0);
        while e.set_piece_kind() != Some(RestartKind::Penalty) {
            e.step(DT);
        }
        e.apply_input(PlayerInput {
            shoot: true,
            shot_power: 0.8,
            move_dir: Vec2::new(1.0, 0.7),
            ..Default::default()
        });
        let (goals, saves, _, _, _) = run_penalty(&mut e);
        shooter_goals += goals;
        shooter_saves += saves;

        // Humano arquero: elige el palo derecho y espera el remate de la IA.
        let mut e = engine(&world, &ids, seed);
        e.set_human_team(Some(1));
        e.begin_penalty(0);
        while e.set_piece_kind() != Some(RestartKind::Penalty) {
            e.step(DT);
        }
        let dive = Vec2::new(0.0, 1.0);
        e.apply_input(PlayerInput::move_towards(dive));
        let (goals, saves, _, retakes, last_y) = run_penalty(&mut e);
        keeper_goals += goals;
        keeper_saves += saves;
        keeper_retakes += retakes;
        if retakes == 0 {
            if (last_y - GOAL_CENTER_Y) * dive.y > 0.0 {
                matched_attempts += 1;
                matched_saves += saves;
            } else {
                wrong_attempts += 1;
                wrong_saves += saves;
            }
        }
    }

    let n = PENALTIES as f32;
    let ai_rate = ai_goals as f32 / n;
    let shooter_rate = shooter_goals as f32 / n;
    let shooter_save_rate = shooter_saves as f32 / n;
    let keeper_save_rate = keeper_saves as f32 / n;
    let keeper_goal_rate = keeper_goals as f32 / n;
    let matched_rate = matched_saves as f32 / matched_attempts.max(1) as f32;
    let wrong_rate = wrong_saves as f32 / wrong_attempts.max(1) as f32;

    eprintln!(
        "PENALES ({PENALTIES}): IA vs IA {ai_rate:.3} · humano pateador goles {shooter_rate:.3}, atajadas {shooter_save_rate:.3} · \
         arquero humano atajadas {keeper_save_rate:.3}, goles {keeper_goal_rate:.3}, retomas {keeper_retakes} · \
         estirada coincide {matched_saves}/{matched_attempts} ({matched_rate:.3}) vs no coincide {wrong_saves}/{wrong_attempts} ({wrong_rate:.3})"
    );

    // IA vs IA: ~0.75-0.80 (el 0.84 original queda fuera).
    assert!(
        (0.70..=0.83).contains(&ai_rate),
        "conversión IA vs IA fuera de rango: {ai_rate:.3}"
    );
    // Humano pateador: ~0.75-0.82 (el 0.65 original queda fuera).
    assert!(
        (0.74..=0.84).contains(&shooter_rate),
        "el pateador humano convierte fuera de rango: {shooter_rate:.3}"
    );
    assert!(
        shooter_save_rate <= 0.18,
        "el arquero IA ataja demasiado al humano: {shooter_save_rate:.3}"
    );
    // Arquero humano: ~0.20-0.30 adivinando el palo (el 0.13 original queda fuera).
    assert!(
        (0.20..=0.34).contains(&keeper_save_rate),
        "el arquero humano ataja fuera de rango: {keeper_save_rate:.3}"
    );
    assert!(
        (0.66..=0.80).contains(&keeper_goal_rate),
        "la IA convierte demasiado contra el arquero humano: {keeper_goal_rate:.3}"
    );
    // Elegir el lado correcto tiene que pesar.
    assert!(
        matched_rate >= wrong_rate + 0.15,
        "elegir bien la estirada no rinde lo suficiente: coincide {matched_rate:.3} vs no coincide {wrong_rate:.3}"
    );
    assert!(
        matched_rate >= 0.25,
        "con la estirada bien elegida debería atajarse una buena parte: {matched_rate:.3}"
    );
}
