//! Buffer de intención de entrada.
//!
//! Un pase, un remate o un quite pedido justo al final de una animación (o
//! durante un cooldown) se perdía: el motor limpia las acciones de un solo
//! disparo al terminar cada paso, así que la tecla que llegaba un cuadro antes
//! de estar disponible no hacía nada. El buffer guarda la última intención por
//! ranura humana durante una ventana corta (~130 ms) y la consume el primer
//! cuadro en que la acción vuelve a estar disponible.
//!
//! La lógica es pura sobre un reloj en segundos ([`f32`]) que el bucle avanza:
//! los tests usan un reloj falso y verifican la caducidad y el consumo sin
//! ventana ni motor.

use rb_sim::{PlayerInput, MAX_HUMAN_SLOTS};

/// Ventana en la que una intención sigue viva, en segundos.
///
/// 130 ms está en el rango 100-150: cubre el final de una animación de remate o
/// el cooldown de un quite sin que una tecla vieja dispare una acción que el
/// jugador ya no quiere.
pub const INPUT_BUFFER_WINDOW: f32 = 0.13;

/// Acción discreta que se puede bufferizar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntentKind {
    Pass,
    Through,
    Shoot,
    Tackle,
}

impl IntentKind {
    /// Etiqueta corta para el HUD y los mensajes.
    #[allow(dead_code)] // API de etiquetas: la usan los mensajes y los tests.
    pub fn label(self) -> &'static str {
        match self {
            IntentKind::Pass => "pase",
            IntentKind::Through => "pase al hueco",
            IntentKind::Shoot => "remate",
            IntentKind::Tackle => "quite",
        }
    }
}

/// Intención guardada: la acción pedida, la entrada que la dispara y cuándo se
/// pidió.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BufferedIntent {
    pub kind: IntentKind,
    pub input: PlayerInput,
    /// Instante del reloj del bucle en que se pidió, en segundos.
    pub requested_at: f32,
}

impl BufferedIntent {
    /// Edad de la intención en `now` (nunca negativa).
    pub fn age(&self, now: f32) -> f32 {
        (now - self.requested_at).max(0.0)
    }

    /// Sigue viva dentro de la ventana.
    pub fn is_fresh(&self, now: f32, window: f32) -> bool {
        self.age(now) <= window
    }
}

/// Intenciones pendientes: una por ranura humana, la última manda.
#[derive(Debug, Clone)]
pub struct InputBuffer {
    slots: [Option<BufferedIntent>; MAX_HUMAN_SLOTS],
    /// Cantidad de intenciones descartadas por caducar.
    expired: u32,
}

impl Default for InputBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl InputBuffer {
    pub fn new() -> Self {
        Self {
            slots: [None; MAX_HUMAN_SLOTS],
            expired: 0,
        }
    }

    /// Guarda la intención de `slot` en `now` (reemplaza la anterior).
    ///
    /// Devuelve la intención que reemplazó, si había una distinta viva.
    pub fn request(&mut self, slot: usize, kind: IntentKind, input: PlayerInput, now: f32) -> Option<BufferedIntent> {
        let Some(entry) = self.slots.get_mut(slot) else {
            return None;
        };
        let replaced = entry.filter(|pending| pending.kind != kind);
        *entry = Some(BufferedIntent {
            kind,
            input,
            requested_at: now,
        });
        replaced
    }

    /// Consume la intención de `slot` si sigue viva y `available` dice que la
    /// acción ya se puede ejecutar.
    ///
    /// Una intención caducada se descarta (y se cuenta en [`Self::expired`]).
    pub fn poll(
        &mut self,
        slot: usize,
        now: f32,
        window: f32,
        available: impl FnOnce(IntentKind) -> bool,
    ) -> Option<PlayerInput> {
        let entry = self.slots.get(slot).copied().flatten()?;
        if !entry.is_fresh(now, window) {
            self.slots[slot] = None;
            self.expired += 1;
            return None;
        }
        if !available(entry.kind) {
            return None;
        }
        self.slots[slot] = None;
        Some(entry.input)
    }

    /// Intención pendiente de `slot`, sin consumirla.
    #[allow(dead_code)] // consulta de diagnóstico, verificada por los tests.
    pub fn pending(&self, slot: usize) -> Option<BufferedIntent> {
        self.slots.get(slot).copied().flatten()
    }

    /// Descarta lo pendiente de `slot`.
    #[cfg(test)] // sólo lo usan los tests: el juego limpia con clear_all.
    pub fn clear(&mut self, slot: usize) {
        if let Some(entry) = self.slots.get_mut(slot) {
            *entry = None;
        }
    }

    /// Descarta todas las intenciones (pausa, pelota parada, fin del partido).
    pub fn clear_all(&mut self) {
        self.slots = [None; MAX_HUMAN_SLOTS];
    }

    /// Intenciones descartadas por caducar desde que se creó el buffer.
    #[allow(dead_code)] // métrica de diagnóstico, verificada por los tests.
    pub fn expired(&self) -> u32 {
        self.expired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass_input() -> PlayerInput {
        PlayerInput {
            pass: true,
            ..Default::default()
        }
    }

    fn shoot_input(power: f32) -> PlayerInput {
        PlayerInput {
            shoot: true,
            shot_power: power,
            ..Default::default()
        }
    }

    #[test]
    fn request_stores_the_latest_intent_per_slot() {
        let mut buffer = InputBuffer::new();
        buffer.request(0, IntentKind::Pass, pass_input(), 0.0);
        assert_eq!(buffer.pending(0).map(|entry| entry.kind), Some(IntentKind::Pass));
        // Un remate más nuevo reemplaza al pase: no se encolan dos acciones.
        buffer.request(0, IntentKind::Shoot, shoot_input(0.9), 0.05);
        let pending = buffer.pending(0).unwrap();
        assert_eq!(pending.kind, IntentKind::Shoot);
        assert_eq!(pending.requested_at, 0.05);
        // La ranura 1 no se contamina.
        assert!(buffer.pending(1).is_none());
    }

    #[test]
    fn poll_consumes_only_when_available() {
        let mut buffer = InputBuffer::new();
        buffer.request(0, IntentKind::Pass, pass_input(), 0.0);
        // La acción todavía está en cooldown: se conserva.
        assert_eq!(
            buffer.poll(0, 0.02, INPUT_BUFFER_WINDOW, |_| false),
            None
        );
        assert!(buffer.pending(0).is_some());
        // Ya disponible: se consume una sola vez.
        let input = buffer
            .poll(0, 0.04, INPUT_BUFFER_WINDOW, |kind| kind == IntentKind::Pass)
            .expect("el pase debía dispararse");
        assert!(input.pass);
        assert!(buffer.pending(0).is_none());
        assert_eq!(
            buffer.poll(0, 0.05, INPUT_BUFFER_WINDOW, |_| true),
            None
        );
        assert_eq!(buffer.expired(), 0);
    }

    #[test]
    fn poll_expires_after_the_window() {
        let mut buffer = InputBuffer::new();
        buffer.request(0, IntentKind::Tackle, PlayerInput { tackle: true, ..Default::default() }, 1.0);
        // Justo en el borde de la ventana todavía vale.
        assert!(buffer
            .poll(0, 1.0 + INPUT_BUFFER_WINDOW, INPUT_BUFFER_WINDOW, |_| true)
            .is_some());
        buffer.request(1, IntentKind::Tackle, PlayerInput { tackle: true, ..Default::default() }, 1.0);
        // Un cuadro después, ya no.
        assert_eq!(
            buffer.poll(1, 1.0 + INPUT_BUFFER_WINDOW + 0.001, INPUT_BUFFER_WINDOW, |_| true),
            None
        );
        assert!(buffer.pending(1).is_none());
        assert_eq!(buffer.expired(), 1);
    }

    #[test]
    fn a_stale_intent_does_not_block_a_new_one() {
        let mut buffer = InputBuffer::new();
        buffer.request(0, IntentKind::Pass, pass_input(), 0.0);
        // Llega una intención nueva antes de que la vieja se consuma.
        buffer.request(0, IntentKind::Shoot, shoot_input(0.5), 0.5);
        // La vieja ya caducó, pero se reemplazó: se consume la nueva.
        let input = buffer
            .poll(0, 0.55, INPUT_BUFFER_WINDOW, |kind| kind == IntentKind::Shoot)
            .unwrap();
        assert!(input.shoot);
        assert_eq!(input.shot_power, 0.5);
    }

    #[test]
    fn slots_are_independent_and_clearable() {
        let mut buffer = InputBuffer::new();
        buffer.request(0, IntentKind::Pass, pass_input(), 0.0);
        buffer.request(2, IntentKind::Tackle, PlayerInput { tackle: true, ..Default::default() }, 0.0);
        // Disponible sólo en la ranura 2: la 0 espera.
        assert!(buffer.poll(0, 0.01, INPUT_BUFFER_WINDOW, |_| false).is_none());
        assert!(buffer.poll(2, 0.01, INPUT_BUFFER_WINDOW, |_| true).is_some());
        assert!(buffer.pending(0).is_some());
        assert!(buffer.pending(2).is_none());
        buffer.clear(0);
        assert!(buffer.pending(0).is_none());
        // clear_all limpia todo lo que quede.
        buffer.request(1, IntentKind::Shoot, shoot_input(0.3), 0.0);
        buffer.clear_all();
        for slot in 0..MAX_HUMAN_SLOTS {
            assert!(buffer.pending(slot).is_none(), "ranura {slot} sin limpiar");
        }
    }

    #[test]
    fn out_of_range_slots_are_ignored() {
        let mut buffer = InputBuffer::new();
        buffer.request(MAX_HUMAN_SLOTS + 3, IntentKind::Pass, pass_input(), 0.0);
        assert!(buffer
            .poll(MAX_HUMAN_SLOTS + 3, 0.0, INPUT_BUFFER_WINDOW, |_| true)
            .is_none());
        buffer.clear(MAX_HUMAN_SLOTS + 3);
    }

    #[test]
    fn age_is_never_negative_with_a_rewound_clock() {
        let mut buffer = InputBuffer::new();
        buffer.request(0, IntentKind::Pass, pass_input(), 5.0);
        let pending = buffer.pending(0).unwrap();
        assert_eq!(pending.age(4.0), 0.0);
        assert!(pending.is_fresh(4.0, INPUT_BUFFER_WINDOW));
    }
}
