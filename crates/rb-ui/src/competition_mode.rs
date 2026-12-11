//! Jugar una competición completa (liga, copa o grupos + eliminación).

use rb_comp::{all_fixtures, KnockoutBracket, LeagueTable};
use rb_core::rng::Rng;
use rb_data::{CompetitionId, CompetitionKind, CompetitionRules, TeamId, World};

use crate::match_mode::{shootout, simulate_match};

/// Resultado de disputar una competición entera.
#[derive(Debug, Clone)]
pub struct CompetitionOutcome {
    pub competition: CompetitionId,
    pub champion: Option<TeamId>,
    /// Tabla de liga o una tabla por grupo.
    pub tables: Vec<LeagueTable>,
    pub bracket: Option<KnockoutBracket>,
    pub matches_played: usize,
}

impl CompetitionOutcome {
    pub fn champion_name(&self, world: &World) -> String {
        self.champion
            .map(|t| crate::text::team_name(world, t))
            .unwrap_or_else(|| "sin campeón".into())
    }
}

/// Juega toda una competición con `rb-sim` (o el modelo rápido de respaldo).
pub fn play_competition(
    world: &World,
    competition: CompetitionId,
    seed: u64,
) -> Result<CompetitionOutcome, String> {
    let comp = world
        .competition(competition)
        .ok_or("competición inexistente")?
        .clone();
    if comp.teams.len() < 2 {
        return Err("la competición necesita al menos 2 equipos".into());
    }
    let rules = comp.rules.clone();
    let teams = comp.teams.clone();

    let is_group_stage = comp.has_groups() && comp.format.group_count > 0;
    let is_knockout =
        comp.is_knockout() || comp.kind == CompetitionKind::SuperCup || is_group_stage;

    if !is_knockout {
        let mut table = LeagueTable::new(&teams, &rules);
        let fixtures = all_fixtures(&teams, comp.format.legs > 1);
        let mut matches_played = 0;
        for (index, fixture) in fixtures.iter().enumerate() {
            let report = simulate_match(
                world,
                fixture.home,
                fixture.away,
                &rules,
                match_seed(seed, index),
            );
            table.record(
                fixture.home,
                fixture.away,
                report.home_goals,
                report.away_goals,
            )?;
            matches_played += 1;
        }
        let champion = table.sorted().first().map(|e| e.team);
        return Ok(CompetitionOutcome {
            competition,
            champion,
            tables: vec![table],
            bracket: None,
            matches_played,
        });
    }

    // ---- Fase de grupos (opcional) ----
    let mut tables = Vec::new();
    let mut seeded: Vec<TeamId> = teams.clone();
    let mut matches_played = 0;
    if is_group_stage {
        let groups = snake_groups(&teams, comp.format.group_count as usize);
        for group in &groups {
            let mut table = LeagueTable::new(group, &rules);
            let fixtures = all_fixtures(group, comp.format.legs > 1);
            for (index, fixture) in fixtures.iter().enumerate() {
                let report = simulate_match(
                    world,
                    fixture.home,
                    fixture.away,
                    &rules,
                    match_seed(seed.wrapping_add(1), matches_played + index),
                );
                table.record(
                    fixture.home,
                    fixture.away,
                    report.home_goals,
                    report.away_goals,
                )?;
                matches_played += 1;
            }
            tables.push(table);
        }
        // Siembra: primeros de cada grupo, después segundos, etc.
        let per_group = comp.format.qualify_per_group.max(1) as usize;
        seeded.clear();
        for rank in 0..per_group {
            for table in &tables {
                if let Some(team) = table.qualifiers(per_group).get(rank) {
                    seeded.push(*team);
                }
            }
        }
        if seeded.len() < 2 {
            return Err("los grupos no clasificaron suficientes equipos".into());
        }
    } else if comp.format.random_draw {
        let mut rng = Rng::new(seed);
        rng.shuffle(&mut seeded);
    }

    // ---- Llave eliminatoria ----
    let mut bracket = KnockoutBracket::new(
        &seeded,
        comp.format.legs.max(1),
        rules.away_goals,
        comp.format.third_place_match,
    )?;

    let mut guard = 0;
    while !bracket.is_complete() {
        guard += 1;
        if guard > 500 {
            return Err("el cuadro eliminatorio no termina".into());
        }
        let round = bracket.current_round();
        let ties = bracket.rounds[round].ties.len();
        for tie in 0..ties {
            play_tie(
                world,
                &mut bracket,
                &rules,
                round,
                tie,
                seed,
                &mut matches_played,
            )?;
        }
    }

    // ---- Tercer puesto ----
    if let Some(third) = bracket.third_place.as_mut() {
        if !third.is_complete() && third.is_ready() {
            let (a, b) = (third.team_a.unwrap(), third.team_b.unwrap());
            let report = simulate_match(
                world,
                a,
                b,
                &rules,
                match_seed(seed.wrapping_add(9_999), matches_played),
            );
            let mut result = report.result();
            if result.winner(a, b).is_none() {
                // El tercer puesto siempre necesita ganador.
                let (hp, ap) = shootout(seed.wrapping_add(77), a, b);
                result.home_penalties = Some(hp);
                result.away_penalties = Some(ap);
            }
            third.record_leg(result)?;
            matches_played += 1;
        }
    }

    Ok(CompetitionOutcome {
        competition,
        champion: bracket.champion(),
        tables,
        bracket: Some(bracket),
        matches_played,
    })
}

/// Juega los partidos pendientes de una serie hasta resolverla.
fn play_tie(
    world: &World,
    bracket: &mut KnockoutBracket,
    rules: &CompetitionRules,
    round: usize,
    tie: usize,
    seed: u64,
    matches_played: &mut usize,
) -> Result<(), String> {
    loop {
        let (winner, team_a, team_b, expected, played) = {
            let t = bracket
                .rounds
                .get(round)
                .and_then(|r| r.ties.get(tie))
                .ok_or("serie inexistente")?;
            (t.winner, t.team_a, t.team_b, t.expected_legs, t.legs.len())
        };
        if winner.is_some() || played >= expected as usize {
            return Ok(());
        }
        let (Some(team_a), Some(team_b)) = (team_a, team_b) else {
            return Err("serie sin ambos equipos".into());
        };
        // El primer partido es en casa de team_a; el segundo en casa de team_b.
        let (home, away) = if played % 2 == 0 {
            (team_a, team_b)
        } else {
            (team_b, team_a)
        };
        let report = simulate_match(
            world,
            home,
            away,
            rules,
            seed.wrapping_add((*matches_played as u64) * 7919 + 13),
        );
        let mut result = report.result();
        if played + 1 == expected as usize {
            // Si la serie queda empatada hace falta una definición por penales.
            let mut probe = bracket.rounds[round].ties[tie].clone();
            let _ = probe.record_leg(result);
            if probe.winner.is_none() {
                let (hp, ap) =
                    shootout(seed.wrapping_add(101 + *matches_played as u64), home, away);
                result.home_penalties = Some(hp);
                result.away_penalties = Some(ap);
            }
        }
        bracket.record_leg(round, tie, result)?;
        *matches_played += 1;
    }
}

/// Reparte equipos en grupos por serpiente.
pub fn snake_groups(teams: &[TeamId], groups: usize) -> Vec<Vec<TeamId>> {
    let groups = groups.max(1).min(teams.len().max(1));
    let mut out: Vec<Vec<TeamId>> = vec![Vec::new(); groups];
    for (index, team) in teams.iter().enumerate() {
        let row = index / groups;
        let col = if row.is_multiple_of(2) {
            index % groups
        } else {
            groups - 1 - (index % groups)
        };
        out[col].push(*team);
    }
    out
}

fn match_seed(seed: u64, index: usize) -> u64 {
    seed.wrapping_add((index as u64) * 0x9E37_79B9)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_comp::CustomCompetitionSpec;

    #[test]
    fn league_plays_every_match() {
        let world = World::sample();
        let league = *world
            .competitions
            .values()
            .find(|c| c.kind == CompetitionKind::League)
            .map(|c| &c.id)
            .unwrap();
        let outcome = play_competition(&world, league, 2017).unwrap();
        let teams = world.competition(league).unwrap().teams.len() as u32;
        let expected = teams * (teams - 1) * 2 / 2;
        assert_eq!(outcome.matches_played as u32, expected);
        assert_eq!(outcome.tables.len(), 1);
        assert!(outcome.tables[0]
            .entries()
            .iter()
            .all(|e| e.played == (teams - 1) * 2));
        assert!(outcome.champion.is_some());
        assert!(outcome.bracket.is_none());
    }

    #[test]
    fn cup_produces_champion_and_is_deterministic() {
        let world = World::sample();
        let cup = *world
            .competitions
            .values()
            .find(|c| c.kind == CompetitionKind::Cup)
            .map(|c| &c.id)
            .unwrap();
        let a = play_competition(&world, cup, 99).unwrap();
        let b = play_competition(&world, cup, 99).unwrap();
        assert_eq!(a.champion, b.champion);
        assert!(a.champion.is_some());
        assert!(a.bracket.is_some());
        assert_eq!(a.matches_played, a.bracket.as_ref().unwrap().match_count());
    }

    #[test]
    fn groups_then_knockout() {
        let mut world = World::sample();
        let mut spec = CustomCompetitionSpec {
            name: "Copa de Grupos".into(),
            group_count: 2,
            qualify_per_group: 2,
            legs: 1,
            ..Default::default()
        };
        spec.teams = world.teams.keys().take(8).copied().collect();
        let id = world.alloc_competition_id();
        world.add_competition(spec.to_competition(id));

        let outcome = play_competition(&world, id, 7).unwrap();
        assert_eq!(outcome.tables.len(), 2);
        assert!(outcome.bracket.is_some());
        assert!(outcome.champion.is_some());
        // 2 grupos de 4 a una rueda = 12 partidos + llave de 4 (3 series).
        assert!(outcome.matches_played >= 15);
    }

    #[test]
    fn errors_on_missing_or_tiny_competition() {
        let world = World::sample();
        assert!(play_competition(&world, CompetitionId(999), 1).is_err());
        let mut world = world;
        let tiny = world.alloc_competition_id();
        let mut comp = rb_data::Competition::empty(tiny);
        comp.teams = vec![TeamId(1)];
        world.add_competition(comp);
        assert!(play_competition(&world, tiny, 1).is_err());
    }

    #[test]
    fn snake_groups_cover_all_teams() {
        let teams: Vec<TeamId> = (1..=10).map(TeamId).collect();
        let groups = snake_groups(&teams, 3);
        assert_eq!(groups.len(), 3);
        let mut flat: Vec<TeamId> = groups.into_iter().flatten().collect();
        flat.sort();
        assert_eq!(flat, teams);
        assert_eq!(snake_groups(&teams, 1).len(), 1);
    }
}
