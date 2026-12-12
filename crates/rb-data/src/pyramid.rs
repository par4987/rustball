//! Construcción de la pirámide de competiciones sobre un `World` existente.
//!
//! Reglas del contrato:
//! - No crea equipos ni jugadores: usa los que ya están en el mundo.
//! - Ranking por fuerza de plantel (promedio de los 11 mejores `overall`).
//! - Deja Primera, Segunda, Copa Nacional, Supercopa, Copa de Segunda y
//!   Superliga Continental listas para jugar cuando hay equipos suficientes.
//! - Es determinista e idempotente sobre el mismo mundo: las competiciones se
//!   buscan por nombre y se actualizan en lugar de duplicarse.
//!
//! Decisiones tomadas (documentadas acá porque el editor puede cambiarlas):
//! - Primera se lleva hasta 18 equipos; Segunda recibe el resto. Con 18 equipos
//!   o menos no se crea Segunda y se avisa en el reporte.
//! - La Copa entra con todos los equipos, a partido único, con alargue y penales.
//! - La Supercopa arranca con placeholders (1.º y 2.º del ranking) hasta que
//!   `rb-comp` cargue los campeones reales de cada temporada.
//! - La Copa de Segunda entra con los equipos de Segunda (si hay al menos 4) y
//!   la Superliga Continental con los mejores clubes del mundo (si hay al menos
//!   `CONTINENTAL_TEAMS`), pensada como vitrina internacional del ranking.
//! - Las ligas son ida y vuelta; las copas y la supercopa, a partido único.
//! - La siembra es determinista (`random_draw = false`) para que dos ejecuciones
//!   sobre el mismo mundo den exactamente el mismo resultado.

use crate::model::{CompetitionFormat, CompetitionId, CompetitionKind, CompetitionRules, TeamId};
use crate::world::World;

/// Cantidad de equipos de Primera División.
pub const PRIMERA_TEAMS: usize = 18;

/// Nombres estables de las competiciones de la pirámide.
///
/// Son la clave de idempotencia: `build_pyramid` busca por nombre exacto.
pub const PRIMERA_NAME: &str = "Primera División";
pub const SEGUNDA_NAME: &str = "Segunda División";
pub const CUP_NAME: &str = "Copa Nacional";
pub const SUPERCUP_NAME: &str = "Supercopa";
pub const SEGUNDA_CUP_NAME: &str = "Copa de Segunda";
pub const CONTINENTAL_NAME: &str = "Superliga Continental";

/// Cantidad de jugadores que forman la "fuerza" de un equipo.
const STRENGTH_SIZE: usize = 11;

/// Mínimo de equipos de Segunda para armar su copa.
pub const SEGUNDA_CUP_MIN_TEAMS: usize = 4;

/// Mínimo de equipos en el mundo para armar la Superliga Continental.
pub const CONTINENTAL_TEAMS: usize = 16;

/// Equipos que juegan la Superliga Continental (los mejor rankeados).
pub const CONTINENTAL_SIZE: usize = 20;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PyramidReport {
    pub primera: Option<CompetitionId>,
    pub segunda: Option<CompetitionId>,
    pub cup: Option<CompetitionId>,
    pub supercup: Option<CompetitionId>,
    /// Copa de los equipos de Segunda.
    pub segunda_cup: Option<CompetitionId>,
    /// Superliga con los mejores clubes del mundo.
    pub continental: Option<CompetitionId>,
    /// Todos los equipos del mundo ordenados de más fuerte a más débil.
    pub strongest: Vec<TeamId>,
    /// Avisos y problemas no fatales: mundo vacío, planteles incompletos, etc.
    pub warnings: Vec<String>,
}

/// Fuerza de un equipo: promedio redondeado de los `overall` de sus 11 mejores
/// jugadores. Un equipo sin jugadores vale 0.
pub fn squad_strength(world: &World, team: TeamId) -> u8 {
    let Some(team) = world.team(team) else {
        return 0;
    };
    let mut overalls: Vec<u8> = team
        .squad
        .iter()
        .filter_map(|id| world.player(*id))
        .map(|player| player.overall())
        .collect();
    if overalls.is_empty() {
        return 0;
    }
    overalls.sort_unstable_by(|a, b| b.cmp(a));
    overalls.truncate(STRENGTH_SIZE);
    let total: u32 = overalls.iter().map(|value| *value as u32).sum();
    ((total as f32 / overalls.len() as f32).round() as u8).clamp(1, 99)
}

/// Ranking de equipos por fuerza de plantel (más fuerte primero).
///
/// Desempata por nombre y, si hiciera falta, por id, para que el resultado sea
/// determinista aunque el mundo venga de un `BTreeMap`.
pub fn rank_teams(world: &World) -> Vec<TeamId> {
    ranked_teams(world).into_iter().map(|(team, _)| team).collect()
}

fn ranked_teams(world: &World) -> Vec<(TeamId, u8)> {
    let mut rows: Vec<(TeamId, u8, &str)> = world
        .teams
        .values()
        .map(|team| {
            (
                team.id,
                squad_strength(world, team.id),
                team.name.as_str(),
            )
        })
        .collect();
    rows.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.2.cmp(b.2))
            .then_with(|| a.0.cmp(&b.0))
    });
    rows.into_iter().map(|(team, strength, _)| (team, strength)).collect()
}

/// Reglas de liga: 5 cambios, banco de 12 y puntos 3/1/0.
fn league_rules() -> CompetitionRules {
    CompetitionRules {
        points_win: 3,
        points_draw: 1,
        points_loss: 0,
        ..CompetitionRules::modern()
    }
}

/// Reglas de eliminación directa: alargue, penales y puntos 3/1/0.
///
/// La cantidad de cambios y el banco se pasan por parámetro porque cada
/// competición tiene los suyos.
fn knockout_rules(substitutions: u8, bench_size: u8) -> CompetitionRules {
    CompetitionRules {
        substitutions,
        bench_size,
        // A partido único no aplica la regla del gol visitante.
        away_goals: false,
        points_win: 3,
        points_draw: 1,
        points_loss: 0,
        ..CompetitionRules::cup()
    }
}

/// Formato de liga: una o dos ruedas, sin grupos ni llaves.
fn league_format(legs: u8) -> CompetitionFormat {
    CompetitionFormat {
        legs,
        group_count: 0,
        teams_per_group: 0,
        qualify_per_group: 0,
        knockout_teams: 0,
        third_place_match: false,
        neutral_final: false,
        random_draw: false,
    }
}

/// Formato de copa: eliminación directa a partido único y final neutral.
fn knockout_format(third_place_match: bool) -> CompetitionFormat {
    CompetitionFormat {
        legs: 1,
        group_count: 0,
        teams_per_group: 0,
        qualify_per_group: 0,
        knockout_teams: 0,
        third_place_match,
        neutral_final: true,
        random_draw: false,
    }
}

/// Arma la pirámide en `world` y devuelve un reporte de lo creado.
///
/// Es idempotente: llamarla dos veces sobre el mismo mundo deja el mundo igual
/// (mismos ids y mismo contenido) y devuelve el mismo reporte.
pub fn build_pyramid(world: &mut World) -> PyramidReport {
    let mut report = PyramidReport::default();
    let ranking = ranked_teams(world);
    report.strongest = ranking.iter().map(|(team, _)| *team).collect();

    if ranking.is_empty() {
        report
            .warnings
            .push("no hay equipos en el mundo: la pirámide quedó vacía".into());
        return report;
    }

    // Avisos de planteles incompletos: la fuerza se calcula con lo disponible.
    for (team_id, _) in &ranking {
        let Some(team) = world.team(*team_id) else {
            continue;
        };
        let players = team
            .squad
            .iter()
            .filter(|id| world.player(**id).is_some())
            .count();
        if players < STRENGTH_SIZE {
            report.warnings.push(format!(
                "{}: plantel de {} jugadores; la fuerza usa los disponibles",
                team.name, players
            ));
        }
    }

    // País de referencia: el del equipo más fuerte (todas las competencias son
    // nacionales y la pirámide no inventa países).
    let country = world
        .team(ranking[0].0)
        .map(|team| team.country.clone())
        .unwrap_or_else(|| "Sin país".into());

    let ordered: Vec<TeamId> = ranking.iter().map(|(team, _)| *team).collect();
    let primera_teams: Vec<TeamId> = ordered.iter().take(PRIMERA_TEAMS).copied().collect();
    let segunda_teams: Vec<TeamId> = ordered.iter().skip(PRIMERA_TEAMS).copied().collect();

    // --- Primera División ---
    let primera = world.upsert_competition(PRIMERA_NAME, |competition| {
        competition.short_name = "PRI".into();
        competition.kind = CompetitionKind::League;
        competition.country = country.clone();
        competition.teams = primera_teams.clone();
        competition.rules = league_rules();
        competition.format = league_format(2);
        competition.level = 1;
        competition.reputation = 90;
    });
    report.primera = Some(primera);

    // --- Segunda División ---
    if segunda_teams.is_empty() {
        report.warnings.push(format!(
            "hay {} equipos: todos entran en Primera y Segunda no se actualizó",
            ordered.len()
        ));
    } else {
        if segunda_teams.len() < 2 {
            report
                .warnings
                .push("Segunda División quedó con un solo equipo: hacen falta más equipos".into());
        }
        let segunda = world.upsert_competition(SEGUNDA_NAME, |competition| {
            competition.short_name = "SEG".into();
            competition.kind = CompetitionKind::League;
            competition.country = country.clone();
            competition.teams = segunda_teams.clone();
            competition.rules = league_rules();
            competition.format = league_format(2);
            competition.level = 2;
            competition.reputation = 70;
        });
        report.segunda = Some(segunda);
    }

    // --- Copa Nacional: todos los equipos, con alargue y penales ---
    let cup = world.upsert_competition(CUP_NAME, |competition| {
        competition.short_name = "CN".into();
        competition.kind = CompetitionKind::Cup;
        competition.country = country.clone();
        competition.teams = ordered.clone();
        competition.rules = knockout_rules(5, 12);
        competition.format = knockout_format(true);
        competition.level = 0;
        competition.reputation = 85;
    });
    report.cup = Some(cup);

    // --- Copa de Segunda: solo con suficientes equipos en la segunda división ---
    if let Some(segunda_id) = report.segunda {
        let segunda_cup_teams: Vec<TeamId> = world
            .competition(segunda_id)
            .map(|competition| competition.teams.clone())
            .unwrap_or_default();
        if segunda_cup_teams.len() >= SEGUNDA_CUP_MIN_TEAMS {
            let segunda_cup = world.upsert_competition(SEGUNDA_CUP_NAME, |competition| {
                competition.short_name = "CS".into();
                competition.kind = CompetitionKind::Cup;
                competition.country = country.clone();
                competition.teams = segunda_cup_teams.clone();
                competition.rules = knockout_rules(5, 12);
                competition.format = knockout_format(false);
                competition.level = 0;
                competition.reputation = 60;
            });
            report.segunda_cup = Some(segunda_cup);
        } else {
            report.warnings.push(format!(
                "Copa de Segunda: {} equipos en Segunda, hacen falta {}",
                segunda_cup_teams.len(),
                SEGUNDA_CUP_MIN_TEAMS
            ));
        }
    }

    // --- Supercopa: campeón de Primera vs. campeón de Copa (placeholders) ---
    if primera_teams.len() < 2 {
        report
            .warnings
            .push("hacen falta al menos dos equipos para armar la Supercopa".into());
    } else {
        // Placeholders editables: el 1.º y el 2.º del ranking. `rb-comp` los
        // reemplaza por los campeones reales cuando cierra la temporada.
        let supercup_teams = vec![primera_teams[0], primera_teams[1]];
        let supercup = world.upsert_competition(SUPERCUP_NAME, |competition| {
            competition.short_name = "SC".into();
            competition.kind = CompetitionKind::SuperCup;
            competition.country = country.clone();
            competition.teams = supercup_teams.clone();
            competition.rules = knockout_rules(3, 7);
            competition.format = knockout_format(false);
            competition.level = 0;
            competition.reputation = 80;
        });
        report.supercup = Some(supercup);
    }

    // --- Superliga Continental: los mejores clubes del mundo, si alcanzan ---
    if ordered.len() >= CONTINENTAL_TEAMS {
        let continental_teams: Vec<TeamId> =
            ordered.iter().take(CONTINENTAL_SIZE).copied().collect();
        let continental = world.upsert_competition(CONTINENTAL_NAME, |competition| {
            competition.short_name = "SCL".into();
            competition.kind = CompetitionKind::League;
            // No es de un país: es la vitrina internacional del ranking.
            competition.country = "Internacional".into();
            competition.teams = continental_teams.clone();
            competition.rules = league_rules();
            competition.format = league_format(2);
            competition.level = 0;
            competition.reputation = 95;
        });
        report.continental = Some(continental);
    } else {
        report.warnings.push(format!(
            "Superliga Continental: {} equipos, hacen falta {}",
            ordered.len(),
            CONTINENTAL_TEAMS
        ));
    }

    report
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::model::{Attributes, Foot, Player, PlayerId, Position};

    /// Jugador de prueba con todos los atributos iguales: su `overall` es
    /// exactamente `strength` en cualquier posición.
    fn test_player(team: TeamId, strength: u8, index: u8) -> Player {
        let attributes = Attributes {
            pace: strength,
            acceleration: strength,
            shooting: strength,
            finishing: strength,
            passing: strength,
            vision: strength,
            dribbling: strength,
            ball_control: strength,
            defending: strength,
            tackling: strength,
            physical: strength,
            stamina: strength,
            gk_reflexes: strength,
            gk_handling: strength,
        };
        Player {
            id: PlayerId(0),
            name: format!("Jugador {index}"),
            shirt_name: format!("J{index}"),
            number: index + 1,
            position: if index == 0 { Position::Gk } else { Position::Cb },
            secondary_positions: Vec::new(),
            age: 25,
            nationality: "Argentina".into(),
            foot: Foot::Right,
            height_cm: 180,
            weight_kg: 75,
            attributes,
            team: Some(team),
            condition: 100,
            form: 0,
        }
    }

    /// Mundo de prueba: un equipo por fuerza indicada, con 11 jugadores cada uno.
    fn test_world(strengths: &[u8]) -> World {
        let mut world = World::empty();
        for (index, strength) in strengths.iter().enumerate() {
            let team = world.create_team(format!("Equipo {index:02}"));
            for slot in 0..11u8 {
                world.add_player(test_player(team, *strength, slot));
            }
        }
        world
    }

    /// Fuerzas distintas y ascendentes para que el ranking no dependa de empates.
    fn ascending_strengths(count: usize) -> Vec<u8> {
        (0..count).map(|index| 50 + (index % 40) as u8).collect()
    }

    #[test]
    fn squad_strength_uses_best_eleven() {
        let mut world = test_world(&[70]);
        let team = *world.teams.keys().next().unwrap();
        assert_eq!(squad_strength(&world, team), 70);
        // Un suplente mejor entra en el promedio y desplaza al peor de los 11.
        world.add_player(test_player(team, 99, 11));
        assert_eq!(squad_strength(&world, team), 73); // (99 + 10 * 70) / 11
    }

    #[test]
    fn divisions_are_disjoint_and_cover_all_teams() {
        let mut world = test_world(&ascending_strengths(36));
        let report = build_pyramid(&mut world);
        let primera = world.competition(report.primera.unwrap()).unwrap();
        let segunda = world.competition(report.segunda.unwrap()).unwrap();

        assert_eq!(primera.teams.len(), 18);
        assert_eq!(segunda.teams.len(), 18);
        assert!(primera.teams.iter().all(|team| !segunda.teams.contains(team)));

        let mut all: Vec<TeamId> = primera
            .teams
            .iter()
            .chain(segunda.teams.iter())
            .copied()
            .collect();
        all.sort();
        all.dedup();
        let world_teams: Vec<TeamId> = world.teams.keys().copied().collect();
        assert_eq!(all, world_teams);
    }

    #[test]
    fn strongest_teams_play_in_primera() {
        let mut world = test_world(&ascending_strengths(20));
        let strongest_team = *world.teams.keys().last().unwrap();
        let report = build_pyramid(&mut world);

        assert_eq!(report.strongest.first(), Some(&strongest_team));
        assert_eq!(report.strongest.len(), 20);
        let unique: BTreeSet<TeamId> = report.strongest.iter().copied().collect();
        assert_eq!(unique.len(), 20);

        let primera = world.competition(report.primera.unwrap()).unwrap();
        let segunda = world.competition(report.segunda.unwrap()).unwrap();
        let weakest_primera = primera
            .teams
            .iter()
            .map(|team| squad_strength(&world, *team))
            .min()
            .unwrap();
        let strongest_segunda = segunda
            .teams
            .iter()
            .map(|team| squad_strength(&world, *team))
            .max()
            .unwrap();
        assert!(weakest_primera >= strongest_segunda);
    }

    #[test]
    fn cup_has_every_team() {
        let mut world = test_world(&ascending_strengths(20));
        let report = build_pyramid(&mut world);
        let cup = world.competition(report.cup.unwrap()).unwrap();

        assert_eq!(cup.kind, CompetitionKind::Cup);
        let cup_teams: BTreeSet<TeamId> = cup.teams.iter().copied().collect();
        let world_teams: BTreeSet<TeamId> = world.teams.keys().copied().collect();
        assert_eq!(cup_teams, world_teams);
    }

    #[test]
    fn each_competition_has_its_own_rules() {
        let mut world = test_world(&ascending_strengths(20));
        let report = build_pyramid(&mut world);
        let primera = world.competition(report.primera.unwrap()).unwrap();
        let segunda = world.competition(report.segunda.unwrap()).unwrap();
        let cup = world.competition(report.cup.unwrap()).unwrap();
        let supercup = world.competition(report.supercup.unwrap()).unwrap();

        // Cambios y banco por competición.
        assert_eq!(
            (primera.rules.substitutions, primera.rules.bench_size),
            (5, 12)
        );
        assert_eq!(
            (segunda.rules.substitutions, segunda.rules.bench_size),
            (5, 12)
        );
        assert_eq!((cup.rules.substitutions, cup.rules.bench_size), (5, 12));
        assert_eq!(
            (supercup.rules.substitutions, supercup.rules.bench_size),
            (3, 7)
        );
        assert_ne!(
            primera.rules.substitutions,
            supercup.rules.substitutions
        );

        // La liga no tiene alargue ni penales; la copa y la supercopa sí.
        assert!(!primera.rules.extra_time && !primera.rules.penalties);
        assert!(cup.rules.extra_time && cup.rules.penalties);
        assert!(supercup.rules.extra_time && supercup.rules.penalties);

        // Puntos 3/1/0 en todas.
        for competition in [primera, segunda, cup, supercup] {
            assert_eq!(
                (
                    competition.rules.points_win,
                    competition.rules.points_draw,
                    competition.rules.points_loss,
                ),
                (3, 1, 0)
            );
        }

        // Ligas ida y vuelta; copa y supercopa a partido único.
        assert_eq!(primera.format.legs, 2);
        assert_eq!(segunda.format.legs, 2);
        assert_eq!(cup.format.legs, 1);
        assert_eq!(supercup.format.legs, 1);
    }

    #[test]
    fn build_is_idempotent() {
        let mut world = test_world(&ascending_strengths(36));
        let first = build_pyramid(&mut world);
        let competitions = world.competitions.clone();
        let json = world.to_json().to_string_pretty();

        let second = build_pyramid(&mut world);

        assert_eq!(world.competitions, competitions);
        assert_eq!(world.to_json().to_string_pretty(), json);
        assert_eq!(first, second);
        assert_eq!(world.competitions.len(), 6);
    }

    #[test]
    fn second_division_has_its_own_cup() {
        let mut world = test_world(&ascending_strengths(36));
        let report = build_pyramid(&mut world);
        let segunda = world.competition(report.segunda.unwrap()).unwrap();
        let segunda_cup = world.competition(report.segunda_cup.unwrap()).unwrap();

        assert_eq!(segunda_cup.name, SEGUNDA_CUP_NAME);
        assert_eq!(segunda_cup.kind, CompetitionKind::Cup);
        assert_eq!(segunda_cup.teams, segunda.teams);
        assert_eq!(
            (
                segunda_cup.rules.substitutions,
                segunda_cup.rules.bench_size
            ),
            (5, 12)
        );
        assert!(segunda_cup.rules.extra_time && segunda_cup.rules.penalties);
        assert_eq!(segunda_cup.format.legs, 1);
        assert_eq!(segunda_cup.country, segunda.country);
    }

    #[test]
    fn continental_superleague_takes_the_best_teams() {
        let mut world = test_world(&ascending_strengths(36));
        let report = build_pyramid(&mut world);
        let continental = world.competition(report.continental.unwrap()).unwrap();

        assert_eq!(continental.name, CONTINENTAL_NAME);
        assert_eq!(continental.kind, CompetitionKind::League);
        assert_eq!(continental.country, "Internacional");
        assert_eq!(continental.teams.len(), CONTINENTAL_SIZE);
        // Usa el ranking del reporte, en orden.
        assert_eq!(
            continental.teams,
            report.strongest[..CONTINENTAL_SIZE].to_vec()
        );
        assert_eq!(continental.format.legs, 2);
        assert_eq!(continental.level, 0);
    }

    #[test]
    fn small_world_has_no_continental_superleague() {
        let mut world = test_world(&ascending_strengths(12));
        let report = build_pyramid(&mut world);
        assert!(report.continental.is_none());
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("Superliga Continental")));
    }

    #[test]
    fn build_is_deterministic() {
        let strengths = ascending_strengths(24);
        let mut a = test_world(&strengths);
        let mut b = test_world(&strengths);

        let report_a = build_pyramid(&mut a);
        let report_b = build_pyramid(&mut b);

        assert_eq!(report_a, report_b);
        assert_eq!(a.competitions, b.competitions);
        assert_eq!(
            a.to_json().to_string_pretty(),
            b.to_json().to_string_pretty()
        );
    }

    #[test]
    fn empty_world_only_reports_a_warning() {
        let mut world = World::empty();
        let report = build_pyramid(&mut world);

        assert!(world.competitions.is_empty());
        assert!(report.strongest.is_empty());
        assert!(!report.warnings.is_empty());
        assert!(report.primera.is_none());
        assert!(report.segunda.is_none());
        assert!(report.cup.is_none());
        assert!(report.supercup.is_none());
        assert!(report.segunda_cup.is_none());
        assert!(report.continental.is_none());
    }

    #[test]
    fn sample_world_gets_a_full_pyramid() {
        // El mundo de ejemplo ya trae varias divisiones y selecciones: la
        // pirámide generada cubre a todos los equipos.
        let mut world = World::sample();
        let report = build_pyramid(&mut world);
        let primera = world.competition(report.primera.unwrap()).unwrap();
        let segunda = world.competition(report.segunda.unwrap()).unwrap();

        assert_eq!(report.strongest.len(), world.teams.len());
        assert_eq!(primera.teams.len(), PRIMERA_TEAMS);
        assert_eq!(primera.teams.len() + segunda.teams.len(), world.teams.len());
        assert!(report.segunda_cup.is_some());
        assert!(report.continental.is_some());
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(world.validate().is_empty(), "{:?}", world.validate());
    }
}
