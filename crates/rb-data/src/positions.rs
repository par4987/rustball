//! Posiciones múltiples: un jugador puede rendir bien en más de un puesto.
//!
//! El modelo guarda la posición natural en [`Player::position`] y las
//! alternativas en [`Player::secondary_positions`]. Este módulo concentra:
//!
//! - la **afinidad** entre puestos ([`affinity`]), calculada con coordenadas
//!   aproximadas de la cancha;
//! - las **consultas** [`positions_of`], [`can_play`] y [`compatibility`];
//! - la **generación determinista** de secundarias coherentes que usa el mundo
//!   de ejemplo ([`sample_secondary_positions`]).
//!
//! # Rendimiento fuera del puesto natural
//!
//! [`compatibility`] es el factor por el que rinde un jugador en un puesto:
//!
//! - posición principal: `1.0` (referencia);
//! - posición secundaria declarada: la afinidad entre ambos puestos, siempre
//!   menor que `1.0` (típicamente `0.80..0.97`, ver [`COHERENT_MIN_AFFINITY`]).
//!   Es el factor documentado de rendimiento reducido: un `LB` con `LMF` como
//!   secundaria rinde `0.85` (15% menos) cuando juega de `LMF`;
//! - puesto no declarado: `0.0` (no lo puede jugar).
//!
//! El motor de partido puede multiplicar su valoración por este factor sin
//! tocar el modelo: el dato vive en `rb-data`.

use crate::model::{Player, Position};

/// Máximo de posiciones secundarias que acepta el editor/`World` (4).
pub const MAX_SECONDARY_POSITIONS: usize = 4;

/// Máximo de posiciones secundarias que genera el mundo de ejemplo.
pub const GENERATED_SECONDARY_MAX: usize = 3;

/// Afinidad mínima para considerar coherente una posición secundaria.
///
/// Por debajo de este valor el puesto no se genera ni se considera un buen
/// encaje: son puestos de otra línea y otra banda.
pub const COHERENT_MIN_AFFINITY: f32 = 0.80;

/// Coordenadas aproximadas de cada puesto: `x` = profundidad (0 arco propio a
/// 4 arco rival), `y` = banda (-0.9 izquierda, 0 centro, 0.9 derecha).
///
/// El arquero queda en el origen; defensores, mediocampistas y delanteros se
/// separan por línea y los carrileros por banda.
pub fn position_coordinates(position: Position) -> (f32, f32) {
    match position {
        Position::Gk => (0.0, 0.0),
        Position::Cb => (1.0, 0.0),
        Position::Lb => (1.1, -0.9),
        Position::Rb => (1.1, 0.9),
        Position::Dmf => (2.0, 0.0),
        Position::Cmf => (2.5, 0.0),
        Position::Lmf => (2.6, -0.9),
        Position::Rmf => (2.6, 0.9),
        Position::Amf => (3.0, 0.0),
        Position::Lwf => (3.5, -0.9),
        Position::Rwf => (3.5, 0.9),
        Position::Ss => (3.7, 0.0),
        Position::Cf => (4.0, 0.0),
    }
}

/// Distancia entre dos puestos en la cancha, pesando la banda 1.5 veces más
/// que la profundidad: cambiar de banda cuesta más que adelantarse una línea.
pub fn position_distance(a: Position, b: Position) -> f32 {
    let (ax, ay) = position_coordinates(a);
    let (bx, by) = position_coordinates(b);
    let dx = ax - bx;
    let dy = (ay - by) * 1.5;
    (dx * dx + dy * dy).sqrt()
}

/// Afinidad entre dos puestos, `0.0..=1.0`, simétrica y con `affinity(p, p) = 1`.
///
/// Sale de la distancia en la cancha: `1 - 0.10 * distancia`, con piso
/// [`COHERENT_MIN_AFFINITY`] para puestos de campo. Arquero contra jugador de
/// campo se trata aparte: son puestos incompatibles (`0.45`/`0.50`).
pub fn affinity(a: Position, b: Position) -> f32 {
    if a == b {
        return 1.0;
    }
    if a.is_goalkeeper() != b.is_goalkeeper() {
        // Un arquero puede jugar de campo sólo de forma excepcional.
        return 0.50;
    }
    (1.0 - 0.10 * position_distance(a, b)).clamp(COHERENT_MIN_AFFINITY, 1.0)
}

/// Puestos secundarios coherentes con `position`, del más afin al menos.
///
/// Lista estática (sin RNG): la usan la generación del mundo de ejemplo y
/// cualquier editor que quiera ofrecer alternativas razonables.
pub fn coherent_positions(position: Position) -> &'static [Position] {
    match position {
        Position::Gk => &[],
        Position::Cb => &[Position::Dmf, Position::Lb, Position::Rb],
        Position::Lb => &[Position::Lmf, Position::Cb, Position::Dmf],
        Position::Rb => &[Position::Rmf, Position::Cb, Position::Dmf],
        Position::Dmf => &[Position::Cmf, Position::Cb, Position::Amf],
        Position::Cmf => &[Position::Dmf, Position::Amf, Position::Lmf, Position::Rmf],
        Position::Lmf => &[Position::Lwf, Position::Cmf, Position::Lb],
        Position::Rmf => &[Position::Rwf, Position::Cmf, Position::Rb],
        Position::Amf => &[Position::Cmf, Position::Ss, Position::Lwf, Position::Rwf],
        Position::Lwf => &[Position::Lmf, Position::Amf, Position::Cf],
        Position::Rwf => &[Position::Rmf, Position::Amf, Position::Cf],
        Position::Ss => &[Position::Cf, Position::Amf, Position::Cmf],
        Position::Cf => &[Position::Ss, Position::Lwf, Position::Rwf],
    }
}

/// Posiciones en las que puede jugar un jugador: la principal primero y
/// después las secundarias, sin repetir la principal ni duplicados.
pub fn positions_of(player: &Player) -> Vec<Position> {
    let mut out = vec![player.position];
    for position in &player.secondary_positions {
        if *position != player.position && !out.contains(position) {
            out.push(*position);
        }
    }
    out
}

/// ¿Puede jugar en `position`? Es la principal o una secundaria declarada.
pub fn can_play(player: &Player, position: Position) -> bool {
    position == player.position || player.secondary_positions.contains(&position)
}

/// Factor de rendimiento del jugador en `position` (ver la nota del módulo).
pub fn compatibility(player: &Player, position: Position) -> f32 {
    if position == player.position {
        return 1.0;
    }
    if player.secondary_positions.contains(&position) {
        affinity(player.position, position)
    } else {
        0.0
    }
}

/// Mezcla de 64 bits (SplitMix64): hash estable entre plataformas y versiones.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Genera 0..=[`GENERATED_SECONDARY_MAX`] posiciones secundarias coherentes
/// para `primary`, de forma determinista a partir de `seed`.
///
/// No usa ningún RNG del mundo: es una función pura de `(primary, seed)`.
/// El mundo de ejemplo la llama al final con el id del jugador como semilla,
/// así que agregar posiciones múltiples no altera el resto del contenido.
pub fn sample_secondary_positions(primary: Position, seed: u64) -> Vec<Position> {
    let candidates = coherent_positions(primary);
    if candidates.is_empty() {
        return Vec::new();
    }
    let mut state = mix(seed ^ ((primary.index() as u64) << 32) ^ 0x5EED_2017);
    let count = (mix(state) as usize) % (GENERATED_SECONDARY_MAX + 1);
    let count = count.min(candidates.len());

    // Mezcla determinista (Fisher-Yates con el hash) para que dos jugadores del
    // mismo puesto no reciban siempre exactamente las mismas secundarias.
    let mut pool = candidates.to_vec();
    for i in (1..pool.len()).rev() {
        state = mix(state);
        let j = (state % (i as u64 + 1)) as usize;
        pool.swap(i, j);
    }
    pool.truncate(count);
    // Las más afines primero: `positions_of` las muestra en ese orden.
    pool.sort_by(|a, b| {
        affinity(primary, *b)
            .partial_cmp(&affinity(primary, *a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    pool
}

impl Player {
    /// Posiciones del jugador: principal primero y luego las secundarias.
    pub fn positions(&self) -> Vec<Position> {
        positions_of(self)
    }

    /// ¿Puede jugar en `position`?
    pub fn can_play(&self, position: Position) -> bool {
        can_play(self, position)
    }

    /// Factor de rendimiento en `position` (1.0 en la principal).
    pub fn compatibility(&self, position: Position) -> f32 {
        compatibility(self, position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Attributes, Foot, PlayerId};

    fn player(position: Position, secondary: &[Position]) -> Player {
        Player {
            id: PlayerId(1),
            name: "Prueba".into(),
            shirt_name: "PRUEBA".into(),
            number: 7,
            position,
            secondary_positions: secondary.to_vec(),
            age: 25,
            nationality: "AR".into(),
            foot: Foot::Right,
            height_cm: 180,
            weight_kg: 75,
            attributes: Attributes::default(),
            team: None,
            condition: 100,
            form: 0,
        }
    }

    #[test]
    fn affinity_is_symmetric_and_bounded() {
        for a in Position::ALL {
            assert_eq!(affinity(a, a), 1.0);
            for b in Position::ALL {
                let ab = affinity(a, b);
                let ba = affinity(b, a);
                assert!((ab - ba).abs() < f32::EPSILON, "{a:?}/{b:?}");
                assert!((0.0..=1.0).contains(&ab), "{a:?}/{b:?} = {ab}");
                if a.is_goalkeeper() != b.is_goalkeeper() {
                    assert!(ab < 0.6, "arquero vs campo: {a:?}/{b:?} = {ab}");
                }
            }
        }
    }

    #[test]
    fn coherent_positions_are_close_and_never_the_primary() {
        for position in Position::ALL {
            for candidate in coherent_positions(position) {
                assert_ne!(*candidate, position);
                assert!(
                    affinity(position, *candidate) >= COHERENT_MIN_AFFINITY,
                    "{position:?} -> {candidate:?}"
                );
                assert!(
                    (position.line() as i8 - candidate.line() as i8).abs() <= 1,
                    "puestos de líneas vecinas: {position:?} -> {candidate:?}"
                );
            }
        }
        assert!(coherent_positions(Position::Gk).is_empty());
    }

    #[test]
    fn positions_of_lists_primary_first_without_duplicates() {
        let p = player(
            Position::Cmf,
            &[Position::Amf, Position::Cmf, Position::Dmf],
        );
        assert_eq!(
            p.positions(),
            vec![Position::Cmf, Position::Amf, Position::Dmf]
        );
    }

    #[test]
    fn can_play_and_compatibility_agree_with_the_model() {
        let p = player(Position::Lb, &[Position::Lmf, Position::Cb]);
        assert!(p.can_play(Position::Lb));
        assert!(p.can_play(Position::Lmf));
        assert!(!p.can_play(Position::Cf));
        assert_eq!(p.compatibility(Position::Lb), 1.0);
        let secondary = p.compatibility(Position::Lmf);
        assert!(secondary > 0.5 && secondary < 1.0, "{secondary}");
        assert_eq!(p.compatibility(Position::Cf), 0.0);
    }

    #[test]
    fn a_weird_secondary_still_counts_but_with_low_affinity() {
        // El dato lo permite, pero el rendimiento cae fuerte.
        let p = player(Position::Gk, &[Position::Cf]);
        assert!(p.can_play(Position::Cf));
        assert!(p.compatibility(Position::Cf) < 0.6);
    }

    #[test]
    fn sample_generation_is_deterministic_and_within_bounds() {
        for position in Position::ALL {
            for seed in 0..200u64 {
                let a = sample_secondary_positions(position, seed);
                let b = sample_secondary_positions(position, seed);
                assert_eq!(a, b);
                assert!(a.len() <= GENERATED_SECONDARY_MAX);
                assert!(!a.contains(&position));
                let mut unique = a.clone();
                unique.sort();
                unique.dedup();
                assert_eq!(unique.len(), a.len(), "sin repetidas");
                for secondary in &a {
                    assert!(coherent_positions(position).contains(secondary));
                }
            }
        }
        assert!(sample_secondary_positions(Position::Gk, 42).is_empty());
    }

    #[test]
    fn sample_generation_uses_every_count_from_zero_to_three() {
        let mut counts = [0usize; GENERATED_SECONDARY_MAX + 1];
        for seed in 0..500u64 {
            counts[sample_secondary_positions(Position::Cmf, seed).len()] += 1;
        }
        for (count, times) in counts.iter().enumerate() {
            assert!(
                *times > 0,
                "el mundo debe generar {count} secundarias alguna vez"
            );
        }
    }

    #[test]
    fn sample_generation_varies_between_players_of_the_same_position() {
        let first: Vec<_> = (0..20)
            .map(|seed| sample_secondary_positions(Position::Cf, seed))
            .collect();
        let distinct: std::collections::BTreeSet<_> = first
            .iter()
            .map(|positions| format!("{positions:?}"))
            .collect();
        assert!(distinct.len() > 1, "no todos iguales: {distinct:?}");
    }
}
