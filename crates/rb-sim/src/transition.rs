//! Transición defensiva: qué hace un equipo cuando pierde el balón.
//!
//! La instrucción de presión decide entre **contra-presionar** (los primeros
//! jugadores van a cerrar la salida) y **replegar** (el bloque se rearma y los
//! que se habían sumado vuelven a su puesto). En los dos casos el resto del
//! equipo no queda colgado: vuelve a la forma defensiva respetando las
//! distancias entre líneas.
//!
//! Este módulo guarda las decisiones puras y las métricas del rearme, para que
//! el motor y los reportes midan lo mismo: jugadores fuera de posición tras la
//! pérdida, tiempo de rearme y goles recibidos en contraataque.

use rb_core::math::Vec2;

use crate::tactics::PressingLevel;

/// Modo de transición defensiva tras perder el balón.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionMode {
    /// Salir a recuperar el balón ya (equipo que presiona alto).
    CounterPress,
    /// Volver a la forma defensiva y rearmar el bloque.
    Retreat,
}

impl TransitionMode {
    pub fn label(self) -> &'static str {
        match self {
            TransitionMode::CounterPress => "contra-presión",
            TransitionMode::Retreat => "repliegue",
        }
    }
}

/// Decide el modo de transición según la instrucción y el lugar de la pérdida.
///
/// - Presión alta: contra-presión siempre (es la identidad del plan).
/// - Presión media: contra-presión sólo si la pérdida fue en campo rival
///   (`loss_advance > 10`, metros desde el centro hacia el arco rival del equipo).
/// - Presión baja: repliegue inmediato.
pub fn transition_mode(pressing: PressingLevel, loss_advance: f32) -> TransitionMode {
    match pressing {
        PressingLevel::High => TransitionMode::CounterPress,
        PressingLevel::Medium if loss_advance > 10.0 => TransitionMode::CounterPress,
        _ => TransitionMode::Retreat,
    }
}

/// Cuántos jugadores se comprometen a la contra-presión: los primeros del
/// equipo por cercanía al balón. Con presión baja ninguno: todos repliegan.
pub fn counter_press_limit(pressing: PressingLevel) -> usize {
    match pressing {
        PressingLevel::High => 3,
        PressingLevel::Medium => 2,
        PressingLevel::Low => 0,
    }
}

/// Tolerancia (m) para considerar que un jugador ya está en su puesto del
/// bloque defensivo. Más lejos cuenta como fuera de posición.
pub const REARM_TOLERANCE: f32 = 12.0;

/// Metros de exceso fuera de puesto (0 si está dentro de la tolerancia).
pub fn excess_distance(pos: Vec2, slot: Vec2, tolerance: f32) -> f32 {
    (pos.distance(slot) - tolerance.max(0.0)).max(0.0)
}

/// Métricas de la transición defensiva de un equipo.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TransitionMetrics {
    /// Pérdidas de balón registradas.
    pub losses: u32,
    /// Suma de jugadores fuera de posición al momento de cada pérdida.
    pub out_of_position_at_loss: u32,
    /// Peor caso de jugadores fuera de posición al momento de perder.
    pub max_out_of_position: u32,
    /// Suma de jugadores adelantados respecto del balón al momento de perder
    /// (los que se habían sumado al ataque y deben volver).
    pub ahead_of_ball_at_loss: u32,
    /// Peor caso de jugadores adelantados respecto del balón al perder.
    pub max_ahead_of_ball: u32,
    /// Veces que el bloque quedó rearmado dentro de la ventana.
    pub rearmed: u32,
    /// Rearmes que no se completaron dentro de la ventana (se siguió
    /// persiguiendo el rearme después).
    pub failed_rearms: u32,
    /// Rearmes que se completaron después de vencida la ventana.
    pub late_rearms: u32,
    /// Rearmes abandonados: ni siquiera en el tope el bloque se armó.
    pub abandoned_rearms: u32,
    /// Transiciones que se cerraron porque el equipo recuperó el balón antes
    /// de que el bloque terminara de armarse (el perseguidor lo interceptó).
    /// No son fallos de rearme: la jugada defensiva terminó con éxito.
    pub regained_before_rearm: u32,
    /// Suma de segundos reales hasta el rearme dentro de la ventana.
    pub rearm_seconds: f32,
    /// Suma de segundos reales hasta el rearme tardío.
    pub late_rearm_seconds: f32,
    /// Transiciones en que se eligió contra-presionar.
    pub counter_presses: u32,
    /// Goles recibidos mientras la transición defensiva estaba abierta.
    pub counter_goals_conceded: u32,
}

impl TransitionMetrics {
    /// Jugadores fuera de posición promedio al perder el balón.
    pub fn average_out_of_position(&self) -> f32 {
        if self.losses == 0 {
            0.0
        } else {
            self.out_of_position_at_loss as f32 / self.losses as f32
        }
    }

    /// Jugadores adelantados respecto del balón promedio al perder.
    pub fn average_ahead_of_ball(&self) -> f32 {
        if self.losses == 0 {
            0.0
        } else {
            self.ahead_of_ball_at_loss as f32 / self.losses as f32
        }
    }

    /// Tiempo medio de rearme del bloque dentro de la ventana (segundos reales).
    pub fn average_rearm_seconds(&self) -> f32 {
        if self.rearmed == 0 {
            0.0
        } else {
            self.rearm_seconds / self.rearmed as f32
        }
    }

    /// Tiempo medio de los rearmes que se completaron tarde.
    pub fn average_late_rearm_seconds(&self) -> f32 {
        if self.late_rearms == 0 {
            0.0
        } else {
            self.late_rearm_seconds / self.late_rearms as f32
        }
    }

    /// Proporción de transiciones que terminaron con el bloque armado (a
    /// tiempo o tarde) sobre las que se resolvieron.
    pub fn rearm_success_rate(&self) -> f32 {
        let resolved = self.rearmed + self.late_rearms + self.abandoned_rearms;
        if resolved == 0 {
            1.0
        } else {
            (self.rearmed + self.late_rearms) as f32 / resolved as f32
        }
    }

    /// Suma otro acumulado (varios partidos en un reporte).
    pub fn accumulate(&mut self, other: &TransitionMetrics) {
        self.losses += other.losses;
        self.out_of_position_at_loss += other.out_of_position_at_loss;
        self.max_out_of_position = self.max_out_of_position.max(other.max_out_of_position);
        self.ahead_of_ball_at_loss += other.ahead_of_ball_at_loss;
        self.max_ahead_of_ball = self.max_ahead_of_ball.max(other.max_ahead_of_ball);
        self.rearmed += other.rearmed;
        self.failed_rearms += other.failed_rearms;
        self.late_rearms += other.late_rearms;
        self.abandoned_rearms += other.abandoned_rearms;
        self.regained_before_rearm += other.regained_before_rearm;
        self.rearm_seconds += other.rearm_seconds;
        self.late_rearm_seconds += other.late_rearm_seconds;
        self.counter_presses += other.counter_presses;
        self.counter_goals_conceded += other.counter_goals_conceded;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_pressure_counter_presses_and_low_pressure_retreats() {
        assert_eq!(
            transition_mode(PressingLevel::High, 0.0),
            TransitionMode::CounterPress
        );
        assert_eq!(
            transition_mode(PressingLevel::Low, 40.0),
            TransitionMode::Retreat
        );
        // Presión media: sólo contra-presiona si la pérdida fue arriba.
        assert_eq!(
            transition_mode(PressingLevel::Medium, 20.0),
            TransitionMode::CounterPress
        );
        assert_eq!(
            transition_mode(PressingLevel::Medium, 2.0),
            TransitionMode::Retreat
        );
        assert_eq!(counter_press_limit(PressingLevel::Low), 0);
        assert!(counter_press_limit(PressingLevel::High) > 1);
    }

    #[test]
    fn metrics_average_and_accumulate() {
        let mut a = TransitionMetrics {
            losses: 2,
            out_of_position_at_loss: 6,
            max_out_of_position: 4,
            ahead_of_ball_at_loss: 4,
            max_ahead_of_ball: 3,
            rearmed: 2,
            failed_rearms: 0,
            rearm_seconds: 5.0,
            counter_presses: 1,
            counter_goals_conceded: 0,
            ..TransitionMetrics::default()
        };
        assert_eq!(a.average_out_of_position(), 3.0);
        assert_eq!(a.average_ahead_of_ball(), 2.0);
        assert_eq!(a.average_rearm_seconds(), 2.5);
        let b = TransitionMetrics {
            losses: 1,
            out_of_position_at_loss: 4,
            max_out_of_position: 5,
            ahead_of_ball_at_loss: 2,
            max_ahead_of_ball: 2,
            rearmed: 1,
            failed_rearms: 1,
            late_rearms: 1,
            abandoned_rearms: 0,
            rearm_seconds: 4.0,
            late_rearm_seconds: 6.0,
            counter_presses: 1,
            counter_goals_conceded: 1,
            regained_before_rearm: 1,
        };
        a.accumulate(&b);
        assert_eq!(a.losses, 3);
        assert_eq!(a.max_out_of_position, 5);
        assert_eq!(a.max_ahead_of_ball, 3);
        assert_eq!(a.failed_rearms, 1);
        assert_eq!(a.late_rearms, 1);
        assert_eq!(a.counter_goals_conceded, 1);
        assert_eq!(a.regained_before_rearm, 1);
        assert!((a.average_rearm_seconds() - 3.0).abs() < 1e-6);
        assert!((a.average_late_rearm_seconds() - 6.0).abs() < 1e-6);
        // Un rearme fallido no cuenta como rearme exitoso.
        assert_eq!(a.rearmed, 3);
    }

    #[test]
    fn a_failed_rearm_is_not_a_success() {
        let metrics = TransitionMetrics {
            rearmed: 2,
            failed_rearms: 1,
            late_rearms: 1,
            abandoned_rearms: 0,
            rearm_seconds: 4.0,
            late_rearm_seconds: 6.0,
            ..TransitionMetrics::default()
        };
        // El promedio a tiempo usa sólo los rearmes dentro de la ventana.
        assert!((metrics.average_rearm_seconds() - 2.0).abs() < 1e-6);
        assert!((metrics.rearm_success_rate() - 1.0).abs() < 1e-6);
        let all_failed = TransitionMetrics {
            failed_rearms: 1,
            abandoned_rearms: 1,
            ..TransitionMetrics::default()
        };
        assert_eq!(all_failed.average_rearm_seconds(), 0.0);
        assert_eq!(all_failed.rearm_success_rate(), 0.0);
    }

    #[test]
    fn excess_distance_only_counts_what_is_beyond_the_tolerance() {
        let slot = Vec2::new(50.0, 34.0);
        assert_eq!(excess_distance(slot + Vec2::new(5.0, 0.0), slot, 12.0), 0.0);
        assert!((excess_distance(slot + Vec2::new(17.0, 0.0), slot, 12.0) - 5.0).abs() < 1e-6);
    }
}
