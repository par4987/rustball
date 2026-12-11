//! Cuadro eliminatorio con series de ida y vuelta, byes y tercer puesto.

use rb_data::TeamId;

use crate::result::MatchResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnockoutTie {
    pub team_a: Option<TeamId>,
    pub team_b: Option<TeamId>,
    /// Resultados en orden de juego. El primer partido es en casa de `team_a`.
    pub legs: Vec<MatchResult>,
    pub expected_legs: u8,
    pub winner: Option<TeamId>,
}

impl KnockoutTie {
    pub fn new(team_a: Option<TeamId>, team_b: Option<TeamId>, legs: u8) -> Self {
        let mut tie = Self {
            team_a,
            team_b,
            legs: Vec::new(),
            expected_legs: legs.max(1),
            winner: None,
        };
        if let (Some(a), None) = (team_a, team_b) {
            tie.winner = Some(a);
        } else if let (None, Some(b)) = (team_a, team_b) {
            tie.winner = Some(b);
        }
        tie
    }

    pub fn is_ready(&self) -> bool {
        self.team_a.is_some() && self.team_b.is_some()
    }

    pub fn is_complete(&self) -> bool {
        self.winner.is_some()
    }

    pub fn is_bye(&self) -> bool {
        !self.is_ready() && self.winner.is_some()
    }

    /// Goles agregados (team_a, team_b).
    pub fn aggregate(&self) -> (u16, u16) {
        let mut a = 0u16;
        let mut b = 0u16;
        for (i, r) in self.legs.iter().enumerate() {
            if i % 2 == 0 {
                a += r.home_goals as u16;
                b += r.away_goals as u16;
            } else {
                b += r.home_goals as u16;
                a += r.away_goals as u16;
            }
        }
        (a, b)
    }

    /// Goles de visitante (team_a, team_b).
    pub fn away_goals(&self) -> (u16, u16) {
        let mut a = 0u16;
        let mut b = 0u16;
        for (i, r) in self.legs.iter().enumerate() {
            if i % 2 == 0 {
                b += r.away_goals as u16;
            } else {
                a += r.away_goals as u16;
            }
        }
        (a, b)
    }

    pub fn loser(&self) -> Option<TeamId> {
        match (self.winner, self.team_a, self.team_b) {
            (Some(w), Some(a), Some(b)) => Some(if w == a { b } else { a }),
            _ => None,
        }
    }

    pub fn record_leg(&mut self, result: MatchResult) -> Result<(), String> {
        if self.winner.is_some() {
            return Err("la serie ya está resuelta".into());
        }
        if !self.is_ready() {
            return Err("la serie todavía no tiene ambos equipos".into());
        }
        if self.legs.len() >= self.expected_legs as usize {
            return Err("ya se jugaron todos los partidos de la serie".into());
        }
        self.legs.push(result);
        Ok(())
    }

    /// Calcula el ganador cuando ya están todos los partidos. Idempotente.
    pub fn resolve(&mut self, away_goals_rule: bool) -> Result<Option<TeamId>, String> {
        if self.winner.is_some() {
            return Ok(self.winner);
        }
        let a = self.team_a.ok_or("falta el equipo A")?;
        let b = self.team_b.ok_or("falta el equipo B")?;
        if self.legs.len() < self.expected_legs as usize {
            return Err(format!(
                "serie incompleta: {}/{} partidos",
                self.legs.len(),
                self.expected_legs
            ));
        }

        let (ga, gb) = self.aggregate();
        if ga != gb {
            self.winner = Some(if ga > gb { a } else { b });
            return Ok(self.winner);
        }

        if away_goals_rule {
            let (awa, awb) = self.away_goals();
            if awa != awb {
                self.winner = Some(if awa > awb { a } else { b });
                return Ok(self.winner);
            }
        }

        // Penales: se toman del último partido, orientados a local/visitante.
        let last_index = self.legs.len() - 1;
        let last = &self.legs[last_index];
        if let (Some(hp), Some(ap)) = (last.home_penalties, last.away_penalties) {
            if hp != ap {
                let home_team = if last_index.is_multiple_of(2) { a } else { b };
                let away_team = if home_team == a { b } else { a };
                self.winner = Some(if hp > ap { home_team } else { away_team });
                return Ok(self.winner);
            }
            return Err("penales empatados: definición inválida".into());
        }

        Err("serie empatada: hace falta una definición por penales".into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnockoutRound {
    pub name: String,
    pub ties: Vec<KnockoutTie>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnockoutBracket {
    pub rounds: Vec<KnockoutRound>,
    pub legs: u8,
    pub away_goals_rule: bool,
    pub third_place: Option<KnockoutTie>,
}

impl KnockoutBracket {
    /// `seeded` va en orden de siembra (1 = mejor). Los equipos sobrantes
    /// descansan con bye si la llave no es potencia de dos.
    pub fn new(
        seeded: &[TeamId],
        legs: u8,
        away_goals_rule: bool,
        third_place_match: bool,
    ) -> Result<Self, String> {
        if seeded.len() < 2 {
            return Err("se necesitan al menos 2 equipos".into());
        }
        let mut unique = seeded.to_vec();
        unique.sort();
        unique.dedup();
        if unique.len() != seeded.len() {
            return Err("hay equipos repetidos en la llave".into());
        }

        let size = seeded.len().next_power_of_two();
        let order = bracket_order(size);
        let slots: Vec<Option<TeamId>> = order
            .iter()
            .map(|seed| seeded.get((*seed - 1) as usize).copied())
            .collect();

        let mut ties = Vec::new();
        for pair in slots.chunks(2) {
            ties.push(KnockoutTie::new(pair[0], pair.get(1).copied().flatten(), legs));
        }

        let mut bracket = Self {
            rounds: vec![KnockoutRound {
                name: round_name(ties.len() * 2),
                ties,
            }],
            legs: legs.max(1),
            away_goals_rule,
            third_place: None,
        };
        bracket.advance_if_possible(third_place_match);
        Ok(bracket)
    }

    pub fn match_count(&self) -> usize {
        let mut total: usize = self.rounds.iter().map(|r| r.ties.len()).sum::<usize>() * self.legs as usize;
        if let Some(tp) = &self.third_place {
            total += tp.expected_legs as usize;
        }
        total
    }

    /// Ronda actual: la primera con series sin resolver.
    pub fn current_round(&self) -> usize {
        self.rounds
            .iter()
            .position(|r| r.ties.iter().any(|t| t.winner.is_none()))
            .unwrap_or(self.rounds.len().saturating_sub(1))
    }

    pub fn record_leg(
        &mut self,
        round: usize,
        tie: usize,
        result: MatchResult,
    ) -> Result<(), String> {
        // Resolver la serie dentro de su ronda, después avanzar el cuadro.
        {
            let r = self
                .rounds
                .get_mut(round)
                .ok_or("ronda inexistente")?;
            let t = r.ties.get_mut(tie).ok_or("serie inexistente")?;
            t.record_leg(result)?;
            if t.legs.len() >= t.expected_legs as usize {
                t.resolve(self.away_goals_rule)?;
            }
        }
        let round_done = self.rounds[round].ties.iter().all(|t| t.winner.is_some());
        if round_done {
            self.advance_if_possible(true);
        }
        Ok(())
    }

    /// Registra un partido del tercer puesto.
    pub fn record_third_place(&mut self, result: MatchResult) -> Result<(), String> {
        let tp = self.third_place.as_mut().ok_or("no hay partido por el tercer puesto")?;
        tp.record_leg(result)?;
        if tp.legs.len() >= tp.expected_legs as usize {
            tp.resolve(false)?;
        }
        Ok(())
    }

    fn advance_if_possible(&mut self, third_place_match: bool) {
        loop {
            let last = self.rounds.len() - 1;
            if self.rounds[last].ties.iter().any(|t| t.winner.is_none()) {
                break;
            }
            // La final ya está jugada: no hay ronda siguiente.
            if self.rounds[last].ties.len() <= 1 {
                break;
            }
            let winners: Vec<Option<TeamId>> =
                self.rounds[last].ties.iter().map(|t| t.winner).collect();
            let next_ties: Vec<KnockoutTie> = winners
                .chunks(2)
                .map(|pair| {
                    KnockoutTie::new(
                        pair[0],
                        pair.get(1).copied().flatten(),
                        self.legs,
                    )
                })
                .collect();

            if third_place_match && self.third_place.is_none() && winners.len() == 2 {
                let losers: Vec<Option<TeamId>> =
                    self.rounds[last].ties.iter().map(|t| t.loser()).collect();
                self.third_place = Some(KnockoutTie::new(losers[0], losers[1], 1));
            }

            self.rounds.push(KnockoutRound {
                name: round_name(next_ties.len() * 2),
                ties: next_ties,
            });
        }
    }

    pub fn is_complete(&self) -> bool {
        self.rounds
            .last()
            .map(|r| r.ties.len() == 1 && r.ties[0].winner.is_some())
            .unwrap_or(false)
    }

    pub fn champion(&self) -> Option<TeamId> {
        if !self.is_complete() {
            return None;
        }
        self.rounds.last().and_then(|r| r.ties.first()).and_then(|t| t.winner)
    }

    pub fn finalist_names(&self) -> Vec<String> {
        self.rounds
            .last()
            .map(|r| r.name.clone())
            .into_iter()
            .collect()
    }
}

fn round_name(teams: usize) -> String {
    match teams {
        2 => "Final".into(),
        4 => "Semifinales".into(),
        8 => "Cuartos de final".into(),
        16 => "Octavos de final".into(),
        32 => "Ronda de 32".into(),
        64 => "Ronda de 64".into(),
        n => format!("Ronda de {n}"),
    }
}

/// Orden de siembra estándar para una llave de `size` (potencia de 2).
/// Ej. size 8 => [1, 8, 4, 5, 2, 7, 3, 6].
pub fn bracket_order(size: usize) -> Vec<u32> {
    let size = size.max(2).next_power_of_two();
    let mut order = vec![1u32, 2];
    while order.len() < size {
        let m = order.len() as u32 * 2;
        let mut next = Vec::with_capacity(order.len() * 2);
        for x in &order {
            next.push(*x);
            next.push(m + 1 - *x);
        }
        order = next;
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(n: u32) -> Vec<TeamId> {
        (1..=n).map(TeamId).collect()
    }

    fn play_all_single_leg(bracket: &mut KnockoutBracket) {
        let mut guard = 0;
        while !bracket.is_complete() {
            guard += 1;
            assert!(guard < 100, "el cuadro no avanza");
            let round = bracket.current_round();
            let ties = bracket.rounds[round].ties.len();
            for tie in 0..ties {
                if bracket.rounds[round].ties[tie].winner.is_some() {
                    continue;
                }
                let result = MatchResult::new(1 + (tie as u8 % 2), tie as u8 % 2);
                bracket.record_leg(round, tie, result).unwrap();
            }
        }
    }

    #[test]
    fn eight_team_bracket_completes() {
        let mut bracket = KnockoutBracket::new(&seed(8), 1, false, true).unwrap();
        assert_eq!(bracket.rounds[0].ties.len(), 4);
        play_all_single_leg(&mut bracket);
        assert!(bracket.champion().is_some());
        assert_eq!(bracket.rounds.len(), 3);
        assert!(bracket.third_place.is_some());
    }

    #[test]
    fn byes_advance_automatically() {
        let bracket = KnockoutBracket::new(&seed(5), 1, false, false).unwrap();
        // 5 equipos => llave de 8 con 3 byes.
        assert_eq!(bracket.rounds[0].ties.len(), 4);
        let with_bye = bracket.rounds[0]
            .ties
            .iter()
            .filter(|t| t.is_bye())
            .count();
        assert_eq!(with_bye, 3);
    }

    #[test]
    fn seeded_pairs_are_standard() {
        let order = bracket_order(8);
        assert_eq!(order, vec![1, 8, 4, 5, 2, 7, 3, 6]);
    }

    #[test]
    fn two_leg_aggregate_and_away_goals() {
        let mut bracket = KnockoutBracket::new(&seed(2), 2, true, false).unwrap();
        // ida: local 1, visitante 2 => 1-0
        bracket.record_leg(0, 0, MatchResult::new(1, 0)).unwrap();
        // vuelta: local 2, visitante 1 => 1-1
        bracket.record_leg(0, 0, MatchResult::new(1, 1)).unwrap();
        // agregado 2-1 para el equipo 1
        assert_eq!(bracket.champion(), Some(TeamId(1)));
    }

    #[test]
    fn away_goals_breaks_aggregate_tie() {
        let mut bracket = KnockoutBracket::new(&seed(2), 2, true, false).unwrap();
        // ida en casa del equipo 1: gana el visitante 0-1
        bracket.record_leg(0, 0, MatchResult::new(0, 1)).unwrap();
        // vuelta en casa del equipo 2: gana el local 1-0
        bracket.record_leg(0, 0, MatchResult::new(1, 0)).unwrap();
        // agregado 1-1; el equipo 2 marcó de visitante en la ida
        assert_eq!(bracket.champion(), Some(TeamId(2)));
    }

    #[test]
    fn penalties_resolve_single_leg() {
        let mut bracket = KnockoutBracket::new(&seed(2), 1, false, false).unwrap();
        bracket
            .record_leg(0, 0, MatchResult::new(1, 1).with_penalties(4, 5))
            .unwrap();
        assert_eq!(bracket.champion(), Some(TeamId(2)));
    }

    #[test]
    fn rejects_duplicate_teams() {
        assert!(KnockoutBracket::new(&[TeamId(1), TeamId(1)], 1, false, false).is_err());
    }
}
