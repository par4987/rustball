//! Motor de competiciones: fixtures, tablas, cuadros y formatos custom.
//!
//! Este crate no simula partidos: recibe resultados ya jugados y mantiene el
//! estado de la competición (posiciones, clasificados, llaves).

pub mod custom;
pub mod draft;
pub mod fixtures;
pub mod form;
pub mod knockout;
pub mod ladder;
pub mod result;
pub mod season;
pub mod series;
pub mod table;

pub use custom::*;
pub use draft::*;
pub use fixtures::*;
pub use form::*;
pub use knockout::*;
pub use ladder::*;
pub use result::*;
pub use season::*;
pub use series::*;
pub use table::*;
