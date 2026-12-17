//! Métricas de reglas del motor de partido.
//!
//! Uso: cargo run -p rb-sim --example rules_metrics -- [partidos] [semilla_inicial]
//!
//! Simula N partidos IA vs IA con semillas consecutivas y resume goles,
//! offsides, manos, penales, tarjetas y jugadas anuladas para comparar antes y
//! después de tocar las reglas.

use rb_data::{CompetitionRules, World};
use rb_sim::{CardKind, CardReason, MatchConfig, MatchEngine, MatchEventKind};

/// Suma una tarjeta del registro del partido al desglose por motivo.
fn tally_card(
    yellow: &mut [u32; 7],
    red: &mut [u32; 7],
    card: CardKind,
    reason: CardReason,
) {
    let index = match reason {
        CardReason::SeriousFoulPlay => 0,
        CardReason::Dogso => 1,
        CardReason::SecondYellow => 2,
        CardReason::Dissent => 3,
        CardReason::Handball => 4,
        CardReason::Spa => 5,
        CardReason::Foul => 6,
    };
    match card {
        CardKind::Yellow => yellow[index] += 1,
        CardKind::Red => red[index] += 1,
    }
}

const REASON_NAMES: [&str; 7] = [
    "juego brusco grave",
    "DOGSO",
    "doble amarilla",
    "disidencia",
    "mano",
    "ataque prometedor",
    "falta/persistencia",
];

fn main() {
    let mut args = std::env::args().skip(1);
    let n: u32 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let first_seed: u64 = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);

    let world = World::sample();
    let ids: Vec<_> = world.teams.keys().copied().collect();
    if ids.len() < 2 {
        eprintln!("el mundo de ejemplo necesita al menos 2 equipos");
        std::process::exit(1);
    }

    let mut goals = 0u32;
    let mut offsides = 0u32;
    let mut handballs = 0u32;
    let mut penalties = 0u32;
    let mut yellows = 0u32;
    let mut reds = 0u32;
    let mut disallowed = 0u32;
    let mut throw_ins = 0u32;
    let mut backpass_feet = 0u32;
    let mut backpass_offences = 0u32;
    let mut card_stops = 0u32;
    let mut dead_ball = 0.0f32;
    // Desglose por motivo: amarillas y rojas por separado.
    let mut yellow_by_reason = [0u32; 7];
    let mut red_by_reason = [0u32; 7];
    // Faltas y persistencia: cuánto de cada falta termina en tarjeta.
    let mut fouls = 0u32;
    let mut light_fouls = 0u32;
    let mut persistence_yellows = 0u32;

    for k in 0..n {
        let seed = first_seed + k as u64;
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
        engine.set_time_scale(9.0);
        engine.simulate_to_end();
        let result = engine.result().unwrap_or_default();
        goals += result.home_goals as u32 + result.away_goals as u32;
        let stats = engine.stats();
        offsides += stats.offsides[0] + stats.offsides[1];
        yellows += stats.yellow_cards[0] + stats.yellow_cards[1];
        reds += stats.red_cards[0] + stats.red_cards[1];
        throw_ins += stats.throw_ins[0] + stats.throw_ins[1];
        backpass_feet += stats.keeper_backpass_feet[0] + stats.keeper_backpass_feet[1];
        backpass_offences +=
            stats.keeper_backpass_offences[0] + stats.keeper_backpass_offences[1];
        card_stops += stats.card_stoppages[0] + stats.card_stoppages[1];
        dead_ball += stats.dead_ball_time;
        fouls += stats.fouls[0] + stats.fouls[1];
        light_fouls += stats.light_fouls[0] + stats.light_fouls[1];
        persistence_yellows += stats.persistence_yellows[0] + stats.persistence_yellows[1];
        for card in engine.card_log() {
            tally_card(
                &mut yellow_by_reason,
                &mut red_by_reason,
                card.card,
                card.reason,
            );
        }
        for event in engine.events() {
            match event.kind {
                MatchEventKind::Handball { .. } => handballs += 1,
                MatchEventKind::PenaltyAwarded { .. } => penalties += 1,
                MatchEventKind::GoalDisallowed { .. } => disallowed += 1,
                _ => {}
            }
        }
    }

    let nf = n.max(1) as f32;
    println!("Partidos: {n}");
    println!("Goles/partido: {:.2}", goals as f32 / nf);
    println!("Offsides/partido: {:.2}", offsides as f32 / nf);
    println!("Manos/partido: {:.2}", handballs as f32 / nf);
    println!("Penales/partido: {:.2}", penalties as f32 / nf);
    println!("Amarillas/partido: {:.2}", yellows as f32 / nf);
    println!("Rojas/partido: {:.2}", reds as f32 / nf);
    println!("Faltas/partido: {:.2}", fouls as f32 / nf);
    println!("Faltas leves (sin tarjeta inmediata)/partido: {:.2}", light_fouls as f32 / nf);
    println!("Amarillas por persistencia/partido: {:.2}", persistence_yellows as f32 / nf);
    println!(
        "Amarillas por falta: {:.2}",
        if fouls == 0 { 0.0 } else { yellows as f32 / fouls as f32 }
    );
    println!("--- Desglose de tarjetas (amarillas / rojas) ---");
    for (index, name) in REASON_NAMES.iter().enumerate() {
        println!(
            "{name}: {:.2} / {:.2}",
            yellow_by_reason[index] as f32 / nf,
            red_by_reason[index] as f32 / nf
        );
    }
    println!("Goles anulados/partido: {:.2}", disallowed as f32 / nf);
    println!("Laterales a mano/partido: {:.2}", throw_ins as f32 / nf);
    println!("Cesiones jugadas al pie/partido: {:.2}", backpass_feet as f32 / nf);
    println!("Cesiones sancionadas/partido: {:.2}", backpass_offences as f32 / nf);
    println!("Tarjetas que detuvieron/partido: {:.2}", card_stops as f32 / nf);
    println!("Juego detenido (s reales)/partido: {:.1}", dead_ball / nf);
}
