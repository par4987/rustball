//! Escala de hinchada: cuánto llena el estadio y cómo se traduce a la mezcla.
//!
//! La escala es un valor en [0, 1] que la app puede derivar de la capacidad del
//! estadio (ver [`crowd_scale_for_capacity`]) o fijar a mano. Modula el ambiente
//! de tribuna y los cantos: a mayor escala, más presencia, más capas y más
//! dinámica; a menor escala, un estadio más íntimo.
//!
//! La referencia es [`DEFAULT_CROWD_SCALE`] (cancha llena): ahí los pesos valen
//! 1 y la mezcla es exactamente la de siempre.

use crate::CrowdMood;

/// Escala por defecto: cancha llena, la mezcla de referencia.
pub const DEFAULT_CROWD_SCALE: f32 = 1.0;

/// Capacidad de un estadio lleno, para derivar la escala de una capacidad.
///
/// Es la referencia de [`crowd_scale_for_capacity`]: estadios más grandes
/// saturan en 1.0 y los más chicos quedan proporcionalmente abajo.
pub const REFERENCE_STADIUM_CAPACITY: u32 = 60_000;

/// Recorta una escala al rango [0, 1].
///
/// Un NaN cae al default: una escala inválida nunca debe envenenar la mezcla.
/// Los infinitos se recortan como cualquier valor fuera de rango.
pub fn clamp_crowd_scale(scale: f32) -> f32 {
    if scale.is_nan() {
        DEFAULT_CROWD_SCALE
    } else {
        scale.clamp(0.0, 1.0)
    }
}

/// Deriva la escala de hinchada de la capacidad del estadio.
///
/// Es lineal contra [`REFERENCE_STADIUM_CAPACITY`] y queda recortada: un
/// estadio vacío da 0 y uno de la referencia (o más grande) da 1. Así "más
/// estadio" siempre suena a más hinchada.
pub fn crowd_scale_for_capacity(capacity: u32) -> f32 {
    (capacity as f32 / REFERENCE_STADIUM_CAPACITY as f32).clamp(0.0, 1.0)
}

/// Recorta el índice de tensión del público a [0, 1].
///
/// Un NaN cae a 0 (sin tensión extra): un valor inválido nunca debe envenenar
/// la mezcla.
pub fn clamp_crowd_tension(tension: f32) -> f32 {
    if tension.is_nan() {
        0.0
    } else {
        tension.clamp(0.0, 1.0)
    }
}

/// Forma que el índice de tensión le da al murmullo de la tribuna.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TensionShape {
    /// Ganancia del murmullo (más tensión = más volumen).
    pub gain: f32,
    /// Realce de agudos sobre el murmullo (más tensión = más agudeza).
    pub sharpness: f32,
}

/// Traduce el índice de tensión a la mezcla de tribuna.
///
/// En 0 es neutro (ganancia 1, sin realce): la mezcla queda igual que sin la
/// API. Con más tensión la hinchada murmura más fuerte y más agudo
/// (expectativa contenida); el canto baja por separado en el mezclador.
pub(crate) fn tension_shape(tension: f32) -> TensionShape {
    let t = clamp_crowd_tension(tension);
    TensionShape {
        gain: 1.0 + 0.35 * t,
        sharpness: 1.5 * t,
    }
}

/// Cómo se reparte una escala en la mezcla de tribuna y canto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CrowdShape {
    /// Peso de cada capa de ambiente (tranquilo, ataque, gol).
    pub layers: [f32; CrowdMood::COUNT],
    /// Peso del canto de tribuna.
    pub chant: f32,
}

/// Traduce la escala a pesos de mezcla.
///
/// En 1.0 todos los pesos valen 1 (identidad). Al bajar la escala:
/// - cae la presencia general (piso del 35 %: un estadio vacío igual tiene eco);
/// - las capas de ataque y gol caen más rápido que la base, porque necesitan
///   más gente para sostenerse: menos capas y menos contraste (dinámica);
/// - el canto necesita tribuna que lo siga, así que también baja, pero menos
///   que el ambiente: en un estadio chico se escucha más la voz que el murmullo.
pub(crate) fn crowd_shape(scale: f32) -> CrowdShape {
    let s = clamp_crowd_scale(scale);
    // Escrito como "1 menos lo que falta" para que en escala 1 los pesos sean
    // exactamente 1 (la mezcla por defecto queda bit a bit igual que antes).
    let missing = 1.0 - s;
    let presence = 1.0 - 0.65 * missing;
    let density = [1.0, 1.0 - 0.8 * missing, 1.0 - 0.9 * missing];
    let mut layers = [0.0; CrowdMood::COUNT];
    for (layer, weight) in layers.iter_mut().zip(density.iter()) {
        *layer = presence * weight;
    }
    CrowdShape {
        layers,
        chant: 1.0 - 0.5 * missing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_is_clamped() {
        assert_eq!(clamp_crowd_scale(-3.0), 0.0);
        assert_eq!(clamp_crowd_scale(7.0), 1.0);
        assert_eq!(clamp_crowd_scale(0.25), 0.25);
        assert_eq!(clamp_crowd_scale(f32::NEG_INFINITY), 0.0);
        assert_eq!(clamp_crowd_scale(f32::INFINITY), 1.0);
        assert_eq!(clamp_crowd_scale(f32::NAN), DEFAULT_CROWD_SCALE);
    }

    #[test]
    fn default_scale_is_the_reference() {
        assert_eq!(DEFAULT_CROWD_SCALE, 1.0);
        let shape = crowd_shape(DEFAULT_CROWD_SCALE);
        assert_eq!(
            shape.layers,
            [1.0; CrowdMood::COUNT],
            "el default no es neutro por capa"
        );
        assert_eq!(shape.chant, 1.0, "el default no es neutro para el canto");
    }

    #[test]
    fn shape_grows_with_the_scale() {
        let mut previous = crowd_shape(0.0);
        for step in 1..=20 {
            let shape = crowd_shape(step as f32 / 20.0);
            for (now, before) in shape.layers.iter().zip(previous.layers.iter()) {
                assert!(now >= before, "una capa bajó al subir la escala");
            }
            let now: f32 = shape.layers.iter().sum();
            let before: f32 = previous.layers.iter().sum();
            assert!(now > before, "la tribuna no creció al subir la escala");
            assert!(shape.chant > previous.chant);
            previous = shape;
        }
    }

    #[test]
    fn bigger_scale_sustains_more_layers() {
        // La capa de gol pesa cada vez más contra la capa base: un estadio
        // lleno sostiene capas que uno chico no.
        let small = crowd_shape(0.2);
        let full = crowd_shape(1.0);
        assert!(
            full.layers[2] / full.layers[0] > small.layers[2] / small.layers[0],
            "el estadio chico no tiene menos capas"
        );
        assert!(small.layers[0] > 0.0, "el estadio chico quedó mudo");
    }

    #[test]
    fn capacity_maps_to_scale_monotonically() {
        assert_eq!(crowd_scale_for_capacity(0), 0.0);
        assert_eq!(crowd_scale_for_capacity(REFERENCE_STADIUM_CAPACITY), 1.0);
        assert_eq!(crowd_scale_for_capacity(u32::MAX), 1.0);
        let mut previous = -1.0;
        for capacity in [0, 5_000, 20_000, 30_000, 45_000, 60_000, 90_000] {
            let scale = crowd_scale_for_capacity(capacity);
            assert!(scale >= previous, "la escala bajó al subir la capacidad");
            previous = scale;
        }
        assert!(
            (crowd_scale_for_capacity(30_000) - 0.5).abs() < 1e-6,
            "la mitad de la capacidad debería ser la mitad de la escala"
        );
    }

    #[test]
    fn tension_is_clamped_and_monotone() {
        assert_eq!(clamp_crowd_tension(-1.0), 0.0);
        assert_eq!(clamp_crowd_tension(2.0), 1.0);
        assert_eq!(clamp_crowd_tension(f32::NAN), 0.0);
        assert_eq!(clamp_crowd_tension(0.4), 0.4);
        let neutral = tension_shape(0.0);
        assert_eq!(neutral.gain, 1.0, "el default debe ser neutro");
        assert_eq!(neutral.sharpness, 0.0, "el default no debe agudizar");
        let mut previous = neutral;
        for step in 1..=20 {
            let shape = tension_shape(step as f32 / 20.0);
            assert!(shape.gain > previous.gain, "la ganancia no creció");
            assert!(shape.sharpness > previous.sharpness, "la agudeza no creció");
            assert!((1.0..=1.35).contains(&shape.gain), "ganancia fuera de rango");
            assert!(
                (0.0..=1.5).contains(&shape.sharpness),
                "agudeza fuera de rango"
            );
            previous = shape;
        }
    }
}
