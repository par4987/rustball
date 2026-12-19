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

    // Los puestos guardan índices dentro de `teams`, no equipos: la localía se
    // decide por la paridad entre índices y así no depende de los ids reales.
    let mut slots: Vec<Option<usize>> = (0..teams.len()).map(Some).collect();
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
                // Localía pareja: entre índices de distinta paridad juega de
                // local el menor y entre los de la misma paridad el mayor. Sobre
                // un todos-contra-todos completo esto deja a cada equipo con
                // (n-2)/2 o n/2 partidos de local cuando n es par (desbalance
                // 1, el mínimo posible con n-1 partidos) y exactamente
                // (n-1)/2 cuando n es impar (desbalance 0).
                let (low, high) = if a < b { (a, b) } else { (b, a) };
                let (home, away) = if (high - low) % 2 == 1 {
                    (low, high)
                } else {
                    (high, low)
                };
                round.push(Fixture {
                    round: r as u32,
                    leg: 0,
                    home: teams[home],
                    away: teams[away],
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

    /// Una sola rueda: todas las localías repartidas. Con n par el desbalance
    /// mínimo posible es 1 (n-1 partidos), con n impar es 0.
    #[test]
    fn single_round_robin_balances_home_and_away() {
        for n in 4..=10u32 {
            let teams: Vec<TeamId> = (1..=n).map(TeamId).collect();
            let rounds = round_robin(&teams, false);
            let mut home = vec![0i32; n as usize];
            let mut away = vec![0i32; n as usize];
            let mut pairs = BTreeSet::new();
            for round in &rounds {
                let mut playing = BTreeSet::new();
                for f in round {
                    assert!(playing.insert(f.home), "n={n}: {} juega dos veces", f.home);
                    assert!(playing.insert(f.away), "n={n}: {} juega dos veces", f.away);
                    let key = if f.home.0 < f.away.0 {
                        (f.home.0, f.away.0)
                    } else {
                        (f.away.0, f.home.0)
                    };
                    assert!(pairs.insert(key), "n={n}: cruce repetido {key:?}");
                    home[(f.home.0 - 1) as usize] += 1;
                    away[(f.away.0 - 1) as usize] += 1;
                }
            }
            assert_eq!(
                pairs.len(),
                (n * (n - 1) / 2) as usize,
                "n={n}: no se jugaron todos los cruces"
            );
            let max_imbalance = (0..n as usize)
                .map(|t| (home[t] - away[t]).abs())
                .max()
                .unwrap();
            if n % 2 == 0 {
                assert!(
                    max_imbalance <= 1,
                    "n={n}: desbalance de localía {max_imbalance} (local {home:?}, visitante {away:?})"
                );
            } else {
                assert_eq!(
                    max_imbalance, 0,
                    "n={n}: desbalance de localía {max_imbalance} (local {home:?}, visitante {away:?})"
                );
            }
        }
    }

    /// Ida y vuelta: la revancha invierte la localía, así que cada equipo juega
    /// n-1 partidos de local en total.
    #[test]
    fn double_round_robin_gives_every_team_the_same_home_games() {
        for n in 4..=9u32 {
            let teams: Vec<TeamId> = (1..=n).map(TeamId).collect();
            let mut home = vec![0i32; n as usize];
            let mut directed = BTreeSet::new();
            for f in all_fixtures(&teams, true) {
                directed.insert((f.home, f.away));
                home[(f.home.0 - 1) as usize] += 1;
            }
            assert_eq!(
                directed.len(),
                (n * (n - 1)) as usize,
                "n={n}: falta alguna vuelta"
            );
            for (t, count) in home.iter().enumerate() {
                assert_eq!(
                    *count,
                    n as i32 - 1,
                    "n={n}: el equipo {t} juega {count} de local"
                );
            }
        }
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
