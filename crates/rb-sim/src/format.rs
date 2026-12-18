//! Formato de partido: 11v11 reglamentario o fútbol reducido (Rush/Rematch).
//!
//! [`MatchFormat`] es la única perilla que necesita el motor para jugar un
//! partido reducido: define cuántos jugadores van por lado, la cancha escalada
//! ([`crate::geometry::PitchGeometry`]) y las reglas simplificadas del modo
//! (sin offside, reinicios rápidos, sin barrera y tiro libre directo). El
//! formato por defecto es 11v11, así que todo el comportamiento histórico
//! queda intacto.
//!
//! Los interruptores de reglas que el usuario ya puede tocar siguen viviendo en
//! [`MatchModifiers`]: el formato sólo fija lo propio del modo reducido y deja
//! el resto (faltas, tarjetas, laterales, balón) como venga configurado.
//!
//! ```
//! use rb_sim::geometry::PitchGeometry;
//! use rb_sim::MatchFormat;
//!
//! let eleven = MatchFormat::default();
//! assert_eq!(eleven.per_side(), 11);
//! assert_eq!(eleven.pitch(), PitchGeometry::STANDARD);
//!
//! let rush = MatchFormat::rush();
//! assert_eq!(rush.per_side(), 4);
//! assert!(rush.is_small_sided());
//! assert!(rush.pitch().length < 105.0);
//! ```

use crate::geometry::PitchGeometry;
use crate::modifiers::MatchModifiers;

/// Mínimo de jugadores por lado que admite un formato reducido (arqueros
/// incluidos).
pub const MIN_PER_SIDE: u8 = 2;
/// Máximo de jugadores por lado de un formato reducido.
pub const MAX_PER_SIDE: u8 = 7;
/// Lado por defecto del modo Rush: 4v4.
pub const RUSH_PER_SIDE: u8 = 4;

/// Formato de un partido: 11v11 o reducido con N por lado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MatchFormat {
    /// Partido reglamentario de 11 por lado con cancha de 105 x 68.
    #[default]
    ElevenASide,
    /// Fútbol reducido: N jugadores por lado (arqueros incluidos) en cancha
    /// escalada y con reglas simplificadas.
    SmallSided { per_side: u8 },
}

impl MatchFormat {
    /// Formato Rush por defecto: 4v4.
    pub const fn rush() -> Self {
        MatchFormat::SmallSided {
            per_side: RUSH_PER_SIDE,
        }
    }

    /// Formato reducido con `per_side` jugadores por lado, acotado al rango
    /// válido ([`MIN_PER_SIDE`]..=[`MAX_PER_SIDE`]).
    pub fn small_sided(per_side: u8) -> Self {
        MatchFormat::SmallSided {
            per_side: per_side.clamp(MIN_PER_SIDE, MAX_PER_SIDE),
        }
    }

    /// Jugadores por lado en cancha (arqueros incluidos).
    pub fn per_side(self) -> usize {
        match self {
            MatchFormat::ElevenASide => 11,
            MatchFormat::SmallSided { per_side } => {
                per_side.clamp(MIN_PER_SIDE, MAX_PER_SIDE) as usize
            }
        }
    }

    /// ¿Es un formato reducido?
    pub fn is_small_sided(self) -> bool {
        matches!(self, MatchFormat::SmallSided { .. })
    }

    /// Etiqueta corta: `11v11`, `4v4`, ...
    pub fn label(self) -> String {
        let n = self.per_side();
        format!("{n}v{n}")
    }

    /// Cancha del formato: reglamentaria en 11v11, escalada en reducido.
    pub fn pitch(self) -> PitchGeometry {
        PitchGeometry::for_players(self.per_side())
    }

    /// Reinicios rápidos: saques y córners se ponen en juego sin esperas largas.
    pub fn quick_restarts(self) -> bool {
        self.is_small_sided()
    }

    /// ¿Se arma barrera en los tiros libres? En reducido no hay barrera.
    pub fn wall_enabled(self) -> bool {
        !self.is_small_sided()
    }

    /// ¿Todo tiro libre es directo? En reducido se patea directo al arco.
    pub fn direct_free_kicks(self) -> bool {
        self.is_small_sided()
    }

    /// Aplica las reglas fijas del formato sobre los modificadores que eligió
    /// el usuario: el modo reducido siempre juega sin offside; faltas,
    /// tarjetas, laterales y balón quedan como vengan configurados.
    pub fn prepare_modifiers(self, modifiers: MatchModifiers) -> MatchModifiers {
        if self.is_small_sided() {
            modifiers.with_offside(false)
        } else {
            modifiers
        }
    }

    /// Modificadores por defecto del formato (reglas estándar salvo las fijas
    /// del reducido).
    pub fn default_modifiers(self) -> MatchModifiers {
        self.prepare_modifiers(MatchModifiers::standard())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_the_regulation_eleven() {
        let format = MatchFormat::default();
        assert_eq!(format, MatchFormat::ElevenASide);
        assert_eq!(format.per_side(), 11);
        assert!(!format.is_small_sided());
        assert_eq!(format.pitch(), PitchGeometry::STANDARD);
        assert_eq!(format.label(), "11v11");
        assert!(!format.quick_restarts());
        assert!(format.wall_enabled());
        assert!(!format.direct_free_kicks());
        assert!(format.default_modifiers().offside_enabled);
    }

    #[test]
    fn rush_is_four_a_side_with_simplified_rules() {
        let format = MatchFormat::rush();
        assert_eq!(format, MatchFormat::SmallSided { per_side: 4 });
        assert_eq!(format.per_side(), 4);
        assert!(format.is_small_sided());
        assert!(format.pitch().length < 105.0);
        assert_eq!(format.label(), "4v4");
        assert!(format.quick_restarts());
        assert!(!format.wall_enabled());
        assert!(format.direct_free_kicks());
        let modifiers = format.default_modifiers();
        assert!(modifiers.offside_disabled());
        // Faltas y tarjetas siguen a cargo del usuario.
        assert!(modifiers.fouls_enabled);
        assert!(modifiers.cards_enabled);
        let without_fouls = format.prepare_modifiers(
            MatchModifiers::standard()
                .with_fouls(false)
                .with_cards(false),
        );
        assert!(!without_fouls.fouls_enabled);
        assert!(!without_fouls.cards_enabled);
        assert!(without_fouls.offside_disabled());
    }

    #[test]
    fn per_side_is_clamped_to_the_supported_range() {
        assert_eq!(
            MatchFormat::small_sided(0).per_side(),
            MIN_PER_SIDE as usize
        );
        assert_eq!(
            MatchFormat::small_sided(99).per_side(),
            MAX_PER_SIDE as usize
        );
        assert_eq!(MatchFormat::small_sided(5).per_side(), 5);
    }
}
