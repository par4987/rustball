//! Relato del partido: cola de líneas de texto con timestamp.
//!
//! rb-audio no sintetiza voz (no usa crates externos ni un motor TTS): el
//! relato se entrega como *cues* de texto que la app muestra en pantalla,
//! acompañados por los efectos que ya dispara [`StadiumEvent`]. La cola es
//! determinista: la misma secuencia de eventos produce exactamente las mismas
//! líneas, y cada evento rota entre varias frases para no repetirse.
//!
//! El flujo típico desde la app:
//!
//! 1. [`Commentary::set_teams`] con los nombres del partido.
//! 2. [`Commentary::on_event`] por cada evento del motor, con el reloj del
//!    partido en segundos.
//! 3. [`Commentary::next_due`] una vez por frame: devuelve la próxima línea
//!    cuyo timestamp ya pasó, para mostrarla.

use std::collections::VecDeque;

use crate::narrative::NarrativeCategory;
use crate::stadium::{Scoreline, StadiumEvent};

/// Capacidad máxima de la cola de relato.
///
/// Si se encolan más líneas que esto (por ejemplo tras una ráfaga de eventos),
/// se descarta la más vieja para que la cola no crezca sin límite.
pub const COMMENTARY_QUEUE_CAPACITY: usize = 16;

/// Cantidad de frases distintas que rota cada evento.
pub const COMMENTARY_VARIANTS: usize = 3;

/// Línea de relato lista para mostrar.
#[derive(Debug, Clone, PartialEq)]
pub struct CommentaryLine {
    /// Segundo del reloj de partido en el que debe mostrarse.
    pub at: f32,
    /// Evento que la originó (los comentarios de contexto no tienen evento).
    pub event: Option<StadiumEvent>,
    /// Marcador en el momento del evento.
    pub scoreline: Scoreline,
    /// Texto listo para mostrar en el HUD.
    pub text: String,
    /// Categoría del relato que la originó.
    pub category: NarrativeCategory,
}

impl CommentaryLine {
    /// ¿La línea ya debe mostrarse en el reloj `now`?
    pub fn is_due(&self, now: f32) -> bool {
        self.at <= now
    }

    /// Minuto del reloj de partido (0 si la línea es del arranque).
    pub fn minute(&self) -> u32 {
        (self.at.max(0.0) / 60.0) as u32
    }

    /// Segundo dentro del minuto, en `[0, 59]`.
    pub fn second(&self) -> u32 {
        (self.at.max(0.0) as u32) % 60
    }

    /// Reloj compacto `MM:SS` para el HUD.
    pub fn clock_label(&self) -> String {
        format!("{:02}:{:02}", self.minute(), self.second())
    }
}

/// Cola de relato del partido.
///
/// Es un buffer acotado y ordenado por timestamp. No conoce el dispositivo de
/// audio: se puede usar (y testear) solo.
#[derive(Debug, Clone)]
pub struct Commentary {
    home: String,
    away: String,
    enabled: bool,
    queue: VecDeque<CommentaryLine>,
    /// Contador de eventos: rota las frases de forma determinista.
    counter: u64,
}

impl Commentary {
    /// Relato vacío con los nombres por defecto ("Local" / "Visitante").
    pub fn new() -> Self {
        Self {
            home: "Local".to_string(),
            away: "Visitante".to_string(),
            enabled: true,
            queue: VecDeque::new(),
            counter: 0,
        }
    }

    /// Relato con los nombres de los equipos.
    pub fn with_teams(home: impl Into<String>, away: impl Into<String>) -> Self {
        let mut commentary = Self::new();
        commentary.set_teams(home, away);
        commentary
    }

    /// Cambia los nombres de los equipos que aparecen en las frases.
    pub fn set_teams(&mut self, home: impl Into<String>, away: impl Into<String>) {
        self.home = home.into();
        self.away = away.into();
    }

    /// Nombre del equipo local.
    pub fn home(&self) -> &str {
        &self.home
    }

    /// Nombre del equipo visitante.
    pub fn away(&self) -> &str {
        &self.away
    }

    /// Prende o apaga el relato. Apagado no encola nada (los eventos ya
    /// encolados siguen disponibles hasta drenarse).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// ¿El relato está prendido?
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Encola el relato de un evento del partido.
    ///
    /// `clock` es el reloj del partido en segundos. La línea queda agendada
    /// unos décimos después para no pisar el golpe del efecto, y nunca antes
    /// que la línea anterior (la cola siempre está ordenada).
    ///
    /// Devuelve la línea encolada, o `None` si el relato está apagado.
    pub fn on_event(
        &mut self,
        event: StadiumEvent,
        clock: f32,
        scoreline: Scoreline,
    ) -> Option<CommentaryLine> {
        if !self.enabled {
            return None;
        }
        let variant = (self.counter as usize) % COMMENTARY_VARIANTS;
        self.counter = self.counter.wrapping_add(1);
        let text = phrase(event, variant, &self.home, &self.away, scoreline);
        let earliest = self.queue.back().map_or(0.0, |line| line.at);
        let at = (clock.max(0.0) + event_delay(event)).max(earliest);
        let line = CommentaryLine {
            at,
            event: Some(event),
            scoreline,
            text,
            category: NarrativeCategory::Event,
        };
        if self.queue.len() >= COMMENTARY_QUEUE_CAPACITY {
            self.queue.pop_front();
        }
        self.queue.push_back(line.clone());
        Some(line)
    }

    /// Encola una línea ya armada (por ejemplo una del motor de relato con
    /// contexto) manteniendo la cola ordenada y acotada.
    ///
    /// La línea nunca queda agendada antes que la anterior de la cola, así el
    /// HUD siempre muestra el relato en orden. Devuelve la línea encolada, o
    /// `None` si el relato está apagado.
    pub fn push_line(&mut self, mut line: CommentaryLine) -> Option<CommentaryLine> {
        if !self.enabled {
            return None;
        }
        let earliest = self.queue.back().map_or(0.0, |queued| queued.at);
        line.at = line.at.max(earliest);
        if self.queue.len() >= COMMENTARY_QUEUE_CAPACITY {
            self.queue.pop_front();
        }
        self.queue.push_back(line.clone());
        Some(line)
    }

    /// Próxima línea cuyo timestamp ya pasó, si hay alguna.
    pub fn next_due(&mut self, now: f32) -> Option<CommentaryLine> {
        match self.queue.front() {
            Some(line) if line.is_due(now) => self.queue.pop_front(),
            _ => None,
        }
    }

    /// Drena todas las líneas vencidas en `out` y devuelve cuántas agregó.
    pub fn drain_due(&mut self, now: f32, out: &mut Vec<CommentaryLine>) -> usize {
        let before = out.len();
        while let Some(line) = self.next_due(now) {
            out.push(line);
        }
        out.len() - before
    }

    /// Próxima línea sin sacarla de la cola.
    pub fn peek(&self) -> Option<&CommentaryLine> {
        self.queue.front()
    }

    /// Cantidad de líneas esperando turno.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// ¿No hay líneas esperando turno?
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Vacía la cola.
    pub fn clear(&mut self) {
        self.queue.clear();
    }
}

impl Default for Commentary {
    fn default() -> Self {
        Self::new()
    }
}

/// Demora entre el evento y su relato, en segundos.
fn event_delay(event: StadiumEvent) -> f32 {
    match event {
        StadiumEvent::Goal { .. } => 0.35,
        StadiumEvent::Shot { .. } => 0.15,
        StadiumEvent::Save => 0.20,
        StadiumEvent::Foul => 0.25,
        StadiumEvent::FreeKick => 0.25,
        StadiumEvent::Corner => 0.20,
        StadiumEvent::Penalty => 0.25,
        StadiumEvent::Card { .. } => 0.30,
        StadiumEvent::AddedTime => 0.40,
        StadiumEvent::FullTime => 0.50,
    }
}

/// Frase del relato para un evento y una variante.
pub(crate) fn phrase(
    event: StadiumEvent,
    variant: usize,
    home: &str,
    away: &str,
    scoreline: Scoreline,
) -> String {
    let variant = variant % COMMENTARY_VARIANTS;
    match event {
        StadiumEvent::Goal { home: true } => match variant {
            0 => format!("¡Gol de {home}! El estadio explota: {scoreline}."),
            1 => format!("¡Golazo de {home}! Se mueve la red: {scoreline}."),
            _ => format!("{home} encuentra el gol. Marcador: {scoreline}."),
        },
        StadiumEvent::Goal { home: false } => match variant {
            0 => format!("¡Gol de {away}! Silencio en la tribuna local: {scoreline}."),
            1 => format!("{away} marca y el estadio se enfría: {scoreline}."),
            _ => format!("Gol visitante. El marcador queda {scoreline}."),
        },
        StadiumEvent::Shot { on_target: true } => match variant {
            0 => "Remate al arco: la pelota lleva veneno.".to_string(),
            1 => "¡Disparo peligroso! El arquero se estira.".to_string(),
            _ => "La pelota viaja al arco y la tribuna se levanta.".to_string(),
        },
        StadiumEvent::Shot { on_target: false } => match variant {
            0 => "El remate se va afuera.".to_string(),
            1 => "¡Cerca! La pelota pasa besando el palo.".to_string(),
            _ => "Disparo desviado: la hinchada respira.".to_string(),
        },
        StadiumEvent::Save => match variant {
            0 => "¡Atajada del arquero!".to_string(),
            1 => "El guante aparece y ahoga el grito de gol.".to_string(),
            _ => "¡Qué atajada! La pelota no entra.".to_string(),
        },
        StadiumEvent::Foul => match variant {
            0 => "Falta: el árbitro no duda.".to_string(),
            1 => "Silbato y protesta: falta en la mitad de la cancha.".to_string(),
            _ => "El árbitro cobra falta y la tribuna se queja.".to_string(),
        },
        StadiumEvent::FreeKick => match variant {
            0 => "Tiro libre: la barrera se acomoda.".to_string(),
            1 => "Silbato y pelota quieta: se viene el tiro libre.".to_string(),
            _ => "Tiro libre peligroso: todos miran la pelota.".to_string(),
        },
        StadiumEvent::Corner => match variant {
            0 => "Córner: todos al área.".to_string(),
            1 => "Se viene el córner: cuidado con el cabezazo.".to_string(),
            _ => "La pelota sale al córner y el área se llena.".to_string(),
        },
        StadiumEvent::Penalty => match variant {
            0 => "¡Penal! Silencio en el estadio.".to_string(),
            1 => "El árbitro señala penal: momento de máxima tensión.".to_string(),
            _ => "¡Penal! La tribuna contiene el aliento.".to_string(),
        },
        StadiumEvent::Card { red: false } => match variant {
            0 => "Tarjeta amarilla por la falta.".to_string(),
            1 => "Amarilla: el árbitro toma nota.".to_string(),
            _ => "Primera advertencia: amarilla.".to_string(),
        },
        StadiumEvent::Card { red: true } => match variant {
            0 => "¡Roja directa! Se va expulsado.".to_string(),
            1 => "¡Tarjeta roja! Qué momento del partido.".to_string(),
            _ => "El árbitro no perdona: roja.".to_string(),
        },
        StadiumEvent::AddedTime => match variant {
            0 => "Tiempo añadido: el cuarto árbitro levanta el tablero.".to_string(),
            1 => "Se jugarán unos minutos más.".to_string(),
            _ => "Añadido: la tensión se estira.".to_string(),
        },
        StadiumEvent::FullTime => match variant {
            0 => format!("Final del partido: {scoreline}."),
            1 => format!("Termina el encuentro: {scoreline}."),
            _ => format!("El árbitro pitó el final: {scoreline}."),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_schedule_lines_in_order() {
        let mut commentary = Commentary::new();
        let scoreline = Scoreline::DRAW;
        let first = commentary
            .on_event(StadiumEvent::Shot { on_target: true }, 10.0, scoreline)
            .expect("el relato está prendido");
        let second = commentary
            .on_event(
                StadiumEvent::Goal { home: true },
                12.0,
                Scoreline::new(1, 0),
            )
            .expect("el relato está prendido");
        assert!(first.at < second.at, "{} >= {}", first.at, second.at);
        assert_eq!(commentary.len(), 2);
        assert_eq!(commentary.peek(), Some(&first));
    }

    #[test]
    fn lines_are_only_delivered_when_due() {
        let mut commentary = Commentary::new();
        let line = commentary
            .on_event(
                StadiumEvent::Goal { home: true },
                30.0,
                Scoreline::new(1, 0),
            )
            .expect("el relato está prendido");
        assert!(commentary.next_due(line.at - 0.01).is_none());
        assert_eq!(commentary.next_due(line.at), Some(line.clone()));
        assert!(commentary.is_empty());
    }

    #[test]
    fn same_event_sequence_is_deterministic() {
        let events = [
            (StadiumEvent::Foul, 5.0),
            (StadiumEvent::Shot { on_target: false }, 6.5),
            (StadiumEvent::Corner, 7.0),
            (StadiumEvent::Goal { home: true }, 7.4),
            (StadiumEvent::Card { red: false }, 9.0),
            (StadiumEvent::FullTime, 90.0),
        ];
        let run = || {
            let mut commentary = Commentary::with_teams("Río Plate", "Boca del Sur");
            let mut scoreline = Scoreline::DRAW;
            let mut lines = Vec::new();
            for (event, clock) in events {
                if let Some(line) = commentary.on_event(event, clock, scoreline) {
                    lines.push(line);
                }
                if matches!(event, StadiumEvent::Goal { home: true }) {
                    scoreline = Scoreline::new(1, 0);
                }
            }
            lines
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn phrases_rotate_between_events() {
        let mut commentary = Commentary::new();
        let mut texts = Vec::new();
        for clock in 0..COMMENTARY_VARIANTS as u32 + 2 {
            let line = commentary
                .on_event(
                    StadiumEvent::Shot { on_target: true },
                    clock as f32,
                    Scoreline::DRAW,
                )
                .expect("el relato está prendido");
            texts.push(line.text);
        }
        // Las tres primeras variantes son distintas: no hay bucle monótono.
        assert_ne!(texts[0], texts[1]);
        assert_ne!(texts[1], texts[2]);
        assert_ne!(texts[0], texts[2]);
        // Y vuelve a empezar la ronda.
        assert_eq!(texts[0], texts[3]);
    }

    #[test]
    fn queue_is_bounded() {
        let mut commentary = Commentary::new();
        for i in 0..(COMMENTARY_QUEUE_CAPACITY + 8) {
            commentary.on_event(StadiumEvent::Corner, i as f32, Scoreline::DRAW);
        }
        assert_eq!(commentary.len(), COMMENTARY_QUEUE_CAPACITY);
        let oldest = commentary.peek().cloned().expect("la cola no está vacía");
        // Sobreviven las líneas más nuevas: la nueva desplaza a la más vieja.
        let last = commentary
            .on_event(StadiumEvent::FullTime, 500.0, Scoreline::DRAW)
            .expect("el relato está prendido");
        assert_ne!(commentary.peek().cloned(), Some(oldest));
        assert_eq!(commentary.queue.back(), Some(&last));
        assert_eq!(commentary.len(), COMMENTARY_QUEUE_CAPACITY);
    }

    #[test]
    fn disabled_commentary_enqueues_nothing() {
        let mut commentary = Commentary::new();
        commentary.set_enabled(false);
        assert!(commentary
            .on_event(StadiumEvent::Goal { home: true }, 1.0, Scoreline::DRAW)
            .is_none());
        assert!(commentary.is_empty());
        commentary.set_enabled(true);
        assert!(commentary
            .on_event(StadiumEvent::Goal { home: true }, 2.0, Scoreline::DRAW)
            .is_some());
    }

    #[test]
    fn goal_phrases_use_team_names_and_scoreline() {
        let mut commentary = Commentary::with_teams("Río Plate", "Boca del Sur");
        let home_goal = commentary
            .on_event(
                StadiumEvent::Goal { home: true },
                10.0,
                Scoreline::new(2, 1),
            )
            .expect("el relato está prendido");
        assert!(home_goal.text.contains("Río Plate"), "{}", home_goal.text);
        let away_goal = commentary
            .on_event(
                StadiumEvent::Goal { home: false },
                11.0,
                Scoreline::new(2, 2),
            )
            .expect("el relato está prendido");
        assert!(
            away_goal.text.contains("Boca del Sur"),
            "{}",
            away_goal.text
        );
    }

    #[test]
    fn every_event_has_variants() {
        let mut commentary = Commentary::new();
        for event in StadiumEvent::ALL {
            let mut texts = Vec::new();
            for clock in 0..COMMENTARY_VARIANTS {
                let line = commentary
                    .on_event(event, clock as f32, Scoreline::DRAW)
                    .expect("el relato está prendido");
                assert!(!line.text.is_empty(), "{event:?} generó texto vacío");
                texts.push(line.text);
            }
            texts.sort();
            texts.dedup();
            assert_eq!(
                texts.len(),
                COMMENTARY_VARIANTS,
                "{event:?} no rota todas sus variantes"
            );
        }
    }

    #[test]
    fn clock_label_formats_minutes_and_seconds() {
        let line = CommentaryLine {
            at: 125.0,
            event: Some(StadiumEvent::Corner),
            scoreline: Scoreline::DRAW,
            text: "Córner".to_string(),
            category: NarrativeCategory::Event,
        };
        assert_eq!(line.minute(), 2);
        assert_eq!(line.second(), 5);
        assert_eq!(line.clock_label(), "02:05");
    }

    #[test]
    fn drain_due_returns_every_expired_line() {
        let mut commentary = Commentary::new();
        commentary.on_event(StadiumEvent::Foul, 1.0, Scoreline::DRAW);
        commentary.on_event(StadiumEvent::Corner, 2.0, Scoreline::DRAW);
        commentary.on_event(StadiumEvent::FullTime, 90.0, Scoreline::DRAW);
        let mut out = Vec::new();
        assert_eq!(commentary.drain_due(3.0, &mut out), 2);
        assert_eq!(out.len(), 2);
        assert_eq!(commentary.len(), 1);
        commentary.clear();
        assert!(commentary.is_empty());
    }

    #[test]
    fn push_line_keeps_order_and_bound() {
        let mut commentary = Commentary::new();
        let line = |at: f32| CommentaryLine {
            at,
            event: None,
            scoreline: Scoreline::DRAW,
            text: format!("contexto {at}"),
            category: NarrativeCategory::Possession,
        };
        commentary
            .push_line(line(10.0))
            .expect("el relato está prendido");
        // Una línea anterior no puede pisar el orden de la cola.
        let pushed = commentary
            .push_line(line(5.0))
            .expect("el relato está prendido");
        assert_eq!(pushed.at, 10.0);
        for i in 0..(COMMENTARY_QUEUE_CAPACITY + 4) {
            commentary.push_line(line(20.0 + i as f32));
        }
        assert_eq!(commentary.len(), COMMENTARY_QUEUE_CAPACITY);
        commentary.set_enabled(false);
        assert!(commentary.push_line(line(99.0)).is_none());
    }
}
