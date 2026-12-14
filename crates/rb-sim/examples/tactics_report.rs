//! Reporte de métricas tácticas: compara instrucciones y presets con partidos
//! IA vs IA deterministas (misma semilla, rival siempre equilibrado).
//!
//! ```text
//! cargo run -p rb-sim --offline --example tactics_report
//! ```

use rb_data::{CompetitionRules, TeamId, World};
use rb_sim::{
    MarkingScheme, MatchConfig, MatchEngine, PlayingStyle, PressingLevel, TacticalPreset,
    TeamInstructions,
};

/// Corre `seeds` partidos con el equipo 0 usando `instructions` y el visitante
/// equilibrado, y devuelve el promedio de cada métrica.
fn measure(world: &World, ids: &[TeamId], instructions: TeamInstructions, seeds: u64) -> Row {
    let mut row = Row::default();
    for seed in 0..seeds {
        let config = MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed,
        };
        let mut e = MatchEngine::new(world, config);
        // 30x: un partido de 90' ocupa 3 minutos reales de simulación, con
        // suficiente juego efectivo para que las métricas no sean ruido.
        e.set_time_scale(30.0);
        e.set_instructions(0, instructions);
        let mut line_sum = 0.0;
        let mut line_samples = 0u32;
        while !e.finished() {
            e.step(1.0 / 60.0);
            for (_, p) in e.teams[0].on_pitch() {
                if p.position.is_defender() {
                    line_sum += p.pos.x;
                    line_samples += 1;
                }
            }
        }
        let result = e.result().unwrap();
        let s = e.stats();
        row.goals_for += result.home_goals as f32 / seeds as f32;
        row.goals_against += result.away_goals as f32 / seeds as f32;
        row.line += line_sum / line_samples.max(1) as f32 / seeds as f32;
        row.high_recoveries += s.high_recoveries[0] as f32 / seeds as f32;
        row.recoveries += s.recoveries[0] as f32 / seeds as f32;
        row.trap_offsides += s.trap_offsides[0] as f32 / seeds as f32;
        row.trap_breaks += s.trap_breaks[0] as f32 / seeds as f32;
        row.passes += s.passes[0] as f32 / seeds as f32;
        row.tackles += s.tackles[0] as f32 / seeds as f32;
        row.tackle_attempts += s.tackle_attempts[0] as f32 / seeds as f32;
        row.fouls += s.fouls[0] as f32 / seeds as f32;
        row.counter_attacks += s.counter_attacks[0] as f32 / seeds as f32;
    }
    row
}

#[derive(Default)]
struct Row {
    goals_for: f32,
    goals_against: f32,
    line: f32,
    recoveries: f32,
    high_recoveries: f32,
    trap_offsides: f32,
    trap_breaks: f32,
    passes: f32,
    tackles: f32,
    tackle_attempts: f32,
    fouls: f32,
    counter_attacks: f32,
}

fn main() {
    let world = World::sample();
    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    ids.sort();

    let balanced = TacticalPreset::Balanced.instructions();
    let mut variants: Vec<(&str, TeamInstructions)> = TacticalPreset::ALL
        .iter()
        .map(|preset| (preset.label(), preset.instructions()))
        .collect();
    variants.extend([
        (
            "línea baja",
            TeamInstructions {
                defensive_line: 15,
                ..balanced
            },
        ),
        (
            "línea alta",
            TeamInstructions {
                defensive_line: 90,
                ..balanced
            },
        ),
        (
            "presión baja",
            TeamInstructions {
                pressing: PressingLevel::Low,
                ..balanced
            },
        ),
        (
            "presión alta",
            TeamInstructions {
                pressing: PressingLevel::High,
                ..balanced
            },
        ),
        ("ancho", TeamInstructions { width: 90, ..balanced }),
        (
            "estrecho",
            TeamInstructions {
                width: 10,
                ..balanced
            },
        ),
        (
            "marcaje hombre",
            TeamInstructions {
                marking: MarkingScheme::Man,
                ..balanced
            },
        ),
        (
            "trampa offside",
            TeamInstructions {
                offside_trap: true,
                defensive_line: 75,
                ..balanced
            },
        ),
        (
            "línea 75 sin trampa",
            TeamInstructions {
                offside_trap: false,
                defensive_line: 75,
                ..balanced
            },
        ),
        (
            "posesión",
            TeamInstructions {
                style: PlayingStyle::Possession,
                ..balanced
            },
        ),
        (
            "contragolpe",
            TeamInstructions {
                style: PlayingStyle::Counter,
                ..balanced
            },
        ),
        (
            "entradas altas",
            TeamInstructions {
                tackle_aggression: 95,
                ..balanced
            },
        ),
        (
            "entradas bajas",
            TeamInstructions {
                tackle_aggression: 5,
                ..balanced
            },
        ),
    ]);

    println!(
        "{:<20} {:>5} {:>5} {:>7} {:>6} {:>7} {:>7} {:>7} {:>6} {:>6} {:>7} {:>6} {:>6}",
        "variante",
        "GF",
        "GC",
        "línea",
        "rec",
        "recAlta",
        "trampaO",
        "roturas",
        "pases",
        "quites",
        "intentos",
        "faltas",
        "contra"
    );
    for (name, instructions) in variants {
        let row = measure(&world, &ids, instructions, 6);
        println!(
            "{:<20} {:>5.1} {:>5.1} {:>7.1} {:>6.1} {:>7.1} {:>7.1} {:>7.1} {:>6.1} {:>6.1} {:>7.1} {:>6.1} {:>6.1}",
            name,
            row.goals_for,
            row.goals_against,
            row.line,
            row.recoveries,
            row.high_recoveries,
            row.trap_offsides,
            row.trap_breaks,
            row.passes,
            row.tackles,
            row.tackle_attempts,
            row.fouls,
            row.counter_attacks
        );
    }
}
