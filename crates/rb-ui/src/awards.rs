//! Premios individuales de temporada y récords de carrera.
//!
//! Los premios se derivan de la tabla final de la liga, que es la fuente de
//! verdad de puntos y goles. Como `quick_simulate` no devuelve goleadores
//! individuales, los goles de cada equipo se reparten entre su plantel con un
//! RNG sembrado por temporada y equipo: mismo mundo y misma temporada ⇒ mismos
//! ganadores, sin azar escondido.
//!
//! Además de los premios de la liga, [`legend_awards`] compara la actuación de
//! la leyenda con esos ganadores para decidir si se lleva MVP, goleador o
//! mejor joven. Esa comparación también es determinista.

use std::collections::BTreeMap;

use rb_comp::LeagueTable;
use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_data::{PlayerId, PositionLine, TeamId, World};

// ---------------------------------------------------------------------------
// Tipos
// ---------------------------------------------------------------------------

/// Ganador de un premio individual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AwardWinner {
    pub player: PlayerId,
    pub team: TeamId,
    /// Goles estimados en la temporada.
    pub goals: u32,
    /// Overall del jugador al momento del premio.
    pub overall: u8,
    /// Puntaje interno con el que se eligió (solo para desempates y tests).
    pub score: u32,
}

impl AwardWinner {
    pub fn label(&self, world: &World) -> String {
        let name = world
            .player(self.player)
            .map(|player| player.name.clone())
            .unwrap_or_else(|| format!("jugador {}", self.player.0));
        format!(
            "{name} · {} · {} goles",
            crate::text::team_short(world, self.team),
            self.goals
        )
    }

    fn to_json(self) -> Json {
        jobj(vec![
            ("player", jnum(self.player.0 as f64)),
            ("team", jnum(self.team.0 as f64)),
            ("goals", jnum(self.goals as f64)),
            ("overall", jnum(self.overall as f64)),
            ("score", jnum(self.score as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            player: PlayerId(ju32_of(j, "player")?),
            team: TeamId(ju32_of(j, "team")?),
            goals: ju32_of(j, "goals")?,
            overall: ju8_of(j, "overall")?,
            score: ju32_of(j, "score")?,
        })
    }
}

/// Premios individuales de una liga en una temporada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SeasonAwards {
    pub mvp: Option<AwardWinner>,
    pub top_scorer: Option<AwardWinner>,
    pub best_young: Option<AwardWinner>,
}

impl SeasonAwards {
    pub fn is_empty(&self) -> bool {
        self.mvp.is_none() && self.top_scorer.is_none() && self.best_young.is_none()
    }

    /// Nombres legibles de los ganadores, uno por premio.
    pub fn lines(&self, world: &World) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(winner) = self.mvp {
            lines.push(format!("MVP: {}", winner.label(world)));
        }
        if let Some(winner) = self.top_scorer {
            lines.push(format!("Goleador: {}", winner.label(world)));
        }
        if let Some(winner) = self.best_young {
            lines.push(format!("Mejor joven: {}", winner.label(world)));
        }
        lines
    }

    pub fn to_json(self) -> Json {
        jobj(vec![
            (
                "mvp",
                self.mvp.map(AwardWinner::to_json).unwrap_or(Json::Null),
            ),
            (
                "top_scorer",
                self.top_scorer
                    .map(AwardWinner::to_json)
                    .unwrap_or(Json::Null),
            ),
            (
                "best_young",
                self.best_young
                    .map(AwardWinner::to_json)
                    .unwrap_or(Json::Null),
            ),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            mvp: opt_winner(j, "mvp")?,
            top_scorer: opt_winner(j, "top_scorer")?,
            best_young: opt_winner(j, "best_young")?,
        })
    }
}

/// Comparación de la leyenda contra los premios de su liga.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LegendAwards {
    pub mvp: bool,
    pub top_scorer: bool,
    pub best_young: bool,
    /// Goles del goleador de la liga (para mostrar la vara).
    pub league_top_scorer_goals: u32,
    /// Overall del MVP de la liga.
    pub league_mvp_overall: u8,
}

impl LegendAwards {
    pub fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        if self.mvp {
            names.push("MVP de la temporada".to_string());
        }
        if self.top_scorer {
            names.push("Máximo goleador".to_string());
        }
        if self.best_young {
            names.push("Mejor joven".to_string());
        }
        names
    }

    pub fn summary(&self) -> String {
        let names = self.names();
        if names.is_empty() {
            format!(
                "sin premio · vara: {} goles del goleador y overall {} del MVP",
                self.league_top_scorer_goals, self.league_mvp_overall
            )
        } else {
            names.join(" · ")
        }
    }

    pub fn to_json(self) -> Json {
        jobj(vec![
            ("mvp", jbool(self.mvp)),
            ("top_scorer", jbool(self.top_scorer)),
            ("best_young", jbool(self.best_young)),
            (
                "league_top_scorer_goals",
                jnum(self.league_top_scorer_goals as f64),
            ),
            ("league_mvp_overall", jnum(self.league_mvp_overall as f64)),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            mvp: jbool_of(j, "mvp")?,
            top_scorer: jbool_of(j, "top_scorer")?,
            best_young: jbool_of(j, "best_young")?,
            league_top_scorer_goals: ju32_of(j, "league_top_scorer_goals")?,
            league_mvp_overall: ju8_of(j, "league_mvp_overall")?,
        })
    }
}

// ---------------------------------------------------------------------------
// Cálculo de premios
// ---------------------------------------------------------------------------

/// Semilla estable de una temporada (no depende de hashes ni del orden).
pub fn season_seed(season: i32) -> u64 {
    0xA5A5_2017_0000_0000 ^ (season as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// Goles estimados por jugador en la liga.
///
/// Reparte `entry.goals_for` de cada equipo entre su plantel ponderando por
/// posición (los delanteros convierten más) y overall. Es determinista.
pub fn league_scorers(world: &World, table: &LeagueTable, season: i32) -> BTreeMap<PlayerId, u32> {
    let mut goals: BTreeMap<PlayerId, u32> = BTreeMap::new();
    for entry in table.entries() {
        let team_goals = entry.goals_for;
        if team_goals == 0 {
            continue;
        }
        let Some(club) = world.team(entry.team) else {
            continue;
        };
        let squad: Vec<PlayerId> = club
            .squad
            .iter()
            .copied()
            .filter(|id| world.player(*id).is_some())
            .collect();
        if squad.is_empty() {
            continue;
        }
        let weights: Vec<f32> = squad
            .iter()
            .map(|id| {
                let player = world.player(*id).expect("filtrado arriba");
                let line = match player.position.line() {
                    PositionLine::Goalkeeper => 0.02,
                    PositionLine::Defense => 0.18,
                    PositionLine::Midfield => 0.55,
                    PositionLine::Attack => 1.0,
                };
                let quality = (player.overall() as f32 / 60.0).max(0.3);
                let age = if player.age <= 21 { 1.1 } else { 1.0 };
                line * quality * age
            })
            .collect();
        let total: f32 = weights.iter().sum();
        if total <= 0.0 {
            continue;
        }
        let mut rng = Rng::from_parts(
            season_seed(season).wrapping_add(entry.team.0 as u64),
            0x60A1_2017,
        );
        for _ in 0..team_goals {
            let mut roll = rng.next_f32() * total;
            let mut chosen = squad.len() - 1;
            for (index, weight) in weights.iter().enumerate() {
                roll -= weight;
                if roll <= 0.0 {
                    chosen = index;
                    break;
                }
            }
            *goals.entry(squad[chosen]).or_insert(0) += 1;
        }
    }
    goals
}

/// Premios de la temporada para una tabla de liga.
pub fn league_awards(world: &World, table: &LeagueTable, season: i32) -> SeasonAwards {
    let sorted = table.sorted();
    if sorted.is_empty() {
        return SeasonAwards::default();
    }
    let goals = league_scorers(world, table, season);
    let team_count = sorted.len();

    let mut mvp: Option<AwardWinner> = None;
    let mut top_scorer: Option<AwardWinner> = None;
    let mut best_young: Option<AwardWinner> = None;

    for (index, entry) in sorted.iter().enumerate() {
        let position = index + 1;
        let club_bonus = ((team_count + 1 - position) * 4) as u32;
        let Some(club) = world.team(entry.team) else {
            continue;
        };
        for id in &club.squad {
            let Some(player) = world.player(*id) else {
                continue;
            };
            let scored = goals.get(id).copied().unwrap_or(0);
            let overall = player.overall() as u32;

            let mvp_score = overall * 2 + scored * 3 + club_bonus;
            let candidate = AwardWinner {
                player: *id,
                team: entry.team,
                goals: scored,
                overall: player.overall(),
                score: mvp_score,
            };
            if beats(candidate, mvp) {
                mvp = Some(candidate);
            }

            let scorer_score = scored * 100 + overall;
            let scorer = AwardWinner {
                score: scorer_score,
                ..candidate
            };
            if scored > 0 && beats(scorer, top_scorer) {
                top_scorer = Some(scorer);
            }

            if player.age <= 21 {
                let young_score = overall * 2 + scored * 4 + club_bonus / 2;
                let young = AwardWinner {
                    score: young_score,
                    ..candidate
                };
                if beats(young, best_young) {
                    best_young = Some(young);
                }
            }
        }
    }

    SeasonAwards {
        mvp,
        top_scorer,
        best_young,
    }
}

/// Premios de la temporada de la leyenda comparados con la liga.
///
/// La vara son los ganadores de [`league_awards`]: la leyenda gana un premio si
/// su puntaje alcanza o supera al del ganador (en goles usa `>=`, así un empate
/// también cuenta).
#[allow(clippy::too_many_arguments)]
pub fn legend_awards(
    world: &World,
    table: &LeagueTable,
    season: i32,
    legend_goals: u32,
    legend_average_tenths: u32,
    legend_overall: u8,
    legend_age: u8,
    club_position: usize,
) -> LegendAwards {
    let league = league_awards(world, table, season);
    let team_count = table.entries().len().max(1);
    let position = if club_position == 0 {
        team_count
    } else {
        club_position.min(team_count)
    };
    let club_bonus = ((team_count + 1 - position) * 4) as u32;
    let average_bonus = legend_average_tenths.saturating_sub(60) / 2;
    let overall = legend_overall as u32;
    let mvp_score = overall * 2 + legend_goals * 3 + club_bonus + average_bonus;
    let young_score = overall * 2 + legend_goals * 4 + club_bonus / 2 + average_bonus;

    LegendAwards {
        mvp: league
            .mvp
            .map(|winner| mvp_score >= winner.score)
            .unwrap_or(mvp_score > 0),
        top_scorer: legend_goals > 0
            && league
                .top_scorer
                .map(|winner| legend_goals >= winner.goals)
                .unwrap_or(true),
        best_young: legend_age <= 21
            && league
                .best_young
                .map(|winner| young_score >= winner.score)
                .unwrap_or(young_score > 0),
        league_top_scorer_goals: league.top_scorer.map(|winner| winner.goals).unwrap_or(0),
        league_mvp_overall: league.mvp.map(|winner| winner.overall).unwrap_or(0),
    }
}

/// ¿`candidate` supera a `current`? Ordena por puntaje, goles y, al final,
/// id ascendente para que el desempate no dependa del orden de iteración.
fn beats(candidate: AwardWinner, current: Option<AwardWinner>) -> bool {
    match current {
        None => true,
        Some(best) => {
            (
                candidate.score,
                candidate.goals,
                std::cmp::Reverse(candidate.player.0),
            ) > (best.score, best.goals, std::cmp::Reverse(best.player.0))
        }
    }
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

fn jnum(value: f64) -> Json {
    Json::Num(value)
}

fn jbool(value: bool) -> Json {
    Json::Bool(value)
}

fn jobj(fields: Vec<(&str, Json)>) -> Json {
    Json::Obj(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

fn jfield<'a>(j: &'a Json, key: &str) -> Result<&'a Json, String> {
    j.get(key).ok_or_else(|| format!("falta el campo '{key}'"))
}

fn jnum_of(j: &Json, key: &str) -> Result<f64, String> {
    jfield(j, key)?
        .as_f64()
        .ok_or_else(|| format!("'{key}' no es número"))
}

fn ju8_of(j: &Json, key: &str) -> Result<u8, String> {
    Ok(jnum_of(j, key)? as u8)
}

fn ju32_of(j: &Json, key: &str) -> Result<u32, String> {
    Ok(jnum_of(j, key)? as u32)
}

fn jbool_of(j: &Json, key: &str) -> Result<bool, String> {
    jfield(j, key)?
        .as_bool()
        .ok_or_else(|| format!("'{key}' no es booleano"))
}

fn opt_winner(j: &Json, key: &str) -> Result<Option<AwardWinner>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(value) => AwardWinner::from_json(value).map(Some),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::CompetitionKind;

    fn sample_league() -> (World, LeagueTable) {
        let world = World::sample();
        let competition = world
            .competitions
            .values()
            .find(|competition| competition.kind == CompetitionKind::League)
            .unwrap();
        let teams = competition.teams.clone();
        let rules = competition.rules.clone();
        let mut table = LeagueTable::new(&teams, &rules);
        // Una rueda completa para que la tabla tenga goles repartidos.
        for (index, home) in teams.iter().enumerate() {
            for away in teams.iter().skip(index + 1) {
                table
                    .record(*home, *away, (index % 4) as u8 + 1, (index % 3) as u8)
                    .unwrap();
            }
        }
        (world, table)
    }

    #[test]
    fn awards_are_deterministic_and_reasonable() {
        let (world, table) = sample_league();
        let first = league_awards(&world, &table, 2017);
        let second = league_awards(&world, &table, 2017);
        assert_eq!(first, second);
        assert!(first.mvp.is_some());
        assert!(first.top_scorer.is_some());
        assert!(first.best_young.is_some());
        let top = first.top_scorer.unwrap();
        assert!(top.goals > 0);
        assert_eq!(top.score, top.goals * 100 + top.overall as u32);
        assert!(first
            .best_young
            .map(|winner| world.player(winner.player).unwrap().age <= 21)
            .unwrap());
        assert!(!first.lines(&world).is_empty());
    }

    #[test]
    fn scorers_do_not_exceed_team_goals() {
        let (world, table) = sample_league();
        let goals = league_scorers(&world, &table, 2017);
        for entry in table.entries() {
            let club = world.team(entry.team).unwrap();
            let scored: u32 = club
                .squad
                .iter()
                .map(|id| goals.get(id).copied().unwrap_or(0))
                .sum();
            assert_eq!(scored, entry.goals_for);
        }
    }

    #[test]
    fn empty_table_has_no_awards() {
        let world = World::sample();
        let table = LeagueTable::new(&[], &rb_data::CompetitionRules::default());
        assert_eq!(league_awards(&world, &table, 1), SeasonAwards::default());
    }

    #[test]
    fn legend_compares_against_league_winners() {
        let (world, table) = sample_league();
        let modest = legend_awards(&world, &table, 2017, 0, 60, 40, 18, 5);
        assert!(!modest.mvp);
        assert!(!modest.top_scorer);

        let huge = legend_awards(&world, &table, 2017, 99, 95, 95, 19, 1);
        assert!(huge.mvp);
        assert!(huge.top_scorer);
        assert!(huge.best_young);
        assert!(!huge.names().is_empty());

        let veteran = legend_awards(&world, &table, 2017, 5, 70, 80, 34, 3);
        assert!(!veteran.best_young);
    }

    #[test]
    fn awards_json_roundtrip() {
        let (world, table) = sample_league();
        let awards = league_awards(&world, &table, 2017);
        let text = awards.to_json().to_string_compact();
        let parsed = rb_core::json::parse(&text).unwrap();
        assert_eq!(SeasonAwards::from_json(&parsed).unwrap(), awards);

        let line = legend_awards(&world, &table, 2017, 20, 80, 85, 20, 2);
        let parsed = rb_core::json::parse(&line.to_json().to_string_compact()).unwrap();
        assert_eq!(LegendAwards::from_json(&parsed).unwrap(), line);
    }
}
