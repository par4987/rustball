//! Simulación de partido: física, IA, reglas, sustituciones y eventos.
//!
//! - `MatchEngine`: partido detallado paso a paso (jugable o simulable).
//! - `quick_simulate`: marcador rápido para temporadas.
//! - `tactics`: instrucciones de equipo y presets de estilo (Game Plan).
//! - `geometry`: medidas oficiales de la cancha.
//! - `format`: formato de partido (11v11 o fútbol reducido 4v4 estilo Rush).
//! - `emotion`: moral de equipo por eventos, con efecto leve en la decisión.

pub mod ai;
pub mod assist;
pub mod ball;
pub mod coach;
pub mod contact;
pub mod decisions;
pub mod discipline;
pub mod emotion;
pub mod engine;
pub mod events;
pub mod fitness;
pub mod format;
pub mod geometry;
pub mod injury;
pub mod input;
pub mod kits;
pub mod modifiers;
pub mod offball;
pub mod player;
pub mod playbook;
pub mod positioning;
pub mod quick;
pub mod rules;
pub mod setpiece;
pub mod skills;
pub mod spatial;
pub mod tactics;
pub mod training;
pub mod transition;

pub use ball::*;
pub use assist::*;
pub use coach::*;
pub use contact::*;
pub use discipline::*;
pub use emotion::*;
pub use engine::*;
pub use events::*;
pub use fitness::*;
pub use format::*;
pub use injury::*;
pub use input::*;
pub use kits::*;
pub use modifiers::*;
pub use player::*;
pub use playbook::*;
pub use quick::*;
pub use setpiece::*;
pub use skills::*;
pub use tactics::*;
pub use training::*;
pub use transition::*;
