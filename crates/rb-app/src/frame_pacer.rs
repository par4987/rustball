//! Pacer de fotogramas por deadline.
//!
//! El bucle de partido dormía 16 ms fijos en cada vuelta: si el cuadro tardaba
//! 10 ms igual esperaba 16 (perdía 10 ms), y si tardaba 30 ms dormía 16 más
//! (acumulaba retraso). El pacer agenda el próximo cuadro en un deadline fijo y
//! duerme sólo lo que falta; cuando el cuadro ya se pasó no duerme nada y
//! resincroniza el deadline para no encadenar una ráfaga de cuadros de catch-up.
//!
//! La lógica es pura sobre un reloj monotónico expresado como [`Duration`]
//! (segundos desde el inicio), así que los tests usan un reloj falso sin dormir
//! de verdad.

use std::time::Duration;

/// Fotogramas por segundo del partido: el objetivo histórico del sleep de 16 ms.
pub const MATCH_FPS: u32 = 60;

/// Reparte los fotogramas de un bucle a un ritmo fijo.
///
/// Se usa así: `begin(now)` ancla el primer deadline y después cada cuadro llama
/// a `wait_time(now)` con el reloj monotónico. Un cuadro que tardó 5 ms de los
/// ~16.7 de 60 fps duerme los ~11.7 restantes; uno que ya se pasó del deadline
/// no duerme y resincroniza.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramePacer {
    /// Duración objetivo de un fotograma.
    frame: Duration,
    /// Instante (reloj monotónico) en el que debería empezar el próximo cuadro.
    deadline: Option<Duration>,
}

impl FramePacer {
    /// Pacer con un período de fotograma explícito.
    pub fn new(frame: Duration) -> Self {
        Self {
            frame,
            deadline: None,
        }
    }

    /// Pacer para `fps` fotogramas por segundo (0 y 1 se tratan como 1 fps).
    pub fn at_fps(fps: u32) -> Self {
        Self::new(Duration::from_secs_f64(1.0 / fps.max(1) as f64))
    }

    /// Período de un fotograma.
    pub fn frame(&self) -> Duration {
        self.frame
    }

    /// Fija el deadline del próximo cuadro en `now + frame`.
    ///
    /// Se llama al empezar el bucle; sin esto el primer [`wait_time`] sólo
    /// inicializa el deadline y no duerme.
    pub fn begin(&mut self, now: Duration) {
        self.deadline = Some(now + self.frame);
    }

    /// Tiempo a dormir antes del próximo cuadro, dado el instante `now`.
    ///
    /// Nunca duerme de más: si `now` ya pasó el deadline devuelve cero y
    /// resincroniza el deadline a `now + frame` (un tirón largo no se paga con
    /// una ráfaga de cuadros). Un `now` que retrocede tampoco rompe: se trata
    /// como un cuadro adelantado.
    pub fn wait_time(&mut self, now: Duration) -> Duration {
        let deadline = match self.deadline {
            Some(deadline) => deadline,
            None => now + self.frame,
        };
        let wait = deadline.saturating_sub(now);
        let next = deadline + self.frame;
        // Si el cuadro se pasó del próximo deadline, se pierde el turno: se
        // reancla el reloj en vez de perseguir el atraso acumulado.
        self.deadline = Some(if next <= now { now + self.frame } else { next });
        wait
    }

    /// Duerme lo que reste hasta el próximo cuadro con el reloj real.
    ///
    /// Devuelve lo que durmió: cero cuando el cuadro llegó tarde.
    pub fn pace(&mut self, now: Duration) -> Duration {
        let wait = self.wait_time(now);
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// Los 60 fps no son exactos en milisegundos: se compara con tolerancia.
    fn assert_close(actual: Duration, expected: Duration) {
        let diff = actual.abs_diff(expected);
        assert!(diff < Duration::from_micros(50), "{actual:?} vs {expected:?}");
    }

    #[test]
    fn without_begin_the_first_wait_is_a_full_frame() {
        // Sin ancla no se sabe cuándo empezó el cuadro: se espera un período
        // completo antes que correr de más.
        let mut pacer = FramePacer::at_fps(60);
        let first = pacer.wait_time(Duration::ZERO);
        assert_close(first, pacer.frame());
        // Después el deadline ya está marcado y el ritmo se mantiene.
        assert_close(pacer.wait_time(first), pacer.frame());
    }

    #[test]
    fn begin_anchors_the_first_frame() {
        let mut pacer = FramePacer::at_fps(60);
        pacer.begin(ms(1_000));
        assert_close(pacer.wait_time(ms(1_000)), pacer.frame());
        // Al segundo cuadro le corresponde el deadline siguiente.
        assert_close(
            pacer.wait_time(ms(1_000) + pacer.frame()),
            pacer.frame(),
        );
    }

    #[test]
    fn early_frame_sleeps_only_the_remainder() {
        let mut pacer = FramePacer::at_fps(60);
        pacer.begin(Duration::ZERO);
        // El cuadro tardó 5 ms de los ~16.7: duerme ~11.7, no 16.
        let wait = pacer.wait_time(ms(5));
        assert_close(wait, pacer.frame() - ms(5));
        assert!(wait < pacer.frame());
    }

    #[test]
    fn on_time_frame_does_not_sleep() {
        let mut pacer = FramePacer::at_fps(60);
        pacer.begin(Duration::ZERO);
        let frame = pacer.frame();
        assert_eq!(pacer.wait_time(frame), Duration::ZERO);
        assert_eq!(pacer.wait_time(frame * 2), Duration::ZERO);
        assert_eq!(pacer.wait_time(frame * 3), Duration::ZERO);
    }

    #[test]
    fn late_frame_never_sleeps_and_resyncs() {
        let mut pacer = FramePacer::at_fps(60);
        pacer.begin(Duration::ZERO);
        // Un cuadro de 100 ms se pasó varios deadlines: no duerme y reancla.
        assert_eq!(pacer.wait_time(ms(100)), Duration::ZERO);
        // El próximo deadline queda a un período del instante actual.
        assert_close(pacer.wait_time(ms(101)), pacer.frame() - ms(1));
    }

    #[test]
    fn slight_overshoot_is_compensated_by_the_next_wait() {
        let mut pacer = FramePacer::at_fps(60);
        pacer.begin(Duration::ZERO);
        let frame = pacer.frame();
        // Deadline 16.7: el cuadro terminó a 20 ms (3.3 tarde).
        assert_eq!(pacer.wait_time(ms(20)), Duration::ZERO);
        // El deadline sigue en 33.3: sólo duerme los 13.3 restantes.
        assert_close(pacer.wait_time(ms(20)), frame * 2 - ms(20));
    }

    #[test]
    fn waits_keep_the_average_rate_with_jitter() {
        let mut pacer = FramePacer::at_fps(60);
        let frame = pacer.frame();
        pacer.begin(Duration::ZERO);
        let mut now = Duration::ZERO;
        let mut slept = Duration::ZERO;
        // Cuadros irregulares (2 ms de cómputo + variación) durante 60 cuadros:
        // la suma de espera + cómputo se mantiene pegada al período.
        for index in 0..60u64 {
            let compute = ms(2 + index % 9);
            now += compute;
            let wait = pacer.wait_time(now);
            slept += wait;
            now += wait;
            // Nunca se duerme más que un período ni se espera de más.
            assert!(wait <= frame);
        }
        assert_close(now, frame * 60);
        assert!(slept > Duration::ZERO);
    }

    #[test]
    fn zero_fps_is_clamped_instead_of_dividing_by_zero() {
        let pacer = FramePacer::at_fps(0);
        assert_eq!(pacer.frame(), Duration::from_secs(1));
        assert_eq!(FramePacer::at_fps(1).frame(), Duration::from_secs(1));
    }
}
