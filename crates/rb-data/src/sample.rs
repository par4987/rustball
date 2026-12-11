//! Genera un mundo de ejemplo determinista para poder jugar y testear sin
//! depender de datos externos. Todo es editable después desde el editor.

use rb_core::rng::Rng;

use crate::model::*;
use crate::world::World;

struct ClubSeed {
    name: &'static str,
    short: &'static str,
    city: &'static str,
    country: &'static str,
    strength: u8,
    primary: &'static str,
    secondary: &'static str,
    stadium: &'static str,
}

const CLUBS: &[ClubSeed] = &[
    ClubSeed { name: "Atlético del Sur", short: "SUR", city: "Buenos Aires", country: "Argentina", strength: 78, primary: "#E30613", secondary: "#FFFFFF", stadium: "El Fortín del Sur" },
    ClubSeed { name: "Deportivo Ribera", short: "RIB", city: "Rosario", country: "Argentina", strength: 76, primary: "#0055A4", secondary: "#FFD700", stadium: "La Ribera" },
    ClubSeed { name: "Racing de la Ría", short: "RIA", city: "Avellaneda", country: "Argentina", strength: 75, primary: "#001F5C", secondary: "#FFFFFF", stadium: "Estadio de la Ría" },
    ClubSeed { name: "Club Andino", short: "AND", city: "Mendoza", country: "Argentina", strength: 72, primary: "#0B6E4F", secondary: "#FFFFFF", stadium: "Valle Nevado" },
    ClubSeed { name: "Ferrocarril Central", short: "FCC", city: "Córdoba", country: "Argentina", strength: 70, primary: "#1E1E1E", secondary: "#F2C300", stadium: "El Taller" },
    ClubSeed { name: "Sportivo Litoral", short: "LIT", city: "Santa Fe", country: "Argentina", strength: 69, primary: "#7A1FA2", secondary: "#FFFFFF", stadium: "Parque del Litoral" },
    ClubSeed { name: "Atlético Pampa", short: "PAM", city: "La Pampa", country: "Argentina", strength: 67, primary: "#C8102E", secondary: "#000000", stadium: "La Pampa Arena" },
    ClubSeed { name: "Unión Portuaria", short: "POR", city: "Mar del Plata", country: "Argentina", strength: 66, primary: "#00A3E0", secondary: "#003057", stadium: "El Puerto" },
    ClubSeed { name: "Defensores del Oeste", short: "OES", city: "Morón", country: "Argentina", strength: 64, primary: "#FF6B00", secondary: "#1A1A1A", stadium: "El Oeste" },
    ClubSeed { name: "Estudiantes del Valle", short: "VAL", city: "Tucumán", country: "Argentina", strength: 62, primary: "#FFD100", secondary: "#00573F", stadium: "Valle Verde" },
];

const FIRST_NAMES: &[&str] = &[
    "Matías", "Julián", "Nicolás", "Franco", "Lautaro", "Tomás", "Emiliano", "Santiago",
    "Facundo", "Alejandro", "Bruno", "Cristian", "Damián", "Ezequiel", "Gonzalo", "Hernán",
    "Ignacio", "Joaquín", "Leandro", "Manuel", "Pablo", "Ramiro", "Sebastián", "Thiago",
    "Valentín", "Agustín", "Bautista", "Claudio", "Diego", "Enzo",
];

const LAST_NAMES: &[&str] = &[
    "Aguirre", "Benítez", "Cabrera", "Domínguez", "Escobar", "Ferreyra", "Gómez", "Herrera",
    "Ibarra", "Juárez", "Ledesma", "Molina", "Navarro", "Ortiz", "Pereyra", "Quiroga",
    "Ramírez", "Sosa", "Torres", "Urquiza", "Vega", "Wagner", "Yáñez", "Zárate",
    "Acosta", "Bustos", "Carrizo", "Díaz", "Figueroa", "Gutiérrez",
];

/// Plantilla base: 18 jugadores con posiciones razonables.
const SQUAD_POSITIONS: &[Position] = &[
    Position::Gk, Position::Gk,
    Position::Cb, Position::Cb, Position::Cb, Position::Lb, Position::Rb,
    Position::Dmf, Position::Cmf, Position::Cmf, Position::Amf,
    Position::Lmf, Position::Rmf, Position::Lwf, Position::Rwf,
    Position::Ss, Position::Cf, Position::Cf,
];

const FORMATIONS: &[&str] = &["4-3-3", "4-4-2", "4-2-3-1", "3-5-2", "4-1-4-1"];

pub fn build_sample_world() -> World {
    let mut world = World::empty();
    world.meta.name = "Rustball · Liga de Ejemplo".into();
    world.meta.season = 2026;
    let mut rng = Rng::new(0x2017_0001);

    let mut team_ids = Vec::new();
    for (index, club) in CLUBS.iter().enumerate() {
        let team_id = world.create_team(club.name);
        {
            let team = world.team_mut(team_id).expect("equipo recién creado");
            team.short_name = club.short.into();
            team.code = club.short.chars().take(3).collect::<String>();
            team.country = club.country.into();
            team.city = club.city.into();
            team.stadium = club.stadium.into();
            team.colors = TeamColors {
                primary: club.primary.into(),
                secondary: club.secondary.into(),
                goalkeeper: if (index % 2) == 0 { "#00AA00".into() } else { "#FF8800".into() },
                text: "#FFFFFF".into(),
            };
            team.reputation = club.strength;
            team.budget = 5_000 + club.strength as u32 * 400;
            let formation_name = FORMATIONS[index % FORMATIONS.len()];
            team.tactics = Tactics {
                attacking: (45 + (index as i32 * 7) % 30) as u8,
                pressing: (40 + (index as i32 * 11) % 35) as u8,
                tempo: (45 + (index as i32 * 5) % 30) as u8,
                width: (45 + (index as i32 * 13) % 30) as u8,
                defensive_line: (45 + (index as i32 * 9) % 30) as u8,
                offside_trap: index % 3 == 0,
                formation: Formation::preset(formation_name).expect("formación válida"),
            };
        }

        for (slot, position) in SQUAD_POSITIONS.iter().enumerate() {
            let player = generate_player(&mut rng, team_id, (*position, slot as u8 + 1), club.strength);
            world.add_player(player);
        }
        team_ids.push(team_id);
    }

    // Liga: todos contra todos, ida y vuelta, 3 sustituciones.
    let league_id = world.alloc_competition_id();
    let mut league = Competition::empty(league_id);
    league.name = "Liga Nacional de Ejemplo".into();
    league.short_name = "LNE".into();
    league.kind = CompetitionKind::League;
    league.country = "Argentina".into();
    league.teams = team_ids.clone();
    league.rules = CompetitionRules::standard();
    league.format = CompetitionFormat { legs: 2, ..Default::default() };
    league.level = 1;
    league.reputation = 80;
    world.add_competition(league);

    // Copa: eliminación directa, alargue, penales y 5 cambios.
    let cup_id = world.alloc_competition_id();
    let mut cup = Competition::empty(cup_id);
    cup.name = "Copa del Interior".into();
    cup.short_name = "CDI".into();
    cup.kind = CompetitionKind::Cup;
    cup.country = "Argentina".into();
    cup.teams = team_ids.iter().take(8).copied().collect();
    cup.rules = CompetitionRules { substitutions: 5, bench_size: 12, ..CompetitionRules::cup() };
    cup.format = CompetitionFormat {
        legs: 1,
        third_place_match: true,
        neutral_final: true,
        ..Default::default()
    };
    cup.reputation = 70;
    world.add_competition(cup);

    // Supercopa: campeón de liga vs. campeón de copa (placeholders editables).
    let super_id = world.alloc_competition_id();
    let mut sup = Competition::empty(super_id);
    sup.name = "Supercopa de Ejemplo".into();
    sup.short_name = "SCE".into();
    sup.kind = CompetitionKind::SuperCup;
    sup.country = "Argentina".into();
    sup.teams = vec![team_ids[0], team_ids[1]];
    sup.rules = CompetitionRules { substitutions: 3, bench_size: 7, ..CompetitionRules::default() };
    sup.format = CompetitionFormat { legs: 1, neutral_final: true, ..Default::default() };
    sup.reputation = 60;
    world.add_competition(sup);

    world
}

fn generate_player(rng: &mut Rng, team: TeamId, (position, number): (Position, u8), strength: u8) -> Player {
    let first = FIRST_NAMES[rng.range_usize(0, FIRST_NAMES.len() - 1)];
    let last = LAST_NAMES[rng.range_usize(0, LAST_NAMES.len() - 1)];
    let age = rng.range_u32(18, 36) as u8;
    let peak_penalty = if age < 22 { 4 } else if age > 32 { 5 } else { 0 };
    let base = (strength as i32 - peak_penalty + rng.range_u32(0, 8) as i32 - 4).clamp(35, 94) as u8;

    let mut attrs = Attributes::default();
    let mut set = |value: &mut u8, offset: i32| {
        *value = (base as i32 + offset + rng.range_u32(0, 8) as i32 - 4).clamp(25, 99) as u8;
    };
    // Cada atributo arranca desde la base y se ajusta por posición.
    set(&mut attrs.gk_reflexes, if position.is_goalkeeper() { 12 } else { -30 });
    set(&mut attrs.gk_handling, if position.is_goalkeeper() { 10 } else { -30 });
    set(&mut attrs.pace, match position.line() {
        PositionLine::Goalkeeper => -18,
        PositionLine::Defense => 0,
        PositionLine::Midfield => 2,
        PositionLine::Attack => 6,
    });
    set(&mut attrs.acceleration, if position.is_forward() { 5 } else { 0 });
    set(&mut attrs.shooting, if position.is_forward() { 8 } else if position.is_defender() { -12 } else { 0 });
    set(&mut attrs.finishing, if position.is_forward() { 10 } else if position.is_defender() { -14 } else { 0 });
    set(&mut attrs.passing, if position.is_midfielder() { 8 } else { 0 });
    set(&mut attrs.vision, if position.is_midfielder() { 8 } else if position.is_forward() { 3 } else { 0 });
    set(&mut attrs.dribbling, if position.is_forward() { 7 } else if position.is_midfielder() { 4 } else { 0 });
    set(&mut attrs.ball_control, if position.is_forward() { 6 } else { 0 });
    set(&mut attrs.defending, if position.is_defender() { 10 } else if position.is_midfielder() { 2 } else { -12 });
    set(&mut attrs.tackling, if position.is_defender() { 9 } else if position.is_midfielder() { 1 } else { -10 });
    set(&mut attrs.physical, if position.is_defender() { 6 } else { 0 });
    set(&mut attrs.stamina, if position.is_midfielder() { 5 } else { 0 });

    Player {
        id: PlayerId(0),
        name: format!("{first} {last}"),
        shirt_name: last.to_uppercase(),
        number,
        position,
        secondary_positions: match position.line() {
            PositionLine::Defense => vec![Position::Dmf],
            PositionLine::Midfield => vec![Position::Amf],
            PositionLine::Attack => vec![Position::Ss],
            PositionLine::Goalkeeper => vec![],
        },
        age,
        nationality: "Argentina".into(),
        foot: match rng.range_u32(0, 9) {
            0 => Foot::Left,
            1 => Foot::Both,
            _ => Foot::Right,
        },
        height_cm: 165 + rng.range_u32(0, 30) as u16,
        weight_kg: 60 + rng.range_u32(0, 22) as u8,
        attributes: attrs,
        team: Some(team),
        condition: 100,
        form: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_sample() {
        let a = build_sample_world();
        let b = build_sample_world();
        assert_eq!(a.teams.len(), b.teams.len());
        let pa: Vec<_> = a.players.values().map(|p| p.name.clone()).collect();
        let pb: Vec<_> = b.players.values().map(|p| p.name.clone()).collect();
        assert_eq!(pa, pb);
    }

    #[test]
    fn every_team_has_eleven_plus() {
        let world = build_sample_world();
        assert!(world
            .teams
            .values()
            .all(|t| t.squad.len() >= 11 && t.squad.len() == 18));
    }
}
