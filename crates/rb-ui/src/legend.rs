//! Modo «Ser leyenda»: la carrera de un jugador.
//!
//! Es el equivalente jugador de [`crate::career`]: una carrera multi-temporada
//! donde el protagonista es un futbolista creado por el usuario (nombre,
//! posición, edad, dorsal, atributos y club inicial) en lugar de un técnico.
//!
//! Decisiones de diseño (el enunciado no cierra estos puntos):
//!
//! - La leyenda es **estado de sesión**: no se inserta en el [`World`] ni se
//!   tocan planteles. Así el mundo del editor queda intacto y la carrera se
//!   puede guardar/cargar sola. El rendimiento del jugador se deriva de la
//!   fuerza del equipo (`rb_sim::team_strength`), su overall, minutos y azar
//!   con semilla.
//! - La temporada del club se juega con [`rb_comp::Season`] (fixtures, tablas,
//!   llaves y campeones) y los marcadores con [`rb_sim::quick_simulate`], igual
//!   que la carrera de técnico. Una fecha es una fecha del calendario.
//! - El jugador sufre lesiones y sanciones: bloquean partidos (el club juega
//!   sin la leyenda) y se sortean de forma determinista con la semilla del
//!   partido. Una lesión de k partidos hace perder k fechas.
//! - Contrato: años restantes y sueldo. El sueldo se acredita al banco cada
//!   temporada y la renovación paga una prima. Al vencer sin renovar, el club
//!   renueva lo mínimo para no dejar a la leyenda sin equipo.
//! - Premios individuales: MVP, goleador y mejor joven se comparan contra los
//!   ganadores de la liga (ver [`crate::awards::legend_awards`]), no se regalan
//!   por umbrales fijos.
//! - Crecimiento por rendimiento y edad: temporadas buenas y jóvenes suman; a
//!   partir de los 28 se estanca y desde los 31 cae, sobre todo ritmo y físico.
//! - Mercado: al cerrar cada temporada se generan ofertas deterministas de
//!   otros clubes; aceptar una cambia de club para la temporada siguiente.
//! - Selección nacional: se convoca con buen overall y buena calificación
//!   media; los partidos se resuelven de forma determinista y cada cuatro años
//!   la temporada coincide con la Copa del Mundo.
//! - Retiro: se puede pedir desde los 30 años y es obligatorio a los 38.
//! - No hay azar escondido: toda la carrera sale de la semilla inicial y de las
//!   semillas que reciben los métodos; misma semilla ⇒ misma carrera.
//! - Guardado: JSON legible con `rb_core::json` en `saves/legends/*.json`.
//!   [`Season`] ya serializa, así que se guarda también la temporada en curso.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rb_comp::{LeagueTable, MatchResult, Season, SeasonConfig, SeasonMatch};
use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_core::time::GameDate;
use rb_data::{Attributes, CompetitionId, CompetitionKind, Position, PositionLine, TeamId, World};
use rb_sim::quick_simulate;

use crate::awards::{legend_awards, LegendAwards};
use crate::contracts::{Injury, LONG_TERM_INJURY};
use crate::fields::{parse_choice, parse_integer, require_text, ValueKind};
use crate::match_mode::shootout;
use crate::save::sanitize_name;

// ---------------------------------------------------------------------------
// Constantes
// ---------------------------------------------------------------------------

/// Edad mínima para crear la leyenda.
pub const LEGEND_MIN_AGE: u8 = 16;
/// Edad máxima para empezar la carrera (después crece en cada temporada).
pub const LEGEND_MAX_START_AGE: u8 = 22;
/// Desde esta edad se puede pedir el retiro.
pub const LEGEND_RETIRE_AGE: u8 = 30;
/// A esta edad el retiro es obligatorio.
pub const LEGEND_FORCED_RETIRE_AGE: u8 = 38;
/// Subdirectorio de `saves/` donde viven las leyendas guardadas.
pub const LEGEND_SAVE_SUBDIR: &str = "legends";
/// Ofertas de mercado que se muestran como máximo.
pub const LEGEND_MARKET_LIMIT: usize = 4;
/// Años del contrato inicial de la leyenda.
pub const LEGEND_START_CONTRACT_YEARS: u8 = 3;
/// Partidos de sanción por roja directa.
pub const LEGEND_RED_SUSPENSION: u8 = 1;

// ---------------------------------------------------------------------------
// Posiciones
// ---------------------------------------------------------------------------

/// Posiciones disponibles para la leyenda (las mismas del editor).
pub fn legend_positions() -> Vec<Position> {
    crate::editor::POSITIONS.to_vec()
}

/// Opciones legibles de posición para prompts.
pub fn legend_position_options() -> Vec<String> {
    legend_positions()
        .iter()
        .map(|position| position.short().to_string())
        .collect()
}

// ---------------------------------------------------------------------------
// Creación del jugador
// ---------------------------------------------------------------------------

/// Atributos base según posición y edad, sin azar (sirve para la vista previa).
fn archetype_attributes(position: Position, age: u8) -> Attributes {
    let mut attributes = Attributes::default();
    let age_bonus = age.clamp(LEGEND_MIN_AGE, LEGEND_MAX_START_AGE) as i32 - 18;
    let set = |value: &mut u8, offset: i32| {
        *value = (60 + age_bonus + offset).clamp(25, 88) as u8;
    };
    let line = position.line();
    set(
        &mut attributes.gk_reflexes,
        if position.is_goalkeeper() { 14 } else { -30 },
    );
    set(
        &mut attributes.gk_handling,
        if position.is_goalkeeper() { 12 } else { -30 },
    );
    set(
        &mut attributes.pace,
        match line {
            PositionLine::Goalkeeper => -15,
            PositionLine::Defense => 0,
            PositionLine::Midfield => 2,
            PositionLine::Attack => 6,
        },
    );
    set(
        &mut attributes.acceleration,
        match line {
            PositionLine::Goalkeeper => -12,
            PositionLine::Defense => -1,
            PositionLine::Midfield => 2,
            PositionLine::Attack => 7,
        },
    );
    set(
        &mut attributes.shooting,
        match line {
            PositionLine::Goalkeeper => -28,
            PositionLine::Defense => -12,
            PositionLine::Midfield => 0,
            PositionLine::Attack => 12,
        },
    );
    set(
        &mut attributes.finishing,
        match line {
            PositionLine::Goalkeeper => -30,
            PositionLine::Defense => -14,
            PositionLine::Midfield => -2,
            PositionLine::Attack => 14,
        },
    );
    set(
        &mut attributes.passing,
        match line {
            PositionLine::Goalkeeper => -6,
            PositionLine::Defense => -3,
            PositionLine::Midfield => 11,
            PositionLine::Attack => 2,
        },
    );
    set(
        &mut attributes.vision,
        match line {
            PositionLine::Goalkeeper => 0,
            PositionLine::Defense => -4,
            PositionLine::Midfield => 10,
            PositionLine::Attack => 4,
        },
    );
    set(
        &mut attributes.dribbling,
        match line {
            PositionLine::Goalkeeper => -14,
            PositionLine::Defense => -4,
            PositionLine::Midfield => 6,
            PositionLine::Attack => 10,
        },
    );
    set(
        &mut attributes.ball_control,
        match line {
            PositionLine::Goalkeeper => -8,
            PositionLine::Defense => -2,
            PositionLine::Midfield => 6,
            PositionLine::Attack => 7,
        },
    );
    set(
        &mut attributes.defending,
        match line {
            PositionLine::Goalkeeper => -12,
            PositionLine::Defense => 14,
            PositionLine::Midfield => 0,
            PositionLine::Attack => -14,
        },
    );
    set(
        &mut attributes.tackling,
        match line {
            PositionLine::Goalkeeper => -14,
            PositionLine::Defense => 13,
            PositionLine::Midfield => 1,
            PositionLine::Attack => -13,
        },
    );
    set(
        &mut attributes.physical,
        match line {
            PositionLine::Goalkeeper => 2,
            PositionLine::Defense => 9,
            PositionLine::Midfield => 1,
            PositionLine::Attack => 0,
        },
    );
    set(
        &mut attributes.stamina,
        match line {
            PositionLine::Goalkeeper => -4,
            PositionLine::Defense => 3,
            PositionLine::Midfield => 9,
            PositionLine::Attack => 2,
        },
    );
    attributes
}

/// Atributos iniciales: arquetipo de la posición más una variación con semilla.
fn starting_attributes(position: Position, age: u8, seed: u64) -> Attributes {
    let mut attributes = archetype_attributes(position, age);
    let mut rng = Rng::from_parts(seed, 0x1E6E_2017);
    macro_rules! vary {
        ($($field:ident),* $(,)?) => {
            $(
                attributes.$field = (attributes.$field as i32 + rng.range_u32(0, 6) as i32 - 3)
                    .clamp(20, 88) as u8;
            )*
        };
    }
    vary!(
        pace,
        acceleration,
        shooting,
        finishing,
        passing,
        vision,
        dribbling,
        ball_control,
        defending,
        tackling,
        physical,
        stamina,
        gk_reflexes,
        gk_handling,
    );
    attributes
}

/// Futbolista de la leyenda: datos visibles y atributos editables por progresión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendPlayer {
    pub name: String,
    pub position: Position,
    pub number: u8,
    pub age: u8,
    pub nationality: String,
    pub attributes: Attributes,
}

impl LegendPlayer {
    pub fn overall(&self) -> u8 {
        self.attributes.weighted_overall(self.position)
    }

    pub fn from_setup(setup: &LegendSetup, seed: u64) -> Self {
        let age = setup.age.clamp(LEGEND_MIN_AGE, LEGEND_MAX_START_AGE);
        let name = setup.name.trim();
        let nationality = setup.nationality.trim();
        Self {
            name: if name.is_empty() {
                "Leyenda".into()
            } else {
                name.to_string()
            },
            position: setup.position,
            number: setup.number.clamp(1, 99),
            age,
            nationality: if nationality.is_empty() {
                "Sin país".into()
            } else {
                nationality.to_string()
            },
            attributes: starting_attributes(setup.position, age, seed),
        }
    }

    pub fn label(&self) -> String {
        format!(
            "{} ({}, {} años, overall {})",
            self.name,
            self.position.short(),
            self.age,
            self.overall()
        )
    }

    fn to_json(&self) -> Json {
        jobj(vec![
            ("name", jstr(self.name.clone())),
            ("position", position_to_json(self.position)),
            ("number", jnum(self.number as f64)),
            ("age", jnum(self.age as f64)),
            ("nationality", jstr(self.nationality.clone())),
            ("attributes", attributes_to_json(&self.attributes)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            name: jstr_of(j, "name")?,
            position: position_from_json(jfield(j, "position")?)?,
            number: ju8_of(j, "number")?,
            age: ju8_of(j, "age")?,
            nationality: jstr_of(j, "nationality")?,
            attributes: attributes_from_json(jfield(j, "attributes")?)?,
        })
    }
}

/// Configuración previa a arrancar la leyenda (pantalla `LegendSetup`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendSetup {
    pub name: String,
    pub position: Position,
    pub age: u8,
    pub nationality: String,
    pub number: u8,
    pub club: Option<TeamId>,
}

impl Default for LegendSetup {
    fn default() -> Self {
        Self {
            name: "Leyenda".into(),
            position: Position::Cf,
            age: 18,
            nationality: "Argentina".into(),
            number: 10,
            club: None,
        }
    }
}

impl LegendSetup {
    /// Overall estimado según posición y edad (sin la variación con semilla).
    pub fn overall(&self) -> u8 {
        archetype_attributes(self.position, self.age).weighted_overall(self.position)
    }

    /// Club elegido o el primero del mundo.
    pub fn resolved_club(&self, world: &World) -> Option<TeamId> {
        self.club.or_else(|| world.teams.keys().next().copied())
    }
}

/// Campos editables de la creación de la leyenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegendField {
    Name,
    Position,
    Age,
    Nationality,
    Number,
}

pub const LEGEND_FIELDS: [LegendField; 5] = [
    LegendField::Name,
    LegendField::Position,
    LegendField::Age,
    LegendField::Nationality,
    LegendField::Number,
];

impl LegendField {
    pub fn label(self) -> &'static str {
        match self {
            LegendField::Name => "Nombre",
            LegendField::Position => "Posición",
            LegendField::Age => "Edad",
            LegendField::Nationality => "Nacionalidad",
            LegendField::Number => "Dorsal",
        }
    }

    pub fn kind(self) -> ValueKind {
        match self {
            LegendField::Name | LegendField::Nationality => ValueKind::Text,
            LegendField::Position => ValueKind::Choice(legend_position_options()),
            LegendField::Age => ValueKind::Integer {
                min: LEGEND_MIN_AGE as i64,
                max: LEGEND_MAX_START_AGE as i64,
            },
            LegendField::Number => ValueKind::Integer { min: 1, max: 99 },
        }
    }

    pub fn current(self, setup: &LegendSetup) -> String {
        match self {
            LegendField::Name => setup.name.clone(),
            LegendField::Position => setup.position.short().to_string(),
            LegendField::Age => setup.age.to_string(),
            LegendField::Nationality => setup.nationality.clone(),
            LegendField::Number => setup.number.to_string(),
        }
    }

    pub fn apply(self, setup: &mut LegendSetup, raw: &str) -> Result<String, String> {
        match self {
            LegendField::Name => {
                let value = require_text(raw)?;
                setup.name = value.clone();
                Ok(format!("nombre: {value}"))
            }
            LegendField::Position => {
                let options = legend_position_options();
                let index = parse_choice(raw, &options)?;
                setup.position = legend_positions()[index];
                Ok(format!("posición: {}", setup.position.short()))
            }
            LegendField::Age => {
                setup.age = parse_integer(
                    raw,
                    LEGEND_MIN_AGE as i64,
                    LEGEND_MAX_START_AGE as i64,
                    "edad",
                )? as u8;
                Ok(format!("edad: {}", setup.age))
            }
            LegendField::Nationality => {
                let value = require_text(raw)?;
                setup.nationality = value.clone();
                Ok(format!("nacionalidad: {value}"))
            }
            LegendField::Number => {
                setup.number = parse_integer(raw, 1, 99, "dorsal")? as u8;
                Ok(format!("dorsal: {}", setup.number))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Estadísticas
// ---------------------------------------------------------------------------

/// Acumulador de estadísticas de un jugador (temporada o carrera completa).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LegendStats {
    pub matches: u32,
    pub starts: u32,
    pub minutes: u32,
    pub goals: u32,
    pub assists: u32,
    pub yellow_cards: u32,
    pub red_cards: u32,
    /// Suma de calificaciones en décimas (70 = 7.0).
    pub rating_sum: u32,
    /// Veces elegido mejor jugador del partido.
    pub motm: u32,
}

impl LegendStats {
    pub fn record(&mut self, played: &LegendMatch) {
        self.matches += 1;
        if played.started {
            self.starts += 1;
        }
        self.minutes += played.minutes as u32;
        self.goals += played.goals as u32;
        self.assists += played.assists as u32;
        if played.yellow {
            self.yellow_cards += 1;
        }
        if played.red {
            self.red_cards += 1;
        }
        self.rating_sum += played.rating_tenths as u32;
        if played.rating_tenths >= 85 {
            self.motm += 1;
        }
    }

    /// Calificación media en décimas (60 = 6.0 si no jugó).
    pub fn average_tenths(&self) -> u32 {
        (self.rating_sum + self.matches / 2)
            .checked_div(self.matches)
            .unwrap_or(60)
    }

    pub fn average_rating(&self) -> f32 {
        self.average_tenths() as f32 / 10.0
    }

    pub fn merge(&mut self, other: &LegendStats) {
        self.matches += other.matches;
        self.starts += other.starts;
        self.minutes += other.minutes;
        self.goals += other.goals;
        self.assists += other.assists;
        self.yellow_cards += other.yellow_cards;
        self.red_cards += other.red_cards;
        self.rating_sum += other.rating_sum;
        self.motm += other.motm;
    }

    /// Línea compacta para las pantallas.
    pub fn line(&self) -> String {
        format!(
            "{} PJ ({} titular) · {} min · {} goles · {} asist. · {} amarillas · {} rojas · calif. {:.1} · {} MVP",
            self.matches,
            self.starts,
            self.minutes,
            self.goals,
            self.assists,
            self.yellow_cards,
            self.red_cards,
            self.average_rating(),
            self.motm
        )
    }

    fn to_json(self) -> Json {
        jobj(vec![
            ("matches", jnum(self.matches as f64)),
            ("starts", jnum(self.starts as f64)),
            ("minutes", jnum(self.minutes as f64)),
            ("goals", jnum(self.goals as f64)),
            ("assists", jnum(self.assists as f64)),
            ("yellow_cards", jnum(self.yellow_cards as f64)),
            ("red_cards", jnum(self.red_cards as f64)),
            ("rating_sum", jnum(self.rating_sum as f64)),
            ("motm", jnum(self.motm as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            matches: ju32_of(j, "matches")?,
            starts: ju32_of(j, "starts")?,
            minutes: ju32_of(j, "minutes")?,
            goals: ju32_of(j, "goals")?,
            assists: ju32_of(j, "assists")?,
            yellow_cards: ju32_of(j, "yellow_cards")?,
            red_cards: ju32_of(j, "red_cards")?,
            rating_sum: ju32_of(j, "rating_sum")?,
            motm: ju32_of(j, "motm")?,
        })
    }
}

/// Partido jugado por la leyenda, con su actuación individual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegendMatch {
    pub season: i32,
    pub round: usize,
    pub home: TeamId,
    pub away: TeamId,
    pub home_goals: u8,
    pub away_goals: u8,
    pub started: bool,
    pub minutes: u8,
    pub goals: u8,
    pub assists: u8,
    pub yellow: bool,
    pub red: bool,
    /// Calificación en décimas (10 = 1.0, 100 = 10.0).
    pub rating_tenths: u8,
}

impl LegendMatch {
    pub fn rating(&self) -> f32 {
        self.rating_tenths as f32 / 10.0
    }

    pub fn scoreline(&self) -> String {
        format!("{} - {}", self.home_goals, self.away_goals)
    }

    pub fn summary(&self, world: &World) -> String {
        format!(
            "{} {} {} · {}' · {} goles · {} asist. · calif. {:.1}{}{}",
            crate::text::team_short(world, self.home),
            self.scoreline(),
            crate::text::team_short(world, self.away),
            self.minutes,
            self.goals,
            self.assists,
            self.rating(),
            if self.yellow { " · amarilla" } else { "" },
            if self.red { " · roja" } else { "" }
        )
    }

    fn to_json(self) -> Json {
        jobj(vec![
            ("season", jnum(self.season as f64)),
            ("round", jnum(self.round as f64)),
            ("home", jnum(self.home.0 as f64)),
            ("away", jnum(self.away.0 as f64)),
            ("home_goals", jnum(self.home_goals as f64)),
            ("away_goals", jnum(self.away_goals as f64)),
            ("started", jbool(self.started)),
            ("minutes", jnum(self.minutes as f64)),
            ("goals", jnum(self.goals as f64)),
            ("assists", jnum(self.assists as f64)),
            ("yellow", jbool(self.yellow)),
            ("red", jbool(self.red)),
            ("rating_tenths", jnum(self.rating_tenths as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            season: ji32_of(j, "season")?,
            round: jusize_of(j, "round")?,
            home: TeamId(ju32_of(j, "home")?),
            away: TeamId(ju32_of(j, "away")?),
            home_goals: ju8_of(j, "home_goals")?,
            away_goals: ju8_of(j, "away_goals")?,
            started: jbool_of(j, "started")?,
            minutes: ju8_of(j, "minutes")?,
            goals: ju8_of(j, "goals")?,
            assists: ju8_of(j, "assists")?,
            yellow: jbool_of(j, "yellow")?,
            red: jbool_of(j, "red")?,
            rating_tenths: ju8_of(j, "rating_tenths")?,
        })
    }
}

// ---------------------------------------------------------------------------
// Mercado, selección, títulos e historial
// ---------------------------------------------------------------------------

/// Oferta de un club para la temporada siguiente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferOffer {
    pub club: TeamId,
    pub wage: u32,
    pub years: u8,
    pub prestige: u8,
    pub signing_bonus: u32,
}

impl TransferOffer {
    /// Calidad relativa de la oferta (para ordenar).
    pub fn quality(&self) -> u32 {
        self.prestige as u32 * 5 + self.wage / 50 + self.signing_bonus / 100
    }

    pub fn label(&self, world: &World) -> String {
        format!(
            "{} · prestigio {} · sueldo {} · {} años · prima {}",
            crate::text::team_name(world, self.club),
            self.prestige,
            self.wage,
            self.years,
            self.signing_bonus
        )
    }

    fn to_json(self) -> Json {
        jobj(vec![
            ("club", jnum(self.club.0 as f64)),
            ("wage", jnum(self.wage as f64)),
            ("years", jnum(self.years as f64)),
            ("prestige", jnum(self.prestige as f64)),
            ("signing_bonus", jnum(self.signing_bonus as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            club: TeamId(ju32_of(j, "club")?),
            wage: ju32_of(j, "wage")?,
            years: ju8_of(j, "years")?,
            prestige: ju8_of(j, "prestige")?,
            signing_bonus: ju32_of(j, "signing_bonus")?,
        })
    }
}

/// Convocatoria a la selección nacional.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NationalCallup {
    pub season: i32,
    pub age: u8,
    pub caps: u32,
    pub goals: u32,
    /// "Amistosos", "Eliminatorias" o "Copa del Mundo".
    pub tournament: String,
}

impl NationalCallup {
    pub fn label(&self) -> String {
        format!(
            "{} · {} años · {} partidos · {} goles · {}",
            self.season, self.age, self.caps, self.goals, self.tournament
        )
    }

    fn to_json(&self) -> Json {
        jobj(vec![
            ("season", jnum(self.season as f64)),
            ("age", jnum(self.age as f64)),
            ("caps", jnum(self.caps as f64)),
            ("goals", jnum(self.goals as f64)),
            ("tournament", jstr(self.tournament.clone())),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            season: ji32_of(j, "season")?,
            age: ju8_of(j, "age")?,
            caps: ju32_of(j, "caps")?,
            goals: ju32_of(j, "goals")?,
            tournament: jstr_of(j, "tournament")?,
        })
    }
}

/// Historial de la selección nacional.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NationalCareer {
    pub caps: u32,
    pub goals: u32,
    pub callups: Vec<NationalCallup>,
}

impl NationalCareer {
    pub fn called_up_seasons(&self) -> usize {
        self.callups.len()
    }

    pub fn summary(&self) -> String {
        format!(
            "Selección: {} partidos · {} goles · {} convocatorias",
            self.caps,
            self.goals,
            self.callups.len()
        )
    }

    fn to_json(&self) -> Json {
        jobj(vec![
            ("caps", jnum(self.caps as f64)),
            ("goals", jnum(self.goals as f64)),
            (
                "callups",
                jarr(self.callups.iter().map(NationalCallup::to_json).collect()),
            ),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            caps: ju32_of(j, "caps")?,
            goals: ju32_of(j, "goals")?,
            callups: jarr_field(j, "callups")?
                .iter()
                .map(NationalCallup::from_json)
                .collect::<Result<_, _>>()?,
        })
    }
}

/// Título ganado con un club.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendTrophy {
    pub season: i32,
    pub club: TeamId,
    pub name: String,
}

impl LegendTrophy {
    fn to_json(&self) -> Json {
        jobj(vec![
            ("season", jnum(self.season as f64)),
            ("club", jnum(self.club.0 as f64)),
            ("name", jstr(self.name.clone())),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            season: ji32_of(j, "season")?,
            club: TeamId(ju32_of(j, "club")?),
            name: jstr_of(j, "name")?,
        })
    }
}

/// Cierre de una temporada: estadísticas, progreso y mercado generado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendSeasonRecord {
    pub season: i32,
    pub club: TeamId,
    pub age: u8,
    /// Puesto del club en la liga (1 = primero).
    pub position: usize,
    pub overall_before: u8,
    pub overall_after: u8,
    pub stats: LegendStats,
    pub champion: Option<TeamId>,
    pub trophies: Vec<String>,
    pub national_caps: u32,
    pub national_goals: u32,
    pub offers: usize,
    pub award: Option<String>,
    /// Premios estructurados de la temporada (MVP, goleador, mejor joven).
    pub awards: LegendAwards,
    /// Campeón de la copa principal, si la hubo.
    pub cup_champion: Option<TeamId>,
    /// Años de contrato al cerrar la temporada.
    pub contract_years: u8,
    /// Sueldo anual al cerrar la temporada.
    pub wage: u32,
}

impl LegendSeasonRecord {
    pub fn summary(&self) -> String {
        format!(
            "T{} · {}º · {} PJ · {} G · {} A · calif. {:.1} · overall {}→{}{}",
            self.season,
            self.position,
            self.stats.matches,
            self.stats.goals,
            self.stats.assists,
            self.stats.average_rating(),
            self.overall_before,
            self.overall_after,
            self.award
                .as_ref()
                .map(|award| format!(" · {award}"))
                .unwrap_or_default()
        )
    }

    fn to_json(&self) -> Json {
        jobj(vec![
            ("season", jnum(self.season as f64)),
            ("club", jnum(self.club.0 as f64)),
            ("age", jnum(self.age as f64)),
            ("position", jnum(self.position as f64)),
            ("overall_before", jnum(self.overall_before as f64)),
            ("overall_after", jnum(self.overall_after as f64)),
            ("stats", self.stats.to_json()),
            (
                "champion",
                self.champion
                    .map(|team| jnum(team.0 as f64))
                    .unwrap_or(Json::Null),
            ),
            (
                "trophies",
                jarr(self.trophies.iter().cloned().map(Json::Str).collect()),
            ),
            ("national_caps", jnum(self.national_caps as f64)),
            ("national_goals", jnum(self.national_goals as f64)),
            ("offers", jnum(self.offers as f64)),
            (
                "award",
                self.award.clone().map(Json::Str).unwrap_or(Json::Null),
            ),
            ("awards", self.awards.to_json()),
            (
                "cup_champion",
                self.cup_champion
                    .map(|team| jnum(team.0 as f64))
                    .unwrap_or(Json::Null),
            ),
            ("contract_years", jnum(self.contract_years as f64)),
            ("wage", jnum(self.wage as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            season: ji32_of(j, "season")?,
            club: TeamId(ju32_of(j, "club")?),
            age: ju8_of(j, "age")?,
            position: jusize_of(j, "position")?,
            overall_before: ju8_of(j, "overall_before")?,
            overall_after: ju8_of(j, "overall_after")?,
            stats: LegendStats::from_json(jfield(j, "stats")?)?,
            champion: opt_u32(j, "champion")?.map(TeamId),
            trophies: jarr_field(j, "trophies")?
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(|s| s.to_string())
                        .ok_or("trofeo sin nombre")
                })
                .collect::<Result<_, _>>()?,
            national_caps: ju32_of(j, "national_caps")?,
            national_goals: ju32_of(j, "national_goals")?,
            offers: ju32_of(j, "offers")? as usize,
            award: opt_str(j, "award")?,
            awards: match j.get("awards") {
                None | Some(Json::Null) => LegendAwards::default(),
                Some(value) => LegendAwards::from_json(value)?,
            },
            cup_champion: opt_u32(j, "cup_champion")?.map(TeamId),
            contract_years: j
                .get("contract_years")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0) as u8,
            wage: j.get("wage").and_then(|v| v.as_f64()).unwrap_or(120.0) as u32,
        })
    }
}

/// Resumen final cuando la leyenda se retira.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendSummary {
    pub name: String,
    pub position: Position,
    pub age: u8,
    pub seasons: u32,
    pub stats: LegendStats,
    pub best_overall: u8,
    pub clubs: Vec<TeamId>,
    pub trophies: Vec<String>,
    pub national_caps: u32,
    pub national_goals: u32,
    /// Premios individuales ganados en toda la carrera.
    pub awards: u32,
    /// Dinero ganado por sueldos y primas.
    pub earnings: u32,
}

impl LegendSummary {
    pub fn titles(&self) -> usize {
        self.trophies.len()
    }

    fn to_json(&self) -> Json {
        jobj(vec![
            ("name", jstr(self.name.clone())),
            ("position", position_to_json(self.position)),
            ("age", jnum(self.age as f64)),
            ("seasons", jnum(self.seasons as f64)),
            ("stats", self.stats.to_json()),
            ("best_overall", jnum(self.best_overall as f64)),
            (
                "clubs",
                jarr(self.clubs.iter().map(|c| jnum(c.0 as f64)).collect()),
            ),
            (
                "trophies",
                jarr(self.trophies.iter().cloned().map(Json::Str).collect()),
            ),
            ("national_caps", jnum(self.national_caps as f64)),
            ("national_goals", jnum(self.national_goals as f64)),
            ("awards", jnum(self.awards as f64)),
            ("earnings", jnum(self.earnings as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            name: jstr_of(j, "name")?,
            position: position_from_json(jfield(j, "position")?)?,
            age: ju8_of(j, "age")?,
            seasons: ju32_of(j, "seasons")?,
            stats: LegendStats::from_json(jfield(j, "stats")?)?,
            best_overall: ju8_of(j, "best_overall")?,
            clubs: jarr_field(j, "clubs")?
                .iter()
                .map(|item| {
                    item.as_f64()
                        .map(|n| TeamId(n as u32))
                        .ok_or_else(|| "club inválido".to_string())
                })
                .collect::<Result<_, _>>()?,
            trophies: jarr_field(j, "trophies")?
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(|s| s.to_string())
                        .ok_or("trofeo sin nombre")
                })
                .collect::<Result<_, _>>()?,
            national_caps: ju32_of(j, "national_caps")?,
            national_goals: ju32_of(j, "national_goals")?,
            awards: j.get("awards").and_then(|v| v.as_f64()).unwrap_or(0.0) as u32,
            earnings: j.get("earnings").and_then(|v| v.as_f64()).unwrap_or(0.0) as u32,
        })
    }
}

// ---------------------------------------------------------------------------
// Récords
// ---------------------------------------------------------------------------

/// Récords personales de la leyenda, recalculados del historial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LegendRecords {
    /// Más goles en una temporada: (temporada, goles).
    pub most_goals_season: Option<(i32, u32)>,
    /// Más asistencias en una temporada.
    pub most_assists_season: Option<(i32, u32)>,
    /// Más MVP de partido en una temporada.
    pub most_motm_season: Option<(i32, u32)>,
    /// Goles de toda la carrera.
    pub career_goals: u32,
    /// Títulos con clubes.
    pub titles: usize,
    /// Premios individuales de temporada.
    pub awards: u32,
}

// ---------------------------------------------------------------------------
// Carrera
// ---------------------------------------------------------------------------

/// Estado completo de una carrera «Ser leyenda».
#[derive(Debug, Clone)]
pub struct LegendCareer {
    pub player: LegendPlayer,
    pub club: TeamId,
    pub league: CompetitionId,
    pub season: i32,
    /// Fechas del calendario ya jugadas en la temporada en curso.
    pub round: usize,
    pub matches: Vec<LegendMatch>,
    pub stats: LegendStats,
    pub history: Vec<LegendSeasonRecord>,
    pub offers: Vec<TransferOffer>,
    pub national: NationalCareer,
    pub trophies: Vec<LegendTrophy>,
    pub season_finished: bool,
    pub retired: bool,
    pub summary: Option<LegendSummary>,
    pub wage: u32,
    /// Años restantes del contrato con el club.
    pub contract_years: u8,
    /// Dinero acumulado por sueldos y primas.
    pub bank: u32,
    /// Lesión en curso: no juega hasta recuperarse.
    pub injury: Option<Injury>,
    /// Partidos de sanción pendientes.
    pub suspension: u8,
    season_state: Season,
    seed: u64,
}

impl LegendCareer {
    /// Arranca la leyenda con la configuración elegida.
    pub fn new(world: &World, setup: &LegendSetup, seed: u64) -> Result<Self, String> {
        let club = setup
            .resolved_club(world)
            .ok_or("no hay equipos en el mundo")?;
        if world.team(club).is_none() {
            return Err("el club elegido no existe".into());
        }
        let league = league_of(world, club).ok_or("ese club no juega ninguna competición")?;
        let season = world.meta.season.max(1);
        let season_state = build_season(world, season)?;
        if season_state.competition(league).is_none() {
            return Err("la competición del club no se puede jugar (menos de 2 equipos)".into());
        }
        let player = LegendPlayer::from_setup(setup, seed);
        Ok(Self {
            player,
            club,
            league,
            season,
            round: 0,
            matches: Vec::new(),
            stats: LegendStats::default(),
            history: Vec::new(),
            offers: Vec::new(),
            national: NationalCareer::default(),
            trophies: Vec::new(),
            season_finished: false,
            retired: false,
            summary: None,
            wage: 120,
            contract_years: LEGEND_START_CONTRACT_YEARS,
            bank: 0,
            injury: None,
            suspension: 0,
            season_state,
            seed,
        })
    }

    // -- consultas --------------------------------------------------------

    pub fn overall(&self) -> u8 {
        self.player.overall()
    }

    pub fn club_name(&self, world: &World) -> String {
        crate::text::team_name(world, self.club)
    }

    pub fn league_name(&self, world: &World) -> String {
        world
            .competition(self.league)
            .map(|competition| competition.name.clone())
            .unwrap_or_else(|| "sin liga".into())
    }

    /// Equipos de la competición principal del club.
    pub fn team_count(&self, world: &World) -> usize {
        world
            .competition(self.league)
            .map(|competition| competition.teams.len())
            .unwrap_or(0)
            .max(1)
    }

    /// Tabla de posiciones de la liga (fuente de verdad: `rb-comp`).
    pub fn table(&self, world: &World) -> LeagueTable {
        if let Some(table) = self.season_state.table(self.league, 0) {
            return table.clone();
        }
        let teams = world
            .competition(self.league)
            .map(|competition| competition.teams.clone())
            .unwrap_or_default();
        let rules = world
            .competition(self.league)
            .map(|competition| competition.rules.clone())
            .unwrap_or_default();
        LeagueTable::new(&teams, &rules)
    }

    /// Puesto del club en la liga (0 si no está en la tabla).
    pub fn position(&self, _world: &World) -> usize {
        self.season_state
            .table(self.league, 0)
            .and_then(|table| table.position_of(self.club))
            .unwrap_or(0)
    }

    pub fn points(&self, world: &World) -> u32 {
        let table = self.table(world);
        table
            .sorted()
            .iter()
            .find(|entry| entry.team == self.club)
            .map(|entry| entry.points)
            .unwrap_or(0)
    }

    /// Fechas pendientes, ordenadas (una fecha juega todos sus partidos).
    fn pending_dates(&self) -> BTreeSet<GameDate> {
        self.season_state
            .competitions
            .iter()
            .flat_map(|competition| competition.matches.iter())
            .filter(|scheduled| scheduled.result.is_none())
            .map(|scheduled| scheduled.date)
            .collect()
    }

    pub fn next_date(&self) -> Option<GameDate> {
        self.pending_dates().into_iter().next()
    }

    /// Jornadas totales estimadas: jugadas + fechas pendientes.
    pub fn total_rounds(&self) -> usize {
        self.round + self.pending_dates().len()
    }

    fn season_complete(&self) -> bool {
        self.pending_dates().is_empty() && self.season_state.is_complete()
    }

    pub fn can_play(&self) -> bool {
        !self.retired && !self.season_finished
    }

    pub fn can_retire(&self) -> bool {
        !self.retired && self.player.age >= LEGEND_RETIRE_AGE
    }

    pub fn last_match(&self) -> Option<&LegendMatch> {
        self.matches.last()
    }

    pub fn recent_matches(&self, count: usize) -> Vec<&LegendMatch> {
        let start = self.matches.len().saturating_sub(count);
        self.matches[start..].iter().collect()
    }

    /// Estadísticas de toda la carrera (historial + temporada en curso).
    ///
    /// Si la temporada en curso ya se cerró, sus números ya están en el
    /// historial: no se suman dos veces.
    pub fn career_stats(&self) -> LegendStats {
        let mut total = LegendStats::default();
        for record in &self.history {
            total.merge(&record.stats);
        }
        if !self.season_in_history() {
            total.merge(&self.stats);
        }
        total
    }

    /// ¿La temporada en curso ya quedó registrada en el historial?
    pub fn season_in_history(&self) -> bool {
        self.history.last().map(|record| record.season) == Some(self.season)
    }

    pub fn best_overall(&self) -> u8 {
        self.history
            .iter()
            .map(|record| record.overall_after)
            .max()
            .unwrap_or(0)
            .max(self.player.overall())
    }

    /// Clubes de la carrera, en orden de aparición y sin repetir.
    pub fn club_history(&self) -> Vec<TeamId> {
        let mut clubs = Vec::new();
        for record in &self.history {
            if !clubs.contains(&record.club) {
                clubs.push(record.club);
            }
        }
        if !clubs.contains(&self.club) {
            clubs.push(self.club);
        }
        clubs
    }

    pub fn best_offer(&self) -> Option<(usize, TransferOffer)> {
        self.offers
            .iter()
            .copied()
            .enumerate()
            .max_by_key(|(index, offer)| (offer.quality(), Reverse(*index)))
    }

    /// ¿La próxima temporada dispara el retiro obligatorio?
    pub fn forced_retirement_next_season(&self) -> bool {
        self.player.age.saturating_add(1) >= LEGEND_FORCED_RETIRE_AGE
    }

    // -- contrato y disponibilidad ---------------------------------------

    /// ¿Puede jugar la próxima fecha? (sin lesión ni sanción)
    pub fn is_available(&self) -> bool {
        self.injury.is_none() && self.suspension == 0
    }

    /// Motivo por el que no juega, si no está disponible.
    pub fn unavailability(&self) -> Option<String> {
        if let Some(injury) = self.injury {
            Some(format!("lesión: {}", injury.label()))
        } else if self.suspension > 0 {
            Some(format!("sanción: {} partido(s)", self.suspension))
        } else {
            None
        }
    }

    /// ¿La lesión actual es de largo plazo?
    pub fn long_term_injury(&self) -> bool {
        self.injury
            .map(|injury| injury.matches_out >= LONG_TERM_INJURY)
            .unwrap_or(false)
    }

    /// Renueva contrato con el club actual. La prima se acredita al banco.
    pub fn renew_contract(&mut self) -> Result<String, String> {
        if self.retired {
            return Err("la leyenda se retiró".into());
        }
        if self.contract_years > 1 {
            return Err(format!(
                "todavía te quedan {} años de contrato",
                self.contract_years
            ));
        }
        let years = 3;
        let wage = (self.wage + 40 + self.overall() as u32 * 2).max(self.wage + 20);
        let bonus = wage / 2;
        self.contract_years = years;
        self.wage = wage;
        self.bank = self.bank.saturating_add(bonus);
        Ok(format!(
            "contrato renovado por {years} años · sueldo {wage} · prima {bonus}"
        ))
    }

    /// Premios individuales ganados en toda la carrera.
    pub fn award_count(&self) -> u32 {
        self.history
            .iter()
            .map(|record| {
                record.awards.mvp as u32
                    + record.awards.top_scorer as u32
                    + record.awards.best_young as u32
            })
            .sum()
    }

    /// Récords personales de la carrera.
    pub fn records(&self) -> LegendRecords {
        let mut records = LegendRecords {
            career_goals: self.career_stats().goals,
            titles: self.trophies.len(),
            awards: self.award_count(),
            ..LegendRecords::default()
        };
        for record in &self.history {
            if records
                .most_goals_season
                .map(|(_, goals)| record.stats.goals > goals)
                .unwrap_or(true)
            {
                records.most_goals_season = Some((record.season, record.stats.goals));
            }
            if records
                .most_assists_season
                .map(|(_, assists)| record.stats.assists > assists)
                .unwrap_or(true)
            {
                records.most_assists_season = Some((record.season, record.stats.assists));
            }
            if records
                .most_motm_season
                .map(|(_, motm)| record.stats.motm > motm)
                .unwrap_or(true)
            {
                records.most_motm_season = Some((record.season, record.stats.motm));
            }
        }
        records
    }

    /// Palmarés: títulos con clubes y campeones por temporada.
    pub fn palmares_lines(&self, world: &World) -> Vec<String> {
        let mut lines = vec![format!(
            "Títulos con clubes: {} · premios individuales: {}",
            self.trophies.len(),
            self.award_count()
        )];
        for trophy in self.trophies.iter().rev().take(8) {
            lines.push(format!(
                "· T{} · {} · {}",
                trophy.season,
                crate::text::team_name(world, trophy.club),
                trophy.name
            ));
        }
        for record in self.history.iter().rev().take(8) {
            lines.push(format!(
                "· T{}: {}º · liga {} · copa {}",
                record.season,
                record.position,
                record
                    .champion
                    .map(|team| crate::text::team_short(world, team))
                    .unwrap_or_else(|| "s/d".into()),
                record
                    .cup_champion
                    .map(|team| crate::text::team_short(world, team))
                    .unwrap_or_else(|| "s/d".into())
            ));
        }
        lines
    }

    /// Descuenta un partido de lesión o sanción.
    fn tick_availability(&mut self) {
        let mut healed = false;
        if let Some(injury) = &mut self.injury {
            injury.matches_out = injury.matches_out.saturating_sub(1);
            healed = injury.matches_out == 0;
        }
        if healed {
            self.injury = None;
        }
        self.suspension = self.suspension.saturating_sub(1);
    }

    /// Suma una lesión al parte médico personal conservando la peor.
    ///
    /// Es el punto de entrada único para lesionar a la leyenda: lo usa el
    /// sorteo del partido y lo puede usar quien tenga una lesión ya tipada.
    /// Conserva lo peor de cada eje (más partidos de baja y tipo más grave) para
    /// que una lesión nueva nunca acorte la que está en curso.
    pub fn register_injury(&mut self, injury: Injury) -> Injury {
        let kept = match self.injury {
            Some(current)
                if current.matches_out >= injury.matches_out && current.kind >= injury.kind =>
            {
                current
            }
            _ => injury,
        };
        self.injury = Some(kept);
        kept
    }

    /// Tarjetas y lesiones que deja un partido jugado.
    fn apply_match_events(&mut self, played: &LegendMatch, match_seed: u64) {
        let mut rng = Rng::from_parts(match_seed, 0x1A1A_2017);
        if played.red {
            let matches = LEGEND_RED_SUSPENSION + rng.range_u32(0, 1) as u8;
            self.suspension = self.suspension.max(matches);
        } else if played.yellow && self.stats.yellow_cards.is_multiple_of(5) {
            self.suspension = self.suspension.max(1);
        }
        let minutes = played.minutes as f32 / 90.0;
        let risk = (if self.player.age >= 32 { 0.04 } else { 0.022 }) * (0.4 + minutes);
        if let Some(injury) = Injury::roll(&mut rng, risk) {
            self.register_injury(injury);
        }
    }

    // -- temporada --------------------------------------------------------

    /// Juega la próxima fecha del calendario.
    ///
    /// Devuelve el partido de la leyenda si su club jugó esa fecha. Registra
    /// todos los partidos en [`Season`] y descarta la fecha si la serie de copa
    /// necesita penales (se definen con [`shootout`], determinista).
    /// Próximo partido del club de la leyenda en la fecha pendiente.
    pub fn next_club_fixture(&self) -> Option<(CompetitionId, usize, SeasonMatch)> {
        let date = self.next_date()?;
        for competition in &self.season_state.competitions {
            for (index, scheduled) in competition.matches.iter().enumerate() {
                if scheduled.result.is_none()
                    && scheduled.date == date
                    && scheduled.involves(self.club)
                {
                    return Some((competition.id, index, scheduled.clone()));
                }
            }
        }
        None
    }

    pub fn play_next_round(
        &mut self,
        world: &World,
        seed: u64,
    ) -> Result<Option<LegendMatch>, String> {
        self.play_next_round_with(world, seed, None)
    }

    /// Como [`Self::play_next_round`], pero permite inyectar el resultado del
    /// partido del club (por ejemplo, si el usuario lo jugó en la ventana).
    pub fn play_next_round_with(
        &mut self,
        world: &World,
        seed: u64,
        played_result: Option<(CompetitionId, usize, MatchResult)>,
    ) -> Result<Option<LegendMatch>, String> {
        if self.retired {
            return Err("la leyenda se retiró".into());
        }
        if self.season_finished {
            return Err("la temporada ya terminó".into());
        }
        let date = self.next_date().ok_or("no hay más fechas programadas")?;
        let mut pending: Vec<(CompetitionId, usize)> = Vec::new();
        for competition in &self.season_state.competitions {
            for (index, scheduled) in competition.matches.iter().enumerate() {
                if scheduled.result.is_none() && scheduled.date == date {
                    pending.push((competition.id, index));
                }
            }
        }
        if pending.is_empty() {
            return Err("la fecha no tiene partidos pendientes".into());
        }

        let available = self.is_available();
        let mut player_match: Option<(LegendMatch, u64)> = None;
        for (ordinal, (competition, index)) in pending.into_iter().enumerate() {
            let scheduled = self
                .season_state
                .match_at(competition, index)
                .cloned()
                .ok_or("partido inexistente en la temporada")?;
            let rules = world
                .competition(competition)
                .map(|competition| competition.rules.clone())
                .unwrap_or_default();
            let match_seed =
                legend_match_seed(seed ^ self.seed, self.round, competition, index, ordinal);
            let mut result = match played_result {
                Some((played_competition, played_index, result))
                    if played_competition == competition && played_index == index =>
                {
                    result
                }
                _ => quick_simulate(world, scheduled.home, scheduled.away, &rules, match_seed)
                    .to_result(),
            };
            if self
                .season_state
                .record_result(competition, index, result)
                .is_err()
            {
                // Serie eliminatoria sin ganador (agregado empatado): penales.
                let (home_penalties, away_penalties) =
                    shootout(match_seed ^ 0x5EED_2017, scheduled.home, scheduled.away);
                result = result.with_penalties(home_penalties, away_penalties);
                self.season_state
                    .record_result(competition, index, result)?;
            }
            // Si está lesionado o suspendido, el club juega sin la leyenda.
            if scheduled.involves(self.club) && available {
                let played = self.simulate_player_match(world, &scheduled, &result, match_seed);
                self.stats.record(&played);
                self.matches.push(played);
                player_match = Some((played, match_seed));
            }
        }

        self.round += 1;
        // Primero descuentan las ausencias vigentes y después se aplican las
        // tarjetas/lesiones nuevas: una lesión de k partidos hace perder k fechas.
        self.tick_availability();
        if let Some((played, match_seed)) = player_match {
            self.apply_match_events(&played, match_seed);
        }
        self.season_finished = self.season_complete();
        Ok(player_match.map(|(played, _)| played))
    }

    /// Simula todas las fechas restantes. Devuelve cuántos partidos jugó la leyenda.
    pub fn simulate_rest(&mut self, world: &World, seed: u64) -> Result<usize, String> {
        let mut played = 0;
        let mut guard = 0;
        while !self.season_finished {
            guard += 1;
            if guard > 500 {
                return Err("el calendario de la temporada no termina".into());
            }
            let round_seed =
                seed.wrapping_add((self.round as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            if self.play_next_round(world, round_seed)?.is_some() {
                played += 1;
            }
        }
        Ok(played)
    }

    /// Simula el resto de la temporada y la cierra (progresión + mercado).
    pub fn simulate_season(
        &mut self,
        world: &World,
        seed: u64,
    ) -> Result<LegendSeasonRecord, String> {
        self.simulate_rest(world, seed)?;
        self.finish_season(world)
    }

    /// Cierra la temporada: títulos, premios, progresión, selección y ofertas.
    pub fn finish_season(&mut self, world: &World) -> Result<LegendSeasonRecord, String> {
        if self.retired {
            return Err("la leyenda se retiró".into());
        }
        if !self.season_finished {
            return Err("faltan partidos por jugar".into());
        }
        if self.history.last().map(|record| record.season) == Some(self.season) {
            return Err("la temporada ya se cerró".into());
        }
        let report = self.season_state.finish()?;
        let position = self.position(world);
        let champion = self.season_state.champion(self.league);
        let overall_before = self.player.overall();

        // Títulos del club en la temporada.
        let mut season_trophies = Vec::new();
        for winner in &report.champions {
            if winner.team != self.club {
                continue;
            }
            let name = world
                .competition(winner.competition)
                .map(|competition| competition.name.clone())
                .unwrap_or_else(|| "Título".into());
            self.trophies.push(LegendTrophy {
                season: self.season,
                club: self.club,
                name: name.clone(),
            });
            season_trophies.push(name);
        }

        // Premios individuales comparados con los de la liga.
        let awards = legend_awards(
            world,
            &self.table(world),
            self.season,
            self.stats.goals,
            self.stats.average_tenths(),
            self.player.overall(),
            self.player.age,
            position,
        );
        let cup_champion = report
            .champions
            .iter()
            .find(|winner| {
                world
                    .competition(winner.competition)
                    .map(|competition| competition.kind == CompetitionKind::Cup)
                    .unwrap_or(false)
            })
            .map(|winner| winner.team);
        let award = awards.names().first().cloned();
        // El sueldo de la temporada se acredita al banco de la leyenda.
        self.bank = self.bank.saturating_add(self.wage);
        self.develop();
        self.update_national();

        let record = LegendSeasonRecord {
            season: self.season,
            club: self.club,
            age: self.player.age,
            position,
            overall_before,
            overall_after: self.player.overall(),
            stats: self.stats,
            champion,
            trophies: season_trophies,
            national_caps: self.national.caps,
            national_goals: self.national.goals,
            offers: 0,
            award,
            awards,
            cup_champion,
            contract_years: self.contract_years,
            wage: self.wage,
        };

        self.refresh_offers(world, &record);
        let mut record = record;
        record.offers = self.offers.len();
        self.history.push(record.clone());
        Ok(record)
    }

    /// Pasa a la temporada siguiente, aceptando (o no) una oferta de mercado.
    ///
    /// Devuelve la oferta aceptada. Si la edad fuerza el retiro, la carrera
    /// queda retirada con su resumen.
    pub fn next_season(
        &mut self,
        world: &World,
        offer_index: Option<usize>,
    ) -> Result<Option<TransferOffer>, String> {
        if self.retired {
            return Err("la leyenda se retiró".into());
        }
        if !self.season_finished {
            return Err("hay que terminar la temporada actual primero".into());
        }
        if self.history.last().map(|record| record.season) != Some(self.season) {
            return Err("cerrá la temporada antes de continuar".into());
        }
        let accepted = match offer_index {
            Some(index) => Some(*self.offers.get(index).ok_or("oferta inexistente")?),
            None => None,
        };
        if let Some(offer) = accepted {
            self.club = offer.club;
            self.wage = offer.wage;
            self.contract_years = offer.years.max(1);
            self.bank = self.bank.saturating_add(offer.signing_bonus);
            self.league =
                league_of(world, self.club).ok_or("el club nuevo no juega ninguna liga")?;
        } else {
            // Sin oferta aceptada el contrato corre un año; si vence, el club
            // renueva lo mínimo para no dejar a la leyenda sin equipo.
            self.contract_years = self.contract_years.saturating_sub(1);
            if self.contract_years == 0 {
                self.contract_years = 1;
            }
        }
        self.injury = None;
        self.suspension = 0;

        self.player.age = self.player.age.saturating_add(1);
        self.season += 1;
        self.round = 0;
        self.matches.clear();
        self.stats = LegendStats::default();
        self.offers.clear();
        self.season_finished = false;
        self.seed = self.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.season_state = build_season(world, self.season)?;
        if self.player.age >= LEGEND_FORCED_RETIRE_AGE {
            self.retire();
        }
        Ok(accepted)
    }

    /// Retira a la leyenda y arma el resumen de la carrera.
    pub fn retire(&mut self) {
        if self.retired {
            return;
        }
        self.retired = true;
        self.summary = Some(self.build_summary());
    }

    fn build_summary(&self) -> LegendSummary {
        LegendSummary {
            name: self.player.name.clone(),
            position: self.player.position,
            age: self.player.age,
            seasons: self.history.len() as u32,
            stats: self.career_stats(),
            best_overall: self.best_overall(),
            clubs: self.club_history(),
            trophies: self
                .trophies
                .iter()
                .map(|trophy| trophy.name.clone())
                .collect(),
            national_caps: self.national.caps,
            national_goals: self.national.goals,
            awards: self.award_count(),
            earnings: self.bank,
        }
    }

    // -- actuación individual ---------------------------------------------

    /// Deriva la actuación del jugador de la fuerza del equipo, su overall, sus
    /// minutos y un RNG con semilla del partido. Determinista.
    fn simulate_player_match(
        &self,
        world: &World,
        scheduled: &SeasonMatch,
        result: &MatchResult,
        match_seed: u64,
    ) -> LegendMatch {
        let is_home = scheduled.home == self.club;
        let (team_goals, rival_goals) = if is_home {
            (result.home_goals, result.away_goals)
        } else {
            (result.away_goals, result.home_goals)
        };
        let rival = if is_home {
            scheduled.away
        } else {
            scheduled.home
        };

        let team_power = rb_sim::team_strength(world, self.club).overall;
        let rival_power = rb_sim::team_strength(world, rival).overall;
        let overall = self.player.overall() as f32;
        let line = self.player.position.line();
        let mut rng = Rng::from_parts(match_seed, self.seed ^ ((self.season as u64) << 32));

        // Titularidad según la diferencia con el nivel del plantel.
        let gap = overall - team_power;
        let start_chance = (0.72 + gap / 45.0).clamp(0.30, 0.98);
        let started = rng.chance(start_chance);
        let minutes: u8 = if started {
            90
        } else {
            rng.range_u32(8, 32) as u8
        };
        let involvement = minutes as f32 / 90.0;
        let quality = ((overall - 45.0) / 50.0).clamp(0.05, 1.1);

        // Goles: más probables para delanteros y si el equipo convirtió.
        let goal_weight = match line {
            PositionLine::Goalkeeper => 0.01,
            PositionLine::Defense => 0.10,
            PositionLine::Midfield => 0.35,
            PositionLine::Attack => 0.62,
        };
        let goal_lambda =
            involvement * goal_weight * (0.25 + quality * 0.85) * (0.55 + team_goals as f32 * 0.22);
        let goals = poisson(&mut rng, goal_lambda).min(team_goals).min(4);

        // Asistencias: los mediocampistas crean más.
        let assist_weight = match line {
            PositionLine::Goalkeeper => 0.01,
            PositionLine::Defense => 0.14,
            PositionLine::Midfield => 0.42,
            PositionLine::Attack => 0.30,
        };
        let assist_lambda = involvement
            * assist_weight
            * (0.30 + quality * 0.70)
            * (0.50 + team_goals as f32 * 0.18);
        let assists = poisson(&mut rng, assist_lambda)
            .min(team_goals.saturating_sub(goals))
            .min(3);

        // Tarjetas: un poco más probables en defensa y mediocampo.
        let card_base = match line {
            PositionLine::Defense | PositionLine::Midfield => 0.11,
            PositionLine::Attack => 0.08,
            PositionLine::Goalkeeper => 0.03,
        };
        let yellow = rng.chance(card_base * involvement);
        let red = rng.chance(0.006) || (yellow && rng.chance(0.008));

        // Calificación: base 6.0 ajustada por actuación, resultado y rival.
        let result_bonus = if team_goals > rival_goals {
            0.35
        } else if team_goals < rival_goals {
            -0.35
        } else {
            0.0
        };
        let mut rating = 6.0
            + goals as f32 * 0.75
            + assists as f32 * 0.35
            + result_bonus
            + ((overall - rival_power) / 120.0).clamp(-0.35, 0.35)
            + (involvement - 0.65) * 0.35
            + rng.range_f32(-0.3, 0.3);
        if yellow {
            rating -= 0.15;
        }
        if red {
            rating -= 0.9;
        }
        let rating_tenths = (rating.clamp(1.0, 10.0) * 10.0).round() as u8;

        LegendMatch {
            season: self.season,
            round: self.round,
            home: scheduled.home,
            away: scheduled.away,
            home_goals: result.home_goals,
            away_goals: result.away_goals,
            started,
            minutes,
            goals,
            assists,
            yellow,
            red,
            rating_tenths,
        }
    }

    // -- progresión -------------------------------------------------------

    /// Ajusta atributos según rendimiento y edad.
    fn develop(&mut self) {
        let average = self.stats.average_rating();
        let apps = self.stats.matches as f32;
        let production = (self.stats.goals as f32 * 0.35 + self.stats.assists as f32 * 0.20)
            / apps.max(1.0).sqrt()
            + (average - 6.0) * 1.4;
        let age = self.player.age;
        let age_factor = match age {
            16..=19 => 1.7,
            20..=23 => 1.35,
            24..=27 => 0.9,
            28..=30 => 0.0,
            31..=32 => -0.5,
            33..=34 => -1.0,
            35..=36 => -1.6,
            _ => -2.4,
        };
        let growth = (1.0 + production) * age_factor;
        let physical_factor = match age {
            ..=27 => 1.0,
            28..=30 => 0.8,
            31..=33 => 1.2,
            _ => 1.5,
        };
        let pace_factor = match age {
            ..=27 => 1.0,
            28..=30 => 0.6,
            31..=33 => 1.2,
            _ => 1.6,
        };

        let position = self.player.position;
        let line = position.line();
        let attributes = &mut self.player.attributes;
        let bump = |value: &mut u8, factor: f32| {
            let next = *value as f32 + growth * factor;
            *value = next.round().clamp(1.0, 99.0) as u8;
        };

        let attack = match line {
            PositionLine::Goalkeeper => 0.1,
            PositionLine::Defense => 0.4,
            PositionLine::Midfield => 0.8,
            PositionLine::Attack => 1.2,
        };
        bump(&mut attributes.shooting, attack);
        bump(&mut attributes.finishing, attack);

        let creation = match line {
            PositionLine::Goalkeeper => 0.2,
            PositionLine::Defense => 0.5,
            PositionLine::Midfield => 1.2,
            PositionLine::Attack => 0.7,
        };
        bump(&mut attributes.passing, creation);
        bump(&mut attributes.vision, creation);

        let skill = match line {
            PositionLine::Goalkeeper => 0.1,
            PositionLine::Defense => 0.5,
            PositionLine::Midfield => 0.9,
            PositionLine::Attack => 1.1,
        };
        bump(&mut attributes.dribbling, skill);
        bump(&mut attributes.ball_control, skill);

        let marking = match line {
            PositionLine::Goalkeeper => 0.1,
            PositionLine::Defense => 1.2,
            PositionLine::Midfield => 0.6,
            PositionLine::Attack => 0.3,
        };
        bump(&mut attributes.defending, marking);
        bump(&mut attributes.tackling, marking);

        bump(&mut attributes.physical, 0.7 * physical_factor);
        bump(
            &mut attributes.stamina,
            0.7 * if age <= 30 { 1.0 } else { physical_factor },
        );
        bump(&mut attributes.pace, 0.8 * pace_factor);
        bump(&mut attributes.acceleration, 0.8 * pace_factor);

        if position.is_goalkeeper() {
            bump(&mut attributes.gk_reflexes, 1.2);
            bump(&mut attributes.gk_handling, 1.2);
        }
    }

    // -- selección --------------------------------------------------------

    /// Convoca a la selección si el nivel y la temporada lo justifican.
    fn update_national(&mut self) {
        let overall = self.player.overall();
        let average = self.stats.average_rating();
        if overall < 70 || average < 6.3 {
            return;
        }
        let mut rng = Rng::from_parts(
            self.seed,
            ((self.season as u64) << 8) | self.player.age as u64,
        );
        let caps = rng.range_u32(2, 6);
        let goal_chance = match self.player.position.line() {
            PositionLine::Goalkeeper => 0.0,
            PositionLine::Defense => 0.08,
            PositionLine::Midfield => 0.30,
            PositionLine::Attack => 0.55,
        };
        let goals = (caps as f32 * goal_chance * (overall as f32 / 80.0)).round() as u32;
        let tournament = if self.season.rem_euclid(4) == 2 {
            "Copa del Mundo"
        } else if self.season.rem_euclid(4) == 0 {
            "Eliminatorias"
        } else {
            "Amistosos"
        };
        self.national.caps += caps;
        self.national.goals += goals;
        self.national.callups.push(NationalCallup {
            season: self.season,
            age: self.player.age,
            caps,
            goals,
            tournament: tournament.to_string(),
        });
    }

    // -- mercado ----------------------------------------------------------

    /// Genera ofertas deterministas de otros clubes según la temporada jugada.
    fn refresh_offers(&mut self, world: &World, record: &LegendSeasonRecord) {
        self.offers.clear();
        let overall = self.player.overall() as i32;
        let average = record.stats.average_tenths() as i32;
        let production = record.stats.goals as i32 * 2 + record.stats.assists as i32;
        let age_penalty = (self.player.age as i32 - 27).max(0) * 2;
        let standing = overall * 2 + (average - 60) / 2 + production - age_penalty;

        let mut rng = Rng::from_parts(self.seed ^ ((self.season as u64) << 17), 0x0FFE_2017);
        let mut clubs: Vec<TeamId> = world
            .teams
            .keys()
            .copied()
            .filter(|club| *club != self.club)
            .collect();
        clubs.sort_by_key(|club| {
            (
                Reverse(world.team(*club).map(|team| team.reputation).unwrap_or(0)),
                club.0,
            )
        });

        for club in clubs {
            let prestige = world.team(club).map(|team| team.reputation).unwrap_or(50) as i32;
            let pull = standing - prestige * 2;
            let chance = if pull > 20 {
                0.85
            } else if pull > 0 {
                0.5
            } else if pull > -15 {
                0.2
            } else {
                0.05
            };
            if !rng.chance(chance) {
                continue;
            }
            let wage = ((prestige.max(1) as u32 * 3 + overall as u32 * 3) / 10 * 10).max(50);
            let years = if self.player.age <= 26 {
                rng.range_u32(3, 5)
            } else {
                rng.range_u32(1, 3)
            } as u8;
            self.offers.push(TransferOffer {
                club,
                wage,
                years,
                prestige: prestige.clamp(1, 99) as u8,
                signing_bonus: wage / 2,
            });
            if self.offers.len() >= LEGEND_MARKET_LIMIT {
                break;
            }
        }

        // Garantía determinista: una gran temporada siempre recibe al menos una
        // oferta del club más reputado que no sea el actual.
        if self.offers.is_empty() && standing >= 120 {
            if let Some(club) = world
                .teams
                .values()
                .filter(|team| team.id != self.club)
                .max_by_key(|team| (team.reputation, Reverse(team.id.0)))
                .map(|team| team.id)
            {
                let prestige = world.team(club).map(|team| team.reputation).unwrap_or(50);
                let wage = (prestige as u32 * 30 + overall as u32 * 25).max(50);
                self.offers.push(TransferOffer {
                    club,
                    wage,
                    years: 3,
                    prestige,
                    signing_bonus: wage / 2,
                });
            }
        }

        // Oferta de renovación del club actual: aparece cuando el contrato
        // vence pronto y compite con las ofertas de otros clubes.
        if self.contract_years <= 2 {
            let prestige = world
                .team(self.club)
                .map(|team| team.reputation)
                .unwrap_or(50);
            let wage = self.wage + 30 + self.player.overall() as u32;
            self.offers.push(TransferOffer {
                club: self.club,
                wage,
                years: 3,
                prestige,
                signing_bonus: wage / 3,
            });
        }

        self.offers
            .sort_by_key(|offer| (Reverse(offer.quality()), offer.club.0));
        self.offers.truncate(LEGEND_MARKET_LIMIT);
    }

    // -- persistencia -----------------------------------------------------

    pub fn to_json(&self) -> Json {
        jobj(vec![
            ("version", jnum(1.0)),
            ("player", self.player.to_json()),
            ("club", jnum(self.club.0 as f64)),
            ("league", jnum(self.league.0 as f64)),
            ("season", jnum(self.season as f64)),
            ("round", jnum(self.round as f64)),
            (
                "matches",
                jarr(self.matches.iter().map(|played| played.to_json()).collect()),
            ),
            ("stats", self.stats.to_json()),
            (
                "history",
                jarr(
                    self.history
                        .iter()
                        .map(LegendSeasonRecord::to_json)
                        .collect(),
                ),
            ),
            (
                "offers",
                jarr(self.offers.iter().map(|offer| offer.to_json()).collect()),
            ),
            ("national", self.national.to_json()),
            (
                "trophies",
                jarr(self.trophies.iter().map(LegendTrophy::to_json).collect()),
            ),
            ("season_finished", jbool(self.season_finished)),
            ("retired", jbool(self.retired)),
            (
                "summary",
                self.summary
                    .as_ref()
                    .map(LegendSummary::to_json)
                    .unwrap_or(Json::Null),
            ),
            ("wage", jnum(self.wage as f64)),
            ("contract_years", jnum(self.contract_years as f64)),
            ("bank", jnum(self.bank as f64)),
            (
                "injury",
                self.injury
                    .map(|injury| injury.to_json())
                    .unwrap_or(Json::Null),
            ),
            ("suspension", jnum(self.suspension as f64)),
            ("seed", jnum(self.seed as f64)),
            ("season_state", self.season_state.to_json()),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            player: LegendPlayer::from_json(jfield(j, "player")?)?,
            club: TeamId(ju32_of(j, "club")?),
            league: CompetitionId(ju32_of(j, "league")?),
            season: ji32_of(j, "season")?,
            round: jusize_of(j, "round")?,
            matches: jarr_field(j, "matches")?
                .iter()
                .map(LegendMatch::from_json)
                .collect::<Result<_, _>>()?,
            stats: LegendStats::from_json(jfield(j, "stats")?)?,
            history: jarr_field(j, "history")?
                .iter()
                .map(LegendSeasonRecord::from_json)
                .collect::<Result<_, _>>()?,
            offers: jarr_field(j, "offers")?
                .iter()
                .map(TransferOffer::from_json)
                .collect::<Result<_, _>>()?,
            national: NationalCareer::from_json(jfield(j, "national")?)?,
            trophies: jarr_field(j, "trophies")?
                .iter()
                .map(LegendTrophy::from_json)
                .collect::<Result<_, _>>()?,
            season_finished: jbool_of(j, "season_finished")?,
            retired: jbool_of(j, "retired")?,
            summary: match j.get("summary") {
                None | Some(Json::Null) => None,
                Some(value) => Some(LegendSummary::from_json(value)?),
            },
            wage: ju32_of(j, "wage")?,
            contract_years: j
                .get("contract_years")
                .and_then(|value| value.as_f64())
                .unwrap_or(LEGEND_START_CONTRACT_YEARS as f64) as u8,
            bank: j
                .get("bank")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0) as u32,
            injury: match j.get("injury") {
                None | Some(Json::Null) => None,
                Some(value) => Some(Injury::from_json(value)?),
            },
            suspension: j
                .get("suspension")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0) as u8,
            seed: ju64_of(j, "seed")?,
            season_state: Season::from_json(jfield(j, "season_state")?)?,
        })
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
            }
        }
        std::fs::write(path, self.to_json().to_string_pretty())
            .map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let contents = std::fs::read_to_string(path)
            .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
        let json = rb_core::json::parse(&contents)
            .map_err(|e| format!("JSON inválido en {}: {e}", path.display()))?;
        Self::from_json(&json)
    }

    /// Guarda la leyenda en `dir/<nombre>.json`.
    pub fn save_named(&self, dir: &Path, name: &str) -> Result<PathBuf, String> {
        let path = dir.join(format!("{}.json", sanitize_name(name)));
        self.save(&path)?;
        Ok(path)
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Directorio de leyendas guardadas dentro del directorio de partidas.
pub fn legends_dir(base: &Path) -> PathBuf {
    base.join(LEGEND_SAVE_SUBDIR)
}

/// Liga (o competición jugable) del club.
fn league_of(world: &World, club: TeamId) -> Option<CompetitionId> {
    world
        .competitions
        .values()
        .find(|competition| competition.is_league() && competition.teams.contains(&club))
        .map(|competition| competition.id)
        .or_else(|| {
            world
                .competitions
                .values()
                .find(|competition| {
                    competition.teams.contains(&club) && competition.teams.len() >= 2
                })
                .map(|competition| competition.id)
        })
}

/// Arma la temporada compartida (`rb-comp`) para un año.
fn build_season(world: &World, year: i32) -> Result<Season, String> {
    let config = SeasonConfig {
        start: GameDate::new(year, 7, 1),
        ..SeasonConfig::default()
    };
    Season::from_world(world, year, config)
}

/// Semilla estable de un partido: depende de la semilla, la jornada y el
/// partido, nunca del orden de iteración de un `HashMap`.
fn legend_match_seed(
    seed: u64,
    round: usize,
    competition: CompetitionId,
    index: usize,
    ordinal: usize,
) -> u64 {
    let mut value = seed.wrapping_add((round as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    value ^= (competition.0 as u64) << 32;
    value ^= (index as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value ^= (ordinal as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
    value
}

/// Muestreo de Poisson por transformada inversa (Knuth).
fn poisson(rng: &mut Rng, lambda: f32) -> u8 {
    let limit = (-lambda.max(0.0)).exp();
    let mut k: u8 = 0;
    let mut product = 1.0f32;
    loop {
        product *= rng.next_f32();
        if product <= limit || k >= 15 {
            return k;
        }
        k = k.saturating_add(1);
    }
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

fn jnum(value: f64) -> Json {
    Json::Num(value)
}

fn jstr(value: impl Into<String>) -> Json {
    Json::Str(value.into())
}

fn jbool(value: bool) -> Json {
    Json::Bool(value)
}

fn jobj(fields: Vec<(&str, Json)>) -> Json {
    Json::Obj(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

fn jarr(items: Vec<Json>) -> Json {
    Json::Arr(items)
}

fn jfield<'a>(j: &'a Json, key: &str) -> Result<&'a Json, String> {
    j.get(key).ok_or_else(|| format!("falta el campo '{key}'"))
}

fn jarr_field<'a>(j: &'a Json, key: &str) -> Result<&'a [Json], String> {
    jfield(j, key)?
        .as_arr()
        .ok_or_else(|| format!("'{key}' no es una lista"))
}

fn jstr_of(j: &Json, key: &str) -> Result<String, String> {
    jfield(j, key)?
        .as_str()
        .map(|value| value.to_string())
        .ok_or_else(|| format!("'{key}' no es texto"))
}

fn jbool_of(j: &Json, key: &str) -> Result<bool, String> {
    jfield(j, key)?
        .as_bool()
        .ok_or_else(|| format!("'{key}' no es booleano"))
}

fn jnum_of(j: &Json, key: &str) -> Result<f64, String> {
    jfield(j, key)?
        .as_f64()
        .ok_or_else(|| format!("'{key}' no es número"))
}

fn ju8_of(j: &Json, key: &str) -> Result<u8, String> {
    Ok(jnum_of(j, key)? as u8)
}

fn ju32_of(j: &Json, key: &str) -> Result<u32, String> {
    Ok(jnum_of(j, key)? as u32)
}

fn ju64_of(j: &Json, key: &str) -> Result<u64, String> {
    Ok(jnum_of(j, key)? as u64)
}

fn ji32_of(j: &Json, key: &str) -> Result<i32, String> {
    Ok(jnum_of(j, key)? as i32)
}

fn jusize_of(j: &Json, key: &str) -> Result<usize, String> {
    Ok(jnum_of(j, key)? as usize)
}

fn opt_u32(j: &Json, key: &str) -> Result<Option<u32>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .map(|number| Some(number as u32))
            .ok_or_else(|| format!("'{key}' no es número")),
    }
}

fn opt_str(j: &Json, key: &str) -> Result<Option<String>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .map(|text| Some(text.to_string()))
            .ok_or_else(|| format!("'{key}' no es texto")),
    }
}

fn position_to_json(position: Position) -> Json {
    jstr(position.short())
}

fn position_from_json(j: &Json) -> Result<Position, String> {
    let raw = j.as_str().ok_or("la posición no es texto")?;
    legend_positions()
        .into_iter()
        .find(|position| position.short().eq_ignore_ascii_case(raw))
        .ok_or_else(|| format!("posición desconocida '{raw}'"))
}

fn attributes_to_json(attributes: &Attributes) -> Json {
    jobj(vec![
        ("pace", jnum(attributes.pace as f64)),
        ("acceleration", jnum(attributes.acceleration as f64)),
        ("shooting", jnum(attributes.shooting as f64)),
        ("finishing", jnum(attributes.finishing as f64)),
        ("passing", jnum(attributes.passing as f64)),
        ("vision", jnum(attributes.vision as f64)),
        ("dribbling", jnum(attributes.dribbling as f64)),
        ("ball_control", jnum(attributes.ball_control as f64)),
        ("defending", jnum(attributes.defending as f64)),
        ("tackling", jnum(attributes.tackling as f64)),
        ("physical", jnum(attributes.physical as f64)),
        ("stamina", jnum(attributes.stamina as f64)),
        ("gk_reflexes", jnum(attributes.gk_reflexes as f64)),
        ("gk_handling", jnum(attributes.gk_handling as f64)),
    ])
}

fn attributes_from_json(j: &Json) -> Result<Attributes, String> {
    Ok(Attributes {
        pace: ju8_of(j, "pace")?,
        acceleration: ju8_of(j, "acceleration")?,
        shooting: ju8_of(j, "shooting")?,
        finishing: ju8_of(j, "finishing")?,
        passing: ju8_of(j, "passing")?,
        vision: ju8_of(j, "vision")?,
        dribbling: ju8_of(j, "dribbling")?,
        ball_control: ju8_of(j, "ball_control")?,
        defending: ju8_of(j, "defending")?,
        tackling: ju8_of(j, "tackling")?,
        physical: ju8_of(j, "physical")?,
        stamina: ju8_of(j, "stamina")?,
        gk_reflexes: ju8_of(j, "gk_reflexes")?,
        gk_handling: ju8_of(j, "gk_handling")?,
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_setup(world: &World) -> LegendSetup {
        LegendSetup {
            name: "Diego Leyenda".into(),
            position: Position::Cf,
            age: 18,
            nationality: "Argentina".into(),
            number: 10,
            club: world.teams.keys().next().copied(),
        }
    }

    fn sample_career() -> (World, LegendCareer) {
        let world = World::sample();
        let setup = sample_setup(&world);
        let career = LegendCareer::new(&world, &setup, 2017).unwrap();
        (world, career)
    }

    /// Sube todos los atributos para simular un jugador de elite.
    fn boost(career: &mut LegendCareer, value: u8) {
        let attributes = &mut career.player.attributes;
        attributes.pace = value;
        attributes.acceleration = value;
        attributes.shooting = value;
        attributes.finishing = value;
        attributes.passing = value;
        attributes.vision = value;
        attributes.dribbling = value;
        attributes.ball_control = value;
        attributes.defending = value;
        attributes.tackling = value;
        attributes.physical = value;
        attributes.stamina = value;
        attributes.gk_reflexes = value;
        attributes.gk_handling = value;
    }

    #[test]
    fn setup_fields_apply_and_validate() {
        let mut setup = LegendSetup::default();
        LegendField::Name
            .apply(&mut setup, "  María Gol  ")
            .unwrap();
        assert_eq!(setup.name, "María Gol");
        LegendField::Position.apply(&mut setup, "GK").unwrap();
        assert_eq!(setup.position, Position::Gk);
        LegendField::Age.apply(&mut setup, "20").unwrap();
        assert_eq!(setup.age, 20);
        LegendField::Number.apply(&mut setup, "1").unwrap();
        assert_eq!(setup.number, 1);
        LegendField::Nationality
            .apply(&mut setup, "Uruguay")
            .unwrap();
        assert_eq!(setup.nationality, "Uruguay");

        assert!(LegendField::Age.apply(&mut setup, "40").is_err());
        assert!(LegendField::Position.apply(&mut setup, "XX").is_err());
        assert!(LegendField::Number.apply(&mut setup, "0").is_err());
        assert!(LegendField::Name.apply(&mut setup, "   ").is_err());
        for field in LEGEND_FIELDS {
            assert!(!field.label().is_empty());
            assert!(!field.current(&setup).is_empty());
            let _ = field.kind();
        }
    }

    #[test]
    fn starting_player_is_position_aware() {
        let forward = LegendPlayer::from_setup(&LegendSetup::default(), 7);
        assert!(forward.attributes.shooting > forward.attributes.defending);
        assert!(forward.overall() > 40);

        let gk_setup = LegendSetup {
            position: Position::Gk,
            ..Default::default()
        };
        let goalkeeper = LegendPlayer::from_setup(&gk_setup, 7);
        assert!(goalkeeper.attributes.gk_reflexes > goalkeeper.attributes.finishing);
        assert!(goalkeeper.overall() > 40);
    }

    #[test]
    fn new_requires_valid_club_and_competition() {
        let world = World::sample();
        let mut setup = sample_setup(&world);
        assert!(LegendCareer::new(&world, &setup, 1).is_ok());

        setup.club = Some(TeamId(9_999));
        assert!(LegendCareer::new(&world, &setup, 1).is_err());
    }

    #[test]
    fn full_season_plays_and_finishes() {
        let (world, mut career) = sample_career();
        let record = career.simulate_season(&world, 11).unwrap();
        assert!(career.season_finished);
        assert_eq!(career.history.len(), 1);
        assert_eq!(record.season, career.season);
        assert!(record.stats.matches > 0);
        assert!(record.position >= 1 && record.position <= career.team_count(&world));
        assert!(career.stats.matches > 0);
        assert_eq!(career.stats.matches as usize, career.matches.len());
        assert!(career.next_date().is_none());
        // Todos los equipos de la liga jugaron todos sus partidos.
        let rivals = career.team_count(&world) as u32;
        assert!(career
            .table(&world)
            .entries()
            .iter()
            .all(|entry| entry.played == (rivals - 1) * 2));
        // La temporada cerrada no se puede volver a cerrar ni jugar.
        assert!(career.play_next_round(&world, 1).is_err());
        assert!(career.finish_season(&world).is_err());
        // El historial ya incluye la temporada: las estadísticas no se duplican.
        assert_eq!(career.career_stats(), career.history[0].stats);
    }

    #[test]
    fn an_injured_legend_does_not_play_and_is_discounted_once() {
        let (world, mut career) = sample_career();
        career.injury = Some(Injury {
            kind: crate::contracts::InjuryKind::Muscle,
            matches_out: 2,
        });
        let matches_before = career.stats.matches;
        let played = career.play_next_round(&world, 1).unwrap();
        assert!(played.is_none(), "lesionado no juega");
        assert_eq!(career.stats.matches, matches_before);
        assert_eq!(
            career.injury.map(|injury| injury.matches_out),
            Some(1),
            "la baja se descuenta una vez por fecha"
        );
        // La fecha siguiente tampoco juega y, cumplida la baja, se cura.
        let played = career.play_next_round(&world, 2).unwrap();
        assert!(played.is_none());
        assert_eq!(career.injury, None);
    }

    #[test]
    fn registering_an_injury_keeps_the_worst() {
        let (_world, mut career) = sample_career();
        let knock = Injury {
            kind: crate::contracts::InjuryKind::Knock,
            matches_out: 1,
        };
        let ligament = Injury {
            kind: crate::contracts::InjuryKind::Ligament,
            matches_out: 5,
        };
        assert_eq!(career.register_injury(knock), knock);
        assert_eq!(career.register_injury(ligament), ligament);
        // Una más leve no acorta la baja en curso.
        assert_eq!(career.register_injury(knock), ligament);
        assert_eq!(career.injury, Some(ligament));
    }

    #[test]
    fn a_window_played_round_discounts_the_injury_once() {
        let (world, mut career) = sample_career();
        let (competition, index, _) = career.next_club_fixture().expect("hay fecha del club");
        career.injury = Some(Injury {
            kind: crate::contracts::InjuryKind::Ligament,
            matches_out: 6,
        });
        let result = MatchResult::new(1, 0);
        career
            .play_next_round_with(&world, 3, Some((competition, index, result)))
            .unwrap();
        // La baja previa se descuenta una sola vez; si el sorteo del partido
        // sumó otra lesión, `register_injury` conserva la peor.
        let remaining = career.injury.expect("sigue lesionado").matches_out;
        assert!(remaining >= 5, "sin doble descuento: {remaining}");
    }

    #[test]
    fn same_seed_reproduces_the_same_career() {
        let world = World::sample();
        let setup = sample_setup(&world);
        let mut career_a = LegendCareer::new(&world, &setup, 1234).unwrap();
        let mut career_b = LegendCareer::new(&world, &setup, 1234).unwrap();

        career_a.simulate_season(&world, 77).unwrap();
        career_b.simulate_season(&world, 77).unwrap();

        assert_eq!(career_a.player, career_b.player);
        assert_eq!(career_a.matches, career_b.matches);
        assert_eq!(career_a.stats, career_b.stats);
        assert_eq!(career_a.history, career_b.history);
        assert_eq!(career_a.offers, career_b.offers);
        assert_eq!(career_a.national, career_b.national);
        assert_eq!(career_a.trophies, career_b.trophies);
        assert_eq!(
            career_a.season_state.to_json().to_string_compact(),
            career_b.season_state.to_json().to_string_compact()
        );
    }

    #[test]
    fn different_seed_changes_the_performances() {
        let world = World::sample();
        let setup = sample_setup(&world);
        let mut career_a = LegendCareer::new(&world, &setup, 1).unwrap();
        let mut career_b = LegendCareer::new(&world, &setup, 2).unwrap();
        career_a.simulate_season(&world, 77).unwrap();
        career_b.simulate_season(&world, 77).unwrap();
        assert_ne!(career_a.matches, career_b.matches);
    }

    #[test]
    fn young_player_grows_after_a_season() {
        let (world, mut career) = sample_career();
        let before = career.overall();
        career.simulate_season(&world, 5).unwrap();
        let after = career.overall();
        assert!(
            after > before,
            "un joven debería crecer: {before} -> {after}"
        );
        assert_eq!(career.history[0].overall_after, after);
        assert!(career.history[0].overall_before <= after);
        assert!(career.history[0].stats.matches > 0);
    }

    #[test]
    fn old_player_declines() {
        let (world, mut career) = sample_career();
        career.player.age = 36;
        boost(&mut career, 80);
        let before = career.overall();
        career.simulate_season(&world, 5).unwrap();
        let after = career.overall();
        assert!(
            after < before,
            "un veterano debería bajar: {before} -> {after}"
        );
    }

    #[test]
    fn market_generates_offers_and_accepting_moves_club() {
        let (world, mut career) = sample_career();
        boost(&mut career, 92);
        career.simulate_season(&world, 8).unwrap();
        assert!(
            !career.offers.is_empty(),
            "una temporada de elite debe generar ofertas"
        );
        let old_club = career.club;
        let old_age = career.player.age;
        let offer = career.offers[0];
        assert_ne!(offer.club, old_club);
        let accepted = career.next_season(&world, Some(0)).unwrap();
        assert_eq!(accepted.map(|offer| offer.club), Some(offer.club));
        assert_eq!(career.club, offer.club);
        assert_eq!(career.player.age, old_age + 1);
        assert_eq!(career.round, 0);
        assert!(!career.history.is_empty());
        assert!(!career.season_finished);
        assert!(career.league_name(&world) != "sin liga");
    }

    #[test]
    fn staying_at_club_keeps_team() {
        let (world, mut career) = sample_career();
        career.simulate_season(&world, 9).unwrap();
        let club = career.club;
        career.next_season(&world, None).unwrap();
        assert_eq!(career.club, club);
    }

    #[test]
    fn retirement_is_forced_at_max_age() {
        let (world, mut career) = sample_career();
        career.player.age = LEGEND_FORCED_RETIRE_AGE - 1;
        career.simulate_season(&world, 3).unwrap();
        career.next_season(&world, None).unwrap();
        assert!(career.retired);
        let summary = career.summary.as_ref().unwrap();
        assert!(summary.seasons >= 1);
        assert!(summary.stats.matches > 0);
        assert!(career.play_next_round(&world, 1).is_err());
    }

    #[test]
    fn explicit_retirement_builds_summary() {
        let (world, mut career) = sample_career();
        career.player.age = LEGEND_RETIRE_AGE;
        assert!(career.can_retire());
        career.simulate_season(&world, 4).unwrap();
        career.retire();
        assert!(career.retired);
        let summary = career.summary.clone().unwrap();
        assert_eq!(summary.name, career.player.name);
        assert!(summary.stats.matches > 0);
        assert!(!summary.clubs.is_empty());
        // Retirarse de nuevo no cambia nada.
        let before = career.summary.clone();
        career.retire();
        assert_eq!(career.summary, before);
    }

    #[test]
    fn national_team_calls_up_elite_players() {
        let (world, mut career) = sample_career();
        boost(&mut career, 94);
        career.simulate_season(&world, 6).unwrap();
        assert!(career.national.caps > 0, "elite sin convocatoria");
        assert!(!career.national.callups.is_empty());
        assert!(
            career.national.callups[0].tournament.contains("Mundo")
                || !career.national.callups[0].tournament.is_empty()
        );
    }

    #[test]
    fn json_roundtrip_preserves_and_continues_the_career() {
        let (world, mut career) = sample_career();
        career.simulate_season(&world, 21).unwrap();

        let text = career.to_json().to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let mut loaded = LegendCareer::from_json(&parsed).unwrap();

        assert_eq!(loaded.player, career.player);
        assert_eq!(loaded.club, career.club);
        assert_eq!(loaded.league, career.league);
        assert_eq!(loaded.season, career.season);
        assert_eq!(loaded.stats, career.stats);
        assert_eq!(loaded.matches, career.matches);
        assert_eq!(loaded.history, career.history);
        assert_eq!(loaded.offers, career.offers);
        assert_eq!(loaded.national, career.national);
        assert_eq!(loaded.season_finished, career.season_finished);

        career.next_season(&world, None).unwrap();
        loaded.next_season(&world, None).unwrap();
        assert_eq!(loaded.season, career.season);
        assert_eq!(loaded.seed, career.seed);
        career.simulate_season(&world, 33).unwrap();
        loaded.simulate_season(&world, 33).unwrap();
        assert_eq!(loaded.matches, career.matches);
        assert_eq!(loaded.history, career.history);
        assert_eq!(loaded.offers, career.offers);
    }

    #[test]
    fn save_and_load_file() {
        let (world, mut career) = sample_career();
        career.simulate_season(&world, 12).unwrap();
        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball-legend-test-{}-{}",
            std::process::id(),
            career.season
        ));
        let path = career.save_named(&dir, "Mi Leyenda").unwrap();
        assert!(path.exists());
        let loaded = LegendCareer::load(&path).unwrap();
        assert_eq!(loaded.player, career.player);
        assert_eq!(loaded.history, career.history);
        assert_eq!(loaded.club, career.club);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contract_renewal_pays_a_bonus() {
        let (_world, mut career) = sample_career();
        assert!(career.renew_contract().is_err(), "contrato todavía largo");
        career.contract_years = 1;
        let bank = career.bank;
        let wage = career.wage;
        let message = career.renew_contract().unwrap();
        assert!(!message.is_empty());
        assert!(career.contract_years > 1);
        assert!(career.wage >= wage);
        assert!(career.bank > bank);
    }

    #[test]
    fn injuries_and_suspensions_block_matches() {
        use crate::contracts::InjuryKind;

        let (world, mut injured) = sample_career();
        injured.injury = Some(Injury {
            kind: InjuryKind::Fracture,
            matches_out: 10,
        });
        assert!(injured.long_term_injury());
        assert!(!injured.is_available());
        injured.simulate_season(&world, 9).unwrap();

        let (healthy_world, mut healthy) = sample_career();
        healthy.simulate_season(&healthy_world, 9).unwrap();
        assert!(
            injured.stats.matches < healthy.stats.matches,
            "las bajas deben costar partidos: {} vs {}",
            injured.stats.matches,
            healthy.stats.matches
        );
    }

    #[test]
    fn season_awards_records_and_palmares() {
        let (world, mut career) = sample_career();
        boost(&mut career, 90);
        career.simulate_season(&world, 12).unwrap();
        let record = &career.history[0];
        assert!(!record.awards.summary().is_empty());
        assert!(record.contract_years >= 1);
        assert!(record.wage > 0);
        let records = career.records();
        assert_eq!(records.career_goals, career.career_stats().goals);
        assert!(records.most_goals_season.is_some());
        assert!(career.bank > 0, "el sueldo se acredita al banco");
        assert!(!career.palmares_lines(&world).is_empty());
    }

    #[test]
    fn renewal_offer_appears_when_contract_expires() {
        let (world, mut career) = sample_career();
        career.contract_years = 1;
        career.simulate_season(&world, 6).unwrap();
        assert!(career.offers.iter().any(|offer| offer.club == career.club));
    }

    #[test]
    fn json_roundtrip_preserves_contract_and_bajas() {
        use crate::contracts::InjuryKind;

        let (world, mut career) = sample_career();
        career.simulate_season(&world, 13).unwrap();
        career.contract_years = 2;
        career.bank = 777;
        career.injury = Some(Injury {
            kind: InjuryKind::Ligament,
            matches_out: 5,
        });
        career.suspension = 2;
        let parsed = rb_core::json::parse(&career.to_json().to_string_pretty()).unwrap();
        let loaded = LegendCareer::from_json(&parsed).unwrap();
        assert_eq!(loaded.contract_years, career.contract_years);
        assert_eq!(loaded.bank, career.bank);
        assert_eq!(loaded.injury, career.injury);
        assert_eq!(loaded.suspension, career.suspension);
        assert_eq!(loaded.history, career.history);
    }
}
