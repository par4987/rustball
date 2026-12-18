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
pub mod local;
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
// `local` va explícito: su atajo `start` choca con el de `draft` en el glob.
pub use local::{
    start as start_local_tournament, HumanEntry, LocalMatch, LocalParticipant,
    LocalParticipantKind, LocalTournamentFormat, LocalTournamentSpec, LocalTournamentState,
    AI_FILL_TEAMS, DEFAULT_SEED, LOCAL_COMPETITION_ID, LOCAL_LEG_DAYS, LOCAL_ROUND_DAYS,
    LOCAL_SEASON_YEAR, MAX_HUMANS, MIN_HUMANS,
};
pub use result::*;
pub use season::*;
pub use series::*;
pub use table::*;
