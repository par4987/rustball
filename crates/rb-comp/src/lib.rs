//! Motor de competiciones: fixtures, tablas, cuadros y formatos custom.
//!
//! Este crate no simula partidos: recibe resultados ya jugados y mantiene el
//! estado de la competición (posiciones, clasificados, llaves).

pub mod custom;
pub mod fixtures;
pub mod form;
pub mod knockout;
pub mod result;
pub mod season;
pub mod table;

pub use custom::*;
pub use fixtures::*;
pub use form::*;
pub use knockout::*;
pub use result::*;
pub use season::*;
pub use table::*;
