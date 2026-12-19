//! Geometría de la cancha, reexportada desde `rb-core`.
//!
//! Las medidas reglamentarias y [`PitchGeometry`] viven en
//! [`rb_core::geometry`] porque también las usa la presentación (`rb-render`,
//! que no depende de `rb-sim`). Este módulo mantiene la ruta histórica
//! `rb_sim::geometry::…` para no romper a sus consumidores.

pub use rb_core::geometry::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reexports_the_shared_geometry() {
        // La ruta de rb-sim es exactamente la de rb-core: mismo tipo, mismas
        // medidas. Si alguien vuelve a duplicar la geometría acá, esto falla.
        let small: PitchGeometry = PitchGeometry::for_players(4);
        assert_eq!(small, rb_core::geometry::PitchGeometry::for_players(4));
        assert!(small.length < PITCH_LENGTH && small.width < PITCH_WIDTH);
    }
}
