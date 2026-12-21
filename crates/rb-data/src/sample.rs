//! Genera un mundo de ejemplo determinista para poder jugar y testear sin
//! depender de datos externos. Todo es editable después desde el editor.
//!
//! El mundo es 100% propio: clubes, ciudades, estadios, selecciones y
//! jugadores son inventados por el proyecto (nada de PES, Transfermarkt ni
//! clubes o planteles reales). Los nombres de países de las selecciones son
//! sólo eso, nombres de países: sus planteles también son generados.
//!
//! Contenido:
//! - 10 clubes fundadores (ids 1..10, en orden estable) en la Liga Nacional.
//! - Segunda y Tercera División con clubes inventados y `level` propio para
//!   que el cierre de temporada de `rb-comp` conecte ascensos y descensos.
//! - Ligas nacionales de 26 países: Argentina (tres categorías), Brasil
//!   (Serie A y B), Inglaterra, España, Italia, Alemania, Francia, Escocia,
//!   Portugal, Países Bajos, Bélgica, Turquía, México, Colombia, Uruguay,
//!   Paraguay, Perú, Ecuador, Chile, Estados Unidos, Bolivia, Venezuela,
//!   Suiza, Japón, Marruecos y Canadá, con primera y segunda división
//!   (Argentina además una tercera) y copa nacional cada uno. Ver
//!   `crate::league_data`: los clubes se generan de forma procedural y
//!   determinista.
//! - Copa del Interior, Supercopa, Copa de Ascenso y los torneos de
//!   selecciones que arma [`crate::international::build_international`].
//!
//! Decisiones:
//! - Los primeros 10 clubes, sus ids y su orden no se tocan: hay tests de
//!   otros crates que dependen de ellos. Sus planteles usan la misma
//!   `SQUAD_POSITIONS` que el resto (30 jugadores).
//! - Todo es determinista: mismo binario, mismo mundo (mismo JSON).
//! - Las divisiones inferiores usan `level` 3 y 4 (no 2) para dejar libre el
//!   nivel 2: los mundos de prueba que arman una segunda división propia
//!   sobre el mundo de ejemplo esperan ser la única liga de nivel 2.
//!   La pirámide sigue conectada: el cierre de temporada empareja ligas
//!   consecutivas por `level` y mueve equipos entre ellas.
//! - Las ligas nacionales agregadas usan niveles 3 (primera), 4 (segunda) y
//!   5 (tercera por el mismo motivo: nunca el nivel 2).
//! - Posiciones múltiples: los jugadores se crean con un solo puesto y una
//!   pasada final (`assign_sample_secondary_positions`) reparte 0-3
//!   secundarias coherentes. Esa pasada no usa el RNG (hash determinista del
//!   id del jugador), así que no corre el stream y ningún otro dato del mundo
//!   cambia.

use std::collections::BTreeSet;

use rb_core::rng::Rng;

use crate::model::*;
use crate::stadium::sample_stadium;
use crate::world::World;

/// Datos mínimos para crear un club. El lifetime permite reusar el mismo
/// generador con los clubes fijos de este módulo y con los nombres procedurales
/// de [`crate::league_data`].
pub(crate) struct ClubSeed<'a> {
    pub name: &'a str,
    pub short: &'a str,
    pub city: &'a str,
    pub country: &'a str,
    pub strength: u8,
    pub primary: &'a str,
    pub secondary: &'a str,
    pub stadium: &'a str,
}

/// Primera División: los 10 clubes fundadores del ejemplo.
///
/// **No modificar**: sus ids (1..10) y su orden son parte del contrato con los
/// tests de otros crates.
const CLUBS: &[ClubSeed<'static>] = &[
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

/// Segunda División: 8 clubes inventados, un escalón abajo de Primera.
const SEGUNDA_CLUBS: &[ClubSeed<'static>] = &[
    ClubSeed { name: "Pampero Unido", short: "PUN", city: "Santa Rosa", country: "Argentina", strength: 60, primary: "#1B5E20", secondary: "#FFFFFF", stadium: "El Vendaval" },
    ClubSeed { name: "Deportivo Ladera", short: "LAD", city: "San Rafael", country: "Argentina", strength: 58, primary: "#4A148C", secondary: "#FFD600", stadium: "La Ladera" },
    ClubSeed { name: "Náutico del Plata", short: "NAP", city: "Necochea", country: "Argentina", strength: 56, primary: "#01579B", secondary: "#FFFFFF", stadium: "Parque del Puerto" },
    ClubSeed { name: "Sportivo Quebracho", short: "QUE", city: "Resistencia", country: "Argentina", strength: 55, primary: "#7B1F1F", secondary: "#F5E6C8", stadium: "El Quebrachal" },
    ClubSeed { name: "Ferroviario del Norte", short: "FNO", city: "Salta", country: "Argentina", strength: 53, primary: "#37474F", secondary: "#FFAB00", stadium: "Talleres del Norte" },
    ClubSeed { name: "Unión Serrana", short: "USE", city: "Tandil", country: "Argentina", strength: 52, primary: "#00695C", secondary: "#FFFFFF", stadium: "La Serranía" },
    ClubSeed { name: "Defensores del Río", short: "DRI", city: "Paraná", country: "Argentina", strength: 50, primary: "#0D47A1", secondary: "#BBDEFB", stadium: "El Río" },
    ClubSeed { name: "Club Altiplano", short: "ALT", city: "San Salvador de Jujuy", country: "Argentina", strength: 48, primary: "#6D4C41", secondary: "#FFE0B2", stadium: "Altitud" },
];

/// Tercera División: 8 clubes inventados, el fondo de la pirámide de ejemplo.
///
/// Se generan después de la Segunda para que las divisiones de ejemplo queden
/// juntas; las ligas nacionales se agregan más tarde y su último club sigue
/// siendo más débil que el primero (algunos tests comparan el primero contra el
/// último id).
const TERCERA_CLUBS: &[ClubSeed<'static>] = &[
    ClubSeed { name: "Club Barranca", short: "BAR", city: "Olavarría", country: "Argentina", strength: 46, primary: "#BF360C", secondary: "#FFFFFF", stadium: "La Barranca" },
    ClubSeed { name: "Deportivo Zonda", short: "ZON", city: "San Juan", country: "Argentina", strength: 44, primary: "#F57F17", secondary: "#212121", stadium: "El Zonda" },
    ClubSeed { name: "Unión Campesina", short: "UCA", city: "Santiago del Estero", country: "Argentina", strength: 43, primary: "#33691E", secondary: "#FFF9C4", stadium: "El Arado" },
    ClubSeed { name: "Club Malón", short: "MAL", city: "Neuquén", country: "Argentina", strength: 42, primary: "#283593", secondary: "#E8EAF6", stadium: "La Maloca" },
    ClubSeed { name: "Sportivo Talar", short: "TAL", city: "Pergamino", country: "Argentina", strength: 41, primary: "#006064", secondary: "#B2EBF2", stadium: "El Talar" },
    ClubSeed { name: "Defensores del Bosque", short: "DBO", city: "Villa Mercedes", country: "Argentina", strength: 40, primary: "#2E7D32", secondary: "#C8E6C9", stadium: "El Bosque" },
    ClubSeed { name: "Deportivo Médano", short: "MED", city: "Río Gallegos", country: "Argentina", strength: 38, primary: "#8D6E63", secondary: "#EFEBE9", stadium: "El Médano" },
    ClubSeed { name: "Club Ombú", short: "OMB", city: "Concordia", country: "Argentina", strength: 36, primary: "#F9A825", secondary: "#3E2723", stadium: "La Sombrilla" },
];

/// Selección nacional del ejemplo.
struct SelectionSeed {
    /// Nombre exacto del país: `international` detecta selecciones por nombre.
    name: &'static str,
    short: &'static str,
    city: &'static str,
    strength: u8,
    primary: &'static str,
    secondary: &'static str,
    stadium: &'static str,
}

/// Selecciones inventadas (planteles generados, sin datos reales).
///
/// Hay 4 sudamericanas para que `build_international` arme la Copa América,
/// y 8 en total para que el Mundial tenga fase de grupos.
const SELECTIONS: &[SelectionSeed] = &[
    SelectionSeed { name: "Argentina", short: "ARG", city: "Buenos Aires", strength: 82, primary: "#75AADB", secondary: "#FFFFFF", stadium: "Arena de la Patria" },
    SelectionSeed { name: "Brasil", short: "BRA", city: "Brasilia", strength: 84, primary: "#FFDF00", secondary: "#009C3B", stadium: "Estadio de la Selva" },
    SelectionSeed { name: "Uruguay", short: "URU", city: "Montevideo", strength: 76, primary: "#5CBFEB", secondary: "#000000", stadium: "Parque del Este" },
    SelectionSeed { name: "Chile", short: "CHI", city: "Santiago", strength: 74, primary: "#D52B1E", secondary: "#0039A6", stadium: "La Cordillera" },
    SelectionSeed { name: "España", short: "ESP", city: "Madrid", strength: 85, primary: "#AA151B", secondary: "#F1BF00", stadium: "Coliseo Ibérico" },
    SelectionSeed { name: "Francia", short: "FRA", city: "París", strength: 83, primary: "#002395", secondary: "#ED2939", stadium: "Arena del Sena" },
    SelectionSeed { name: "Alemania", short: "ALE", city: "Berlín", strength: 80, primary: "#FFFFFF", secondary: "#000000", stadium: "Estadio de la Línea" },
    SelectionSeed { name: "Japón", short: "JPN", city: "Tokio", strength: 72, primary: "#0033A0", secondary: "#FFFFFF", stadium: "Arena del Sol Naciente" },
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

/// Nombres adicionales para las selecciones: más variedad sin tocar los pools
/// de los clubes fundadores (que deben quedar idénticos).
const INTL_FIRST_NAMES: &[&str] = &[
    "Aarón", "Aitor", "Álvaro", "Andrés", "Ariel", "Baltasar", "Camilo", "César",
    "Dante", "Eduardo", "Elías", "Fabián", "Gael", "Gaspar", "Hugo", "Iker",
    "Iván", "Javier", "Kevin", "Lorenzo", "Lucas", "Marcos", "Mateo", "Mauro",
    "Óscar", "Rafael", "Renato", "Rodrigo", "Samuel", "Teo", "Ulises", "Vicente",
];

const INTL_LAST_NAMES: &[&str] = &[
    "Almeida", "Andrade", "Arce", "Brito", "Cáceres", "Cardoso", "Castro", "Duarte",
    "Estrada", "Falcón", "Ferreira", "Gallo", "García", "Iriarte", "Lagos", "León",
    "Machado", "Marín", "Mendes", "Montoya", "Oliveira", "Paz", "Peralta", "Pineda",
    "Rojas", "Salas", "Silva", "Suárez", "Tapia", "Valdés", "Vargas", "Zúñiga",
];

/// Plantilla base: 30 jugadores con posiciones razonables.
///
/// El reparto es el de un plantel largo: 3 arqueros, 8 defensores, 10
/// mediocampistas y 9 delanteros. Alcanza para cualquier formación de 11
/// titulares con banco, y deja siempre al menos 3 arqueros por equipo.
const SQUAD_POSITIONS: &[Position] = &[
    // Arqueros (3): titular, suplente y tercero.
    Position::Gk, Position::Gk, Position::Gk,
    // Defensores (8): cuatro centrales y dos por banda.
    Position::Cb, Position::Cb, Position::Cb, Position::Cb,
    Position::Lb, Position::Lb, Position::Rb, Position::Rb,
    // Mediocampistas (10): contención, creación, enganche y bandas.
    Position::Dmf, Position::Dmf, Position::Dmf,
    Position::Cmf, Position::Cmf, Position::Cmf,
    Position::Amf, Position::Amf,
    Position::Lmf, Position::Rmf,
    // Delanteros (9): extremos, segunda punta y centrodelanteros.
    Position::Lwf, Position::Lwf, Position::Rwf, Position::Rwf,
    Position::Ss, Position::Cf, Position::Cf, Position::Cf, Position::Cf,
];

/// Formaciones de la Primera División (orden histórico: no cambiar).
const FORMATIONS: &[&str] = &["4-3-3", "4-4-2", "4-2-3-1", "3-5-2", "4-1-4-1"];

/// Formaciones para divisiones inferiores y selecciones: suma 5-3-2 y rota.
pub(crate) const VARIED_FORMATIONS: &[&str] = &[
    "4-3-3", "4-4-2", "4-2-3-1", "3-5-2", "5-3-2", "4-1-4-1",
];

/// Perfil de plantel de cada categoría: edades, ajuste de atributos y
/// presupuesto. Todo se aplica con el RNG del mundo (determinista).
#[derive(Clone, Copy)]
pub(crate) struct SquadProfile {
    pub age_min: u32,
    pub age_max: u32,
    /// Ajuste fijo a todos los atributos (canteras más flojas que Primera).
    pub attribute_bias: i32,
    /// Probabilidad de destacar un atributo (0 = nunca y no consume RNG).
    pub specialty_chance: f32,
    pub budget_base: u32,
    pub budget_per_strength: u32,
}

const SEGUNDA_PROFILE: SquadProfile = SquadProfile {
    age_min: 17,
    age_max: 34,
    attribute_bias: -3,
    specialty_chance: 0.30,
    budget_base: 3_000,
    budget_per_strength: 250,
};

const TERCERA_PROFILE: SquadProfile = SquadProfile {
    age_min: 16,
    age_max: 31,
    attribute_bias: -7,
    specialty_chance: 0.35,
    budget_base: 1_200,
    budget_per_strength: 120,
};

const SELECTION_PROFILE: SquadProfile = SquadProfile {
    age_min: 20,
    age_max: 34,
    attribute_bias: 3,
    specialty_chance: 0.45,
    budget_base: 20_000,
    budget_per_strength: 500,
};

/// Mundo de ejemplo completo.
///
/// Equivale a `build_sample_world_raw` más la pasada de posiciones
/// secundarias: el contenido base se genera igual que siempre y la pasada
/// final sólo completa `secondary_positions`.
pub fn build_sample_world() -> World {
    let mut world = build_sample_world_raw();
    assign_sample_secondary_positions(&mut world);
    world
}

/// Mundo de ejemplo tal como lo deja la generación con RNG, sin la pasada de
/// posiciones secundarias. Sólo para tests: permite comprobar que la pasada no
/// cambia nada más.
fn build_sample_world_raw() -> World {
    let mut world = World::empty();
    world.meta.name = "Rustball · Mundo de Ejemplo".into();
    world.meta.season = 2026;
    let mut rng = Rng::new(0x2017_0001);

    // --- Primera División: los 10 clubes fundadores, sin cambios ---
    // Este bloque se mantiene idéntico al original a propósito: mismos ids,
    // mismo orden e incluso mismos planteles (mismo consumo del RNG).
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
            team.venue = sample_stadium(club.stadium, club.strength);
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

    // --- Segunda División: clubes inventados con perfil propio ---
    let segunda_ids = spawn_division(&mut world, &mut rng, SEGUNDA_CLUBS, &SEGUNDA_PROFILE);

    // --- Selecciones: entre las divisiones para dejar la Tercera al final ---
    spawn_selections(&mut world, &mut rng);

    // --- Tercera División: el fondo de la pirámide doméstica de ejemplo ---
    let tercera_ids = spawn_division(&mut world, &mut rng, TERCERA_CLUBS, &TERCERA_PROFILE);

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

    // --- Segunda y Tercera División ---
    //
    // `level` 3 y 4 dejan libre el nivel 2 (ver la nota del módulo). El cierre
    // de temporada empareja ligas consecutivas por nivel, así que igual hay
    // ascensos y descensos entre Primera ↔ Segunda ↔ Tercera.
    add_league(
        &mut world,
        "Segunda División de Ejemplo",
        "SDE",
        &segunda_ids,
        3,
        55,
        CompetitionRules { substitutions: 5, bench_size: 9, ..CompetitionRules::modern() },
        1,
    );
    add_league(
        &mut world,
        "Tercera División de Ejemplo",
        "TDE",
        &tercera_ids,
        4,
        40,
        CompetitionRules { substitutions: 5, bench_size: 7, ..CompetitionRules::modern() },
        1,
    );

    // Copa de Ascenso: cruce directo entre Segunda y Tercera.
    let mut ascenso_teams: Vec<TeamId> = segunda_ids.clone();
    ascenso_teams.extend(tercera_ids.iter().copied());
    let ascenso_id = world.alloc_competition_id();
    let mut ascenso = Competition::empty(ascenso_id);
    ascenso.name = "Copa de Ascenso".into();
    ascenso.short_name = "CAS".into();
    ascenso.kind = CompetitionKind::Cup;
    ascenso.country = "Argentina".into();
    ascenso.teams = ascenso_teams;
    ascenso.rules = CompetitionRules { substitutions: 5, bench_size: 9, ..CompetitionRules::cup() };
    ascenso.format = CompetitionFormat {
        legs: 1,
        neutral_final: true,
        ..Default::default()
    };
    ascenso.reputation = 45;
    world.add_competition(ascenso);

    // --- Torneos de selecciones (Mundial, Copa América y amistosos) ---
    world.ensure_international();

    // --- Ligas nacionales inspiradas en Argentina, Brasil y Europa ---
    // Van al final a propósito: así el RNG del resto del mundo no cambia y todo
    // lo anterior queda idéntico. El último equipo generado es el más débil de
    // la última liga (Segunda División de Canadá), todavía muy por debajo del
    // primero: hay tests de otros crates que comparan el primer id contra el
    // último.
    crate::league_data::spawn_national_leagues(&mut world, &mut rng);

    world
}

/// Reparte 0-3 posiciones secundarias coherentes con el puesto de cada
/// jugador del mundo de ejemplo.
///
/// **No consume el RNG del mundo**: la cantidad y la elección salen de un hash
/// determinista de `(puesto, id del jugador)` ([`crate::positions::sample_secondary_positions`]).
/// Se corre al final del armado, así que aunque agregue datos a los jugadores
/// no corre el stream ni cambia ningún otro campo, id o nombre existente.
fn assign_sample_secondary_positions(world: &mut World) {
    let assignments: Vec<(PlayerId, Position)> = world
        .players
        .iter()
        .map(|(id, player)| (*id, player.position))
        .collect();
    for (id, position) in assignments {
        let mut secondaries = crate::positions::sample_secondary_positions(position, id.0 as u64);
        // El principal manda: por si acaso, nunca se repite.
        secondaries.retain(|secondary| *secondary != position);
        world
            .set_secondary_positions(id, secondaries)
            .expect("generación dentro de los límites del modelo");
    }
}

/// Agrega una división completa (equipos + jugadores) y devuelve sus ids.
fn spawn_division(
    world: &mut World,
    rng: &mut Rng,
    clubs: &[ClubSeed<'_>],
    profile: &SquadProfile,
) -> Vec<TeamId> {
    let mut ids = Vec::with_capacity(clubs.len());
    for (index, club) in clubs.iter().enumerate() {
        let formation = VARIED_FORMATIONS[index % VARIED_FORMATIONS.len()];
        let team_id = spawn_team(
            world,
            rng,
            club,
            index,
            formation,
            *profile,
            None,
        );
        ids.push(team_id);
    }
    ids
}

/// Agrega las selecciones nacionales del ejemplo.
fn spawn_selections(world: &mut World, rng: &mut Rng) -> Vec<TeamId> {
    let mut ids = Vec::with_capacity(SELECTIONS.len());
    for (index, selection) in SELECTIONS.iter().enumerate() {
        let seed = ClubSeed {
            name: selection.name,
            short: selection.short,
            city: selection.city,
            country: selection.name,
            strength: selection.strength,
            primary: selection.primary,
            secondary: selection.secondary,
            stadium: selection.stadium,
        };
        let formation = VARIED_FORMATIONS[(index + 2) % VARIED_FORMATIONS.len()];
        let team_id = spawn_team(
            world,
            rng,
            &seed,
            index,
            formation,
            SELECTION_PROFILE,
            Some((INTL_FIRST_NAMES, INTL_LAST_NAMES)),
        );
        // La nacionalidad del plantel es la del país de la selección.
        if let Some(team) = world.team(team_id) {
            let squad = team.squad.clone();
            for player in squad {
                if let Some(player) = world.player_mut(player) {
                    player.nationality = selection.name.to_string();
                }
            }
        }
        ids.push(team_id);
    }
    ids
}

/// Crea un equipo con táctica, colores y [`SQUAD_POSITIONS`] jugadores
/// generados.
pub(crate) fn spawn_team(
    world: &mut World,
    rng: &mut Rng,
    club: &ClubSeed<'_>,
    index: usize,
    formation_name: &str,
    profile: SquadProfile,
    names: Option<(&[&str], &[&str])>,
) -> TeamId {
    let team_id = world.create_team(club.name);
    {
        let team = world.team_mut(team_id).expect("equipo recién creado");
        team.short_name = club.short.into();
        team.code = club.short.chars().take(3).collect::<String>();
        team.country = club.country.into();
        team.city = club.city.into();
        team.stadium = club.stadium.into();
        team.venue = sample_stadium(club.stadium, club.strength);
        team.colors = TeamColors {
            primary: club.primary.into(),
            secondary: club.secondary.into(),
            goalkeeper: if index.is_multiple_of(2) { "#00AA00".into() } else { "#FF8800".into() },
            text: "#FFFFFF".into(),
        };
        team.reputation = club.strength;
        team.budget = profile.budget_base + club.strength as u32 * profile.budget_per_strength;
        team.tactics = varied_tactics(rng, formation_name, index);
    }

    // Nombres ya usados en este plantel: evita dos jugadores con el mismo
    // nombre completo en el mismo club sin consumir RNG de más.
    let mut squad_names: BTreeSet<String> = BTreeSet::new();
    for (slot, position) in SQUAD_POSITIONS.iter().enumerate() {
        let mut player = generate_player(rng, team_id, (*position, slot as u8 + 1), club.strength);
        if let Some((first_names, last_names)) = names {
            let first = first_names[rng.range_usize(0, first_names.len() - 1)];
            let last = last_names[rng.range_usize(0, last_names.len() - 1)];
            let mut name = format!("{first} {last}");
            if squad_names.contains(&name) {
                'unique: for suffix in last_names {
                    for prefix in first_names {
                        let candidate = format!("{prefix} {suffix}");
                        if !squad_names.contains(&candidate) {
                            name = candidate;
                            break 'unique;
                        }
                    }
                }
            }
            squad_names.insert(name.clone());
            player.shirt_name = name
                .split_whitespace()
                .last()
                .unwrap_or(&name)
                .to_uppercase();
            player.name = name;
        }
        shape_player(rng, &mut player, profile);
        world.add_player(player);
    }
    team_id
}

/// Táctica variada pero determinista: cada equipo recibe un estilo propio.
fn varied_tactics(rng: &mut Rng, formation_name: &str, index: usize) -> Tactics {
    Tactics {
        attacking: rng.range_u32(30, 80) as u8,
        pressing: rng.range_u32(30, 80) as u8,
        tempo: rng.range_u32(35, 85) as u8,
        width: rng.range_u32(30, 85) as u8,
        defensive_line: rng.range_u32(25, 75) as u8,
        offside_trap: (index % 4) == 1,
        formation: Formation::preset(formation_name).expect("formación válida"),
    }
}

/// Ajusta un jugador recién generado al perfil de su categoría.
fn shape_player(rng: &mut Rng, player: &mut Player, profile: SquadProfile) {
    player.age = rng.range_u32(profile.age_min, profile.age_max) as u8;
    player.attributes.adjust(profile.attribute_bias);
    if profile.specialty_chance > 0.0 && rng.chance(profile.specialty_chance) {
        match rng.range_u32(0, 3) {
            // Velocista.
            0 => {
                player.attributes.pace = bump(player.attributes.pace, 6);
                player.attributes.acceleration = bump(player.attributes.acceleration, 6);
            }
            // Definidor.
            1 => {
                player.attributes.shooting = bump(player.attributes.shooting, 6);
                player.attributes.finishing = bump(player.attributes.finishing, 7);
            }
            // Cerebro.
            2 => {
                player.attributes.passing = bump(player.attributes.passing, 6);
                player.attributes.vision = bump(player.attributes.vision, 7);
            }
            // Muro.
            _ => {
                player.attributes.defending = bump(player.attributes.defending, 6);
                player.attributes.tackling = bump(player.attributes.tackling, 6);
                player.attributes.physical = bump(player.attributes.physical, 4);
            }
        }
    }
}

fn bump(value: u8, delta: i32) -> u8 {
    (value as i32 + delta).clamp(1, 99) as u8
}

/// Agrega una liga con sus reglas y formato.
#[allow(clippy::too_many_arguments)]
fn add_league(
    world: &mut World,
    name: &str,
    short_name: &str,
    teams: &[TeamId],
    level: u8,
    reputation: u8,
    rules: CompetitionRules,
    legs: u8,
) -> CompetitionId {
    let id = world.alloc_competition_id();
    let mut league = Competition::empty(id);
    league.name = name.into();
    league.short_name = short_name.into();
    league.kind = CompetitionKind::League;
    league.country = "Argentina".into();
    league.teams = teams.to_vec();
    league.rules = rules;
    league.format = CompetitionFormat { legs, ..Default::default() };
    league.level = level;
    league.reputation = reputation;
    world.add_competition(league);
    id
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
        // Las posiciones múltiples se asignan al final, sin RNG: ver
        // `assign_sample_secondary_positions`.
        secondary_positions: Vec::new(),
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
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::international::national_teams;
    use crate::lifecycle::{LifecycleConfig, PlayerLifecycle};
    use crate::stadium::{MAX_CAPACITY, MIN_CAPACITY};

    #[test]
    fn deterministic_sample() {
        let a = build_sample_world();
        let b = build_sample_world();
        assert_eq!(a.teams.len(), b.teams.len());
        assert_eq!(a.competitions.len(), b.competitions.len());
        let pa: Vec<_> = a.players.values().map(|p| p.name.clone()).collect();
        let pb: Vec<_> = b.players.values().map(|p| p.name.clone()).collect();
        assert_eq!(pa, pb);
        assert_eq!(
            a.to_json().to_string_pretty(),
            b.to_json().to_string_pretty()
        );
    }

    #[test]
    fn every_team_has_eleven_plus() {
        let world = build_sample_world();
        assert!(world
            .teams
            .values()
            .all(|t| t.squad.len() >= 11 && t.squad.len() == SQUAD_POSITIONS.len()));
    }

    #[test]
    fn founding_clubs_keep_their_ids_and_order() {
        let world = build_sample_world();
        let names: Vec<&str> = world
            .teams
            .values()
            .take(CLUBS.len())
            .map(|team| team.name.as_str())
            .collect();
        let expected: Vec<&str> = CLUBS.iter().map(|club| club.name).collect();
        assert_eq!(names, expected);
        for (index, club) in CLUBS.iter().enumerate() {
            let team = world.team(TeamId(index as u32 + 1)).expect("club fundador");
            assert_eq!(team.name, club.name);
            assert_eq!(team.city, club.city);
            assert_eq!(team.stadium, club.stadium);
        }
    }

    #[test]
    fn world_has_a_connected_pyramid_and_reserves_level_two() {
        let world = build_sample_world();
        let levels: BTreeSet<u8> = world
            .competitions
            .values()
            .filter(|competition| competition.kind == CompetitionKind::League)
            .map(|competition| competition.level)
            .collect();
        // Liga Nacional de Ejemplo (1), ligas nacionales (3 y 4) y la tercera
        // argentina (5).
        assert_eq!(
            levels.into_iter().collect::<Vec<_>>(),
            vec![1, 3, 4, 5],
            "la pirámide usa 1, 3, 4 y 5"
        );
        // El nivel 2 sigue libre: hay mundos de prueba que arman ahí su liga.
        assert!(
            world.competitions.values().all(|competition| {
                competition.kind != CompetitionKind::League || competition.level != 2
            }),
            "el nivel 2 queda reservado para ligas de prueba"
        );
        // Cada división de ejemplo tiene equipos y son disjuntas.
        let segunda = world
            .competitions
            .values()
            .find(|competition| competition.name == "Segunda División de Ejemplo")
            .unwrap();
        let tercera = world
            .competitions
            .values()
            .find(|competition| competition.name == "Tercera División de Ejemplo")
            .unwrap();
        assert_eq!(segunda.teams.len(), SEGUNDA_CLUBS.len());
        assert_eq!(tercera.teams.len(), TERCERA_CLUBS.len());
        let segunda_set: BTreeSet<TeamId> = segunda.teams.iter().copied().collect();
        assert!(tercera.teams.iter().all(|team| !segunda_set.contains(team)));
        assert!(segunda.teams.iter().all(|team| world.team(*team).is_some()));
    }

    #[test]
    fn national_teams_are_detected_with_own_squads() {
        let world = build_sample_world();
        let selections = national_teams(&world);
        assert_eq!(selections.len(), SELECTIONS.len());
        for selection in &selections {
            let team = world.team(selection.team).unwrap();
            assert_eq!(team.squad.len(), SQUAD_POSITIONS.len());
            assert!(team
                .squad
                .iter()
                .filter_map(|id| world.player(*id))
                .all(|player| player.nationality == selection.country.name));
        }
        // El Mundial y la Copa América existen como competiciones.
        assert!(world.competitions.values().any(|c| c.name == "Mundial"));
        assert!(world.competitions.values().any(|c| c.name == "Copa América"));
    }

    #[test]
    fn sample_has_variety_of_formations_ages_and_attributes() {
        let world = build_sample_world();
        let formations: BTreeSet<String> = world
            .teams
            .values()
            .map(|team| team.tactics.formation.name.clone())
            .collect();
        assert!(formations.len() >= 6, "formaciones: {formations:?}");

        let ages: BTreeSet<u8> = world.players.values().map(|player| player.age).collect();
        assert!(ages.len() >= 10, "edades distintas: {}", ages.len());
        assert!(ages.iter().min().copied().unwrap() >= 16);
        assert!(ages.iter().max().copied().unwrap() <= 36);
    }

    #[test]
    fn sample_world_is_valid() {
        let world = build_sample_world();
        assert!(world.validate().is_empty(), "{:?}", world.validate());
    }

    #[test]
    fn sample_world_has_varied_stadiums() {
        let world = build_sample_world();
        let capacities: BTreeSet<u32> = world
            .teams
            .values()
            .map(|team| team.venue.capacity)
            .collect();
        assert!(
            capacities.len() >= 15,
            "capacidades distintas: {}",
            capacities.len()
        );
        assert!(
            capacities.iter().min().copied().unwrap() < capacities.iter().max().copied().unwrap()
        );
        for team in world.teams.values() {
            assert!(!team.venue.name.is_empty(), "{} sin nombre de estadio", team.name);
            assert_eq!(team.venue.name, team.stadium);
            assert!(
                (MIN_CAPACITY..=MAX_CAPACITY).contains(&team.venue.capacity),
                "{}: capacidad {}",
                team.name,
                team.venue.capacity
            );
            let crowd = team.venue.crowd_factor();
            assert!((0.0..=1.0).contains(&crowd), "{}: factor {crowd}", team.name);
        }
    }

    #[test]
    fn national_leagues_and_cups_are_present() {
        let world = build_sample_world();
        let league = |name: &str| {
            world
                .competitions
                .values()
                .find(|competition| competition.name == name)
                .unwrap_or_else(|| panic!("falta la liga {name}"))
        };
        // Argentina: tres categorías; Brasil: dos series; Europa: primera y segunda.
        for (name, min_teams, level) in [
            ("Liga Profesional Argentina", 16, 3),
            ("Primera Nacional", 14, 4),
            ("Torneo Federal A", 12, 5),
            ("Brasileirão Série A", 14, 3),
            ("Brasileirão Série B", 12, 4),
            ("Premier League de Inglaterra", 14, 3),
            ("Championship de Inglaterra", 12, 4),
            ("La Liga de España", 14, 3),
            ("La Liga 2 de España", 12, 4),
            ("Serie A de Italia", 14, 3),
            ("Serie B de Italia", 12, 4),
            ("Bundesliga de Alemania", 14, 3),
            ("2. Bundesliga de Alemania", 12, 4),
            ("Ligue 1 de Francia", 14, 3),
            ("Ligue 2 de Francia", 12, 4),
            ("Premiership de Escocia", 18, 3),
            ("Championship de Escocia", 16, 4),
            ("Primeira Liga de Portugal", 18, 3),
            ("Segunda Liga de Portugal", 16, 4),
            ("Eredivisie de Países Bajos", 18, 3),
            ("Eerste Divisie de Países Bajos", 16, 4),
            ("Pro League de Bélgica", 18, 3),
            ("Challenger League de Bélgica", 16, 4),
            ("Süper Lig de Turquía", 18, 3),
            ("1. Lig de Turquía", 16, 4),
            ("Liga MX de México", 18, 3),
            ("Liga de Ascenso de México", 16, 4),
            ("Primera A de Colombia", 18, 3),
            ("Primera B de Colombia", 16, 4),
            ("Primera División de Uruguay", 18, 3),
            ("Segunda División de Uruguay", 16, 4),
            ("Primera División de Paraguay", 18, 3),
            ("División Intermedia de Paraguay", 16, 4),
            ("Primera División de Perú", 18, 3),
            ("Segunda División de Perú", 16, 4),
            ("Serie A de Ecuador", 18, 3),
            ("Serie B de Ecuador", 16, 4),
            ("Primera División de Chile", 18, 3),
            ("Primera B de Chile", 16, 4),
            ("MLS de Estados Unidos", 18, 3),
            ("USL Championship de Estados Unidos", 16, 4),
            ("Primera División de Bolivia", 16, 3),
            ("Segunda División de Bolivia", 14, 4),
            ("Primera División de Venezuela", 16, 3),
            ("Segunda División de Venezuela", 14, 4),
            ("Super Liga de Suiza", 16, 3),
            ("Challenge League de Suiza", 14, 4),
            ("Primera División de Japón", 16, 3),
            ("Segunda División de Japón", 14, 4),
            ("Primera División de Marruecos", 16, 3),
            ("Segunda División de Marruecos", 14, 4),
            ("Primera División de Canadá", 16, 3),
            ("Segunda División de Canadá", 14, 4),
        ] {
            let competition = league(name);
            assert_eq!(competition.kind, CompetitionKind::League, "{name}");
            assert_eq!(competition.level, level, "{name}");
            assert!(
                competition.teams.len() >= min_teams,
                "{name}: {} equipos",
                competition.teams.len()
            );
            let unique: BTreeSet<TeamId> = competition.teams.iter().copied().collect();
            assert_eq!(unique.len(), competition.teams.len(), "{name} repite equipos");
            assert!(
                competition.teams.iter().all(|team| world.team(*team).is_some()),
                "{name} tiene equipos inexistentes"
            );
        }

        for name in [
            "Copa de Argentina",
            "Copa de Brasil",
            "Copa de Inglaterra",
            "Copa de España",
            "Copa de Italia",
            "Copa de Alemania",
            "Copa de Francia",
            "Copa de Escocia",
            "Copa de Portugal",
            "Copa de Países Bajos",
            "Copa de Bélgica",
            "Copa de Turquía",
            "Copa de México",
            "Copa de Colombia",
            "Copa de Uruguay",
            "Copa de Paraguay",
            "Copa de Perú",
            "Copa de Ecuador",
            "Copa de Chile",
            "Copa de Estados Unidos",
            "Copa de Bolivia",
            "Copa de Venezuela",
            "Copa de Suiza",
            "Copa de Japón",
            "Copa de Marruecos",
            "Copa de Canadá",
        ] {
            let cup = world
                .competitions
                .values()
                .find(|competition| competition.name == name)
                .unwrap_or_else(|| panic!("falta la copa {name}"));
            assert_eq!(cup.kind, CompetitionKind::Cup, "{name}");
            assert!(cup.teams.len() >= 16, "{name}: {} equipos", cup.teams.len());
            assert!(cup.rules.extra_time && cup.rules.penalties, "{name}");
        }

        // El nivel 2 sigue libre: hay mundos de prueba que arman ahí su liga.
        assert!(world.competitions.values().all(|competition| {
            competition.kind != CompetitionKind::League || competition.level != 2
        }));
    }

    #[test]
    fn national_divisions_respect_their_competitive_level() {
        let world = build_sample_world();
        let mean_strength = |name: &str| {
            let competition = world
                .competitions
                .values()
                .find(|competition| competition.name == name)
                .unwrap_or_else(|| panic!("falta {name}"));
            let total: u32 = competition
                .teams
                .iter()
                .map(|team| world.team(*team).map(|team| team.reputation as u32).unwrap_or(0))
                .sum();
            total as f32 / competition.teams.len() as f32
        };
        // Argentina: primera > segunda > tercera.
        let argentina = [
            mean_strength("Liga Profesional Argentina"),
            mean_strength("Primera Nacional"),
            mean_strength("Torneo Federal A"),
        ];
        assert!(argentina[0] > argentina[1], "{argentina:?}");
        assert!(argentina[1] > argentina[2], "{argentina:?}");
        // Europa: cada primera supera a su segunda.
        for (top, second) in [
            ("Premier League de Inglaterra", "Championship de Inglaterra"),
            ("La Liga de España", "La Liga 2 de España"),
            ("Serie A de Italia", "Serie B de Italia"),
            ("Bundesliga de Alemania", "2. Bundesliga de Alemania"),
            ("Ligue 1 de Francia", "Ligue 2 de Francia"),
        ] {
            assert!(mean_strength(top) > mean_strength(second), "{top} vs {second}");
        }
        // Y una primera europea es más fuerte que una segunda sudamericana.
        assert!(
            mean_strength("Premier League de Inglaterra") > mean_strength("Brasileirão Série B")
        );
        // Todas las pirámides: cada división promedia más que la siguiente.
        let mut by_country: BTreeMap<&str, Vec<&crate::league_data::LeagueSeed>> = BTreeMap::new();
        for seed in crate::league_data::LEAGUES {
            by_country.entry(seed.country).or_default().push(seed);
        }
        for (country, mut seeds) in by_country {
            seeds.sort_by_key(|seed| seed.level);
            for pair in seeds.windows(2) {
                if pair[0].level == pair[1].level {
                    continue;
                }
                let top = mean_strength(pair[0].name);
                let bottom = mean_strength(pair[1].name);
                assert!(
                    top > bottom,
                    "{country}: {} ({top}) no supera a {} ({bottom})",
                    pair[0].name,
                    pair[1].name
                );
            }
        }
    }

    #[test]
    fn national_league_clubs_are_unique_and_have_squads() {
        let world = build_sample_world();
        let names: BTreeSet<&str> = world.teams.values().map(|team| team.name.as_str()).collect();
        assert_eq!(names.len(), world.teams.len(), "nombres de club repetidos");
        let mut seen = BTreeSet::new();
        let duplicates: Vec<&str> = world
            .teams
            .values()
            .map(|team| team.short_name.as_str())
            .filter(|short| !seen.insert(*short))
            .collect();
        assert!(duplicates.is_empty(), "siglas repetidas: {duplicates:?}");
        assert!(world
            .teams
            .values()
            .all(|team| team.squad.len() == SQUAD_POSITIONS.len()));
    }

    #[test]
    fn world_has_expected_teams_players_and_competitions() {
        use crate::league_data::{CUPS, LEAGUES};

        let world = build_sample_world();
        let expected_teams = CLUBS.len()
            + SEGUNDA_CLUBS.len()
            + TERCERA_CLUBS.len()
            + SELECTIONS.len()
            + LEAGUES.iter().map(|league| league.teams).sum::<usize>();
        assert_eq!(world.teams.len(), expected_teams);
        assert_eq!(
            world.players.len(),
            expected_teams * SQUAD_POSITIONS.len(),
            "cada club tiene un plantel completo"
        );

        let mut leagues = 0;
        let mut cups = 0;
        let mut others = 0;
        for competition in world.competitions.values() {
            match competition.kind {
                CompetitionKind::League => leagues += 1,
                CompetitionKind::Cup => cups += 1,
                _ => others += 1,
            }
        }
        // Liga Nacional de Ejemplo + Segunda + Tercera + las ligas nacionales.
        assert_eq!(leagues, 3 + LEAGUES.len());
        // Copa del Interior + Copa de Ascenso + las copas nacionales + la
        // Copa América (los torneos continentales de selecciones son copas).
        assert_eq!(cups, 3 + CUPS.len());
        // Supercopa de Ejemplo, Mundial y amistosos.
        assert_eq!(others, 3);
        assert_eq!(world.competitions.len(), leagues + cups + others);
    }

    #[test]
    fn every_team_has_a_full_squad_with_a_goalkeeper() {
        let world = build_sample_world();
        for team in world.teams.values() {
            assert_eq!(team.squad.len(), SQUAD_POSITIONS.len(), "{}", team.name);
            let players: Vec<&Player> = team
                .squad
                .iter()
                .filter_map(|id| world.player(*id))
                .collect();
            assert_eq!(
                players.len(),
                team.squad.len(),
                "{} tiene jugadores inexistentes",
                team.name
            );
            assert!(
                players.iter().any(|player| player.position.is_goalkeeper()),
                "{} no tiene arquero",
                team.name
            );
            assert!(
                players.iter().all(|player| player.team == Some(team.id)),
                "{} tiene jugadores de otro equipo",
                team.name
            );
            let numbers: BTreeSet<u8> = players.iter().map(|player| player.number).collect();
            assert_eq!(numbers.len(), players.len(), "{} repite números", team.name);
        }
    }

    #[test]
    fn every_team_has_thirty_players_with_at_least_three_goalkeepers() {
        let world = build_sample_world();
        for team in world.teams.values() {
            assert_eq!(team.squad.len(), 30, "{}: {} jugadores", team.name, team.squad.len());
            let players: Vec<&Player> = team
                .squad
                .iter()
                .filter_map(|id| world.player(*id))
                .collect();
            assert_eq!(players.len(), team.squad.len(), "{} tiene jugadores inexistentes", team.name);

            let goalkeepers = players
                .iter()
                .filter(|player| player.position.is_goalkeeper())
                .count();
            assert!(goalkeepers >= 3, "{}: sólo {goalkeepers} arqueros", team.name);

            // Sin jugadores duplicados: el plantel no repite ids ni dorsales y
            // cada jugador pertenece a este equipo.
            let unique_ids: BTreeSet<PlayerId> = team.squad.iter().copied().collect();
            assert_eq!(unique_ids.len(), team.squad.len(), "{} repite jugadores", team.name);
            let unique_numbers: BTreeSet<u8> = players.iter().map(|player| player.number).collect();
            assert_eq!(unique_numbers.len(), players.len(), "{} repite dorsales", team.name);
            assert!(
                players.iter().all(|player| player.team == Some(team.id)),
                "{} tiene jugadores de otro equipo",
                team.name
            );
        }
    }

    #[test]
    fn squad_position_distribution_is_balanced_and_covers_every_position() {
        let world = build_sample_world();
        let team = world.teams.values().next().expect("hay equipos");
        let players: Vec<&Player> = team
            .squad
            .iter()
            .filter_map(|id| world.player(*id))
            .collect();

        let mut by_line = [0usize; 4];
        for player in &players {
            let index = match player.position.line() {
                PositionLine::Goalkeeper => 0,
                PositionLine::Defense => 1,
                PositionLine::Midfield => 2,
                PositionLine::Attack => 3,
            };
            by_line[index] += 1;
        }
        assert_eq!(by_line, [3, 8, 10, 9], "arqueros, defensores, medios y delanteros");

        let positions: BTreeSet<Position> = players.iter().map(|player| player.position).collect();
        let expected: BTreeSet<Position> = Position::ALL.iter().copied().collect();
        assert_eq!(positions, expected, "el plantel cubre todos los puestos");
    }

    #[test]
    fn thirty_player_squads_fit_the_competition_limits() {
        let world = build_sample_world();
        for competition in world.competitions.values() {
            assert!(
                competition.rules.max_squad >= 30,
                "{}: máximo {} no admite 30 jugadores",
                competition.name,
                competition.rules.max_squad
            );
            assert!(
                competition.rules.clamped_max_squad() >= 30,
                "{}: el tope acotado no admite 30 jugadores",
                competition.name
            );
        }
    }

    #[test]
    fn sample_world_builds_a_pyramid_without_warnings() {
        let mut world = build_sample_world();
        let report = crate::pyramid::build_pyramid(&mut world);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(world.validate().is_empty(), "{:?}", world.validate());
    }

    /// Marcador determinista del smoke test de temporada: la fuerza del plantel
    /// pesa, pero cualquier equipo puede ganar.
    fn simulated_score(home: u8, away: u8, seed: u64) -> (u8, u8) {
        let mut rng = Rng::new(seed ^ 0x5EED_2017);
        let edge = home as i32 - away as i32;
        let home_base = (2 + edge / 8).clamp(0, 5);
        let away_base = (2 - edge / 10).clamp(0, 5);
        let home_goals = (home_base + rng.range_u32(0, 2) as i32).clamp(0, 9) as u8;
        let away_goals = (away_base + rng.range_u32(0, 2) as i32).clamp(0, 9) as u8;
        (home_goals, away_goals)
    }

    /// Juega todos contra todos (tantas ruedas como el formato) y devuelve la
    /// cantidad de partidos disputados. No usa `rb-comp` ni `rb-sim`: rb-data no
    /// depende de ellos, así que es un smoke test propio del mundo ampliado.
    fn simulate_round_robin(
        strengths: &BTreeMap<TeamId, u8>,
        teams: &[TeamId],
        competition: CompetitionId,
        legs: usize,
    ) -> usize {
        let n = teams.len();
        assert!(n >= 2);
        let rounds = if n.is_multiple_of(2) { n - 1 } else { n };
        let mut order = teams.to_vec();
        let mut played = 0;
        for leg in 0..legs {
            for round in 0..rounds {
                for pair in 0..n / 2 {
                    let a = order[pair];
                    let b = order[n - 1 - pair];
                    let (home, away) = if leg % 2 == 0 { (a, b) } else { (b, a) };
                    let seed = competition.0 as u64
                        ^ (((leg * rounds + round) as u64) << 16)
                        ^ pair as u64;
                    let (home_goals, away_goals) =
                        simulated_score(strengths[&home], strengths[&away], seed);
                    assert!(home_goals <= 9 && away_goals <= 9);
                    played += 1;
                }
                if n > 2 {
                    order[1..].rotate_right(1);
                }
            }
        }
        played
    }

    #[test]
    fn full_season_simulation_plays_every_competition_without_panics() {
        let mut world = build_sample_world();
        let strengths: BTreeMap<TeamId, u8> = world
            .teams
            .values()
            .map(|team| (team.id, crate::pyramid::squad_strength(&world, team.id)))
            .collect();

        let ids: Vec<CompetitionId> = world.competitions.keys().copied().collect();
        let mut total_matches = 0usize;
        for id in ids {
            let competition = world.competition(id).unwrap();
            if competition.teams.len() < 2 {
                continue;
            }
            let unique: BTreeSet<TeamId> = competition.teams.iter().copied().collect();
            assert_eq!(
                unique.len(),
                competition.teams.len(),
                "{} repite equipos",
                competition.name
            );
            let legs = competition.format.legs.max(1) as usize;
            let n = competition.teams.len();
            let expected = n * (n - 1) / 2 * legs;
            let played = simulate_round_robin(&strengths, &competition.teams, id, legs);
            assert_eq!(played, expected, "{}", competition.name);
            total_matches += played;
        }
        // Con 26 países el calendario completo supera los diez mil partidos.
        assert!(total_matches > 10_000, "sólo {total_matches} partidos");

        // Cerrar la temporada: desarrollo, retiros y cantera de todos los clubes.
        let mut lifecycle = PlayerLifecycle::new(LifecycleConfig::standard());
        let report = lifecycle.advance_season(&mut world, 2027, &BTreeMap::new(), 38, 0x2017);
        assert!(!report.intakes.is_empty());
        assert!(world.validate().is_empty(), "{:?}", world.validate());
    }

    #[test]
    fn sample_players_have_coherent_secondary_positions() {
        let world = build_sample_world();
        let mut with_secondaries = 0;
        for player in world.players.values() {
            assert!(
                player.secondary_positions.len() <= crate::positions::GENERATED_SECONDARY_MAX,
                "{}: {:?}",
                player.name,
                player.secondary_positions
            );
            assert!(!player.secondary_positions.contains(&player.position));
            let mut unique = player.secondary_positions.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), player.secondary_positions.len(), "sin repetidas");
            for secondary in &player.secondary_positions {
                assert!(
                    crate::positions::coherent_positions(player.position).contains(secondary),
                    "{} ({:?}) no debería poder jugar de {secondary:?}",
                    player.name,
                    player.position
                );
                let factor = player.compatibility(*secondary);
                assert!(factor > 0.5 && factor < 1.0, "factor {factor}");
            }
            if player.position.is_goalkeeper() {
                assert!(player.secondary_positions.is_empty());
            }
            if !player.secondary_positions.is_empty() {
                with_secondaries += 1;
            }
        }
        assert!(with_secondaries > 0);
        assert!(with_secondaries < world.players.len(), "tiene que haber alguno sin secundarias");
    }

    #[test]
    fn secondary_positions_pass_only_changes_that_field() {
        let full = build_sample_world();
        let mut cleared = full.clone();
        for player in cleared.players.values_mut() {
            player.secondary_positions.clear();
        }
        let raw = build_sample_world_raw();

        // La pasada final no toca nada más: ids, nombres, atributos, equipos y
        // el resto del mundo quedan idénticos al armado con RNG.
        assert_eq!(cleared.players, raw.players);
        assert_eq!(cleared.teams, raw.teams);
        assert_eq!(cleared.competitions, raw.competitions);
        assert_eq!(cleared.meta, raw.meta);
        assert_eq!(cleared.settings, raw.settings);
        assert_eq!(cleared.physics, raw.physics);
        assert_eq!(cleared.next_team_id, raw.next_team_id);
        assert_eq!(cleared.next_player_id, raw.next_player_id);
        assert_eq!(cleared.next_competition_id, raw.next_competition_id);
        assert_eq!(
            cleared.players.keys().collect::<Vec<_>>(),
            raw.players.keys().collect::<Vec<_>>()
        );
    }
}
