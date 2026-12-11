//! Editor de competiciones personalizadas sobre `CustomCompetitionSpec`.

use rb_comp::CustomCompetitionSpec;
use rb_data::{CompetitionId, TeamId, World};

use crate::fields::{parse_bool, parse_integer, require_text, ValueKind};

/// Campos editables del borrador de competición personalizada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomField {
    Name,
    ShortName,
    Country,
    GroupCount,
    QualifyPerGroup,
    Legs,
    ThirdPlace,
    NeutralFinal,
    Substitutions,
    BenchSize,
}

pub const CUSTOM_FIELDS: [CustomField; 10] = [
    CustomField::Name,
    CustomField::ShortName,
    CustomField::Country,
    CustomField::GroupCount,
    CustomField::QualifyPerGroup,
    CustomField::Legs,
    CustomField::ThirdPlace,
    CustomField::NeutralFinal,
    CustomField::Substitutions,
    CustomField::BenchSize,
];

impl CustomField {
    pub fn label(self) -> &'static str {
        match self {
            CustomField::Name => "Nombre",
            CustomField::ShortName => "Sigla",
            CustomField::Country => "País",
            CustomField::GroupCount => "Cantidad de grupos",
            CustomField::QualifyPerGroup => "Clasificados por grupo",
            CustomField::Legs => "Ruedas (1 = solo ida, 2 = ida y vuelta)",
            CustomField::ThirdPlace => "Partido por el tercer puesto",
            CustomField::NeutralFinal => "Final en cancha neutral",
            CustomField::Substitutions => "Sustituciones por partido",
            CustomField::BenchSize => "Jugadores en el banco",
        }
    }

    pub fn kind(self) -> ValueKind {
        match self {
            CustomField::Name | CustomField::ShortName | CustomField::Country => ValueKind::Text,
            CustomField::GroupCount => ValueKind::Integer { min: 0, max: 16 },
            CustomField::QualifyPerGroup => ValueKind::Integer { min: 0, max: 8 },
            CustomField::Legs => ValueKind::Integer { min: 1, max: 2 },
            CustomField::ThirdPlace | CustomField::NeutralFinal => ValueKind::Bool,
            CustomField::Substitutions => ValueKind::Integer { min: 0, max: 12 },
            CustomField::BenchSize => ValueKind::Integer { min: 0, max: 20 },
        }
    }
}

/// Borrador editable que se convierte en `Competition` al confirmar.
#[derive(Debug, Clone, Default)]
pub struct CustomCompetitionDraft {
    pub spec: CustomCompetitionSpec,
}

impl CustomCompetitionDraft {
    pub fn new() -> Self {
        Self {
            spec: CustomCompetitionSpec::default(),
        }
    }

    pub fn current(&self, field: CustomField) -> String {
        match field {
            CustomField::Name => self.spec.name.clone(),
            CustomField::ShortName => self.spec.short_name.clone(),
            CustomField::Country => self.spec.country.clone(),
            CustomField::GroupCount => self.spec.group_count.to_string(),
            CustomField::QualifyPerGroup => self.spec.qualify_per_group.to_string(),
            CustomField::Legs => self.spec.legs.to_string(),
            CustomField::ThirdPlace => yes_no(self.spec.third_place_match),
            CustomField::NeutralFinal => yes_no(self.spec.neutral_final),
            CustomField::Substitutions => self.spec.rules.substitutions.to_string(),
            CustomField::BenchSize => self.spec.rules.bench_size.to_string(),
        }
    }

    pub fn set_field(&mut self, field: CustomField, raw: &str) -> Result<String, String> {
        match field {
            CustomField::Name => {
                self.spec.name = require_text(raw)?;
                Ok(format!("nombre: {}", self.spec.name))
            }
            CustomField::ShortName => {
                self.spec.short_name = require_text(raw)?.to_uppercase();
                Ok(format!("sigla: {}", self.spec.short_name))
            }
            CustomField::Country => {
                self.spec.country = require_text(raw)?;
                Ok(format!("país: {}", self.spec.country))
            }
            CustomField::GroupCount => {
                self.spec.group_count = parse_integer(raw, 0, 16, "grupos")? as u8;
                Ok(format!("grupos: {}", self.spec.group_count))
            }
            CustomField::QualifyPerGroup => {
                self.spec.qualify_per_group = parse_integer(raw, 0, 8, "clasificados")? as u8;
                Ok(format!(
                    "clasificados por grupo: {}",
                    self.spec.qualify_per_group
                ))
            }
            CustomField::Legs => {
                self.spec.legs = parse_integer(raw, 1, 2, "ruedas")? as u8;
                Ok(format!("ruedas: {}", self.spec.legs))
            }
            CustomField::ThirdPlace => {
                self.spec.third_place_match = parse_bool(raw)?;
                Ok(format!(
                    "tercer puesto: {}",
                    yes_no(self.spec.third_place_match)
                ))
            }
            CustomField::NeutralFinal => {
                self.spec.neutral_final = parse_bool(raw)?;
                Ok(format!(
                    "final neutral: {}",
                    yes_no(self.spec.neutral_final)
                ))
            }
            CustomField::Substitutions => {
                self.spec.rules.substitutions = parse_integer(raw, 0, 12, "sustituciones")? as u8;
                Ok(format!("sustituciones: {}", self.spec.rules.substitutions))
            }
            CustomField::BenchSize => {
                self.spec.rules.bench_size = parse_integer(raw, 0, 20, "banco")? as u8;
                Ok(format!("banco: {}", self.spec.rules.bench_size))
            }
        }
    }

    pub fn has_team(&self, team: TeamId) -> bool {
        self.spec.teams.contains(&team)
    }

    /// Agrega o quita un equipo. Devuelve `true` si quedó agregado.
    pub fn toggle_team(&mut self, team: TeamId) -> bool {
        if let Some(pos) = self.spec.teams.iter().position(|t| *t == team) {
            self.spec.teams.remove(pos);
            false
        } else {
            self.spec.teams.push(team);
            true
        }
    }

    pub fn add_all(&mut self, teams: impl IntoIterator<Item = TeamId>) {
        for team in teams {
            if !self.spec.teams.contains(&team) {
                self.spec.teams.push(team);
            }
        }
    }

    pub fn clear_teams(&mut self) {
        self.spec.teams.clear();
    }

    pub fn validate(&self) -> Vec<String> {
        self.spec.validate()
    }

    /// Crea la competición dentro del mundo si el borrador es válido.
    pub fn commit(&self, world: &mut World) -> Result<CompetitionId, String> {
        let problems = self.spec.validate();
        if !problems.is_empty() {
            return Err(format!("competición inválida: {}", problems.join("; ")));
        }
        let id = world.alloc_competition_id();
        let competition = self.spec.to_competition(id);
        world.add_competition(competition);
        Ok(id)
    }
}

fn yes_no(value: bool) -> String {
    if value {
        "sí".into()
    } else {
        "no".into()
    }
}

/// Opciones de equipo para el editor (todas las del mundo).
pub fn team_options(world: &World) -> Vec<(TeamId, String)> {
    world
        .teams
        .values()
        .map(|t| (t.id, t.name.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft_with_teams(world: &World, count: usize) -> CustomCompetitionDraft {
        let mut draft = CustomCompetitionDraft::new();
        let teams: Vec<TeamId> = world.teams.keys().take(count).copied().collect();
        draft.add_all(teams);
        draft
    }

    #[test]
    fn set_fields_updates_spec() {
        let mut draft = CustomCompetitionDraft::new();
        draft.set_field(CustomField::Name, "Copa Custom").unwrap();
        draft.set_field(CustomField::GroupCount, "2").unwrap();
        draft.set_field(CustomField::QualifyPerGroup, "2").unwrap();
        draft.set_field(CustomField::Legs, "2").unwrap();
        draft.set_field(CustomField::Substitutions, "5").unwrap();
        assert_eq!(draft.spec.name, "Copa Custom");
        assert_eq!(draft.spec.group_count, 2);
        assert_eq!(draft.spec.qualify_per_group, 2);
        assert_eq!(draft.spec.legs, 2);
        assert_eq!(draft.spec.rules.substitutions, 5);
        assert!(draft.set_field(CustomField::GroupCount, "99").is_err());
    }

    #[test]
    fn toggle_adds_and_removes() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let mut draft = CustomCompetitionDraft::new();
        assert!(draft.toggle_team(team));
        assert!(draft.has_team(team));
        assert!(!draft.toggle_team(team));
        assert!(!draft.has_team(team));
    }

    #[test]
    fn commit_requires_valid_spec() {
        let mut world = World::sample();
        let draft = CustomCompetitionDraft::new();
        assert!(draft.commit(&mut world).is_err());

        let mut draft = draft_with_teams(&world, 8);
        draft.set_field(CustomField::Name, "Mi Copa").unwrap();
        draft.set_field(CustomField::GroupCount, "2").unwrap();
        draft.set_field(CustomField::QualifyPerGroup, "2").unwrap();
        let before = world.competitions.len();
        let id = draft.commit(&mut world).unwrap();
        assert_eq!(world.competitions.len(), before + 1);
        let competition = world.competition(id).unwrap();
        assert_eq!(competition.name, "Mi Copa");
        assert_eq!(competition.teams.len(), 8);
        assert!(competition.has_groups());
        assert_eq!(competition.format.knockout_teams, 4);
    }

    #[test]
    fn team_options_cover_world() {
        let world = World::sample();
        let options = team_options(&world);
        assert_eq!(options.len(), world.teams.len());
        assert_eq!(options[0].0, *world.teams.keys().next().unwrap());
    }
}
