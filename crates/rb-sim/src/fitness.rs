//! Cansancio por jugador: gasto de energía según el esfuerzo y la resistencia,
//! recuperación al caminar o parar y merma del rendimiento por fatiga.
//!
//! El motor llama a estas funciones puras por cada paso de juego: así el gasto
//! (correr, esprintar, acelerar, frenar) y la recuperación son deterministas y
//! se pueden probar sin simular un partido.
//!
//! La energía actual vive en [`crate::player::MatchPlayer::stamina`] (0..1) y
//! la resistencia del jugador es su atributo `stamina` (1..99): el resistente
//! gasta menos y se recupera más rápido.

/// Gasto base por segundo de juego a esfuerzo máximo con resistencia neutra.
pub const DRAIN_FULL_EFFORT: f32 = 0.00034;
/// Cuánto más gasta un sprint que una carrera al mismo esfuerzo percibido.
pub const SPRINT_DRAIN_FACTOR: f32 = 1.6;
/// Peso de la aceleración/frenada en el gasto: un cambio de ritmo cuesta.
pub const ACCEL_DRAIN_FACTOR: f32 = 0.06;
/// Recuperación por segundo caminando (esfuerzo apenas por encima de cero).
pub const WALK_RECOVERY: f32 = 0.00011;
/// Recuperación por segundo parado.
pub const REST_RECOVERY: f32 = 0.00028;
/// Esfuerzo por debajo del cual el jugador recupera energía (trote suave).
pub const RECOVERY_EFFORT: f32 = 0.30;

/// Resistencia normalizada 0..1 (atributo 1..99).
pub fn endurance01(endurance: u8) -> f32 {
    (endurance.clamp(1, 99) as f32 - 1.0) / 98.0
}

/// Factor de gasto por resistencia: el de resistencia baja gasta hasta ~1,6x
/// más que la media; el de resistencia alta, ~0,55x.
pub fn endurance_drain_factor(endurance: u8) -> f32 {
    1.6 - endurance01(endurance) * 1.05
}

/// Factor de recuperación por resistencia: el resistente recupera hasta 1,5x
/// más rápido que el que no lo es.
pub fn endurance_recovery_factor(endurance: u8) -> f32 {
    0.65 + endurance01(endurance) * 0.85
}

/// Gasto de energía de un paso (`seconds` = segundos de juego transcurridos).
///
/// - `effort`: velocidad actual sobre velocidad máxima (0..1).
/// - `sprint`: el jugador va a fondo.
/// - `accel`: módulo de la aceleración aplicada (m/s²), sea acelerar o frenar.
/// - `endurance`: atributo de resistencia (1..99).
pub fn drain(effort: f32, sprint: bool, accel: f32, endurance: u8, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        return 0.0;
    }
    let effort = effort.clamp(0.0, 1.0);
    // El gasto crece con el cuadrado del esfuerzo: trotar es barato, esprintar
    // es caro.
    let sprint_factor = if sprint {
        1.0 + (SPRINT_DRAIN_FACTOR - 1.0) * effort
    } else {
        1.0
    };
    // Acelerar y frenar gasta extra: cada m/s² aplicado pesa sobre el gasto base.
    let accel_factor = 1.0 + accel.max(0.0) * ACCEL_DRAIN_FACTOR;
    DRAIN_FULL_EFFORT
        * effort
        * effort
        * sprint_factor
        * accel_factor
        * endurance_drain_factor(endurance)
        * seconds
}

/// Recuperación de energía de un paso: al trotar suave, caminar o pararse.
///
/// Con esfuerzo alto no hay recuperación (el jugador sigue gastando).
pub fn recovery(effort: f32, endurance: u8, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        return 0.0;
    }
    if effort >= RECOVERY_EFFORT {
        return 0.0;
    }
    let effort = effort.max(0.0);
    let walk = effort / RECOVERY_EFFORT;
    // Parado se recupera más que caminando; caminar más que trotando.
    let base = REST_RECOVERY + (WALK_RECOVERY - REST_RECOVERY) * walk;
    base * endurance_recovery_factor(endurance) * seconds
}

/// Factor de velocidad máxima por fatiga (1.0 fresco, 0.55 agotado).
///
/// Es la misma curva que usaba el motor antes de separar el modelo: el cansancio
/// reduce la velocidad punta de forma lineal.
pub fn speed_factor(stamina: f32) -> f32 {
    0.55 + 0.45 * stamina.clamp(0.0, 1.0)
}

/// Factor de aceleración por fatiga (1.0 fresco, ~0.58 agotado): al cansado le
/// cuesta más arrancar y más frenar.
pub fn acceleration_factor(stamina: f32) -> f32 {
    let t = stamina.clamp(0.0, 1.0);
    0.58 + 0.42 * t.powf(0.7)
}

/// Factor de error de pase/remate (1.0 fresco, hasta ~1.7 agotado): multiplica
/// el error angular, así el cansado reparte peor.
pub fn error_factor(stamina: f32) -> f32 {
    1.0 + (1.0 - stamina.clamp(0.0, 1.0)).powi(2) * 0.7
}

/// Factor de demora de decisión (1.0 fresco, hasta ~1.55 agotado): el cansado
/// reacciona y elige más tarde.
pub fn decision_delay_factor(stamina: f32) -> f32 {
    1.0 + (1.0 - stamina.clamp(0.0, 1.0)).powi(2) * 0.55
}

/// Recuperación en el entretiempo (0..1 de energía): el resistente descansa
/// mejor.
pub fn half_time_recovery(endurance: u8) -> f32 {
    0.14 + endurance01(endurance) * 0.10
}

/// Urgencia de rotación de un jugador (0..1): el cansado y poco resistente es
/// el primero que la IA saca.
pub fn rotation_urgency(stamina: f32, endurance: u8) -> f32 {
    let fatigue = 1.0 - stamina.clamp(0.0, 1.0);
    let susceptibility = 0.7 + (1.0 - endurance01(endurance)) * 0.6;
    (fatigue * susceptibility).clamp(0.0, 1.0)
}

/// Umbral de urgencia a partir del cual la IA rota al jugador.
pub const ROTATION_THRESHOLD: f32 = 0.55;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprint_costs_more_than_a_jog() {
        let endurance = 60;
        let jog = drain(0.55, false, 0.0, endurance, 1.0);
        let sprint = drain(0.55, true, 0.0, endurance, 1.0);
        assert!(
            sprint > jog * 1.25,
            "el sprint debe gastar bastante más: {sprint} vs {jog}"
        );
        // Correr gasta más que trotar y trotar más que caminar.
        assert!(drain(0.8, false, 0.0, endurance, 1.0) > jog);
        assert!(drain(0.2, false, 0.0, endurance, 1.0) < jog);
    }

    #[test]
    fn accelerating_and_braking_cost_extra() {
        let endurance = 60;
        let cruise = drain(0.6, false, 0.0, endurance, 1.0);
        let burst = drain(0.6, false, 9.0, endurance, 1.0);
        assert!(
            burst > cruise,
            "acelerar/frenar debe gastar más: {burst} vs {cruise}"
        );
    }

    #[test]
    fn high_endurance_drains_less_and_recovers_more() {
        let low = 25;
        let high = 92;
        let low_drain = drain(0.8, true, 5.0, low, 1.0);
        let high_drain = drain(0.8, true, 5.0, high, 1.0);
        assert!(
            low_drain > high_drain * 1.6,
            "diferencia notable de gasto: {low_drain} vs {high_drain}"
        );
        let low_recovery = recovery(0.1, low, 1.0);
        let high_recovery = recovery(0.1, high, 1.0);
        assert!(
            high_recovery > low_recovery * 1.5,
            "diferencia notable de recuperación: {high_recovery} vs {low_recovery}"
        );
        assert!(half_time_recovery(high) > half_time_recovery(low));
    }

    #[test]
    fn running_does_not_recover_and_walking_recovers_less_than_resting() {
        assert_eq!(recovery(0.9, 60, 1.0), 0.0);
        let walking = recovery(0.25, 60, 1.0);
        let resting = recovery(0.0, 60, 1.0);
        assert!(walking > 0.0 && resting > walking);
    }

    #[test]
    fn fatigue_degrades_every_skill() {
        let fresh = 1.0;
        let tired = 0.25;
        assert!(speed_factor(fresh) > speed_factor(tired));
        assert!(acceleration_factor(fresh) > acceleration_factor(tired));
        assert!(error_factor(fresh) < error_factor(tired));
        assert!(decision_delay_factor(fresh) < decision_delay_factor(tired));
        // Un fresco no arrastra penalidad.
        assert_eq!(error_factor(fresh), 1.0);
        assert_eq!(decision_delay_factor(fresh), 1.0);
    }

    #[test]
    fn rotation_picks_the_tired_and_less_enduring_first() {
        let tired_low = rotation_urgency(0.35, 25);
        let tired_high = rotation_urgency(0.35, 92);
        let fresh = rotation_urgency(0.95, 25);
        assert!(tired_low > tired_high, "{tired_low} vs {tired_high}");
        assert!(tired_high > fresh);
        assert!(tired_low >= ROTATION_THRESHOLD);
        assert!(fresh < ROTATION_THRESHOLD);
    }
}
