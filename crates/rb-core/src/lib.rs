//! Núcleo compartido: matemática 2D, RNG determinista, JSON y fechas.
//!
//! Regla del proyecto: este crate no depende de nada externo. Todo el juego
//! debe poder compilar offline con la toolchain de Rust instalada.

pub mod geometry;
pub mod json;
pub mod math;
pub mod rng;
pub mod testing;
pub mod time;
pub mod weather;
