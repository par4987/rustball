//! Demo del relato del partido: encola eventos y muestra las líneas cuando su
//! timestamp vence.
//!
//! No abre dispositivo de audio: sirve para ver el texto que la app mostraría
//! en el HUD.
//!
//! Uso: `cargo run -p rb-audio --example commentary_demo`

use rb_audio::{AudioEngine, Scoreline, StadiumEvent};

fn main() {
    let mut engine = AudioEngine::silent();
    engine.set_commentary_teams("Río Plate", "Boca del Sur");

    // (reloj del partido en segundos, evento, marcador tras el evento)
    let events: [(f32, StadiumEvent, Scoreline); 10] = [
        (
            45.0,
            StadiumEvent::Shot { on_target: true },
            Scoreline::DRAW,
        ),
        (46.0, StadiumEvent::Save, Scoreline::DRAW),
        (52.0, StadiumEvent::Corner, Scoreline::DRAW),
        (60.0, StadiumEvent::Foul, Scoreline::DRAW),
        (61.0, StadiumEvent::Card { red: false }, Scoreline::DRAW),
        (
            72.0,
            StadiumEvent::Goal { home: true },
            Scoreline::new(1, 0),
        ),
        (78.0, StadiumEvent::Penalty, Scoreline::new(1, 0)),
        (
            79.0,
            StadiumEvent::Goal { home: false },
            Scoreline::new(1, 1),
        ),
        (90.0, StadiumEvent::AddedTime, Scoreline::new(1, 1)),
        (95.0, StadiumEvent::FullTime, Scoreline::new(1, 1)),
    ];

    for &(clock, event, scoreline) in &events {
        engine.set_scoreline(scoreline);
        engine.call_event(event, clock);
    }

    // Drena el relato como lo haría la app una vez por frame.
    let mut shown = 0;
    let mut now = 0.0f32;
    while now <= 96.0 {
        while let Some(line) = engine.next_commentary(now) {
            println!("{:>6}  {}", line.clock_label(), line.text);
            shown += 1;
        }
        now += 0.5;
    }
    println!("{shown} líneas de relato");
}
