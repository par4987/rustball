//! Generación de fixtures (método del círculo) y calendario.

use rb_core::time::GameDate;
use rb_data::TeamId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fixture {
    pub round: u32,
    /// 0 = primera rueda, 1 = revancha.
    pub leg: u8,
    pub home: TeamId,
    pub away: TeamId,
}

/// Devuelve rondas con los enfrentamientos de todos contra todos.
/// Si `double`, agrega la revancha invirtiendo la localía.
pub fn round_robin(teams: &[TeamId], double: bool) -> Vec<Vec<Fixture>> {
    if teams.len() < 2 {
        return Vec::new();
    }

    let mut slots: Vec<Option<TeamId>> = teams.iter().map(|t| Some(*t)).collect();
    if slots.len() % 2 == 1 {
        slots.push(None);
    }
    let n = slots.len();
    let rounds = n - 1;
    let half = n / 2;
    let mut schedule = Vec::with_capacity(rounds);

    for r in 0..rounds {
        let mut round = Vec::new();
        for i in 0..half {
            if let (Some(a), Some(b)) = (slots[i], slots[n - 1 - i]) {
                // Alterna localía para que no sea siempre el mismo local.
                let (home, away) = if (r + i) % 2 == 0 { (a, b) } else { (b, a) };
                round.push(Fixture {
                    round: r as u32,
                    leg: 0,
                    home,
                    away,
                });
            }
        }
        schedule.push(round);
        // Rotación: el primero queda fijo, el resto rota.
        slots[1..].rotate_right(1);
    }

    if double {
        let first_leg: Vec<Vec<Fixture>> = schedule.clone();
        for round in first_leg {
            let revancha: Vec<Fixture> = round
                .into_iter()
                .map(|f| Fixture {
                    round: f.round + rounds as u32,
                    leg: 1,
                    home: f.away,
                    away: f.home,
                })
                .collect();
            schedule.push(revancha);
        }
    }

    schedule
}

/// Todos los fixtures en una lista plana.
pub fn all_fixtures(teams: &[TeamId], double: bool) -> Vec<Fixture> {
    round_robin(teams, double).into_iter().flatten().collect()
}

/// Cantidad de partidos de un todos-contra-todos.
pub fn round_robin_match_count(team_count: usize, double: bool) -> usize {
    let single = team_count * team_count.saturating_sub(1) / 2;
    if double {
        single * 2
    } else {
        single
    }
}

/// Fechas semanales para una cantidad de rondas.
pub fn weekly_dates(rounds: usize, start: GameDate, weekday: u8, days_between: i64) -> Vec<GameDate> {
    let first = start.next_weekday(weekday);
    (0..rounds)
        .map(|i| first.add_days(days_between * i as i64))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn single_round_robin_has_all_pairs() {
        let teams: Vec<TeamId> = (1..=6).map(TeamId).collect();
        let fixtures = all_fixtures(&teams, false);
        assert_eq!(fixtures.len(), round_robin_match_count(teams.len(), false));
        let mut pairs = BTreeSet::new();
        for f in &fixtures {
            let (a, b) = if f.home.0 < f.away.0 {
                (f.home.0, f.away.0)
            } else {
                (f.away.0, f.home.0)
            };
            assert!(pairs.insert((a, b)), "par repetido {a}-{b}");
        }
        assert_eq!(pairs.len(), 15);
    }

    #[test]
    fn odd_team_count_works() {
        let teams: Vec<TeamId> = (1..=5).map(TeamId).collect();
        let fixtures = all_fixtures(&teams, false);
        assert_eq!(fixtures.len(), 10);
        for round in round_robin(&teams, false) {
            // Con 5 equipos: 2 partidos por ronda y uno descansa.
            assert_eq!(round.len(), 2);
        }
    }

    #[test]
    fn double_round_robin_home_and_away() {
        let teams: Vec<TeamId> = (1..=4).map(TeamId).collect();
        let fixtures = all_fixtures(&teams, true);
        assert_eq!(fixtures.len(), 12);
        let first = fixtures.iter().find(|f| f.round == 0).copied().unwrap();
        let revancha = fixtures
            .iter()
            .find(|f| f.leg == 1 && f.home == first.away && f.away == first.home)
            .copied();
        assert!(revancha.is_some());
    }

    #[test]
    fn weekly_dates_align_to_weekday() {
        let start = GameDate::new(2026, 8, 1);
        let dates = weekly_dates(3, start, 6, 7); // sábados
        assert_eq!(dates.len(), 3);
        assert!(dates.iter().all(|d| d.weekday() == 6));
        assert_eq!(dates[1], dates[0].add_days(7));
    }
}
