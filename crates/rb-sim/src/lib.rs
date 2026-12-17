//! Simulación de partido: física, IA, reglas, sustituciones y eventos.
//!
//! - `MatchEngine`: partido detallado paso a paso (jugable o simulable).
//! - `quick_simulate`: marcador rápido para temporadas.
//! - `tactics`: instrucciones de equipo y presets de estilo (Game Plan).
//! - `geometry`: medidas oficiales de la cancha.

pub mod ai;
pub mod ball;
pub mod coach;
pub mod decisions;
pub mod engine;
pub mod events;
pub mod geometry;
pub mod input;
pub mod kits;
pub mod offball;
pub mod player;
pub mod positioning;
pub mod quick;
pub mod rules;
pub mod setpiece;
pub mod spatial;
pub mod tactics;
pub mod training;

pub use ball::*;
pub use coach::*;
pub use engine::*;
pub use events::*;
pub use input::*;
pub use kits::*;
pub use player::*;
pub use quick::*;
pub use setpiece::*;
pub use tactics::*;
pub use training::*;
