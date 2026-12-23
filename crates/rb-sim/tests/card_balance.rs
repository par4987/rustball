//! Rango esperado de tarjetas en partidos completos IA vs IA.
//!
//! Juega una tanda fija de partidos con el mismo ritmo y las mismas semillas
//! que `balance_report` y `rules_metrics` (velocidad 9x) y exige que la tasa de
//! expulsiones se mantenga en un rango de fútbol real.
//!
//! Regresión que cubre: con los umbrales viejos de fuerza excesiva (6.0 m/s
//! desde atrás y 7.5 m/s en cualquier barrida) el motor repartía ~0.74 rojas
//! por partido (más de una expulsión cada dos partidos). El tope es 0.30.

use rb_data::{CompetitionRules, World};
use rb_sim::{CardKind, CardReason, MatchConfig, MatchEngine};

/// Mismos partidos que el comienzo de `balance_report` (semillas 0..MATCHES).
///
/// Con 16 partidos una sola expulsión mueve la tasa 0.06 y el rango se rompía
/// por azar de la muestra (la tasa real medida en 120 partidos es ~0.20). 32
/// partidos conservan el test rápido y miden con la mitad de ruido.
const MATCHES: u64 = 32;

#[test]
fn red_cards_per_match_stay_in_a_realistic_range() {
    let world = World::sample();
    let ids: Vec<_> = world.teams.keys().copied().collect();
    let mut reds = 0u32;
    let mut yellows = 0u32;
    let mut fouls = 0u32;
    let mut serious_foul_play = 0u32;
    let mut dogso = 0u32;
    let mut second_yellow = 0u32;
    for seed in 0..MATCHES {
        let config = MatchConfig {
            home: ids[(seed as usize) % ids.len()],
            away: ids[(seed as usize + 1) % ids.len()],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed,
        };
        let mut engine = MatchEngine::new(&world, config);
        engine.set_time_scale(9.0);
        engine.simulate_to_end();
        let stats = engine.stats();
        reds += stats.red_cards[0] + stats.red_cards[1];
        yellows += stats.yellow_cards[0] + stats.yellow_cards[1];
        fouls += stats.fouls[0] + stats.fouls[1];
        for card in engine.card_log() {
            if card.card != CardKind::Red {
                continue;
            }
            match card.reason {
                CardReason::SeriousFoulPlay => serious_foul_play += 1,
                CardReason::Dogso => dogso += 1,
                CardReason::SecondYellow => second_yellow += 1,
                _ => {}
            }
        }
    }
    let per_match = reds as f32 / MATCHES as f32;
    let yellows_per_match = yellows as f32 / MATCHES as f32;
    eprintln!(
        "TARJETAS ({MATCHES} partidos): rojas {reds} ({per_match:.2}/partido) · \
         juego brusco grave {serious_foul_play} · DOGSO {dogso} · doble amarilla {second_yellow} · \
         amarillas {yellows} ({yellows_per_match:.2}/partido) · faltas {fouls}"
    );
    assert!(
        per_match < 0.30,
        "demasiadas rojas: {reds} en {MATCHES} partidos ({per_match:.2}/partido) · \
         juego brusco grave {serious_foul_play}, DOGSO {dogso}, doble amarilla {second_yellow}"
    );
    // Las amarillas normales siguen existiendo: el ajuste no apaga el juego
    // disciplinario.
    assert!(
        yellows >= MATCHES as u32,
        "casi sin amarillas: {yellows} en {MATCHES} partidos"
    );
    assert!(
        yellows_per_match <= 6.0,
        "demasiadas amarillas: {yellows} en {MATCHES} partidos"
    );
    assert!(fouls > 0, "sin faltas no hay partido");
}
