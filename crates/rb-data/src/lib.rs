//! Modelo de datos del juego: equipos, jugadores, competiciones y reglas.
//!
//! Todo es editable y serializable a JSON legible. La intención es que el
//! editor del juego pueda tocar cualquier campo sin tocar código.

pub mod import;
pub mod injury;
pub mod international;
pub mod jsonable;
pub mod kit;
mod league_data;
pub mod formation;
pub mod lifecycle;
pub mod model;
pub mod modern;
pub mod positions;
pub mod presets;
pub mod pyramid;
pub mod sample;
pub mod stadium;
pub mod training;
pub mod world;

pub use import::*;
pub use injury::{Injury, InjuryBook, InjuryKind, LONG_TERM_INJURY};
pub use kit::*;
pub use model::*;
pub use formation::*;
pub use positions::*;
pub use stadium::*;
pub use world::*;

// Reexport para que las macros de JSON funcionen en crates consumidores.
pub use rb_core;
