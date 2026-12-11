//! Tabla de posiciones de liga/grupo con desempates clásicos.

use rb_data::{CompetitionRules, TeamId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableEntry {
    pub team: TeamId,
    pub played: u32,
    pub won: u32,
    pub drawn: u32,
    pub lost: u32,
    pub goals_for: u32,
    pub goals_against: u32,
    pub points: u32,
}

impl TableEntry {
    pub fn new(team: TeamId) -> Self {
        Self {
            team,
            played: 0,
            won: 0,
            drawn: 0,
            lost: 0,
            goals_for: 0,
            goals_against: 0,
            points: 0,
        }
    }

    pub fn goal_diff(&self) -> i32 {
        self.goals_for as i32 - self.goals_against as i32
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeagueTable {
    entries: Vec<TableEntry>,
    points_win: u32,
    points_draw: u32,
    points_loss: u32,
}

impl LeagueTable {
    pub fn new(teams: &[TeamId], rules: &CompetitionRules) -> Self {
        Self {
            entries: teams.iter().map(|t| TableEntry::new(*t)).collect(),
            points_win: rules.points_win as u32,
            points_draw: rules.points_draw as u32,
            points_loss: rules.points_loss as u32,
        }
    }

    pub fn entries(&self) -> &[TableEntry] {
        &self.entries
    }

    fn entry_mut(&mut self, team: TeamId) -> Result<&mut TableEntry, String> {
        self.entries
            .iter_mut()
            .find(|e| e.team == team)
            .ok_or_else(|| format!("equipo {team} no está en la tabla"))
    }

    pub fn record(
        &mut self,
        home: TeamId,
        away: TeamId,
        home_goals: u8,
        away_goals: u8,
    ) -> Result<(), String> {
        if home == away {
            return Err("un equipo no puede jugar contra sí mismo".into());
        }
        // Validar ambos antes de mutar para no dejar la tabla a medias.
        let _ = self.entries.iter().find(|e| e.team == home).ok_or("local ausente")?;
        let _ = self.entries.iter().find(|e| e.team == away).ok_or("visitante ausente")?;

        let (home_points, away_points) = if home_goals > away_goals {
            (self.points_win, self.points_loss)
        } else if home_goals < away_goals {
            (self.points_loss, self.points_win)
        } else {
            (self.points_draw, self.points_draw)
        };

        {
            let e = self.entry_mut(home)?;
            e.played += 1;
            e.goals_for += home_goals as u32;
            e.goals_against += away_goals as u32;
            e.points += home_points;
            match home_goals.cmp(&away_goals) {
                std::cmp::Ordering::Greater => e.won += 1,
                std::cmp::Ordering::Equal => e.drawn += 1,
                std::cmp::Ordering::Less => e.lost += 1,
            }
        }
        {
            let e = self.entry_mut(away)?;
            e.played += 1;
            e.goals_for += away_goals as u32;
            e.goals_against += home_goals as u32;
            e.points += away_points;
            match away_goals.cmp(&home_goals) {
                std::cmp::Ordering::Greater => e.won += 1,
                std::cmp::Ordering::Equal => e.drawn += 1,
                std::cmp::Ordering::Less => e.lost += 1,
            }
        }
        Ok(())
    }

    /// Tabla ordenada: puntos, diferencia de gol, goles a favor, victorias, id.
    pub fn sorted(&self) -> Vec<&TableEntry> {
        let mut out: Vec<&TableEntry> = self.entries.iter().collect();
        out.sort_by(|a, b| {
            b.points
                .cmp(&a.points)
                .then(b.goal_diff().cmp(&a.goal_diff()))
                .then(b.goals_for.cmp(&a.goals_for))
                .then(b.won.cmp(&a.won))
                .then(a.team.cmp(&b.team))
        });
        out
    }

    /// Posición 1-based del equipo en la tabla ordenada.
    pub fn position_of(&self, team: TeamId) -> Option<usize> {
        self.sorted()
            .iter()
            .position(|e| e.team == team)
            .map(|p| p + 1)
    }

    /// Primeros `n` equipos (clasificados), en orden.
    pub fn qualifiers(&self, n: usize) -> Vec<TeamId> {
        self.sorted().into_iter().take(n).map(|e| e.team).collect()
    }

    /// Últimos `n` equipos (descenso).
    pub fn bottom(&self, n: usize) -> Vec<TeamId> {
        let sorted = self.sorted();
        let skip = sorted.len().saturating_sub(n);
        sorted.into_iter().skip(skip).map(|e| e.team).collect()
    }

    pub fn reset(&mut self) {
        for e in &mut self.entries {
            *e = TableEntry::new(e.team);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(|e| e.played == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn teams() -> Vec<TeamId> {
        (1..=4).map(TeamId).collect()
    }

    #[test]
    fn records_points_and_goal_diff() {
        let rules = CompetitionRules::default();
        let mut table = LeagueTable::new(&teams(), &rules);
        table.record(TeamId(1), TeamId(2), 3, 1).unwrap();
        table.record(TeamId(3), TeamId(4), 0, 0).unwrap();
        table.record(TeamId(1), TeamId(3), 0, 2).unwrap();

        let sorted = table.sorted();
        assert_eq!(sorted[0].team, TeamId(3)); // 4 pts
        assert_eq!(sorted[0].points, 4);
        assert_eq!(table.position_of(TeamId(2)).unwrap(), 4);
        let t1 = sorted.iter().find(|e| e.team == TeamId(1)).unwrap();
        assert_eq!(t1.played, 2);
        assert_eq!(t1.goals_for, 3);
        assert_eq!(t1.goals_against, 3);
        assert_eq!(t1.goal_diff(), 0);
    }

    #[test]
    fn rejects_unknown_team_without_partial_update() {
        let rules = CompetitionRules::default();
        let mut table = LeagueTable::new(&teams(), &rules);
        assert!(table.record(TeamId(1), TeamId(99), 1, 0).is_err());
        assert!(table.entries().iter().all(|e| e.played == 0));
    }

    #[test]
    fn qualifiers_and_bottom() {
        let rules = CompetitionRules::default();
        let mut table = LeagueTable::new(&teams(), &rules);
        table.record(TeamId(1), TeamId(2), 5, 0).unwrap();
        table.record(TeamId(3), TeamId(4), 5, 0).unwrap();
        table.record(TeamId(3), TeamId(1), 1, 0).unwrap();
        assert_eq!(table.qualifiers(2).len(), 2);
        assert_eq!(table.qualifiers(2)[0], TeamId(3));
        assert_eq!(table.bottom(1).len(), 1);
    }

    #[test]
    fn custom_points_rules() {
        let rules = CompetitionRules {
            points_win: 2,
            points_draw: 1,
            points_loss: 0,
            ..Default::default()
        };
        let mut table = LeagueTable::new(&teams(), &rules);
        table.record(TeamId(1), TeamId(2), 1, 0).unwrap();
        assert_eq!(table.sorted()[0].points, 2);
    }
}
