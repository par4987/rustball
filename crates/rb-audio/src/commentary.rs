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
//!
//! Las líneas tienen vida útil: si la jugada ya pasó (el reloj avanzó más que
//! [`CommentaryLine::lifetime`]), [`Commentary::next_due`] las descarta en vez
//! de relatarlas tarde. Las jugadas clave (gol, penal, roja) duran más que un
//! comentario de contexto.
//!
//! Se muestra una sola línea por vez: [`Commentary::next_due`] no entrega otra
//! mientras la anterior siga en pantalla (ver
//! [`CommentaryLine::visible_seconds`]) y la cola descarta lo que se pisa en
//! lugar de apilarlo.
//!
//! El texto suena a relator, no a lector de datos: frases cortas, exclamaciones
//! y expresiones rioplatenses, con los nombres de los equipos y los números en
//! palabras. Cada evento rota entre las variantes del paquete de relato
//! (`contenido/relatos/`, ver [`crate::lines`]) y se evita repetir una de las
//! últimas [`COMMENTARY_HISTORY`].

use std::collections::VecDeque;

use crate::lines::{self, ExtendedEvent, LineCast};
use crate::narrative::NarrativeCategory;
use crate::numbers::scoreline_to_words;
use crate::stadium::{Scoreline, StadiumEvent};

/// Capacidad máxima de la cola de relato.
///
/// Si se encolan más líneas que esto (por ejemplo tras una ráfaga de eventos),
/// se descarta la más vieja para que la cola no crezca sin límite.
pub const COMMENTARY_QUEUE_CAPACITY: usize = 16;

/// Mínimo de frases distintas que rota cada evento.
///
/// Es el piso que exige la validación del paquete de relato: la rotación usa
/// el largo real de cada pool (entre este mínimo y
/// [`crate::lines::EVENT_VARIANTS_MAX`]).
pub const COMMENTARY_VARIANTS: usize = crate::lines::EVENT_VARIANTS_MIN;

/// Frases recientes que se recuerdan para no repetirlas.
///
/// Es más chico que [`COMMENTARY_VARIANTS`] para que una misma jugada siempre
/// tenga una frase nueva a mano antes de dar la vuelta completa, y bastante
/// más grande que antes: con pools de dieciséis a veintiocho variantes, doce
/// frases de memoria evitan que una línea vuelva seguido.
pub const COMMENTARY_HISTORY: usize = 12;

const _: () = assert!(COMMENTARY_HISTORY < COMMENTARY_VARIANTS);

/// Demora del relato extendido respecto del reloj del partido.
const EXTENDED_DELAY: f32 = 0.12;

/// Separación mínima entre dos líneas encadenadas, en segundos.
///
/// Chica a propósito: el relato se encadena sin pausas muertas, pero sin
/// pisarse una línea con la otra.
pub const COMMENTARY_CHAIN_GAP: f32 = 0.30;

/// Vida útil de una línea después de su horario, en segundos.
pub const COMMENTARY_MAX_LATENESS: f32 = 5.0;

/// Vida útil de una jugada clave (gol, penal, roja, momentum), en segundos.
pub const COMMENTARY_KEY_LATENESS: f32 = 9.0;

/// Caracteres por segundo que se leen en pantalla.
pub const COMMENTARY_READING_CHARS_PER_SECOND: f32 = 14.0;

/// Tiempo mínimo que una línea queda visible, en segundos.
pub const COMMENTARY_VISIBLE_MIN: f32 = 3.2;

/// Tiempo máximo que una línea queda visible, en segundos.
pub const COMMENTARY_VISIBLE_MAX: f32 = 8.0;

/// Margen entre el fin de una línea y el inicio de la siguiente.
pub const COMMENTARY_VISIBLE_GAP: f32 = 0.25;

/// Línea de relato lista para mostrar.
#[derive(Debug, Clone, PartialEq)]
pub struct CommentaryLine {
    /// Segundo del reloj de partido en el que debe mostrarse.
    pub at: f32,
    /// Segundo del reloj en el que ocurrió la jugada.
    ///
    /// Puede ser anterior a `at` si la cola estaba ocupada. Es lo que decide si
    /// la línea llegó tarde: una jugada vieja no se relata aunque recién le
    /// toque el turno.
    pub origin: f32,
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

    /// Cuántos segundos después de `at` la línea sigue teniendo sentido.
    ///
    /// Las jugadas clave (gol, penal, roja) y las noticias de contexto que
    /// importan (torneo, momentum) duran más: se pueden contar un rato después
    /// sin quedar fuera de lugar. Un remate o una posesión, no.
    pub fn lifetime(&self) -> f32 {
        match self.event {
            Some(StadiumEvent::Goal { .. })
            | Some(StadiumEvent::Penalty)
            | Some(StadiumEvent::Card { red: true }) => COMMENTARY_KEY_LATENESS,
            Some(_) => COMMENTARY_MAX_LATENESS,
            None => match self.category {
                NarrativeCategory::Tournament | NarrativeCategory::Momentum => {
                    COMMENTARY_KEY_LATENESS
                }
                _ => COMMENTARY_MAX_LATENESS,
            },
        }
    }

    /// Instante del reloj de partido en el que la línea deja de valer.
    ///
    /// Se cuenta desde que ocurrió la jugada ([`Self::origin`]), no desde que
    /// le toca el turno: si la cola se atrasó, la línea se descarta en vez de
    /// relatarse tarde.
    pub fn expires_at(&self) -> f32 {
        self.origin + self.lifetime()
    }

    /// ¿Llegó demasiado tarde para relatarla?
    pub fn is_stale(&self, now: f32) -> bool {
        now > self.expires_at()
    }

    /// Cuántos segundos se espera que la línea quede en pantalla.
    ///
    /// Se calcula desde el largo del texto (1,6 s más un carácter por cada 14,
    /// acotado entre 3,2 y 8 s). El relato lo usa para no entregar otra línea
    /// mientras ésta siga visible: dos subtítulos superpuestos no se leen.
    pub fn visible_seconds(&self) -> f32 {
        (1.6 + self.text.chars().count() as f32 / COMMENTARY_READING_CHARS_PER_SECOND)
            .clamp(COMMENTARY_VISIBLE_MIN, COMMENTARY_VISIBLE_MAX)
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
    /// Últimas frases relatadas, para no repetirlas.
    recent: VecDeque<String>,
    /// Líneas descartadas por llegar tarde.
    expired: u64,
    /// Reloj hasta el que la última línea entregada sigue en pantalla.
    visible_until: f32,
    /// Reloj de la última línea entregada (un reloj que vuelve atrás es otro
    /// partido y libera la pantalla).
    shown_at: f32,
    /// Categoría de la última línea entregada.
    shown_category: Option<NarrativeCategory>,
    /// Líneas descartadas por pisarse con la que está en pantalla.
    overlapped: u64,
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
            recent: VecDeque::new(),
            expired: 0,
            visible_until: 0.0,
            shown_at: 0.0,
            shown_category: None,
            overlapped: 0,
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

    /// Líneas descartadas por haber vencido antes de mostrarse.
    pub fn expired(&self) -> u64 {
        self.expired
    }

    /// Líneas descartadas por pisarse con la que estaba en pantalla.
    pub fn overlapped(&self) -> u64 {
        self.overlapped
    }

    /// Reloj hasta el que la línea entregada sigue visible (0 = pantalla libre).
    pub fn visible_until(&self) -> f32 {
        self.visible_until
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
        let variants = lines::event_variants_for(event, scoreline);
        let variant = if variants.is_empty() {
            0
        } else {
            (self.counter as usize) % variants.len()
        };
        self.counter = self.counter.wrapping_add(1);
        // Rota desde la variante que toca, salteando las frases recientes: una
        // misma jugada no se repite al toque.
        let text = if variants.is_empty() {
            // El paquete validado garantiza variantes; el fallback solo evita
            // que un contenido roto deje el evento sin relato.
            format!("¡{}!", event.label())
        } else {
            (0..variants.len())
                .map(|offset| {
                    render_event(
                        variants[(variant + offset) % variants.len()],
                        &self.home,
                        &self.away,
                        scoreline,
                    )
                })
                .find(|candidate| !self.recent.iter().any(|recent| recent == candidate))
                .unwrap_or_else(|| {
                    render_event(
                        variants[variant % variants.len()],
                        &self.home,
                        &self.away,
                        scoreline,
                    )
                })
        };
        self.remember(text.clone());
        let earliest = self
            .queue
            .back()
            .map_or(0.0, |line| line.at + chain_gap(line));
        let clock = clock.max(0.0);
        let at = (clock + event_delay(event)).max(earliest);
        let line = CommentaryLine {
            at,
            origin: clock,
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

    /// Encola el relato de una jugada extendida (palo, penal errado, cambio,
    /// tarjeta con nombre, lesión, gol anulado o gol con autor).
    ///
    /// Es la contraparte de [`Commentary::on_event`] para lo que
    /// [`StadiumEvent`] no puede representar sin cambiar el modelo: la jugada
    /// llega como [`ExtendedEvent`] y los nombres ya resueltos en [`LineCast`].
    /// Devuelve la línea encolada, o `None` si el relato está apagado, si
    /// faltan datos obligatorios o si la línea se pisa con la que está en
    /// pantalla.
    pub fn on_extended(
        &mut self,
        kind: ExtendedEvent,
        cast: &LineCast,
        clock: f32,
    ) -> Option<CommentaryLine> {
        if !self.enabled {
            return None;
        }
        let variants = lines::extended_variants(kind);
        if variants.is_empty() {
            return None;
        }
        let variant = (self.counter as usize) % variants.len();
        self.counter = self.counter.wrapping_add(1);
        let text = (0..variants.len())
            .map(|offset| lines::extended_phrase(kind, variant + offset, cast))
            .find(|candidate| match candidate {
                Some(text) => !self.recent.iter().any(|recent| recent == text),
                None => false,
            })
            .flatten()
            .or_else(|| lines::extended_phrase(kind, variant, cast))?;
        let clock = clock.max(0.0);
        let line = CommentaryLine {
            at: clock + EXTENDED_DELAY,
            origin: clock,
            event: None,
            scoreline: cast.scoreline,
            text,
            category: NarrativeCategory::Event,
        };
        self.push_line(line)
    }

    /// Encola una línea ya armada (por ejemplo una del motor de relato con
    /// contexto) manteniendo la cola ordenada y acotada.
    ///
    /// La línea nunca queda agendada antes que la anterior de la cola, así el
    /// HUD siempre muestra el relato en orden. Devuelve la línea encolada, o
    /// `None` si el relato está apagado o si la línea repite la última frase
    /// (no se relata dos veces lo mismo al toque).
    pub fn push_line(&mut self, mut line: CommentaryLine) -> Option<CommentaryLine> {
        if !self.enabled {
            return None;
        }
        if self.recent.back() == Some(&line.text) {
            return None;
        }
        // El origen manda para el vencimiento: nunca después del horario.
        line.origin = line.origin.max(0.0).min(line.at);
        let earliest = self.queue.back().map_or(0.0, |queued| queued.at);
        line.at = line.at.max(earliest);
        // Una sola línea visible por vez: si la que está en pantalla todavía no
        // terminó, otra de la misma categoría se descarta en vez de apilarse.
        if self.shown_category == Some(line.category) && line.at <= self.visible_until {
            self.overlapped = self.overlapped.wrapping_add(1);
            return None;
        }
        self.remember(line.text.clone());
        if self.queue.len() >= COMMENTARY_QUEUE_CAPACITY {
            self.queue.pop_front();
        }
        self.queue.push_back(line.clone());
        Some(line)
    }

    /// Próxima línea cuyo timestamp ya pasó, si hay alguna.
    ///
    /// Las líneas vencidas (ver [`CommentaryLine::is_stale`]) se descartan: es
    /// mejor no relatar que relatar una jugada que ya pasó. Devuelve la próxima
    /// línea fresca; si no hay, `None`.
    pub fn next_due(&mut self, now: f32) -> Option<CommentaryLine> {
        if now < self.shown_at {
            // El reloj volvió atrás: otro partido, la pantalla queda libre.
            self.visible_until = 0.0;
            self.shown_at = 0.0;
            self.shown_category = None;
        }
        // Una sola línea visible por vez: se espera a que la anterior cumpla su
        // vida en pantalla antes de entregar la siguiente.
        if now < self.visible_until {
            return None;
        }
        loop {
            let line = self.queue.front()?;
            if !line.is_due(now) {
                return None;
            }
            let line = self.queue.pop_front().expect("la cola no está vacía");
            if line.is_stale(now) {
                self.expired = self.expired.wrapping_add(1);
                continue;
            }
            self.shown_at = now.max(line.at);
            self.visible_until = self.shown_at + line.visible_seconds() + COMMENTARY_VISIBLE_GAP;
            self.shown_category = Some(line.category);
            return Some(line);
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
        self.visible_until = 0.0;
        self.shown_at = 0.0;
        self.shown_category = None;
    }

    /// Recuerda una frase recién relatada (ventana acotada).
    fn remember(&mut self, text: String) {
        self.recent.push_back(text);
        while self.recent.len() > COMMENTARY_HISTORY {
            self.recent.pop_front();
        }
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
        // Delays cortos: la voz tiene que llegar con la jugada, no después.
        StadiumEvent::Goal { .. } => 0.10,
        StadiumEvent::Shot { .. } => 0.05,
        StadiumEvent::Save => 0.06,
        StadiumEvent::Foul => 0.08,
        StadiumEvent::Offside => 0.08,
        StadiumEvent::FreeKick => 0.08,
        StadiumEvent::Corner => 0.06,
        StadiumEvent::Penalty => 0.08,
        StadiumEvent::Card { .. } => 0.10,
        StadiumEvent::AddedTime => 0.15,
        StadiumEvent::FullTime => 0.20,
    }
}

/// Separación con la línea anterior de la cola.
fn chain_gap(previous: &CommentaryLine) -> f32 {
    if previous.event.is_some() {
        COMMENTARY_CHAIN_GAP
    } else {
        // Las líneas de contexto ya vienen escalonadas por el motor de relato.
        COMMENTARY_CHAIN_GAP * 0.5
    }
}

/// Frase del relato para un evento y una variante.
///
/// Toma la variante del paquete de relato (`contenido/relatos/eventos.json` y
/// el cierre del resultado para el final) y completa sus placeholders. Son
/// frases cortas y exclamadas, con el tono de un relator rioplatense que
/// reacciona en el momento. Los números se dicen en palabras y el marcador se
/// nombra "dos a uno": nunca se leen identificadores ni cifras crudas.
pub(crate) fn phrase(
    event: StadiumEvent,
    variant: usize,
    home: &str,
    away: &str,
    scoreline: Scoreline,
) -> String {
    let variants = lines::event_variants_for(event, scoreline);
    if variants.is_empty() {
        return format!("¡{}!", event.label());
    }
    render_event(variants[variant % variants.len()], home, away, scoreline)
}

/// Completa una plantilla de evento con los nombres y el marcador en palabras.
fn render_event(template: &str, home: &str, away: &str, scoreline: Scoreline) -> String {
    let score = scoreline_to_words(scoreline);
    lines::render(
        template,
        &[("home", home), ("away", away), ("score", &score)],
    )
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
    fn stale_lines_are_discarded_instead_of_narrated_late() {
        let mut commentary = Commentary::new();
        // Contexto con vida corta, gol con vida larga, agendados casi juntos.
        let context = commentary
            .push_line(CommentaryLine {
                at: 10.0,
                origin: 10.0,
                event: None,
                scoreline: Scoreline::DRAW,
                text: "posesión".to_string(),
                category: NarrativeCategory::Possession,
            })
            .expect("el relato está prendido");
        let goal = commentary
            .on_event(
                StadiumEvent::Goal { home: true },
                10.0,
                Scoreline::new(1, 0),
            )
            .expect("el relato está prendido");
        assert!(goal.at > context.at);
        // En 16.0 el contexto ya venció (10 + 5) pero el gol sigue vivo.
        let delivered = commentary.next_due(16.0).expect("el gol se relata");
        assert_eq!(delivered.event, Some(StadiumEvent::Goal { home: true }));
        assert_eq!(commentary.expired(), 1);
        assert!(commentary.is_empty());
    }

    #[test]
    fn key_plays_live_longer_than_ordinary_ones() {
        let mut commentary = Commentary::new();
        let shot = commentary
            .on_event(
                StadiumEvent::Shot { on_target: true },
                10.0,
                Scoreline::DRAW,
            )
            .expect("el relato está prendido");
        let goal = commentary
            .on_event(
                StadiumEvent::Goal { home: true },
                10.0,
                Scoreline::new(1, 0),
            )
            .expect("el relato está prendido");
        assert!(goal.lifetime() > shot.lifetime());
        // El remate vence primero; el gol se entrega igual.
        assert!(shot.is_stale(shot.expires_at() + 0.1));
        assert!(!goal.is_stale(shot.expires_at() + 0.1));
    }

    #[test]
    fn stale_lines_do_not_block_the_next_fresh_one() {
        let mut commentary = Commentary::new();
        for clock in [0.0, 1.0, 2.0] {
            commentary.on_event(StadiumEvent::Corner, clock, Scoreline::DRAW);
        }
        let fresh = commentary
            .on_event(
                StadiumEvent::Goal { home: true },
                20.0,
                Scoreline::new(1, 0),
            )
            .expect("el relato está prendido");
        // A los 25 s los córners (vida 5) vencieron; el gol sigue fresco.
        let delivered = commentary.next_due(25.0).expect("el gol llega");
        assert_eq!(delivered, fresh);
        assert_eq!(commentary.expired(), 3);
    }

    #[test]
    fn expiry_is_counted_from_the_play_not_from_the_slot() {
        let mut commentary = Commentary::new();
        // Ráfaga de eventos en el mismo segundo: la cola los escalona.
        let mut lines = Vec::new();
        for _ in 0..6 {
            lines.push(
                commentary
                    .on_event(StadiumEvent::Corner, 10.0, Scoreline::DRAW)
                    .expect("el relato está prendido"),
            );
        }
        let last = lines.last().expect("hubo líneas");
        assert!(last.at > 11.0, "la cola los escalonó: {}", last.at);
        assert_eq!(last.origin, 10.0);
        // Aunque al último recién le toque el turno a los ~11,5, a los 16 ya
        // venció: la jugada fue a los 10.
        assert!(commentary.next_due(16.0).is_none());
        assert_eq!(commentary.expired(), 6);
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
        let pool = lines::event_variants(StadiumEvent::Shot { on_target: true }).len();
        let mut commentary = Commentary::new();
        let mut texts = Vec::new();
        for clock in 0..pool as u32 + 2 {
            let line = commentary
                .on_event(
                    StadiumEvent::Shot { on_target: true },
                    clock as f32,
                    Scoreline::DRAW,
                )
                .expect("el relato está prendido");
            texts.push(line.text);
        }
        // Todas las variantes de la ronda son distintas: no hay bucle monótono.
        let mut round = texts[..pool].to_vec();
        round.sort();
        round.dedup();
        assert_eq!(round.len(), pool);
        // Y vuelve a empezar la ronda.
        assert_eq!(texts[0], texts[pool]);
    }

    #[test]
    fn consecutive_event_lines_never_repeat_the_same_phrase() {
        let pool = lines::event_variants(StadiumEvent::Corner).len();
        let mut commentary = Commentary::with_teams("Río Plate", "Boca del Sur");
        let mut texts = Vec::new();
        for clock in 0..(pool as u32 * 3) {
            let line = commentary
                .on_event(StadiumEvent::Corner, clock as f32, Scoreline::DRAW)
                .expect("el relato está prendido");
            texts.push(line.text);
        }
        for pair in texts.windows(2) {
            assert_ne!(pair[0], pair[1], "se repitió la misma frase al toque");
        }
        // La primera ronda tampoco repite dentro de su ventana de memoria.
        let mut first_round = texts[..pool].to_vec();
        first_round.sort();
        first_round.dedup();
        assert_eq!(first_round.len(), pool);
    }

    #[test]
    fn push_line_drops_an_immediate_duplicate() {
        let mut commentary = Commentary::new();
        let line = CommentaryLine {
            at: 1.0,
            origin: 1.0,
            event: None,
            scoreline: Scoreline::DRAW,
            text: "la pelota circula".to_string(),
            category: NarrativeCategory::Possession,
        };
        assert!(commentary.push_line(line.clone()).is_some());
        assert!(commentary.push_line(line).is_none());
        assert_eq!(commentary.len(), 1);
    }

    #[test]
    fn every_event_sounds_like_a_commentator() {
        for event in StadiumEvent::ALL {
            for variant in 0..lines::event_variants(event).len() {
                let text = phrase(
                    event,
                    variant,
                    "Río Plate",
                    "Boca del Sur",
                    Scoreline::new(2, 1),
                );
                assert!(
                    text.contains('¡') && text.contains('!'),
                    "{event:?} variante {variant} no exclama: {text}"
                );
                assert!(
                    !text.chars().any(|c| c.is_ascii_digit()),
                    "{event:?} variante {variant} lee datos crudos: {text}"
                );
            }
        }
    }

    #[test]
    fn scoreline_is_spoken_in_words() {
        let text = phrase(
            StadiumEvent::Goal { home: true },
            0,
            "Río Plate",
            "Boca del Sur",
            Scoreline::new(2, 1),
        );
        assert!(text.contains("dos a uno"), "{text}");
        assert!(!text.contains("2-1"), "{text}");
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
            let pool = lines::event_variants(event).len();
            let mut texts = Vec::new();
            for clock in 0..pool {
                let line = commentary
                    .on_event(event, clock as f32, Scoreline::DRAW)
                    .expect("el relato está prendido");
                assert!(!line.text.is_empty(), "{event:?} generó texto vacío");
                texts.push(line.text);
            }
            texts.sort();
            texts.dedup();
            assert_eq!(texts.len(), pool, "{event:?} no rota todas sus variantes");
        }
    }

    #[test]
    fn extended_lines_rotate_and_never_repeat_back_to_back() {
        let cast = LineCast::new("Río Plate", "Boca del Sur")
            .with_team("Río Plate")
            .with_player("Pérez")
            .with_scoreline(Scoreline::new(1, 0));
        let pool = lines::extended_variants(ExtendedEvent::YellowCard).len();
        let mut commentary = Commentary::with_teams("Río Plate", "Boca del Sur");
        let mut texts = Vec::new();
        for clock in 0..pool as u32 {
            let line = commentary
                .on_extended(ExtendedEvent::YellowCard, &cast, clock as f32)
                .expect("la amarilla se relata");
            texts.push(line.text);
        }
        for pair in texts.windows(2) {
            assert_ne!(pair[0], pair[1], "se repitió la misma frase al toque");
        }
        let mut round = texts.clone();
        round.sort();
        round.dedup();
        assert_eq!(round.len(), pool);
    }

    #[test]
    fn clock_label_formats_minutes_and_seconds() {
        let line = CommentaryLine {
            at: 125.0,
            origin: 125.0,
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
    fn drain_due_delivers_one_line_at_a_time() {
        let mut commentary = Commentary::new();
        commentary.on_event(StadiumEvent::Foul, 1.0, Scoreline::DRAW);
        commentary.on_event(StadiumEvent::Corner, 5.0, Scoreline::DRAW);
        commentary.on_event(StadiumEvent::FullTime, 90.0, Scoreline::DRAW);
        let mut out = Vec::new();
        assert_eq!(commentary.drain_due(3.0, &mut out), 1);
        assert_eq!(out.len(), 1);
        // La segunda espera a que la primera termine en pantalla.
        let free = commentary.visible_until();
        assert_eq!(commentary.drain_due(free, &mut out), 1);
        assert_eq!(out.len(), 2);
        assert_eq!(commentary.len(), 1);
        commentary.clear();
        assert!(commentary.is_empty());
        assert_eq!(commentary.visible_until(), 0.0);
    }

    #[test]
    fn only_one_line_is_visible_at_a_time() {
        let mut commentary = Commentary::new();
        // Primera línea corta a propósito: una frase larga podría dejar a la
        // segunda vencida antes de que le toque el turno (eso lo cubre el test
        // de líneas vencidas).
        let first = commentary
            .push_line(CommentaryLine {
                at: 10.0,
                origin: 10.0,
                event: None,
                scoreline: Scoreline::DRAW,
                text: "corto".to_string(),
                category: NarrativeCategory::Possession,
            })
            .expect("el relato está prendido");
        let second = commentary
            .on_event(StadiumEvent::Corner, 10.0, Scoreline::DRAW)
            .expect("el relato está prendido");
        assert_eq!(commentary.next_due(first.at), Some(first.clone()));
        // La segunda ya está agendada, pero la primera sigue en pantalla.
        assert!(commentary.next_due(second.at).is_none());
        let free = first.at + first.visible_seconds() + COMMENTARY_VISIBLE_GAP;
        assert_eq!(commentary.next_due(free), Some(second));
        assert!(commentary.next_due(free + 0.1).is_none());
        assert_eq!(commentary.overlapped(), 0, "la cola vacía no descarta nada");
    }

    #[test]
    fn same_category_is_discarded_while_visible() {
        let line = |at: f32, text: &str, category: NarrativeCategory| CommentaryLine {
            at,
            origin: at,
            event: None,
            scoreline: Scoreline::DRAW,
            text: text.to_string(),
            category,
        };
        let mut commentary = Commentary::new();
        let first = commentary
            .push_line(line(10.0, "posesión", NarrativeCategory::Possession))
            .expect("el relato está prendido");
        assert_eq!(commentary.next_due(10.0), Some(first));
        // Otra de la misma categoría mientras la anterior se ve: se descarta.
        assert!(commentary
            .push_line(line(
                11.0,
                "posesión otra vez",
                NarrativeCategory::Possession
            ))
            .is_none());
        assert_eq!(commentary.overlapped(), 1);
        assert_eq!(commentary.len(), 0);
        // Otra categoría sí se encola (y espera su turno).
        assert!(commentary
            .push_line(line(11.0, "pases", NarrativeCategory::Passing))
            .is_some());
        assert_eq!(commentary.len(), 1);
    }

    #[test]
    fn clock_rewind_frees_the_screen_for_a_new_match() {
        let mut commentary = Commentary::new();
        let line = commentary
            .on_event(StadiumEvent::Foul, 100.0, Scoreline::DRAW)
            .expect("el relato está prendido");
        assert_eq!(commentary.next_due(line.at), Some(line.clone()));
        assert!(commentary.next_due(line.at + 0.1).is_none());
        // Un reloj que vuelve atrás es otro partido: se puede volver a mostrar.
        commentary.on_event(StadiumEvent::Corner, 1.0, Scoreline::DRAW);
        assert!(commentary.next_due(1.5).is_some());
    }

    #[test]
    fn push_line_keeps_order_and_bound() {
        let mut commentary = Commentary::new();
        let line = |at: f32| CommentaryLine {
            at,
            origin: at,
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
