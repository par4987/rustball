//! Plantillas de competiciones personalizadas listas para jugar.
//!
//! `PresetSpec` es el equivalente en `rb-data` de `CustomCompetitionSpec`
//! (`rb-comp`): `rb-data` no puede depender de `rb-comp` según la arquitectura,
//! pero la forma es la misma (equipos, grupos, clasificados, ida/vuelta y
//! reglas) para que la UI lo traduzca sin pérdida.
//!
//! Decisiones de diseño:
//! - Los equipos se eligen de pools inferidos del mundo: la confederación de un
//!   club sale de la competición en la que juega (dato estructural) y, si no
//!   juega en ninguna, de `Team::country`. Las selecciones nacionales nunca
//!   entran en un preset de clubes.
//! - El ranking del pool es por fuerza de plantel, luego reputación, luego
//!   nombre e id: siempre el mismo resultado para el mismo mundo.
//! - Aplicar un preset es idempotente: se busca la competición por nombre y se
//!   actualiza conservando su id.
//! - Si el mundo no tiene equipos suficientes para un preset, se saltea con un
//!   mensaje claro en vez de armar una competición injugable.

use crate::international::{confederation_of_label, country_of_name, Confederation};
use crate::model::{
    Competition, CompetitionFormat, CompetitionId, CompetitionKind, CompetitionRules, TeamId,
};
use crate::pyramid::squad_strength;
use crate::world::World;

/// Clave estable de cada preset (se usa en saves y en la UI).
pub const COPA_SUDAMERICANA_KEY: &str = "copa-sudamericana";
pub const COPA_LIBERTADORES_KEY: &str = "copa-libertadores";
pub const CHAMPIONS_KEY: &str = "champions";
pub const MUNDIALITO_KEY: &str = "mundialito-de-clubes";

/// Metadata de un preset, para listarlo en la UI sin construirlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresetInfo {
    pub key: &'static str,
    pub name: &'static str,
    pub short_name: &'static str,
    pub country: &'static str,
    pub description: &'static str,
    pub min_teams: usize,
    pub max_teams: usize,
}

/// Catálogo de presets en orden fijo (determinista).
pub const PRESETS: &[PresetInfo] = &[
    PresetInfo {
        key: COPA_SUDAMERICANA_KEY,
        name: "Copa Sudamericana",
        short_name: "SUD",
        country: "Sudamérica",
        description:
            "32 equipos sudamericanos, eliminación directa ida y vuelta con gol de visitante",
        min_teams: 8,
        max_teams: 32,
    },
    PresetInfo {
        key: COPA_LIBERTADORES_KEY,
        name: "Copa Libertadores",
        short_name: "LIB",
        country: "Sudamérica",
        description: "32 equipos sudamericanos, fase de grupos y eliminación ida y vuelta",
        min_teams: 8,
        max_teams: 32,
    },
    PresetInfo {
        key: CHAMPIONS_KEY,
        name: "Champions League",
        short_name: "CHA",
        country: "Europa",
        description:
            "32 equipos europeos, grupos de 4 con 2 clasificados y eliminación ida y vuelta",
        min_teams: 8,
        max_teams: 32,
    },
    PresetInfo {
        key: MUNDIALITO_KEY,
        name: "Mundialito de Clubs",
        short_name: "MUN",
        country: "Internacional",
        description: "8 clubes, eliminación directa a partido único con alargue y penales",
        min_teams: 4,
        max_teams: 8,
    },
];

/// Busca la metadata de un preset por clave.
pub fn preset_info(key: &str) -> Option<&'static PresetInfo> {
    PRESETS.iter().find(|info| info.key == key)
}

/// Especificación de una competición lista para jugar, equivalente a
/// `CustomCompetitionSpec` de `rb-comp`.
#[derive(Debug, Clone, PartialEq)]
pub struct PresetSpec {
    pub name: String,
    pub short_name: String,
    pub country: String,
    pub description: String,
    pub teams: Vec<TeamId>,
    pub group_count: u8,
    pub qualify_per_group: u8,
    pub legs: u8,
    pub third_place_match: bool,
    pub neutral_final: bool,
    pub rules: CompetitionRules,
    pub reputation: u8,
}

impl PresetSpec {
    /// Problemas detectados (vacío = la competición es jugable).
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
            if qualified > 0 && !qualified.is_power_of_two() {
                problems.push(format!(
                    "clasifican {qualified} equipos: la llave eliminatoria necesita una potencia de 2"
                ));
            }
        }
        problems.extend(self.rules.validate());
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
            let col = if row.is_multiple_of(2) {
                i % groups
            } else {
                groups - 1 - (i % groups)
            };
            out[col].push(*team);
        }
        out
    }

    /// Convierte la especificación en una `Competition` completa.
    pub fn to_competition(&self, id: CompetitionId) -> Competition {
        Competition {
            id,
            name: self.name.clone(),
            short_name: self.short_name.clone(),
            kind: if self.group_count > 0 {
                CompetitionKind::GroupsAndKnockout
            } else {
                CompetitionKind::Cup
            },
            country: self.country.clone(),
            teams: self.teams.clone(),
            rules: self.rules.clone(),
            format: CompetitionFormat {
                legs: self.legs,
                group_count: self.group_count,
                teams_per_group: if self.group_count > 0 {
                    (self.teams.len() / self.group_count as usize) as u8
                } else {
                    0
                },
                qualify_per_group: self.qualify_per_group,
                knockout_teams: self.group_count * self.qualify_per_group,
                third_place_match: self.third_place_match,
                neutral_final: self.neutral_final,
                random_draw: false,
            },
            level: 0,
            reputation: self.reputation,
        }
    }
}

/// Resultado de aplicar todos los presets a un mundo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresetReport {
    /// Presets aplicados en orden del catálogo: (clave, id de competición).
    pub applied: Vec<(String, CompetitionId)>,
    /// Presets salteados: (clave, motivo).
    pub skipped: Vec<(String, String)>,
    pub warnings: Vec<String>,
}

/// Un club es usable en presets si no es una selección y tiene jugadores.
fn is_usable_club(world: &World, team: TeamId) -> bool {
    let Some(club) = world.team(team) else {
        return false;
    };
    if country_of_name(&club.name).is_some() {
        return false;
    }
    club.squad.iter().any(|id| world.player(*id).is_some())
}

/// Confederación inferida de un club.
///
/// Prioriza la competición en la que juega (prefiriendo ligas antes que copas y,
/// entre iguales, la de menor id) porque es un dato estructural. Si no juega en
/// ninguna competición reconocible, usa el país cargado en el equipo.
pub fn infer_team_confederation(world: &World, team: TeamId) -> Option<Confederation> {
    let club = world.team(team)?;
    let mut hints: Vec<(bool, u32, Confederation)> = Vec::new();
    for competition in world.competitions.values() {
        if !competition.teams.contains(&team) {
            continue;
        }
        let Some(confederation) = confederation_of_label(&competition.country) else {
            continue;
        };
        hints.push((
            competition.kind == CompetitionKind::League,
            competition.id.0,
            confederation,
        ));
    }
    hints.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    if let Some((_, _, confederation)) = hints.first() {
        return Some(*confederation);
    }
    confederation_of_label(&club.country)
}

/// Clubes ordenados de más fuerte a más débil, filtrando por confederación.
///
/// Desempata por reputación, nombre e id para que sea determinista.
pub fn ranked_clubs(world: &World, confederation: Option<Confederation>) -> Vec<TeamId> {
    let mut rows: Vec<(TeamId, u8, u8, &str)> = world
        .teams
        .values()
        .filter(|club| is_usable_club(world, club.id))
        .filter(|club| match confederation {
            None => true,
            Some(wanted) => infer_team_confederation(world, club.id) == Some(wanted),
        })
        .map(|club| {
            (
                club.id,
                squad_strength(world, club.id),
                club.reputation,
                club.name.as_str(),
            )
        })
        .collect();
    rows.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.3.cmp(b.3))
            .then_with(|| a.0.cmp(&b.0))
    });
    rows.into_iter().map(|(team, _, _, _)| team).collect()
}

/// Toma hasta `max` clubes del pool y exige al menos `min`.
fn take_pool(
    world: &World,
    confederation: Option<Confederation>,
    min: usize,
    max: usize,
) -> Result<Vec<TeamId>, String> {
    let ranked = ranked_clubs(world, confederation);
    if ranked.len() < min {
        let region = confederation
            .map(|confederation| confederation.code().to_string())
            .unwrap_or_else(|| "el mundo".to_string());
        return Err(format!(
            "se necesitan al menos {min} clubes en {region} y hay {}",
            ranked.len()
        ));
    }
    Ok(ranked.into_iter().take(max).collect())
}

/// Reglas de copa continental de clubes: alargue, penales y gol de visitante.
fn continental_cup_rules() -> CompetitionRules {
    CompetitionRules {
        substitutions: 5,
        bench_size: 12,
        substitution_windows: 3,
        extra_time_sub_windows: 1,
        away_goals: true,
        ..CompetitionRules::cup()
    }
}

/// Reglas de eliminatoria a partido único (cancha neutral).
fn single_match_rules() -> CompetitionRules {
    CompetitionRules {
        substitutions: 5,
        bench_size: 12,
        substitution_windows: 3,
        extra_time_sub_windows: 1,
        away_goals: false,
        ..CompetitionRules::cup()
    }
}

/// Cantidad de grupos para un torneo de `teams` equipos: grupos de 4, entre 2 y 8.
fn groups_for(teams: usize) -> u8 {
    (teams / 4).clamp(2, 8) as u8
}

/// Construye la especificación de un preset sobre un mundo concreto.
///
/// Devuelve `Err` si no hay equipos suficientes o la clave no existe.
pub fn build_preset(world: &World, key: &str) -> Result<PresetSpec, String> {
    let info = preset_info(key).ok_or_else(|| format!("preset desconocido: '{key}'"))?;
    match key {
        COPA_SUDAMERICANA_KEY => {
            let teams = take_pool(
                world,
                Some(Confederation::Conmebol),
                info.min_teams,
                info.max_teams,
            )?;
            Ok(PresetSpec {
                name: info.name.into(),
                short_name: info.short_name.into(),
                country: info.country.into(),
                description: info.description.into(),
                teams,
                group_count: 0,
                qualify_per_group: 0,
                legs: 2,
                third_place_match: false,
                neutral_final: true,
                rules: continental_cup_rules(),
                reputation: 85,
            })
        }
        COPA_LIBERTADORES_KEY => {
            let teams = take_pool(
                world,
                Some(Confederation::Conmebol),
                info.min_teams,
                info.max_teams,
            )?;
            let group_count = groups_for(teams.len());
            Ok(PresetSpec {
                name: info.name.into(),
                short_name: info.short_name.into(),
                country: info.country.into(),
                description: info.description.into(),
                teams,
                group_count,
                qualify_per_group: 2,
                legs: 2,
                third_place_match: false,
                neutral_final: true,
                rules: continental_cup_rules(),
                reputation: 90,
            })
        }
        CHAMPIONS_KEY => {
            let teams = take_pool(
                world,
                Some(Confederation::Uefa),
                info.min_teams,
                info.max_teams,
            )?;
            let group_count = groups_for(teams.len());
            Ok(PresetSpec {
                name: info.name.into(),
                short_name: info.short_name.into(),
                country: info.country.into(),
                description: info.description.into(),
                teams,
                group_count,
                qualify_per_group: 2,
                legs: 2,
                third_place_match: false,
                neutral_final: true,
                rules: continental_cup_rules(),
                reputation: 95,
            })
        }
        MUNDIALITO_KEY => {
            let teams = take_pool(world, None, info.min_teams, info.max_teams)?;
            Ok(PresetSpec {
                name: info.name.into(),
                short_name: info.short_name.into(),
                country: info.country.into(),
                description: info.description.into(),
                teams,
                group_count: 0,
                qualify_per_group: 0,
                legs: 1,
                third_place_match: true,
                neutral_final: true,
                rules: single_match_rules(),
                reputation: 80,
            })
        }
        other => Err(format!("preset desconocido: '{other}'")),
    }
}

/// Aplica un preset al mundo (crea o actualiza la competición por nombre).
pub fn apply_preset(world: &mut World, key: &str) -> Result<CompetitionId, String> {
    let spec = build_preset(world, key)?;
    let problems = spec.validate();
    if !problems.is_empty() {
        return Err(format!("preset inválido: {}", problems.join("; ")));
    }
    let name = spec.name.clone();
    Ok(world.upsert_competition(&name, |competition| {
        *competition = spec.to_competition(competition.id);
    }))
}

/// Aplica todos los presets del catálogo en orden fijo.
pub fn apply_all_presets(world: &mut World) -> PresetReport {
    let mut report = PresetReport::default();
    for info in PRESETS {
        match apply_preset(world, info.key) {
            Ok(id) => report.applied.push((info.key.to_string(), id)),
            Err(error) => report.skipped.push((info.key.to_string(), error)),
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::import::generate_player;
    use crate::model::Position;

    /// Crea un club con un jugador (suficiente para entrar en un pool).
    fn add_club(world: &mut World, name: &str) -> TeamId {
        let team = world.create_team(name);
        let player = generate_player(team, Position::Cf, 1, name);
        world.add_player(player);
        team
    }

    /// Crea una liga con `count` clubes y la agrega al mundo.
    fn add_league(
        world: &mut World,
        name: &str,
        country: &str,
        count: usize,
        prefix: &str,
    ) -> Vec<TeamId> {
        let teams: Vec<TeamId> = (0..count)
            .map(|index| add_club(world, &format!("{prefix} {index:02}")))
            .collect();
        let id = world.alloc_competition_id();
        let mut competition = Competition::empty(id);
        competition.name = name.into();
        competition.country = country.into();
        competition.kind = CompetitionKind::League;
        competition.teams = teams.clone();
        world.add_competition(competition);
        teams
    }

    /// Mundo con ligas sudamericanas y europeas (100 clubes en total).
    fn club_world() -> World {
        let mut world = World::empty();
        add_league(&mut world, "Liga Argentina", "Argentina", 20, "ARG");
        add_league(&mut world, "Brasileirão", "Brasil", 20, "BRA");
        add_league(&mut world, "La Liga", "España", 20, "ESP");
        add_league(&mut world, "Premier League", "Inglaterra", 20, "ENG");
        add_league(&mut world, "Serie A", "Italia", 20, "ITA");
        world
    }

    #[test]
    fn preset_catalog_is_stable_and_unique() {
        let keys: BTreeSet<&str> = PRESETS.iter().map(|info| info.key).collect();
        assert_eq!(keys.len(), PRESETS.len());
        for info in PRESETS {
            assert!(!info.name.is_empty());
            assert!(info.min_teams >= 2);
            assert!(info.max_teams >= info.min_teams);
            assert_eq!(
                preset_info(info.key).map(|found| found.name),
                Some(info.name)
            );
        }
        assert_eq!(preset_info("no-existe"), None);
    }

    #[test]
    fn sudamericana_is_two_legged_cup_with_away_goals() {
        let world = club_world();
        let spec = build_preset(&world, COPA_SUDAMERICANA_KEY).unwrap();
        assert_eq!(spec.teams.len(), 32);
        assert_eq!(spec.group_count, 0);
        assert_eq!(spec.legs, 2);
        assert!(spec.rules.away_goals);
        assert!(spec.rules.extra_time && spec.rules.penalties);
        assert!(spec.validate().is_empty(), "{:?}", spec.validate());

        let competition = spec.to_competition(CompetitionId(1));
        assert_eq!(competition.kind, CompetitionKind::Cup);
        assert_eq!(competition.name, "Copa Sudamericana");
    }

    #[test]
    fn champions_has_groups_and_knockout() {
        let world = club_world();
        let spec = build_preset(&world, CHAMPIONS_KEY).unwrap();
        assert_eq!(spec.teams.len(), 32);
        assert_eq!(spec.group_count, 8);
        assert_eq!(spec.qualify_per_group, 2);
        assert_eq!(spec.legs, 2);
        assert!(spec.validate().is_empty(), "{:?}", spec.validate());

        let competition = spec.to_competition(CompetitionId(2));
        assert_eq!(competition.kind, CompetitionKind::GroupsAndKnockout);
        assert!(competition.has_groups());
        assert_eq!(competition.format.group_count, 8);
        assert_eq!(competition.format.knockout_teams, 16);

        let groups = spec.build_groups();
        assert_eq!(groups.len(), 8);
        let flat: Vec<TeamId> = groups.into_iter().flatten().collect();
        assert_eq!(flat.len(), 32);
        let unique: BTreeSet<TeamId> = flat.iter().copied().collect();
        assert_eq!(unique.len(), 32);
    }

    #[test]
    fn mundialito_is_single_match_knockout() {
        let world = club_world();
        let spec = build_preset(&world, MUNDIALITO_KEY).unwrap();
        assert_eq!(spec.teams.len(), 8);
        assert_eq!(spec.group_count, 0);
        assert_eq!(spec.legs, 1);
        assert!(!spec.rules.away_goals);
        assert!(spec.rules.penalties);
        let competition = spec.to_competition(CompetitionId(3));
        assert_eq!(competition.kind, CompetitionKind::Cup);
        assert!(competition.format.third_place_match);
    }

    #[test]
    fn regional_presets_only_use_their_confederation() {
        let world = club_world();
        let conmebol: BTreeSet<TeamId> = ranked_clubs(&world, Some(Confederation::Conmebol))
            .into_iter()
            .collect();
        let uefa: BTreeSet<TeamId> = ranked_clubs(&world, Some(Confederation::Uefa))
            .into_iter()
            .collect();
        assert_eq!(conmebol.len(), 40);
        assert_eq!(uefa.len(), 60);

        let sudamericana = build_preset(&world, COPA_SUDAMERICANA_KEY).unwrap();
        assert!(sudamericana
            .teams
            .iter()
            .all(|team| conmebol.contains(team)));

        let champions = build_preset(&world, CHAMPIONS_KEY).unwrap();
        assert!(champions.teams.iter().all(|team| uefa.contains(team)));
    }

    #[test]
    fn infer_team_confederation_prefers_leagues_over_cups() {
        let mut world = World::empty();
        let team = add_club(&mut world, "Club Raro");
        // Copa asiática con id menor...
        let cup_id = world.alloc_competition_id();
        let mut cup = Competition::empty(cup_id);
        cup.name = "Copa de Asia".into();
        cup.country = "Asia".into();
        cup.kind = CompetitionKind::Cup;
        cup.teams = vec![team];
        world.add_competition(cup);
        // ...y una liga argentina con id mayor: gana la liga.
        let league_id = world.alloc_competition_id();
        let mut league = Competition::empty(league_id);
        league.name = "Liga Argentina".into();
        league.country = "Argentina".into();
        league.kind = CompetitionKind::League;
        league.teams = vec![team];
        world.add_competition(league);
        assert_eq!(
            infer_team_confederation(&world, team),
            Some(Confederation::Conmebol)
        );

        // Sin competiciones manda el país del equipo.
        let lonely = add_club(&mut world, "Club Solo");
        world.team_mut(lonely).unwrap().country = "España".into();
        assert_eq!(
            infer_team_confederation(&world, lonely),
            Some(Confederation::Uefa)
        );

        // Regiones genéricas también se entienden.
        world.team_mut(lonely).unwrap().country = "Asia".into();
        assert_eq!(
            infer_team_confederation(&world, lonely),
            Some(Confederation::Afc)
        );

        // Un país desconocido no inventa confederación.
        world.team_mut(lonely).unwrap().country = "Sin país".into();
        assert_eq!(infer_team_confederation(&world, lonely), None);
    }

    #[test]
    fn national_teams_never_enter_club_pools() {
        let mut world = club_world();
        world.create_team("ARGENTINA");
        world.create_team("SPAIN");
        let ranked = ranked_clubs(&world, None);
        assert_eq!(ranked.len(), 100);
        assert!(ranked.iter().all(|team| !matches!(
            world.team(*team).unwrap().name.as_str(),
            "ARGENTINA" | "SPAIN"
        )));
    }

    #[test]
    fn presets_are_idempotent_and_deterministic() {
        let mut a = club_world();
        let mut b = club_world();

        let first = apply_all_presets(&mut a);
        assert_eq!(first.skipped, Vec::new(), "{:?}", first.skipped);
        assert_eq!(first.applied.len(), PRESETS.len());
        let competitions = a.competitions.clone();
        let json = a.to_json().to_string_pretty();

        let second = apply_all_presets(&mut a);
        assert_eq!(first, second);
        assert_eq!(a.competitions, competitions);
        assert_eq!(a.to_json().to_string_pretty(), json);

        let other = apply_all_presets(&mut b);
        assert_eq!(first, other);
        assert_eq!(a.competitions, b.competitions);
    }

    #[test]
    fn preset_without_clubs_is_skipped() {
        let mut world = World::empty();
        let report = apply_all_presets(&mut world);
        assert!(report.applied.is_empty());
        assert_eq!(report.skipped.len(), PRESETS.len());
        assert!(world.competitions.is_empty());
        assert!(report
            .skipped
            .iter()
            .all(|(_, reason)| reason.contains("se necesitan al menos")));
    }

    #[test]
    fn spec_validate_catches_problems() {
        let mut spec = build_preset(&club_world(), CHAMPIONS_KEY).unwrap();
        spec.teams.push(spec.teams[0]);
        assert!(spec
            .validate()
            .iter()
            .any(|problem| problem.contains("repetidos")));
        spec.teams.clear();
        spec.teams = vec![TeamId(1), TeamId(2)];
        assert!(spec
            .validate()
            .iter()
            .any(|problem| problem.contains("grupos")));
        spec.group_count = 0;
        spec.rules.substitutions = 13;
        assert!(spec
            .validate()
            .iter()
            .any(|problem| problem.contains("sustituciones")));
    }
}
