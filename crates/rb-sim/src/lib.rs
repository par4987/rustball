//! Simulación de partido: física, IA, reglas, sustituciones y eventos.
//!
//! - `MatchEngine`: partido detallado paso a paso (jugable o simulable).
//! - `quick_simulate`: marcador rápido para temporadas.
//! - `geometry`: medidas oficiales de la cancha.

pub mod ai;
pub mod ball;
pub mod engine;
pub mod events;
pub mod geometry;
pub mod input;
pub mod player;
pub mod quick;
pub mod rules;
pub mod training;

pub use ball::*;
pub use engine::*;
pub use events::*;
pub use input::*;
pub use player::*;
pub use quick::*;
pub use training::*;
