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
    /// Veces que el bloque quedó rearmado.
    pub rearmed: u32,
    /// Rearmes que no se completaron dentro de la ventana.
    pub failed_rearms: u32,
    /// Suma de segundos reales hasta el rearme.
    pub rearm_seconds: f32,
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

    /// Tiempo medio de rearme del bloque (segundos reales).
    pub fn average_rearm_seconds(&self) -> f32 {
        if self.rearmed == 0 {
            0.0
        } else {
            self.rearm_seconds / self.rearmed as f32
        }
    }

    /// Suma otro acumulado (varios partidos en un reporte).
    pub fn accumulate(&mut self, other: &TransitionMetrics) {
        self.losses += other.losses;
        self.out_of_position_at_loss += other.out_of_position_at_loss;
        self.max_out_of_position = self.max_out_of_position.max(other.max_out_of_position);
        self.rearmed += other.rearmed;
        self.failed_rearms += other.failed_rearms;
        self.rearm_seconds += other.rearm_seconds;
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
            rearmed: 2,
            failed_rearms: 0,
            rearm_seconds: 5.0,
            counter_presses: 1,
            counter_goals_conceded: 0,
        };
        assert_eq!(a.average_out_of_position(), 3.0);
        assert_eq!(a.average_rearm_seconds(), 2.5);
        let b = TransitionMetrics {
            losses: 1,
            out_of_position_at_loss: 4,
            max_out_of_position: 5,
            rearmed: 1,
            failed_rearms: 1,
            rearm_seconds: 4.0,
            counter_presses: 1,
            counter_goals_conceded: 1,
        };
        a.accumulate(&b);
        assert_eq!(a.losses, 3);
        assert_eq!(a.max_out_of_position, 5);
        assert_eq!(a.failed_rearms, 1);
        assert_eq!(a.counter_goals_conceded, 1);
        assert!((a.average_rearm_seconds() - 3.0).abs() < 1e-6);
    }

    #[test]
    fn excess_distance_only_counts_what_is_beyond_the_tolerance() {
        let slot = Vec2::new(50.0, 34.0);
        assert_eq!(excess_distance(slot + Vec2::new(5.0, 0.0), slot, 12.0), 0.0);
        assert!((excess_distance(slot + Vec2::new(17.0, 0.0), slot, 12.0) - 5.0).abs() < 1e-6);
    }
}
