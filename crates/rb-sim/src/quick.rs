//! Simulación rápida y estadística para temporadas y resultados instantáneos.
//!
//! No reemplaza al motor detallado: usa la fuerza de los planteles para generar
//! un marcador plausible de forma determinista y barata (ideal para simular
//! cientos de partidos de una temporada).

use rb_core::rng::Rng;
use rb_data::{CompetitionRules, TeamId, World};

use crate::engine::{shootout_winner, MatchScore};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TeamStrength {
    pub overall: f32,
    pub attack: f32,
    pub midfield: f32,
    pub defence: f32,
}

impl TeamStrength {
    pub fn from_ratings(overall: f32) -> Self {
        Self {
            overall,
            attack: overall,
            midfield: overall,
            defence: overall,
        }
    }
}

/// Fuerza del equipo a partir de sus 11 mejores jugadores.
pub fn team_strength(world: &World, team: TeamId) -> TeamStrength {
    // `match_squad` resuelve la convocatoria de una selección y, para clubes,
    // sigue devolviendo el plantel del club.
    let mut squad: Vec<&rb_data::Player> = world
        .match_squad(team)
        .into_iter()
        .filter_map(|id| world.player(id))
        .collect();
    if squad.is_empty() {
        let rep = world.team(team).map(|t| t.reputation as f32).unwrap_or(55.0);
        return TeamStrength::from_ratings(rep);
    }
    squad.sort_by_key(|a| std::cmp::Reverse(a.overall()));
    let starters = &squad[..squad.len().min(11)];

    let mean = |vals: &[f32]| {
        if vals.is_empty() {
            55.0
        } else {
            vals.iter().sum::<f32>() / vals.len() as f32
        }
    };

    let overall = mean(&starters.iter().map(|p| p.overall() as f32).collect::<Vec<_>>());

    let attack = {
        let mut vals: Vec<f32> = starters
            .iter()
            .filter(|p| p.position.is_forward() || p.position.is_midfielder())
            .map(|p| {
                let a = &p.attributes;
                (a.shooting as f32 + a.finishing as f32 + a.dribbling as f32 + a.passing as f32) / 4.0
            })
            .collect();
        vals.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        mean(&vals[..vals.len().min(6)])
    };

    let midfield = mean(
        &starters
            .iter()
            .filter(|p| p.position.is_midfielder())
            .map(|p| {
                let a = &p.attributes;
                (a.passing as f32 + a.vision as f32 + a.ball_control as f32 + a.stamina as f32) / 4.0
            })
            .collect::<Vec<_>>(),
    );

    let defence = {
        let mut vals: Vec<f32> = starters
            .iter()
            .filter(|p| p.position.is_defender() || p.position.is_goalkeeper())
            .map(|p| {
                let a = &p.attributes;
                if p.position.is_goalkeeper() {
                    (a.gk_reflexes as f32 + a.gk_handling as f32) / 2.0
                } else {
                    (a.defending as f32 + a.tackling as f32 + a.physical as f32) / 3.0
                }
            })
            .collect();
        vals.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        mean(&vals[..vals.len().min(5)])
    };

    TeamStrength {
        overall,
        attack,
        midfield,
        defence,
    }
}

/// Marcador rápido y determinista de un partido.
pub fn quick_simulate(
    world: &World,
    home: TeamId,
    away: TeamId,
    rules: &CompetitionRules,
    seed: u64,
) -> MatchScore {
    let mut rng = Rng::new(seed);
    let h = team_strength(world, home);
    let a = team_strength(world, away);

    let attack_diff = (h.attack - a.defence) / 26.0;
    let midfield_diff = (h.midfield - a.midfield) / 40.0;
    let home_edge = 0.18;

    let mut lambda_home = (1.35 + attack_diff * 0.45 + midfield_diff * 0.25 + home_edge).clamp(0.15, 4.5);
    let mut lambda_away = (1.10 - attack_diff * 0.35 - midfield_diff * 0.20).clamp(0.12, 4.0);

    let mut home_goals = poisson(&mut rng, lambda_home);
    let mut away_goals = poisson(&mut rng, lambda_away);

    // Alargue: 30 minutos extra con la mitad del ritmo.
    if home_goals == away_goals && rules.extra_time {
        lambda_home *= 0.5;
        lambda_away *= 0.5;
        home_goals = home_goals.saturating_add(poisson(&mut rng, lambda_home).min(2));
        away_goals = away_goals.saturating_add(poisson(&mut rng, lambda_away).min(2));
    }

    let mut home_penalties = None;
    let mut away_penalties = None;
    if home_goals == away_goals && rules.penalties {
        let (_, [hp, ap]) = quick_shootout(&mut rng, h.overall, a.overall);
        home_penalties = Some(hp);
        away_penalties = Some(ap);
    }

    MatchScore {
        home_goals,
        away_goals,
        home_penalties,
        away_penalties,
    }
}

fn poisson(rng: &mut Rng, lambda: f32) -> u8 {
    let limit = (-lambda.max(0.0)).exp();
    let mut k = 0u8;
    let mut p = 1.0f32;
    loop {
        k = k.saturating_add(1);
        p *= rng.next_f32();
        if p <= limit || k >= 15 {
            return k - 1;
        }
    }
}

/// Tanda rápida: devuelve los remates y los goles de cada equipo.
///
/// La decisión usa la misma regla que el motor ([`shootout_winner`]): no se
/// cierra en muerte súbita hasta que los dos patearon la misma cantidad.
fn quick_shootout(rng: &mut Rng, home: f32, away: f32) -> ([u8; 2], [u8; 2]) {
    let h_prob = (0.76 + (home - away) / 400.0).clamp(0.55, 0.9);
    let a_prob = (0.76 + (away - home) / 400.0).clamp(0.55, 0.9);
    let mut h = 0u8;
    let mut a = 0u8;
    let mut h_att = 0u8;
    let mut a_att = 0u8;
    loop {
        if h_att <= a_att && h_att < 5 || h_att >= 5 && h_att == a_att {
            h_att += 1;
            if rng.chance(h_prob) {
                h += 1;
            }
        } else {
            a_att += 1;
            if rng.chance(a_prob) {
                a += 1;
            }
        }
        if shootout_winner([h_att, a_att], [h, a]).is_some() {
            return ([h_att, a_att], [h, a]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (World, TeamId, TeamId) {
        let world = World::sample();
        let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
        ids.sort();
        (world, ids[0], ids[1])
    }

    #[test]
    fn deterministic() {
        let (world, a, b) = setup();
        let rules = CompetitionRules::standard();
        let r1 = quick_simulate(&world, a, b, &rules, 123);
        let r2 = quick_simulate(&world, a, b, &rules, 123);
        let r3 = quick_simulate(&world, a, b, &rules, 124);
        assert_eq!(r1, r2);
        assert_ne!(r1, r3);
    }

    #[test]
    fn plausible_average_goals() {
        let (world, a, b) = setup();
        let rules = CompetitionRules::standard();
        let mut total = 0u32;
        let n = 400;
        for seed in 0..n {
            let r = quick_simulate(&world, a, b, &rules, seed as u64);
            total += r.home_goals as u32 + r.away_goals as u32;
        }
        let avg = total as f32 / n as f32;
        assert!(avg > 1.5 && avg < 4.5, "promedio de goles raro: {avg}");
    }

    #[test]
    fn penalties_only_in_knockout_ties() {
        let (world, a, b) = setup();
        let league = CompetitionRules::standard();
        let cup = CompetitionRules::cup();
        for seed in 0..100 {
            let r = quick_simulate(&world, a, b, &league, seed);
            assert!(r.home_penalties.is_none());
            let c = quick_simulate(&world, a, b, &cup, seed);
            if c.home_goals == c.away_goals {
                assert!(c.home_penalties.is_some());
                assert_ne!(c.home_penalties, c.away_penalties);
            }
        }
    }

    #[test]
    fn quick_shootout_never_ends_with_the_other_team_pending() {
        let mut rng = Rng::new(7);
        for _ in 0..2000 {
            let (attempts, goals) = quick_shootout(&mut rng, 80.0, 75.0);
            assert_ne!(goals[0], goals[1], "tanda empatada {goals:?}");
            if attempts[0] != attempts[1] {
                let less = if attempts[0] < attempts[1] { 0 } else { 1 };
                let more = 1 - less;
                // En muerte súbita no se cierra hasta que ambos patean; en las
                // cinco rondas, o el que patea ya gana, o el otro no alcanza a
                // empatar con lo que le queda.
                assert!(
                    attempts[less] < 5,
                    "se cerró en muerte súbita sin que el rival patee: {attempts:?} {goals:?}"
                );
                assert!(
                    goals[less] > goals[more]
                        || goals[more] > goals[less] + (5 - attempts[less]),
                    "el rival podía empatar: {attempts:?} {goals:?}"
                );
            }
        }
    }

    #[test]
    fn stronger_team_wins_more() {
        let world = World::sample();
        let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
        ids.sort();
        let strong = ids[0];
        let weak = *ids.last().unwrap();
        let rules = CompetitionRules::standard();
        let mut strong_wins = 0;
        let mut weak_wins = 0;
        for seed in 0..300 {
            let r = quick_simulate(&world, strong, weak, &rules, seed);
            if r.home_goals > r.away_goals {
                strong_wins += 1;
            } else if r.away_goals > r.home_goals {
                weak_wins += 1;
            }
        }
        assert!(strong_wins > weak_wins, "{strong_wins} vs {weak_wins}");
    }

    #[test]
    fn team_strength_uses_national_callups() {
        let mut world = World::empty();
        let selection = world.create_team("Argentina");
        world.team_mut(selection).unwrap().reputation = 1;
        let club = world.create_team("Club");
        // Sin plantel propio ni convocatoria cae a la reputación.
        assert_eq!(team_strength(&world, selection).overall, 1.0);

        for number in 1..=11 {
            let mut player = rb_data::generate_player(
                club,
                rb_data::Position::Cmf,
                number,
                &format!("Jugador {number}"),
            );
            player.nationality = "Argentina".into();
            let id = world.add_player(player);
            world.call_up(selection, id).unwrap();
        }
        let strength = team_strength(&world, selection);
        assert!(
            strength.overall > 40.0,
            "debería usar la convocatoria: {strength:?}"
        );
    }
}
