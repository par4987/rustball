//! Campos editables de equipos, jugadores y competiciones.
//!
//! Cada enum sabe su etiqueta, qué tipo de valor pide, cómo mostrarlo y cómo
//! aplicarlo sobre [`World`]. La máquina de pantallas solo arma los menús.

use rb_data::{Formation, PlayerId, Position, TeamId, World};

use crate::editor::{
    competition_kind_options, competition_kinds, foot_from_index, foot_index, foot_options,
    parse_color, position_options, AttributeKind, POSITIONS,
};
use crate::fields::{parse_bool, parse_choice, parse_integer, require_text, ValueKind};

fn yes_no(value: bool) -> String {
    if value {
        "sí".into()
    } else {
        "no".into()
    }
}

// ---------------------------------------------------------------------------
// Equipos
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamField {
    Name,
    ShortName,
    Country,
    City,
    Stadium,
    Budget,
    Reputation,
    PrimaryColor,
    SecondaryColor,
    GoalkeeperColor,
    TextColor,
    Formation,
    Attacking,
    Pressing,
    Tempo,
    Width,
    DefensiveLine,
    OffsideTrap,
}

pub const TEAM_FIELDS: [TeamField; 18] = [
    TeamField::Name,
    TeamField::ShortName,
    TeamField::Country,
    TeamField::City,
    TeamField::Stadium,
    TeamField::Budget,
    TeamField::Reputation,
    TeamField::PrimaryColor,
    TeamField::SecondaryColor,
    TeamField::GoalkeeperColor,
    TeamField::TextColor,
    TeamField::Formation,
    TeamField::Attacking,
    TeamField::Pressing,
    TeamField::Tempo,
    TeamField::Width,
    TeamField::DefensiveLine,
    TeamField::OffsideTrap,
];

impl TeamField {
    pub fn label(self) -> &'static str {
        match self {
            TeamField::Name => "Nombre",
            TeamField::ShortName => "Nombre corto",
            TeamField::Country => "País",
            TeamField::City => "Ciudad",
            TeamField::Stadium => "Estadio",
            TeamField::Budget => "Presupuesto",
            TeamField::Reputation => "Reputación",
            TeamField::PrimaryColor => "Color primario",
            TeamField::SecondaryColor => "Color secundario",
            TeamField::GoalkeeperColor => "Color del arquero",
            TeamField::TextColor => "Color de texto",
            TeamField::Formation => "Formación",
            TeamField::Attacking => "Ataque",
            TeamField::Pressing => "Presión",
            TeamField::Tempo => "Ritmo",
            TeamField::Width => "Amplitud",
            TeamField::DefensiveLine => "Línea defensiva",
            TeamField::OffsideTrap => "Trampa del fuera de juego",
        }
    }

    pub fn kind(self) -> ValueKind {
        match self {
            TeamField::Name
            | TeamField::ShortName
            | TeamField::Country
            | TeamField::City
            | TeamField::Stadium
            | TeamField::PrimaryColor
            | TeamField::SecondaryColor
            | TeamField::GoalkeeperColor
            | TeamField::TextColor => ValueKind::Text,
            TeamField::Budget => ValueKind::Integer {
                min: 0,
                max: 10_000_000,
            },
            TeamField::Reputation => ValueKind::Integer { min: 1, max: 99 },
            TeamField::Formation => ValueKind::Choice(
                Formation::preset_names()
                    .iter()
                    .map(|n| n.to_string())
                    .collect(),
            ),
            TeamField::Attacking
            | TeamField::Pressing
            | TeamField::Tempo
            | TeamField::Width
            | TeamField::DefensiveLine => ValueKind::Integer { min: 0, max: 100 },
            TeamField::OffsideTrap => ValueKind::Bool,
        }
    }

    pub fn current(self, world: &World, team: TeamId) -> String {
        let Some(t) = world.team(team) else {
            return "-".into();
        };
        match self {
            TeamField::Name => t.name.clone(),
            TeamField::ShortName => t.short_name.clone(),
            TeamField::Country => t.country.clone(),
            TeamField::City => t.city.clone(),
            TeamField::Stadium => t.stadium.clone(),
            TeamField::Budget => t.budget.to_string(),
            TeamField::Reputation => t.reputation.to_string(),
            TeamField::PrimaryColor => t.colors.primary.clone(),
            TeamField::SecondaryColor => t.colors.secondary.clone(),
            TeamField::GoalkeeperColor => t.colors.goalkeeper.clone(),
            TeamField::TextColor => t.colors.text.clone(),
            TeamField::Formation => t.tactics.formation.name.clone(),
            TeamField::Attacking => t.tactics.attacking.to_string(),
            TeamField::Pressing => t.tactics.pressing.to_string(),
            TeamField::Tempo => t.tactics.tempo.to_string(),
            TeamField::Width => t.tactics.width.to_string(),
            TeamField::DefensiveLine => t.tactics.defensive_line.to_string(),
            TeamField::OffsideTrap => yes_no(t.tactics.offside_trap),
        }
    }

    pub fn apply(self, world: &mut World, team: TeamId, raw: &str) -> Result<String, String> {
        let t = world.team_mut(team).ok_or("equipo inexistente")?;
        match self {
            TeamField::Name => {
                t.name = require_text(raw)?;
                Ok(format!("nombre: {}", t.name))
            }
            TeamField::ShortName => {
                t.short_name = require_text(raw)?;
                Ok(format!("nombre corto: {}", t.short_name))
            }
            TeamField::Country => {
                t.country = require_text(raw)?;
                Ok(format!("país: {}", t.country))
            }
            TeamField::City => {
                t.city = require_text(raw)?;
                Ok(format!("ciudad: {}", t.city))
            }
            TeamField::Stadium => {
                t.stadium = require_text(raw)?;
                Ok(format!("estadio: {}", t.stadium))
            }
            TeamField::Budget => {
                t.budget = parse_integer(raw, 0, 10_000_000, "presupuesto")? as u32;
                Ok(format!("presupuesto: {}", t.budget))
            }
            TeamField::Reputation => {
                t.reputation = parse_integer(raw, 1, 99, "reputación")? as u8;
                Ok(format!("reputación: {}", t.reputation))
            }
            TeamField::PrimaryColor => {
                t.colors.primary = parse_color(raw)?;
                Ok(format!("color primario: {}", t.colors.primary))
            }
            TeamField::SecondaryColor => {
                t.colors.secondary = parse_color(raw)?;
                Ok(format!("color secundario: {}", t.colors.secondary))
            }
            TeamField::GoalkeeperColor => {
                t.colors.goalkeeper = parse_color(raw)?;
                Ok(format!("color del arquero: {}", t.colors.goalkeeper))
            }
            TeamField::TextColor => {
                t.colors.text = parse_color(raw)?;
                Ok(format!("color de texto: {}", t.colors.text))
            }
            TeamField::Formation => {
                let options: Vec<String> = Formation::preset_names()
                    .iter()
                    .map(|n| n.to_string())
                    .collect();
                let index = parse_choice(raw, &options)?;
                let name = options[index].clone();
                // `set_preset` reinicia también los contextos (con pelota / sin pelota).
                if !t.tactics.formation.set_preset(&name) {
                    return Err("formación desconocida".into());
                }
                Ok(format!("formación: {name}"))
            }
            TeamField::Attacking => {
                t.tactics.attacking = parse_integer(raw, 0, 100, "ataque")? as u8;
                Ok(format!("ataque: {}", t.tactics.attacking))
            }
            TeamField::Pressing => {
                t.tactics.pressing = parse_integer(raw, 0, 100, "presión")? as u8;
                Ok(format!("presión: {}", t.tactics.pressing))
            }
            TeamField::Tempo => {
                t.tactics.tempo = parse_integer(raw, 0, 100, "ritmo")? as u8;
                Ok(format!("ritmo: {}", t.tactics.tempo))
            }
            TeamField::Width => {
                t.tactics.width = parse_integer(raw, 0, 100, "amplitud")? as u8;
                Ok(format!("amplitud: {}", t.tactics.width))
            }
            TeamField::DefensiveLine => {
                t.tactics.defensive_line = parse_integer(raw, 0, 100, "línea")? as u8;
                Ok(format!("línea defensiva: {}", t.tactics.defensive_line))
            }
            TeamField::OffsideTrap => {
                t.tactics.offside_trap = parse_bool(raw)?;
                Ok(format!(
                    "trampa del fuera de juego: {}",
                    yes_no(t.tactics.offside_trap)
                ))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Jugadores
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerField {
    Name,
    ShirtName,
    Number,
    Position,
    SecondaryPositions,
    Age,
    Nationality,
    Foot,
    Height,
    Weight,
    Condition,
    Form,
}

pub const PLAYER_FIELDS: [PlayerField; 12] = [
    PlayerField::Name,
    PlayerField::ShirtName,
    PlayerField::Number,
    PlayerField::Position,
    PlayerField::SecondaryPositions,
    PlayerField::Age,
    PlayerField::Nationality,
    PlayerField::Foot,
    PlayerField::Height,
    PlayerField::Weight,
    PlayerField::Condition,
    PlayerField::Form,
];

impl PlayerField {
    pub fn label(self) -> &'static str {
        match self {
            PlayerField::Name => "Nombre",
            PlayerField::ShirtName => "Nombre de camiseta",
            PlayerField::Number => "Dorsal",
            PlayerField::Position => "Posición",
            PlayerField::SecondaryPositions => "Posiciones secundarias",
            PlayerField::Age => "Edad",
            PlayerField::Nationality => "Nacionalidad",
            PlayerField::Foot => "Pie hábil",
            PlayerField::Height => "Altura (cm)",
            PlayerField::Weight => "Peso (kg)",
            PlayerField::Condition => "Condición",
            PlayerField::Form => "Forma (-5..5)",
        }
    }

    pub fn kind(self) -> ValueKind {
        match self {
            PlayerField::Name | PlayerField::ShirtName | PlayerField::Nationality => {
                ValueKind::Text
            }
            PlayerField::Number => ValueKind::Integer { min: 1, max: 99 },
            PlayerField::Position => ValueKind::Choice(position_options()),
            PlayerField::SecondaryPositions => ValueKind::Text,
            PlayerField::Age => ValueKind::Integer { min: 15, max: 50 },
            PlayerField::Foot => ValueKind::Choice(foot_options()),
            PlayerField::Height => ValueKind::Integer { min: 140, max: 220 },
            PlayerField::Weight => ValueKind::Integer { min: 40, max: 150 },
            PlayerField::Condition => ValueKind::Integer { min: 0, max: 100 },
            PlayerField::Form => ValueKind::Integer { min: -5, max: 5 },
        }
    }

    pub fn current(self, world: &World, player: PlayerId) -> String {
        let Some(p) = world.player(player) else {
            return "-".into();
        };
        match self {
            PlayerField::Name => p.name.clone(),
            PlayerField::ShirtName => p.shirt_name.clone(),
            PlayerField::Number => p.number.to_string(),
            PlayerField::Position => p.position.short().to_string(),
            PlayerField::SecondaryPositions => {
                if p.secondary_positions.is_empty() {
                    "-".into()
                } else {
                    p.secondary_positions
                        .iter()
                        .map(|position| position.short())
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            }
            PlayerField::Age => p.age.to_string(),
            PlayerField::Nationality => p.nationality.clone(),
            PlayerField::Foot => foot_options()[foot_index(p.foot)].clone(),
            PlayerField::Height => p.height_cm.to_string(),
            PlayerField::Weight => p.weight_kg.to_string(),
            PlayerField::Condition => p.condition.to_string(),
            PlayerField::Form => format!("{:+}", p.form),
        }
    }

    pub fn apply(self, world: &mut World, player: PlayerId, raw: &str) -> Result<String, String> {
        let p = world.player_mut(player).ok_or("jugador inexistente")?;
        match self {
            PlayerField::Name => {
                p.name = require_text(raw)?;
                Ok(format!("nombre: {}", p.name))
            }
            PlayerField::ShirtName => {
                p.shirt_name = require_text(raw)?;
                Ok(format!("camiseta: {}", p.shirt_name))
            }
            PlayerField::Number => {
                p.number = parse_integer(raw, 1, 99, "dorsal")? as u8;
                Ok(format!("dorsal: {}", p.number))
            }
            PlayerField::Position => {
                let index = parse_choice(raw, &position_options())?;
                p.position = POSITIONS[index];
                Ok(format!("posición: {}", p.position.short()))
            }
            PlayerField::SecondaryPositions => {
                let positions = parse_secondary_positions(raw, p.position)?;
                p.secondary_positions = positions;
                Ok(format!(
                    "posiciones secundarias: {}",
                    if p.secondary_positions.is_empty() {
                        "ninguna".into()
                    } else {
                        p.secondary_positions
                            .iter()
                            .map(|position| position.short())
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                ))
            }
            PlayerField::Age => {
                p.age = parse_integer(raw, 15, 50, "edad")? as u8;
                Ok(format!("edad: {}", p.age))
            }
            PlayerField::Nationality => {
                p.nationality = require_text(raw)?;
                Ok(format!("nacionalidad: {}", p.nationality))
            }
            PlayerField::Foot => {
                let index = parse_choice(raw, &foot_options())?;
                p.foot = foot_from_index(index);
                Ok(format!("pie: {}", foot_options()[index]))
            }
            PlayerField::Height => {
                p.height_cm = parse_integer(raw, 140, 220, "altura")? as u16;
                Ok(format!("altura: {} cm", p.height_cm))
            }
            PlayerField::Weight => {
                p.weight_kg = parse_integer(raw, 40, 150, "peso")? as u8;
                Ok(format!("peso: {} kg", p.weight_kg))
            }
            PlayerField::Condition => {
                p.condition = parse_integer(raw, 0, 100, "condición")? as u8;
                Ok(format!("condición: {}", p.condition))
            }
            PlayerField::Form => {
                p.form = parse_integer(raw, -5, 5, "forma")? as i8;
                Ok(format!("forma: {:+}", p.form))
            }
        }
    }
}

/// Lee posiciones secundarias separadas por coma, barra o espacio (`CMF, AMF`).
///
/// Acepta los códigos cortos del editor (`GK`, `CB`, `CMF`…) sin importar
/// mayúsculas. Descarta la posición principal y los repetidos; `-` o vacío
/// deja al jugador sin posiciones múltiples.
fn parse_secondary_positions(
    raw: &str,
    primary: Position,
) -> Result<Vec<Position>, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "-" {
        return Ok(Vec::new());
    }
    let mut out: Vec<Position> = Vec::new();
    for token in raw.split(|c: char| c == ',' || c == '/' || c == ';' || c.is_whitespace()) {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let upper = token.to_uppercase();
        let position = Position::ALL
            .iter()
            .copied()
            .find(|position| position.short() == upper)
            .ok_or_else(|| format!("posición desconocida: {token}"))?;
        if position != primary && !out.contains(&position) {
            out.push(position);
        }
    }
    if out.len() > 4 {
        return Err("máximo 4 posiciones secundarias".into());
    }
    Ok(out)
}

/// Atributo individual de un jugador (1..99).
pub fn apply_attribute(
    world: &mut World,
    player: PlayerId,
    attribute: AttributeKind,
    raw: &str,
) -> Result<String, String> {
    let value = parse_integer(raw, 1, 99, attribute.label())? as u8;
    let p = world.player_mut(player).ok_or("jugador inexistente")?;
    attribute.set(&mut p.attributes, value);
    Ok(format!("{}: {value}", attribute.label()))
}

pub fn attribute_current(world: &World, player: PlayerId, attribute: AttributeKind) -> String {
    world
        .player(player)
        .map(|p| attribute.get(&p.attributes).to_string())
        .unwrap_or_else(|| "-".into())
}

// ---------------------------------------------------------------------------
// Competiciones
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompetitionField {
    Name,
    ShortName,
    Country,
    Kind,
    Level,
    Reputation,
    Legs,
    GroupCount,
    TeamsPerGroup,
    QualifyPerGroup,
    KnockoutTeams,
    ThirdPlace,
    NeutralFinal,
    RandomDraw,
}

pub const COMPETITION_FIELDS: [CompetitionField; 14] = [
    CompetitionField::Name,
    CompetitionField::ShortName,
    CompetitionField::Country,
    CompetitionField::Kind,
    CompetitionField::Level,
    CompetitionField::Reputation,
    CompetitionField::Legs,
    CompetitionField::GroupCount,
    CompetitionField::TeamsPerGroup,
    CompetitionField::QualifyPerGroup,
    CompetitionField::KnockoutTeams,
    CompetitionField::ThirdPlace,
    CompetitionField::NeutralFinal,
    CompetitionField::RandomDraw,
];

impl CompetitionField {
    pub fn label(self) -> &'static str {
        match self {
            CompetitionField::Name => "Nombre",
            CompetitionField::ShortName => "Sigla",
            CompetitionField::Country => "País",
            CompetitionField::Kind => "Tipo",
            CompetitionField::Level => "División / nivel",
            CompetitionField::Reputation => "Reputación",
            CompetitionField::Legs => "Ruedas (1 o 2)",
            CompetitionField::GroupCount => "Cantidad de grupos",
            CompetitionField::TeamsPerGroup => "Equipos por grupo",
            CompetitionField::QualifyPerGroup => "Clasificados por grupo",
            CompetitionField::KnockoutTeams => "Equipos en la llave (0 = auto)",
            CompetitionField::ThirdPlace => "Partido por el tercer puesto",
            CompetitionField::NeutralFinal => "Final en cancha neutral",
            CompetitionField::RandomDraw => "Sorteo aleatorio",
        }
    }

    pub fn kind(self) -> ValueKind {
        match self {
            CompetitionField::Name | CompetitionField::ShortName | CompetitionField::Country => {
                ValueKind::Text
            }
            CompetitionField::Kind => ValueKind::Choice(competition_kind_options()),
            CompetitionField::Level => ValueKind::Integer { min: 0, max: 10 },
            CompetitionField::Reputation => ValueKind::Integer { min: 1, max: 99 },
            CompetitionField::Legs => ValueKind::Integer { min: 1, max: 2 },
            CompetitionField::GroupCount => ValueKind::Integer { min: 0, max: 16 },
            CompetitionField::TeamsPerGroup => ValueKind::Integer { min: 0, max: 20 },
            CompetitionField::QualifyPerGroup => ValueKind::Integer { min: 0, max: 8 },
            CompetitionField::KnockoutTeams => ValueKind::Integer { min: 0, max: 64 },
            CompetitionField::ThirdPlace
            | CompetitionField::NeutralFinal
            | CompetitionField::RandomDraw => ValueKind::Bool,
        }
    }

    pub fn current(self, world: &World, competition: rb_data::CompetitionId) -> String {
        let Some(c) = world.competition(competition) else {
            return "-".into();
        };
        match self {
            CompetitionField::Name => c.name.clone(),
            CompetitionField::ShortName => c.short_name.clone(),
            CompetitionField::Country => c.country.clone(),
            CompetitionField::Kind => c.kind.label().to_string(),
            CompetitionField::Level => c.level.to_string(),
            CompetitionField::Reputation => c.reputation.to_string(),
            CompetitionField::Legs => c.format.legs.to_string(),
            CompetitionField::GroupCount => c.format.group_count.to_string(),
            CompetitionField::TeamsPerGroup => c.format.teams_per_group.to_string(),
            CompetitionField::QualifyPerGroup => c.format.qualify_per_group.to_string(),
            CompetitionField::KnockoutTeams => c.format.knockout_teams.to_string(),
            CompetitionField::ThirdPlace => yes_no(c.format.third_place_match),
            CompetitionField::NeutralFinal => yes_no(c.format.neutral_final),
            CompetitionField::RandomDraw => yes_no(c.format.random_draw),
        }
    }

    pub fn apply(
        self,
        world: &mut World,
        competition: rb_data::CompetitionId,
        raw: &str,
    ) -> Result<String, String> {
        let c = world
            .competition_mut(competition)
            .ok_or("competición inexistente")?;
        match self {
            CompetitionField::Name => {
                c.name = require_text(raw)?;
                Ok(format!("nombre: {}", c.name))
            }
            CompetitionField::ShortName => {
                c.short_name = require_text(raw)?;
                Ok(format!("sigla: {}", c.short_name))
            }
            CompetitionField::Country => {
                c.country = require_text(raw)?;
                Ok(format!("país: {}", c.country))
            }
            CompetitionField::Kind => {
                let index = parse_choice(raw, &competition_kind_options())?;
                c.kind = competition_kinds()[index];
                Ok(format!("tipo: {}", c.kind.label()))
            }
            CompetitionField::Level => {
                c.level = parse_integer(raw, 0, 10, "nivel")? as u8;
                Ok(format!("nivel: {}", c.level))
            }
            CompetitionField::Reputation => {
                c.reputation = parse_integer(raw, 1, 99, "reputación")? as u8;
                Ok(format!("reputación: {}", c.reputation))
            }
            CompetitionField::Legs => {
                c.format.legs = parse_integer(raw, 1, 2, "ruedas")? as u8;
                Ok(format!("ruedas: {}", c.format.legs))
            }
            CompetitionField::GroupCount => {
                c.format.group_count = parse_integer(raw, 0, 16, "grupos")? as u8;
                Ok(format!("grupos: {}", c.format.group_count))
            }
            CompetitionField::TeamsPerGroup => {
                c.format.teams_per_group = parse_integer(raw, 0, 20, "equipos por grupo")? as u8;
                Ok(format!("equipos por grupo: {}", c.format.teams_per_group))
            }
            CompetitionField::QualifyPerGroup => {
                c.format.qualify_per_group =
                    parse_integer(raw, 0, 8, "clasificados por grupo")? as u8;
                Ok(format!(
                    "clasificados por grupo: {}",
                    c.format.qualify_per_group
                ))
            }
            CompetitionField::KnockoutTeams => {
                c.format.knockout_teams = parse_integer(raw, 0, 64, "equipos en la llave")? as u8;
                Ok(format!("equipos en la llave: {}", c.format.knockout_teams))
            }
            CompetitionField::ThirdPlace => {
                c.format.third_place_match = parse_bool(raw)?;
                Ok(format!(
                    "tercer puesto: {}",
                    yes_no(c.format.third_place_match)
                ))
            }
            CompetitionField::NeutralFinal => {
                c.format.neutral_final = parse_bool(raw)?;
                Ok(format!("final neutral: {}", yes_no(c.format.neutral_final)))
            }
            CompetitionField::RandomDraw => {
                c.format.random_draw = parse_bool(raw)?;
                Ok(format!(
                    "sorteo aleatorio: {}",
                    yes_no(c.format.random_draw)
                ))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompetitionRuleField {
    Substitutions,
    BenchSize,
    ExtraTime,
    Penalties,
    AwayGoals,
    MatchMinutes,
    YellowSuspension,
    RedSuspension,
    PointsWin,
    PointsDraw,
    PointsLoss,
    MaxSquad,
}

pub const COMPETITION_RULE_FIELDS: [CompetitionRuleField; 12] = [
    CompetitionRuleField::Substitutions,
    CompetitionRuleField::BenchSize,
    CompetitionRuleField::ExtraTime,
    CompetitionRuleField::Penalties,
    CompetitionRuleField::AwayGoals,
    CompetitionRuleField::MatchMinutes,
    CompetitionRuleField::YellowSuspension,
    CompetitionRuleField::RedSuspension,
    CompetitionRuleField::PointsWin,
    CompetitionRuleField::PointsDraw,
    CompetitionRuleField::PointsLoss,
    CompetitionRuleField::MaxSquad,
];

impl CompetitionRuleField {
    pub fn label(self) -> &'static str {
        match self {
            CompetitionRuleField::Substitutions => "Sustituciones",
            CompetitionRuleField::BenchSize => "Jugadores en el banco",
            CompetitionRuleField::ExtraTime => "Alargue",
            CompetitionRuleField::Penalties => "Penales",
            CompetitionRuleField::AwayGoals => "Valor doble de gol visitante",
            CompetitionRuleField::MatchMinutes => "Minutos por partido",
            CompetitionRuleField::YellowSuspension => "Suspensión por amarillas",
            CompetitionRuleField::RedSuspension => "Fechas por roja",
            CompetitionRuleField::PointsWin => "Puntos por victoria",
            CompetitionRuleField::PointsDraw => "Puntos por empate",
            CompetitionRuleField::PointsLoss => "Puntos por derrota",
            CompetitionRuleField::MaxSquad => "Plantel máximo",
        }
    }

    pub fn kind(self) -> ValueKind {
        match self {
            CompetitionRuleField::Substitutions => ValueKind::Integer { min: 0, max: 12 },
            CompetitionRuleField::BenchSize => ValueKind::Integer { min: 0, max: 20 },
            CompetitionRuleField::ExtraTime
            | CompetitionRuleField::Penalties
            | CompetitionRuleField::AwayGoals
            | CompetitionRuleField::YellowSuspension => ValueKind::Bool,
            CompetitionRuleField::MatchMinutes => ValueKind::Integer { min: 1, max: 120 },
            CompetitionRuleField::RedSuspension => ValueKind::Integer { min: 0, max: 5 },
            CompetitionRuleField::PointsWin
            | CompetitionRuleField::PointsDraw
            | CompetitionRuleField::PointsLoss => ValueKind::Integer { min: 0, max: 10 },
            CompetitionRuleField::MaxSquad => ValueKind::Integer { min: 11, max: 60 },
        }
    }

    pub fn current(self, world: &World, competition: rb_data::CompetitionId) -> String {
        let Some(c) = world.competition(competition) else {
            return "-".into();
        };
        let r = &c.rules;
        match self {
            CompetitionRuleField::Substitutions => r.substitutions.to_string(),
            CompetitionRuleField::BenchSize => r.bench_size.to_string(),
            CompetitionRuleField::ExtraTime => yes_no(r.extra_time),
            CompetitionRuleField::Penalties => yes_no(r.penalties),
            CompetitionRuleField::AwayGoals => yes_no(r.away_goals),
            CompetitionRuleField::MatchMinutes => r.match_minutes.to_string(),
            CompetitionRuleField::YellowSuspension => yes_no(r.yellow_card_suspension),
            CompetitionRuleField::RedSuspension => r.red_card_suspension_matches.to_string(),
            CompetitionRuleField::PointsWin => r.points_win.to_string(),
            CompetitionRuleField::PointsDraw => r.points_draw.to_string(),
            CompetitionRuleField::PointsLoss => r.points_loss.to_string(),
            CompetitionRuleField::MaxSquad => r.max_squad.to_string(),
        }
    }

    pub fn apply(
        self,
        world: &mut World,
        competition: rb_data::CompetitionId,
        raw: &str,
    ) -> Result<String, String> {
        let c = world
            .competition_mut(competition)
            .ok_or("competición inexistente")?;
        let r = &mut c.rules;
        match self {
            CompetitionRuleField::Substitutions => {
                r.substitutions = parse_integer(raw, 0, 12, "sustituciones")? as u8;
                Ok(format!("sustituciones: {}", r.substitutions))
            }
            CompetitionRuleField::BenchSize => {
                r.bench_size = parse_integer(raw, 0, 20, "banco")? as u8;
                Ok(format!("banco: {}", r.bench_size))
            }
            CompetitionRuleField::ExtraTime => {
                r.extra_time = parse_bool(raw)?;
                Ok(format!("alargue: {}", yes_no(r.extra_time)))
            }
            CompetitionRuleField::Penalties => {
                r.penalties = parse_bool(raw)?;
                Ok(format!("penales: {}", yes_no(r.penalties)))
            }
            CompetitionRuleField::AwayGoals => {
                r.away_goals = parse_bool(raw)?;
                Ok(format!("gol visitante: {}", yes_no(r.away_goals)))
            }
            CompetitionRuleField::MatchMinutes => {
                r.match_minutes = parse_integer(raw, 1, 120, "minutos")? as u8;
                Ok(format!("minutos: {}", r.match_minutes))
            }
            CompetitionRuleField::YellowSuspension => {
                r.yellow_card_suspension = parse_bool(raw)?;
                Ok(format!(
                    "suspensión por amarillas: {}",
                    yes_no(r.yellow_card_suspension)
                ))
            }
            CompetitionRuleField::RedSuspension => {
                r.red_card_suspension_matches = parse_integer(raw, 0, 5, "fechas")? as u8;
                Ok(format!(
                    "fechas por roja: {}",
                    r.red_card_suspension_matches
                ))
            }
            CompetitionRuleField::PointsWin => {
                r.points_win = parse_integer(raw, 0, 10, "puntos victoria")? as u8;
                Ok(format!("puntos por victoria: {}", r.points_win))
            }
            CompetitionRuleField::PointsDraw => {
                r.points_draw = parse_integer(raw, 0, 10, "puntos empate")? as u8;
                Ok(format!("puntos por empate: {}", r.points_draw))
            }
            CompetitionRuleField::PointsLoss => {
                r.points_loss = parse_integer(raw, 0, 10, "puntos derrota")? as u8;
                Ok(format!("puntos por derrota: {}", r.points_loss))
            }
            CompetitionRuleField::MaxSquad => {
                r.max_squad = parse_integer(raw, 11, 60, "plantel máximo")? as u16;
                Ok(format!("plantel máximo: {}", r.max_squad))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_fields_edit_and_report() {
        let mut world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        TeamField::Name
            .apply(&mut world, team, "Nuevo Nombre")
            .unwrap();
        assert_eq!(world.team(team).unwrap().name, "Nuevo Nombre");
        TeamField::PrimaryColor
            .apply(&mut world, team, "#123456")
            .unwrap();
        assert_eq!(world.team(team).unwrap().colors.primary, "#123456");
        TeamField::Formation.apply(&mut world, team, "2").unwrap();
        assert_eq!(world.team(team).unwrap().tactics.formation.name, "4-4-2");
        TeamField::OffsideTrap.apply(&mut world, team, "s").unwrap();
        assert!(world.team(team).unwrap().tactics.offside_trap);
        assert!(TeamField::Reputation.apply(&mut world, team, "0").is_err());
        assert!(TeamField::PrimaryColor
            .apply(&mut world, team, "rojo")
            .is_err());
    }

    #[test]
    fn player_fields_edit_and_report() {
        let mut world = World::sample();
        let player = *world.players.keys().next().unwrap();
        PlayerField::Name
            .apply(&mut world, player, "Nuevo Jugador")
            .unwrap();
        assert_eq!(world.player(player).unwrap().name, "Nuevo Jugador");
        PlayerField::Position
            .apply(&mut world, player, "CF")
            .unwrap();
        assert_eq!(
            world.player(player).unwrap().position,
            rb_data::Position::Cf
        );
        PlayerField::Form.apply(&mut world, player, "-3").unwrap();
        assert_eq!(world.player(player).unwrap().form, -3);
        assert!(PlayerField::Number.apply(&mut world, player, "0").is_err());
        assert!(PlayerField::Position
            .apply(&mut world, player, "XX")
            .is_err());
    }

    #[test]
    fn secondary_positions_are_edited_as_a_list() {
        let mut world = World::sample();
        let player = *world.players.keys().next().unwrap();
        PlayerField::Position
            .apply(&mut world, player, "CMF")
            .unwrap();
        PlayerField::SecondaryPositions
            .apply(&mut world, player, "AMF, dmf ; amf")
            .unwrap();
        assert_eq!(
            world.player(player).unwrap().secondary_positions,
            vec![rb_data::Position::Amf, rb_data::Position::Dmf]
        );
        // La principal no se repite como secundaria.
        PlayerField::SecondaryPositions
            .apply(&mut world, player, "CMF, CF")
            .unwrap();
        assert_eq!(
            world.player(player).unwrap().secondary_positions,
            vec![rb_data::Position::Cf]
        );
        assert_eq!(
            PlayerField::SecondaryPositions.current(&world, player),
            "CF"
        );
        // `-` limpia la lista y una posición inválida se rechaza.
        PlayerField::SecondaryPositions
            .apply(&mut world, player, "-")
            .unwrap();
        assert!(world
            .player(player)
            .unwrap()
            .secondary_positions
            .is_empty());
        assert!(PlayerField::SecondaryPositions
            .apply(&mut world, player, "XX")
            .is_err());
        assert_eq!(
            PlayerField::SecondaryPositions.current(&world, player),
            "-"
        );
    }

    #[test]
    fn attributes_edit() {
        let mut world = World::sample();
        let player = *world.players.keys().next().unwrap();
        apply_attribute(&mut world, player, AttributeKind::Pace, "88").unwrap();
        assert_eq!(world.player(player).unwrap().attributes.pace, 88);
        assert_eq!(attribute_current(&world, player, AttributeKind::Pace), "88");
        assert!(apply_attribute(&mut world, player, AttributeKind::Pace, "100").is_err());
    }

    #[test]
    fn competition_fields_and_rules_edit() {
        let mut world = World::sample();
        let competition = *world.competitions.keys().next().unwrap();
        CompetitionField::Name
            .apply(&mut world, competition, "Liga Editada")
            .unwrap();
        assert_eq!(world.competition(competition).unwrap().name, "Liga Editada");
        CompetitionField::GroupCount
            .apply(&mut world, competition, "2")
            .unwrap();
        assert_eq!(
            world.competition(competition).unwrap().format.group_count,
            2
        );
        CompetitionRuleField::Substitutions
            .apply(&mut world, competition, "5")
            .unwrap();
        assert_eq!(
            world.competition(competition).unwrap().rules.substitutions,
            5
        );
        CompetitionRuleField::Penalties
            .apply(&mut world, competition, "s")
            .unwrap();
        assert!(world.competition(competition).unwrap().rules.penalties);
        assert!(CompetitionRuleField::BenchSize
            .apply(&mut world, competition, "99")
            .is_err());
    }
}
