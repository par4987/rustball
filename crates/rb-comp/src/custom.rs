//! Competiciones personalizadas: el usuario define formato y reglas.

use rb_data::{
    Competition, CompetitionFormat, CompetitionId, CompetitionKind, CompetitionRules, TeamId,
};

#[derive(Debug, Clone, PartialEq)]
pub struct CustomCompetitionSpec {
    pub name: String,
    pub short_name: String,
    pub country: String,
    pub teams: Vec<TeamId>,
    pub group_count: u8,
    pub qualify_per_group: u8,
    pub legs: u8,
    pub third_place_match: bool,
    pub neutral_final: bool,
    pub rules: CompetitionRules,
}

impl Default for CustomCompetitionSpec {
    fn default() -> Self {
        Self {
            name: "Mi Competición".into(),
            short_name: "MIA".into(),
            country: "Personalizada".into(),
            teams: Vec::new(),
            group_count: 0,
            qualify_per_group: 0,
            legs: 1,
            third_place_match: false,
            neutral_final: true,
            rules: CompetitionRules::modern(),
        }
    }
}

impl CustomCompetitionSpec {
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.name.trim().is_empty() {
            problems.push("la competición necesita un nombre".into());
        }
        if self.teams.len() < 2 {
            problems.push("se necesitan al menos 2 equipos".into());
        }
        let mut unique = self.teams.clone();
        unique.sort();
        unique.dedup();
        if unique.len() != self.teams.len() {
            problems.push("hay equipos repetidos".into());
        }
        if self.group_count > 0 {
            if self.teams.len() < self.group_count as usize * 2 {
                problems.push("muy pocos equipos para la cantidad de grupos".into());
            }
            if self.qualify_per_group == 0 {
                problems.push("definí cuántos clasifican por grupo".into());
            }
            let qualified = self.group_count as usize * self.qualify_per_group as usize;
            if !qualified.is_power_of_two() && qualified > 0 {
                problems.push(format!(
                    "clasifican {qualified} equipos: la llave eliminatoria necesita una potencia de 2"
                ));
            }
        }
        if self.rules.substitutions > self.rules.bench_size {
            problems.push("las sustituciones superan el tamaño del banco".into());
        }
        problems
    }

    /// Reparte equipos en grupos (serpentina si hay más de uno).
    pub fn build_groups(&self) -> Vec<Vec<TeamId>> {
        if self.group_count <= 1 {
            return vec![self.teams.clone()];
        }
        let groups = self.group_count as usize;
        let mut out: Vec<Vec<TeamId>> = vec![Vec::new(); groups];
        for (i, team) in self.teams.iter().enumerate() {
            let row = i / groups;
            let col = if row.is_multiple_of(2) { i % groups } else { groups - 1 - (i % groups) };
            out[col].push(*team);
        }
        out
    }

    pub fn to_competition(&self, id: CompetitionId) -> Competition {
        Competition {
            id,
            name: self.name.clone(),
            short_name: self.short_name.clone(),
            kind: if self.group_count > 0 {
                CompetitionKind::GroupsAndKnockout
            } else {
                CompetitionKind::Custom
            },
            country: self.country.clone(),
            teams: self.teams.clone(),
            rules: self.rules.clone(),
            format: CompetitionFormat {
                legs: self.legs,
                group_count: self.group_count,
                teams_per_group: if self.group_count > 0 {
                    self.teams.len() as u8 / self.group_count
                } else {
                    0
                },
                qualify_per_group: self.qualify_per_group,
                knockout_teams: self.group_count * self.qualify_per_group,
                third_place_match: self.third_place_match,
                neutral_final: self.neutral_final,
                random_draw: true,
            },
            level: 0,
            reputation: 50,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(n: u32) -> CustomCompetitionSpec {
        CustomCompetitionSpec {
            teams: (1..=n).map(TeamId).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn groups_cover_every_team_once() {
        let mut s = spec(10);
        s.group_count = 2;
        s.qualify_per_group = 2;
        let groups = s.build_groups();
        assert_eq!(groups.len(), 2);
        let mut flat: Vec<TeamId> = groups.into_iter().flatten().collect();
        flat.sort();
        assert_eq!(flat, s.teams);
        assert!(s.validate().is_empty(), "{:?}", s.validate());
    }

    #[test]
    fn validates_sizes_and_power_of_two() {
        let mut s = spec(6);
        s.group_count = 2;
        s.qualify_per_group = 2;
        assert!(s.validate().is_empty());
        s.qualify_per_group = 1; // 2 clasificados: ok
        assert!(s.validate().is_empty());
        s.qualify_per_group = 2; // 4 clasificados: ok
        assert!(s.validate().is_empty());
        s.teams = vec![TeamId(1)]; // muy pocos
        assert!(!s.validate().is_empty());
    }

    #[test]
    fn to_competition_keeps_rules() {
        let mut s = spec(8);
        s.rules.substitutions = 7;
        s.group_count = 2;
        s.qualify_per_group = 2;
        let c = s.to_competition(CompetitionId(5));
        assert_eq!(c.rules.substitutions, 7);
        assert_eq!(c.teams.len(), 8);
        assert_eq!(c.format.group_count, 2);
        assert_eq!(c.format.knockout_teams, 4);
        assert!(c.has_groups());
    }
}
