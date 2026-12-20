//! Parte médico compartido: lesiones y libro de bajas de un torneo.
//!
//! Vive en `rb-data` porque lo usan capas distintas: la carrera y la UI
//! ([`crate::Injury`] dentro del estado del plantel), y los modos
//! multi-partido de `rb-comp` (torneo local, escalera y draft), que guardan un
//! [`InjuryBook`] en su estado serializado para que las bajas sobrevivan a
//! guardar y reanudar.
//!
//! Convenciones:
//!
//! - Una lesión guarda su tipo clínico y los partidos que le quedan de baja.
//!   Las de largo plazo son las de 3+ partidos ([`LONG_TERM_INJURY`]).
//! - El JSON es el histórico de los guardados de carrera y leyenda: el tipo se
//!   escribe con su etiqueta en español y los partidos como número. No cambiar
//!   esos dos nombres ni la etiqueta de cada variante.
//! - [`InjuryBook`] se serializa como objeto de equipos, cada uno con sus
//!   jugadores: `{"1":{"7":{"kind":"golpe","matches_out":2}}}`. Un JSON sin el
//!   campo (o con `null`) se lee como libro vacío.
//!
//! Lo que depende del motor de partidos (`rb_sim::MatchInjury`) no vive acá:
//! `rb-ui::contracts` extiende [`InjuryBook`] con el cierre de un partido.

use std::collections::BTreeMap;

use rb_core::json::Json;
use rb_core::rng::Rng;

use crate::{PlayerId, TeamId};

/// Partidos mínimos de una lesión de largo plazo.
pub const LONG_TERM_INJURY: u8 = 3;

// ---------------------------------------------------------------------------
// Lesión
// ---------------------------------------------------------------------------

/// Tipo de lesión. El orden es de menor a mayor gravedad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum InjuryKind {
    #[default]
    Knock,
    Muscle,
    Ligament,
    Fracture,
}

impl InjuryKind {
    pub fn label(self) -> &'static str {
        match self {
            InjuryKind::Knock => "golpe",
            InjuryKind::Muscle => "desgarro",
            InjuryKind::Ligament => "ligamentos",
            InjuryKind::Fracture => "fractura",
        }
    }

    /// Partidos de baja típicos (mínimo, máximo) de este tipo de lesión.
    pub fn matches_out_range(self) -> (u8, u8) {
        match self {
            InjuryKind::Knock => (1, 2),
            InjuryKind::Muscle => (2, 4),
            InjuryKind::Ligament => (4, 8),
            InjuryKind::Fracture => (8, 14),
        }
    }

    /// Variante a partir de su etiqueta guardada en JSON.
    pub fn from_label(label: &str) -> Option<Self> {
        [
            InjuryKind::Knock,
            InjuryKind::Muscle,
            InjuryKind::Ligament,
            InjuryKind::Fracture,
        ]
        .into_iter()
        .find(|kind| kind.label() == label)
    }
}

/// Lesión con partidos estimados de recuperación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Injury {
    pub kind: InjuryKind,
    pub matches_out: u8,
}

impl Injury {
    /// ¿Es de largo plazo? (3 partidos o más)
    pub fn is_long_term(&self) -> bool {
        self.matches_out >= LONG_TERM_INJURY
    }

    pub fn label(&self) -> String {
        format!(
            "{} · {} partido{}{}",
            self.kind.label(),
            self.matches_out,
            if self.matches_out == 1 { "" } else { "s" },
            if self.is_long_term() {
                " (largo plazo)"
            } else {
                ""
            }
        )
    }

    /// Lesión determinista: la mayoría son leves y las graves son raras.
    pub fn roll(rng: &mut Rng, risk: f32) -> Option<Self> {
        if !rng.chance(risk.clamp(0.0, 1.0)) {
            return None;
        }
        let roll = rng.next_f32();
        let kind = if roll < 0.55 {
            InjuryKind::Knock
        } else if roll < 0.85 {
            InjuryKind::Muscle
        } else if roll < 0.96 {
            InjuryKind::Ligament
        } else {
            InjuryKind::Fracture
        };
        let (min, max) = kind.matches_out_range();
        Some(Self {
            kind,
            matches_out: rng.range_u32(min as u32, max as u32) as u8,
        })
    }

    /// Lesión del parte médico a partir de una lesión del partido.
    ///
    /// Determinista, sin azar: una grave cuesta varios partidos y una leve uno.
    /// El tipo clínico acompaña la gravedad y la baja es el mínimo del rango de
    /// ese tipo, que es lo mismo que ya usa la carrera al sortear lesiones.
    pub fn from_match_injury(severe: bool) -> Self {
        let kind = if severe {
            InjuryKind::Ligament
        } else {
            InjuryKind::Knock
        };
        let (matches_out, _) = kind.matches_out_range();
        Self { kind, matches_out }
    }

    pub fn to_json(self) -> Json {
        Json::Obj(vec![
            ("kind".into(), Json::Str(self.kind.label().into())),
            ("matches_out".into(), Json::Num(self.matches_out as f64)),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let raw = j
            .get("kind")
            .and_then(|value| value.as_str())
            .ok_or_else(|| "'kind' no es texto".to_string())?;
        let kind =
            InjuryKind::from_label(raw).ok_or_else(|| format!("lesión desconocida '{raw}'"))?;
        let matches_out =
            j.get("matches_out")
                .and_then(|value| value.as_f64())
                .ok_or_else(|| "'matches_out' no es número".to_string())? as u8;
        Ok(Self { kind, matches_out })
    }
}

// ---------------------------------------------------------------------------
// Libro de lesiones
// ---------------------------------------------------------------------------

/// Libro de lesiones en memoria de los torneos y competiciones multi-partido.
///
/// Es el parte médico de un torneo: guarda por equipo la lesión en curso de
/// cada jugador y sobrevive entre los partidos del mismo torneo. Los modos
/// multi-partido lo llevan dentro de su estado serializado, así que guardar y
/// reanudar conserva las bajas y su descuento.
///
/// Ciclo por partido (siempre en este orden):
///
/// 1. antes: [`InjuryBook::unavailable_for`] da los jugadores que no pueden
///    jugar y se excluyen de la alineación;
/// 2. después: [`InjuryBook::tick`] descuenta un partido a las bajas vigentes
///    de los equipos que jugaron y [`InjuryBook::register`] da de alta las
///    lesiones nuevas, que así no se descuentan en el partido en que ocurrieron.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InjuryBook {
    teams: BTreeMap<TeamId, BTreeMap<PlayerId, Injury>>,
}

/// Mapa vacío compartido por [`InjuryBook::injuries`] para un equipo sin bajas.
static NO_INJURIES: BTreeMap<PlayerId, Injury> = BTreeMap::new();

impl InjuryBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Vacía el libro: al iniciar o terminar un torneo o competición.
    pub fn clear(&mut self) {
        self.teams.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.teams.values().all(BTreeMap::is_empty)
    }

    /// Equipos con alguna baja registrada.
    pub fn teams(&self) -> impl Iterator<Item = TeamId> + '_ {
        self.teams.keys().copied()
    }

    /// Lesiones vigentes de un equipo, por jugador.
    pub fn injuries(&self, team: TeamId) -> &BTreeMap<PlayerId, Injury> {
        self.teams.get(&team).unwrap_or(&NO_INJURIES)
    }

    /// Lesión vigente de un jugador, si la tiene.
    pub fn injury(&self, team: TeamId, player: PlayerId) -> Option<Injury> {
        self.teams
            .get(&team)
            .and_then(|squad| squad.get(&player))
            .copied()
    }

    /// Jugadores del equipo que no pueden jugar el próximo partido.
    pub fn unavailable(&self, team: TeamId) -> Vec<PlayerId> {
        self.injuries(team)
            .iter()
            .filter(|(_, injury)| injury.matches_out > 0)
            .map(|(player, _)| *player)
            .collect()
    }

    /// Jugadores de varios equipos que no pueden jugar, sin repetir.
    pub fn unavailable_for(&self, teams: &[TeamId]) -> Vec<PlayerId> {
        let mut out: Vec<PlayerId> = Vec::new();
        for team in teams {
            for player in self.unavailable(*team) {
                if !out.contains(&player) {
                    out.push(player);
                }
            }
        }
        out
    }

    /// Suma una lesión conservando lo peor de cada eje: si el jugador ya tenía
    /// una, se queda con la mayor cantidad de partidos y el tipo más grave.
    pub fn register(&mut self, team: TeamId, player: PlayerId, injury: Injury) {
        if injury.matches_out == 0 {
            return;
        }
        let squad = self.teams.entry(team).or_default();
        squad
            .entry(player)
            .and_modify(|current| {
                current.matches_out = current.matches_out.max(injury.matches_out);
                current.kind = current.kind.max(injury.kind);
            })
            .or_insert(injury);
    }

    /// Descuenta un partido a las bajas de un equipo (el equipo jugó) y da de
    /// alta a las que se recuperaron. Un equipo sin bajas no deja rastro.
    pub fn tick(&mut self, team: TeamId) {
        let Some(squad) = self.teams.get_mut(&team) else {
            return;
        };
        for injury in squad.values_mut() {
            injury.matches_out = injury.matches_out.saturating_sub(1);
        }
        squad.retain(|_, injury| injury.matches_out > 0);
        if squad.is_empty() {
            self.teams.remove(&team);
        }
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(
            self.teams
                .iter()
                .filter(|(_, squad)| !squad.is_empty())
                .map(|(team, squad)| {
                    (
                        team.0.to_string(),
                        Json::Obj(
                            squad
                                .iter()
                                .map(|(player, injury)| (player.0.to_string(), injury.to_json()))
                                .collect(),
                        ),
                    )
                })
                .collect(),
        )
    }

    /// Lee el libro guardado. Un campo ausente o `null` es un libro vacío, así
    /// los guardados viejos (sin parte médico) siguen cargando.
    pub fn from_json(j: &Json) -> Result<Self, String> {
        if j.is_null() {
            return Ok(Self::new());
        }
        let teams = j
            .as_obj()
            .ok_or_else(|| "el parte médico no es un objeto JSON".to_string())?;
        let mut book = Self::new();
        for (team_key, squad) in teams {
            let team: u32 = team_key
                .parse()
                .map_err(|_| format!("id de equipo inválido en el parte médico: {team_key}"))?;
            let entries = squad
                .as_obj()
                .ok_or_else(|| format!("el equipo {team_key} del parte médico no es un objeto"))?;
            for (player_key, injury) in entries {
                let player: u32 = player_key.parse().map_err(|_| {
                    format!("id de jugador inválido en el parte médico: {player_key}")
                })?;
                book.register(TeamId(team), PlayerId(player), Injury::from_json(injury)?);
            }
        }
        Ok(book)
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn injury(kind: InjuryKind, matches_out: u8) -> Injury {
        Injury { kind, matches_out }
    }

    #[test]
    fn injury_json_keeps_the_historic_format() {
        let long = injury(InjuryKind::Ligament, 5);
        let text = long.to_json().to_string_compact();
        assert!(text.contains("\"kind\":\"ligamentos\""));
        assert!(text.contains("\"matches_out\":5"));
        let parsed = rb_core::json::parse(&text).unwrap();
        assert_eq!(Injury::from_json(&parsed).unwrap(), long);

        let unknown = rb_core::json::parse(r#"{"kind":"esguince","matches_out":2}"#).unwrap();
        assert!(Injury::from_json(&unknown).is_err());
        assert!(Injury::from_json(&Json::Null).is_err());
    }

    #[test]
    fn injury_kinds_keep_their_order_and_labels() {
        assert!(InjuryKind::Knock < InjuryKind::Fracture);
        assert_eq!(InjuryKind::default(), InjuryKind::Knock);
        for kind in [
            InjuryKind::Knock,
            InjuryKind::Muscle,
            InjuryKind::Ligament,
            InjuryKind::Fracture,
        ] {
            assert_eq!(InjuryKind::from_label(kind.label()), Some(kind));
        }
        assert_eq!(InjuryKind::from_label("esguince"), None);
    }

    #[test]
    fn injury_book_json_roundtrip() {
        let mut book = InjuryBook::new();
        assert!(book.is_empty());
        book.register(TeamId(2), PlayerId(5), injury(InjuryKind::Muscle, 3));
        book.register(TeamId(1), PlayerId(9), injury(InjuryKind::Fracture, 8));
        assert_eq!(book.teams().count(), 2);
        let text = book.to_json().to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        assert_eq!(InjuryBook::from_json(&parsed).unwrap(), book);
    }

    #[test]
    fn old_json_without_the_book_loads_empty() {
        assert_eq!(
            InjuryBook::from_json(&Json::Null).unwrap(),
            InjuryBook::new()
        );
        assert_eq!(
            InjuryBook::from_json(&Json::obj()).unwrap(),
            InjuryBook::new()
        );
        // Los torneos viejos no tienen el campo: quien lo lee usa el default.
        let old = rb_core::json::parse(r#"{"version":1,"spec":{}}"#).unwrap();
        assert!(old.get("injuries").is_none());
        assert!(
            InjuryBook::from_json(old.get("injuries").unwrap_or(&Json::Null))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn bad_book_json_is_an_error() {
        for text in [
            r#"{"1":{"x":{"kind":"golpe","matches_out":2}}}"#,
            r#"{"x":{"7":{"kind":"golpe","matches_out":2}}}"#,
            r#"{"1":{"7":{"kind":"esguince","matches_out":2}}}"#,
            r#"{"1":5}"#,
        ] {
            let parsed = rb_core::json::parse(text).unwrap();
            assert!(
                InjuryBook::from_json(&parsed).is_err(),
                "debería fallar: {text}"
            );
        }
    }
}
