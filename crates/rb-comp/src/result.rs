//! Resultado de un partido y resolución de series.

use rb_data::TeamId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MatchResult {
    pub home_goals: u8,
    pub away_goals: u8,
    /// Definición por penales, si la hubo.
    pub home_penalties: Option<u8>,
    pub away_penalties: Option<u8>,
}

impl MatchResult {
    pub fn new(home_goals: u8, away_goals: u8) -> Self {
        Self {
            home_goals,
            away_goals,
            home_penalties: None,
            away_penalties: None,
        }
    }

    pub fn with_penalties(mut self, home: u8, away: u8) -> Self {
        self.home_penalties = Some(home);
        self.away_penalties = Some(away);
        self
    }

    /// Ganador de un partido único, considerando penales.
    pub fn winner(&self, home: TeamId, away: TeamId) -> Option<TeamId> {
        if self.home_goals > self.away_goals {
            Some(home)
        } else if self.away_goals > self.home_goals {
            Some(away)
        } else {
            match (self.home_penalties, self.away_penalties) {
                (Some(hp), Some(ap)) if hp > ap => Some(home),
                (Some(hp), Some(ap)) if ap > hp => Some(away),
                _ => None,
            }
        }
    }

    pub fn total_goals(&self) -> u8 {
        self.home_goals + self.away_goals
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winner_by_goals() {
        let a = TeamId(1);
        let b = TeamId(2);
        assert_eq!(MatchResult::new(2, 1).winner(a, b), Some(a));
        assert_eq!(MatchResult::new(0, 3).winner(a, b), Some(b));
    }

    #[test]
    fn winner_by_penalties() {
        let a = TeamId(1);
        let b = TeamId(2);
        let r = MatchResult::new(1, 1).with_penalties(3, 5);
        assert_eq!(r.winner(a, b), Some(b));
        assert_eq!(MatchResult::new(1, 1).winner(a, b), None);
    }
}
