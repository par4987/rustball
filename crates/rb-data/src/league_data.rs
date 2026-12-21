//! Ligas nacionales del mundo de ejemplo: 26 países con pirámide propia.
//!
//! Argentina, Brasil, Inglaterra, España, Italia, Alemania y Francia ya estaban
//! en el mundo original; la ampliación suma Escocia, Portugal, Países Bajos,
//! Bélgica, Turquía, México, Colombia, Uruguay, Paraguay, Perú, Ecuador, Chile
//! y Estados Unidos, y una segunda ampliación completa Sudamérica con Bolivia y
//! Venezuela y suma Suiza, Japón, Marruecos y Canadá. Cada país tiene primera y
//! segunda división (Argentina además una tercera) y su copa nacional.
//!
//! Todo es **propio**: los clubes no existen. Los nombres se combinan de forma
//! procedural con las listas de este módulo (prefijo + sufijo), las ciudades son
//! ciudades plausibles del país, los colores salen de una paleta fija y los
//! planteles los genera [`spawn_national_leagues`] con el RNG del mundo. Nada
//! sale de PES, Transfermarkt ni de clubes o jugadores reales.
//!
//! Niveles: 3 = primera de un país, 4 = segunda, 5 = tercera. Es el único rango
//! disponible: el mundo de ejemplo reserva el nivel 1 para su Liga Nacional y
//! el nivel 2 para los mundos de prueba que arman su propia segunda división
//! (hay tests de otros crates que dependen de eso). Compartir niveles entre
//! pirámides es a propósito: `rb-comp` empareja ligas consecutivas por nivel,
//! así que cada división queda conectada con la de al lado.

use std::collections::BTreeSet;

use rb_core::rng::Rng;

use crate::model::{Competition, CompetitionFormat, CompetitionKind, CompetitionRules, TeamId};
use crate::sample::{spawn_team, ClubSeed, SquadProfile, VARIED_FORMATIONS};
use crate::world::World;

/// Perfil de plantel de una división (se convierte en `SquadProfile`).
#[derive(Clone, Copy)]
pub(crate) struct ProfileSeed {
    pub age_min: u32,
    pub age_max: u32,
    pub attribute_bias: i32,
    pub specialty_chance: f32,
    pub budget_base: u32,
    pub budget_per_strength: u32,
}

/// Primera división: plantel experimentado y buen presupuesto.
const TOP_PROFILE: ProfileSeed = ProfileSeed {
    age_min: 18,
    age_max: 34,
    attribute_bias: 0,
    specialty_chance: 0.40,
    budget_base: 8_000,
    budget_per_strength: 400,
};

/// Segunda división: un escalón abajo en atributos y dinero.
const SECOND_PROFILE: ProfileSeed = ProfileSeed {
    age_min: 17,
    age_max: 33,
    attribute_bias: -3,
    specialty_chance: 0.30,
    budget_base: 3_000,
    budget_per_strength: 250,
};

/// Tercera división: canteras, planteles cortos y presupuesto mínimo.
const THIRD_PROFILE: ProfileSeed = ProfileSeed {
    age_min: 16,
    age_max: 31,
    attribute_bias: -7,
    specialty_chance: 0.35,
    budget_base: 1_200,
    budget_per_strength: 120,
};

/// Una liga nacional generada de forma procedural.
pub(crate) struct LeagueSeed {
    pub name: &'static str,
    pub short_name: &'static str,
    pub country: &'static str,
    pub level: u8,
    pub reputation: u8,
    pub teams: usize,
    /// Fuerza del club más fuerte y del más débil de la división.
    pub strength_top: u8,
    pub strength_bottom: u8,
    /// Ruedas de la liga (2 = ida y vuelta).
    pub legs: u8,
    pub profile: ProfileSeed,
    pub prefixes: &'static [&'static str],
    pub suffixes: &'static [&'static str],
    pub cities: &'static [&'static str],
    pub first_names: &'static [&'static str],
    pub last_names: &'static [&'static str],
}

/// Copa nacional de un país.
pub(crate) struct CupSeed {
    pub name: &'static str,
    pub short_name: &'static str,
    pub country: &'static str,
    pub reputation: u8,
    /// Tope de participantes (se toman de las ligas del país, de primera abajo).
    pub max_teams: usize,
}

// ---------------------------------------------------------------------------
// Paleta y nombres de estadio (compartidos)
// ---------------------------------------------------------------------------

/// Pares (primario, secundario) para los escudos procedurales.
const COLORS: &[(&str, &str)] = &[
    ("#C8102E", "#FFFFFF"),
    ("#003087", "#FFFFFF"),
    ("#111111", "#F2C300"),
    ("#00A650", "#FFFFFF"),
    ("#7A1FA2", "#FFD100"),
    ("#E30613", "#111111"),
    ("#0055A4", "#E30613"),
    ("#F57F17", "#1A1A1A"),
    ("#0B6E4F", "#FFFFFF"),
    ("#8D6E63", "#212121"),
    ("#283593", "#FFD600"),
    ("#B71C1C", "#FFD600"),
    ("#00838F", "#FFFFFF"),
    ("#4A148C", "#FFFFFF"),
    ("#FF6B00", "#1A1A1A"),
    ("#1B5E20", "#FFEB3B"),
];

const STADIUM_PREFIXES: &[&str] = &["Estadio", "Arena", "Parque", "Coliseo", "Campo"];

const STADIUM_SUFFIXES: &[&str] = &[
    "del Norte",
    "del Sur",
    "del Este",
    "del Oeste",
    "de la Ribera",
    "de la Cumbre",
    "del Puerto",
    "de la Llanura",
    "del Roble",
    "de los Pinos",
    "del Mirador",
    "de la Caldera",
    "del Alba",
    "de la Estrella",
    "del Molino",
    "de la Fuente",
    "del Horizonte",
    "de la Bahía",
    "del Valle",
    "de la Costa",
    "del Encuentro",
    "de la Ría",
    "del Robledal",
    "de la Arena",
];

// ---------------------------------------------------------------------------
// Argentina
// ---------------------------------------------------------------------------

const ARG_PREFIXES: &[&str] = &[
    "Deportivo",
    "Sportivo",
    "Unión",
    "Ferroviario",
    "Defensores",
    "Náutico",
    "Estudiantes",
    "Central",
    "Independiente",
    "Alianza",
    "Argentino",
    "Racing",
];

const ARG_SUFFIXES: &[&str] = &[
    "del Norte",
    "del Oeste",
    "del Este",
    "de la Pampa",
    "del Litoral",
    "de la Montaña",
    "del Puerto",
    "de la Estación",
    "del Parque",
    "de la Costa",
    "del Valle",
    "de la Frontera",
    "del Llano",
    "de los Andes",
    "del Río",
    "de la Llanura",
];

const ARG_CITIES: &[&str] = &[
    "Buenos Aires",
    "Rosario",
    "Mendoza",
    "La Plata",
    "Mar del Plata",
    "Salta",
    "San Miguel de Tucumán",
    "Santa Fe",
    "Paraná",
    "Bahía Blanca",
    "Neuquén",
    "San Juan",
    "Resistencia",
    "Santiago del Estero",
    "San Salvador de Jujuy",
    "Río Cuarto",
    "Comodoro Rivadavia",
    "Tandil",
    "Olavarría",
    "Posadas",
    "San Luis",
    "Rafaela",
    "Pergamino",
    "Villa María",
];

const ARG_FIRST_NAMES: &[&str] = &[
    "Agustín",
    "Bautista",
    "Ciro",
    "Dante",
    "Emanuel",
    "Facundo",
    "Gonzalo",
    "Hernán",
    "Ignacio",
    "Joaquín",
    "Lisandro",
    "Matías",
    "Nahuel",
    "Octavio",
    "Pablo",
    "Ramiro",
    "Santiago",
    "Tomás",
    "Ulises",
    "Valentín",
    "Wenceslao",
    "Yamil",
    "Zacarías",
    "Emiliano",
];

const ARG_LAST_NAMES: &[&str] = &[
    "Aguirre", "Barrios", "Carrizo", "Díaz", "Escobar", "Ferreyra", "Gómez", "Herrera", "Ibarra",
    "Juárez", "Ledesma", "Molina", "Navarro", "Ortiz", "Pereyra", "Quiroga", "Ramírez", "Sosa",
    "Torres", "Urquiza", "Vega", "Wagner", "Yáñez", "Zárate",
];

// ---------------------------------------------------------------------------
// Brasil
// ---------------------------------------------------------------------------

const BRA_PREFIXES: &[&str] = &[
    "Sport",
    "Náutico",
    "União",
    "Fluvial",
    "Serrano",
    "Portuário",
    "Tropical",
    "Real",
];

const BRA_SUFFIXES: &[&str] = &[
    "do Sul",
    "da Serra",
    "do Litoral",
    "das Palmeiras",
    "do Cerrado",
    "da Baía",
    "do Vale",
    "da Mata",
    "do Rio",
    "do Planalto",
    "das Dunas",
    "da Costa",
];

const BRA_CITIES: &[&str] = &[
    "São Paulo",
    "Rio de Janeiro",
    "Belo Horizonte",
    "Porto Alegre",
    "Curitiba",
    "Salvador",
    "Recife",
    "Fortaleza",
    "Goiânia",
    "Manaus",
    "Natal",
    "Florianópolis",
    "Campinas",
    "Santos",
    "Vitória",
    "Uberlândia",
    "Londrina",
    "Joinville",
];

const BRA_FIRST_NAMES: &[&str] = &[
    "João",
    "Pedro",
    "Lucas",
    "Gabriel",
    "Rafael",
    "Bruno",
    "Thiago",
    "Matheus",
    "Felipe",
    "Gustavo",
    "Henrique",
    "Igor",
    "Jonas",
    "Kauã",
    "Leandro",
    "Murilo",
    "Nícolas",
    "Otávio",
    "Paulo",
    "Renan",
    "Samuel",
    "Vinícius",
    "Wesley",
    "Caio",
];

const BRA_LAST_NAMES: &[&str] = &[
    "Almeida",
    "Barbosa",
    "Cardoso",
    "Duarte",
    "Ferreira",
    "Gomes",
    "Lima",
    "Machado",
    "Nascimento",
    "Oliveira",
    "Pereira",
    "Ribeiro",
    "Santos",
    "Teixeira",
    "Vieira",
    "Rocha",
    "Mendes",
    "Araújo",
    "Costa",
    "Souza",
    "Batista",
    "Moreira",
    "Nunes",
    "Camargo",
];

// ---------------------------------------------------------------------------
// Inglaterra
// ---------------------------------------------------------------------------

const ENG_PREFIXES: &[&str] = &[
    "Valebrook",
    "Thornfield",
    "Ashwater",
    "Brayford",
    "Caldermoor",
    "Elmhurst",
    "Stanwick",
    "Kestrelwood",
];

const ENG_SUFFIXES: &[&str] = &[
    "United",
    "City",
    "Rovers",
    "Town",
    "Athletic",
    "Wanderers",
    "Albion",
    "Forest",
    "County",
    "Park",
];

const ENG_CITIES: &[&str] = &[
    "Londres",
    "Manchester",
    "Birmingham",
    "Liverpool",
    "Leeds",
    "Sheffield",
    "Bristol",
    "Newcastle",
    "Nottingham",
    "Leicester",
    "Southampton",
    "Brighton",
    "Coventry",
    "Sunderland",
    "Reading",
    "Oxford",
    "Cambridge",
    "Norwich",
    "Derby",
    "Hull",
];

const ENG_FIRST_NAMES: &[&str] = &[
    "Oliver", "Harry", "Jack", "George", "Charlie", "Thomas", "Jacob", "Alfie", "Freddie", "Oscar",
    "Leo", "Arthur", "Joseph", "Edward", "Samuel", "Henry", "William", "James", "Daniel", "Lewis",
    "Ethan", "Noah", "Callum", "Reece",
];

const ENG_LAST_NAMES: &[&str] = &[
    "Smith", "Walker", "Taylor", "Brown", "Wilson", "Evans", "Thomas", "Roberts", "Johnson",
    "White", "Wright", "Green", "Hall", "Wood", "Clarke", "Jackson", "Turner", "Hill", "Baker",
    "Ward", "Cooper", "Hughes", "Bennett", "Foster",
];

// ---------------------------------------------------------------------------
// España
// ---------------------------------------------------------------------------

const ESP_PREFIXES: &[&str] = &[
    "CD",
    "Real",
    "Unión",
    "Racing",
    "Sporting",
    "Deportivo",
    "Club",
    "AD",
];

const ESP_SUFFIXES: &[&str] = &[
    "Valdoro",
    "Monteverde",
    "Peñalta",
    "Riahonda",
    "Castroflor",
    "Torreluz",
    "Almendral",
    "Sierrablanca",
    "Bocanegra",
    "Cantalobos",
];

const ESP_CITIES: &[&str] = &[
    "Madrid",
    "Barcelona",
    "Valencia",
    "Sevilla",
    "Bilbao",
    "Zaragoza",
    "Málaga",
    "Murcia",
    "Palma",
    "Vigo",
    "La Coruña",
    "Gijón",
    "Granada",
    "Valladolid",
    "San Sebastián",
    "Santander",
    "Oviedo",
    "Almería",
    "Cádiz",
    "Salamanca",
];

const ESP_FIRST_NAMES: &[&str] = &[
    "Álvaro", "Iker", "Pablo", "Sergio", "Adrián", "Bruno", "Carlos", "Diego", "Eduardo",
    "Fernando", "Gonzalo", "Hugo", "Ignacio", "Javier", "Luis", "Marcos", "Nicolás", "Óscar",
    "Raúl", "Rubén", "Santiago", "Tomás", "Víctor", "Mateo",
];

const ESP_LAST_NAMES: &[&str] = &[
    "García",
    "Martínez",
    "López",
    "Sánchez",
    "Pérez",
    "Gómez",
    "Fernández",
    "Ruiz",
    "Díaz",
    "Moreno",
    "Álvarez",
    "Romero",
    "Alonso",
    "Gutiérrez",
    "Navarro",
    "Torres",
    "Domínguez",
    "Vázquez",
    "Ramos",
    "Gil",
    "Serrano",
    "Molina",
    "Castro",
    "Ortega",
];

// ---------------------------------------------------------------------------
// Italia
// ---------------------------------------------------------------------------

const ITA_PREFIXES: &[&str] = &["AC", "US", "Calcio", "SS", "FC", "AS"];

const ITA_SUFFIXES: &[&str] = &[
    "Valnera",
    "Montedoro",
    "Riosalda",
    "Roccanera",
    "Pievesalda",
    "Torrabbia",
    "Castelbruno",
    "Valverde",
    "Montealto",
    "Rivabella",
];

const ITA_CITIES: &[&str] = &[
    "Roma",
    "Milán",
    "Turín",
    "Nápoles",
    "Florencia",
    "Bolonia",
    "Génova",
    "Palermo",
    "Bari",
    "Verona",
    "Catania",
    "Cagliari",
    "Parma",
    "Údine",
    "Lecce",
    "Brescia",
    "Perugia",
    "Ancona",
    "Salerno",
    "Pescara",
];

const ITA_FIRST_NAMES: &[&str] = &[
    "Lorenzo",
    "Matteo",
    "Alessandro",
    "Marco",
    "Davide",
    "Federico",
    "Gabriele",
    "Luca",
    "Simone",
    "Tommaso",
    "Andrea",
    "Riccardo",
    "Stefano",
    "Nicolò",
    "Pietro",
    "Enrico",
    "Fabio",
    "Giulio",
    "Leonardo",
    "Massimo",
    "Paolo",
    "Salvatore",
    "Vincenzo",
    "Edoardo",
];

const ITA_LAST_NAMES: &[&str] = &[
    "Rossi", "Russo", "Ferrari", "Esposito", "Bianchi", "Romano", "Colombo", "Ricci", "Marino",
    "Greco", "Bruno", "Gallo", "Conti", "De Luca", "Mancini", "Costa", "Giordano", "Rizzo",
    "Lombardi", "Moretti", "Barone", "Fontana", "Santoro", "Mariani",
];

// ---------------------------------------------------------------------------
// Alemania
// ---------------------------------------------------------------------------

const ALE_PREFIXES: &[&str] = &["FC", "SV", "TSV", "VfB", "SC", "SpVgg"];

const ALE_SUFFIXES: &[&str] = &[
    "Bergental",
    "Moorbach",
    "Felsenau",
    "Lindenhof",
    "Sonnenberg",
    "Eichwald",
    "Talheim",
    "Wolkenstein",
    "Rheinfeld",
    "Hohenbrunn",
];

const ALE_CITIES: &[&str] = &[
    "Berlín",
    "Múnich",
    "Hamburgo",
    "Colonia",
    "Fráncfort",
    "Stuttgart",
    "Düsseldorf",
    "Leipzig",
    "Dortmund",
    "Essen",
    "Bremen",
    "Dresde",
    "Hanóver",
    "Núremberg",
    "Bochum",
    "Bielefeld",
    "Maguncia",
    "Kiel",
    "Augsburgo",
    "Friburgo",
];

const ALE_FIRST_NAMES: &[&str] = &[
    "Lukas",
    "Jonas",
    "Leon",
    "Felix",
    "Maximilian",
    "Paul",
    "Elias",
    "Noah",
    "Ben",
    "Finn",
    "Julian",
    "Moritz",
    "Niklas",
    "Tim",
    "Jan",
    "Florian",
    "Dominik",
    "Sebastian",
    "Tobias",
    "Marvin",
    "Erik",
    "Simon",
    "Kai",
    "Nico",
];

const ALE_LAST_NAMES: &[&str] = &[
    "Müller",
    "Schmidt",
    "Schneider",
    "Fischer",
    "Weber",
    "Meyer",
    "Wagner",
    "Becker",
    "Schulz",
    "Hoffmann",
    "Koch",
    "Bauer",
    "Richter",
    "Klein",
    "Wolf",
    "Schröder",
    "Neumann",
    "Braun",
    "Krüger",
    "Hartmann",
    "Lange",
    "Werner",
    "Krause",
    "Lehmann",
];

// ---------------------------------------------------------------------------
// Francia
// ---------------------------------------------------------------------------

const FRA_PREFIXES: &[&str] = &["AS", "FC", "Olympique", "US", "Stade", "AC"];

const FRA_SUFFIXES: &[&str] = &[
    "Valmure",
    "Roqueblanc",
    "Montfleur",
    "Aubemer",
    "Clairval",
    "Vergerive",
    "Beaupré",
    "Sainte-Rive",
    "Verdier",
    "Fontmerle",
];

const FRA_CITIES: &[&str] = &[
    "París",
    "Marsella",
    "Lyon",
    "Toulouse",
    "Niza",
    "Nantes",
    "Estrasburgo",
    "Montpellier",
    "Burdeos",
    "Lille",
    "Rennes",
    "Reims",
    "Saint-Étienne",
    "Toulon",
    "Grenoble",
    "Dijon",
    "Angers",
    "Nîmes",
    "El Havre",
    "Clermont-Ferrand",
];

const FRA_FIRST_NAMES: &[&str] = &[
    "Hugo", "Lucas", "Nathan", "Théo", "Louis", "Jules", "Gabriel", "Raphaël", "Arthur", "Ethan",
    "Enzo", "Maxime", "Antoine", "Clément", "Baptiste", "Julien", "Mathis", "Noé", "Thibault",
    "Alexis", "Romain", "Quentin", "Yanis", "Sacha",
];

const FRA_LAST_NAMES: &[&str] = &[
    "Dubois", "Martin", "Bernard", "Petit", "Robert", "Richard", "Durand", "Moreau", "Laurent",
    "Simon", "Lefèvre", "Michel", "Garcia", "David", "Bertrand", "Roux", "Thomas", "Fournier",
    "Girard", "Lambert", "Bonnet", "Fontaine", "Rousseau", "Vincent",
];

// ---------------------------------------------------------------------------
// Escocia
// ---------------------------------------------------------------------------

const SCO_PREFIXES: &[&str] = &[
    "Caledonian",
    "Highland",
    "Lochside",
    "Glenmore",
    "Strathmore",
    "Dunvegan",
    "Kilbride",
    "Braemore",
    "Heatherdale",
    "Cairnwood",
];

const SCO_SUFFIXES: &[&str] = &[
    "United",
    "Athletic",
    "Rovers",
    "City",
    "Wanderers",
    "Albion",
    "County",
    "Forest",
    "Harbour",
    "Thistle",
];

const SCO_CITIES: &[&str] = &[
    "Edimburgo",
    "Glasgow",
    "Aberdeen",
    "Dundee",
    "Inverness",
    "Perth",
    "Stirling",
    "Paisley",
    "Kilmarnock",
    "Motherwell",
    "Falkirk",
    "Ayr",
    "Kirkcaldy",
    "Greenock",
    "Livingston",
    "Hamilton",
];

const SCO_FIRST_NAMES: &[&str] = &[
    "Angus",
    "Brodie",
    "Callum",
    "Douglas",
    "Ewan",
    "Fergus",
    "Gordon",
    "Hamish",
    "Iain",
    "Jamie",
    "Keir",
    "Lachlan",
    "Malcolm",
    "Niall",
    "Owen",
    "Rory",
    "Struan",
    "Tavish",
    "William",
    "Craig",
    "Duncan",
    "Finn",
    "Gavin",
    "Alasdair",
];

const SCO_LAST_NAMES: &[&str] = &[
    "Campbell",
    "Fraser",
    "Grant",
    "Henderson",
    "MacLeod",
    "Murray",
    "Ross",
    "Sinclair",
    "Stewart",
    "Sutherland",
    "Wallace",
    "Young",
    "Boyd",
    "Cameron",
    "Douglas",
    "Ferguson",
    "Graham",
    "Kerr",
    "MacIntyre",
    "Munro",
    "Buchanan",
    "Hamilton",
    "Mackay",
    "Ramsay",
];

// ---------------------------------------------------------------------------
// Portugal
// ---------------------------------------------------------------------------

const POR_PREFIXES: &[&str] = &[
    "Clube",
    "Sporting",
    "Real",
    "Académico",
    "Náutico",
    "Vitória",
    "União",
    "Atlântico",
    "Estrela",
    "Ribeirinha",
];

const POR_SUFFIXES: &[&str] = &[
    "de Lisvale",
    "do Marques",
    "de Aveira",
    "da Serra Nova",
    "do Vale Claro",
    "de Pedraverde",
    "do Castelejo",
    "de Fontoura",
    "da Ribeira Alta",
    "de Monteclaro",
];

const POR_CITIES: &[&str] = &[
    "Lisboa",
    "Oporto",
    "Braga",
    "Coímbra",
    "Aveiro",
    "Faro",
    "Funchal",
    "Évora",
    "Guimarães",
    "Setúbal",
    "Leiría",
    "Viseo",
    "Santarém",
    "Portimão",
    "Braganza",
    "Beja",
];

const POR_FIRST_NAMES: &[&str] = &[
    "Afonso",
    "André",
    "Bruno",
    "Diogo",
    "Duarte",
    "Filipe",
    "Gonçalo",
    "Hugo",
    "João",
    "Luís",
    "Martim",
    "Miguel",
    "Nuno",
    "Pedro",
    "Rafael",
    "Rui",
    "Simão",
    "Tiago",
    "Tomás",
    "Vasco",
    "Vicente",
    "Alexandre",
    "António",
    "Daniel",
];

const POR_LAST_NAMES: &[&str] = &[
    "Almeida",
    "Barros",
    "Carvalho",
    "Costa",
    "Dias",
    "Fernandes",
    "Ferreira",
    "Fonseca",
    "Gomes",
    "Lopes",
    "Marques",
    "Martins",
    "Mendes",
    "Moreira",
    "Neves",
    "Oliveira",
    "Pereira",
    "Pinto",
    "Ribeiro",
    "Rodrigues",
    "Silva",
    "Sousa",
    "Teixeira",
    "Vieira",
];

// ---------------------------------------------------------------------------
// Países Bajos
// ---------------------------------------------------------------------------

const NED_PREFIXES: &[&str] = &[
    "FC", "SC", "VV", "SV", "USV", "AVV", "DVV", "HFC", "RKSV", "ASV",
];

const NED_SUFFIXES: &[&str] = &[
    "Meerhout",
    "Zandvoorde",
    "Duinbeek",
    "Vaartdal",
    "Brakken",
    "Hondsdijk",
    "Klaverweide",
    "Noordbroek",
    "Zuiderheide",
    "Oostvaart",
    "Westerdijk",
    "Groenendal",
];

const NED_CITIES: &[&str] = &[
    "Ámsterdam",
    "Róterdam",
    "La Haya",
    "Utrecht",
    "Eindhoven",
    "Groninga",
    "Tilburgo",
    "Arnhem",
    "Breda",
    "Enschede",
    "Leeuwarden",
    "Maastricht",
    "Zwolle",
    "Dordrecht",
    "Leiden",
    "Haarlem",
];

const NED_FIRST_NAMES: &[&str] = &[
    "Daan",
    "Sem",
    "Luuk",
    "Bram",
    "Joris",
    "Stijn",
    "Thijs",
    "Ruben",
    "Timo",
    "Niels",
    "Sven",
    "Mika",
    "Joep",
    "Lars",
    "Jens",
    "Jesse",
    "Teun",
    "Wout",
    "Koen",
    "Pim",
    "Gijs",
    "Hidde",
    "Rik",
    "Tijn",
];

const NED_LAST_NAMES: &[&str] = &[
    "de Vries",
    "van Dijk",
    "Jansen",
    "Bakker",
    "Visser",
    "Smit",
    "Meijer",
    "de Boer",
    "Mulder",
    "Bos",
    "Vos",
    "Peters",
    "Hendriks",
    "van Leeuwen",
    "Dekker",
    "Brouwer",
    "de Wit",
    "Dijkstra",
    "Smits",
    "de Groot",
    "van den Berg",
    "Kok",
    "Jacobs",
    "Vermeulen",
];

// ---------------------------------------------------------------------------
// Bélgica
// ---------------------------------------------------------------------------

const BEL_PREFIXES: &[&str] = &[
    "Royal", "FC", "KV", "SC", "Union", "Sporting", "Racing", "Olympique", "Etoile", "Rapid",
];

const BEL_SUFFIXES: &[&str] = &[
    "Brugham",
    "Valkenrode",
    "Zonneveld",
    "Meerbeek",
    "Hazewinkel",
    "Klaverdal",
    "Wolvenberg",
    "Steenvoort",
    "Lindekouter",
    "Molenhoek",
    "Vlierbeek",
    "Dassenberg",
];

const BEL_CITIES: &[&str] = &[
    "Bruselas",
    "Amberes",
    "Gante",
    "Lieja",
    "Brujas",
    "Namur",
    "Lovaina",
    "Mons",
    "Aalst",
    "Malinas",
    "Kortrique",
    "Hasselt",
    "Ostende",
    "Tournai",
    "Genk",
    "Charleroi",
    "La Louvière",
    "Roeselare",
];

const BEL_FIRST_NAMES: &[&str] = &[
    "Lars",
    "Mathis",
    "Wout",
    "Jelle",
    "Arno",
    "Senne",
    "Milan",
    "Lowie",
    "Kobe",
    "Robbe",
    "Jonas",
    "Simon",
    "Louis",
    "Victor",
    "Martin",
    "Thomas",
    "Nicolas",
    "Maxime",
    "Julien",
    "Antoine",
    "Bram",
    "Gilles",
    "Emile",
    "Lucas",
];

const BEL_LAST_NAMES: &[&str] = &[
    "Peeters",
    "Janssens",
    "Maes",
    "Jacobs",
    "Mertens",
    "Willems",
    "Claes",
    "Goossens",
    "Wouters",
    "De Smet",
    "Dubois",
    "Lambert",
    "Dupont",
    "Martin",
    "Simon",
    "Laurent",
    "Leclercq",
    "Denis",
    "Van Damme",
    "Verhoeven",
    "De Clercq",
    "Michiels",
    "Aerts",
    "Hermans",
];

// ---------------------------------------------------------------------------
// Turquía
// ---------------------------------------------------------------------------

const TUR_PREFIXES: &[&str] = &[
    "Anadolu",
    "Yıldız",
    "Karadeniz",
    "Ege",
    "Akdeniz",
    "Boğaz",
    "Trakya",
    "Kapadokya",
    "Marmara",
    "Toros",
];

const TUR_SUFFIXES: &[&str] = &[
    "Spor",
    "FK",
    "Gücü",
    "Gençlik",
    "Yurdu",
    "SK",
    "Belediyespor",
    "İdman",
];

const TUR_CITIES: &[&str] = &[
    "Estambul",
    "Ankara",
    "Esmirna",
    "Bursa",
    "Antalya",
    "Adana",
    "Konya",
    "Gaziantep",
    "Trabzon",
    "Kayseri",
    "Samsun",
    "Denizli",
    "Eskişehir",
    "Mersin",
    "Diyarbakır",
    "Malatya",
];

const TUR_FIRST_NAMES: &[&str] = &[
    "Emre",
    "Mert",
    "Burak",
    "Can",
    "Deniz",
    "Efe",
    "Kaan",
    "Kerem",
    "Onur",
    "Serkan",
    "Tolga",
    "Uğur",
    "Yusuf",
    "Arda",
    "Berk",
    "Cem",
    "Hakan",
    "İlkay",
    "Ozan",
    "Volkan",
    "Cenk",
    "Baran",
    "Alper",
    "Selim",
];

const TUR_LAST_NAMES: &[&str] = &[
    "Yılmaz",
    "Kaya",
    "Demir",
    "Şahin",
    "Çelik",
    "Yıldız",
    "Aydın",
    "Öztürk",
    "Arslan",
    "Doğan",
    "Kılıç",
    "Aslan",
    "Çetin",
    "Kara",
    "Koç",
    "Kurt",
    "Özdemir",
    "Şimşek",
    "Polat",
    "Erdem",
    "Aktaş",
    "Güneş",
    "Bulut",
    "Tekin",
];

// ---------------------------------------------------------------------------
// México
// ---------------------------------------------------------------------------

const MEX_PREFIXES: &[&str] = &[
    "Club",
    "Deportivo",
    "Atlético",
    "Real",
    "Unión",
    "Sporting",
    "CF",
    "Ferroviario",
];

const MEX_SUFFIXES: &[&str] = &[
    "de Hidalgo",
    "de Jalisco",
    "del Bajío",
    "de Sonora",
    "de Yucatán",
    "de Oaxaca",
    "de Sinaloa",
    "de Michoacán",
    "del Golfo",
    "de la Frontera",
    "del Desierto",
    "de los Volcanes",
];

const MEX_CITIES: &[&str] = &[
    "Ciudad de México",
    "Guadalajara",
    "Monterrey",
    "Puebla",
    "Tijuana",
    "León",
    "Mérida",
    "Querétaro",
    "Toluca",
    "Ciudad Juárez",
    "Torreón",
    "Culiacán",
    "Veracruz",
    "Oaxaca",
    "Tuxtla Gutiérrez",
    "Mazatlán",
];

const MEX_FIRST_NAMES: &[&str] = &[
    "Alejandro",
    "Bruno",
    "Carlos",
    "Diego",
    "Emiliano",
    "Fernando",
    "Guillermo",
    "Héctor",
    "Iván",
    "Jorge",
    "Luis",
    "Marco",
    "Néstor",
    "Óscar",
    "Pablo",
    "Raúl",
    "Sergio",
    "Ulises",
    "Víctor",
    "Alonso",
    "Arturo",
    "Benjamín",
    "Cristóbal",
    "Gerardo",
];

const MEX_LAST_NAMES: &[&str] = &[
    "Hernández",
    "García",
    "Martínez",
    "López",
    "González",
    "Pérez",
    "Rodríguez",
    "Sánchez",
    "Ramírez",
    "Cruz",
    "Flores",
    "Gómez",
    "Morales",
    "Vázquez",
    "Jiménez",
    "Reyes",
    "Torres",
    "Mendoza",
    "Aguilar",
    "Ortiz",
    "Chávez",
    "Domínguez",
    "Rivera",
    "Salazar",
];

// ---------------------------------------------------------------------------
// Colombia
// ---------------------------------------------------------------------------

const COL_PREFIXES: &[&str] = &[
    "Deportivo",
    "Atlético",
    "Club",
    "Unión",
    "Real",
    "Sporting",
    "Cafetero",
    "Andino",
    "Llanero",
    "Caribe",
];

const COL_SUFFIXES: &[&str] = &[
    "del Magdalena",
    "de Antioquia",
    "del Pacífico",
    "de los Llanos",
    "del Caribe",
    "de Nariño",
    "del Cauca",
    "de Caldas",
    "del Tolima",
    "de la Sabana",
    "del Meta",
    "de Santander",
];

const COL_CITIES: &[&str] = &[
    "Bogotá",
    "Medellín",
    "Cali",
    "Barranquilla",
    "Cartagena",
    "Bucaramanga",
    "Cúcuta",
    "Pereira",
    "Santa Marta",
    "Manizales",
    "Ibagué",
    "Pasto",
    "Neiva",
    "Villavicencio",
    "Armenia",
    "Montería",
];

const COL_FIRST_NAMES: &[&str] = &[
    "Andrés",
    "Camilo",
    "Daniel",
    "Esteban",
    "Felipe",
    "Gustavo",
    "Jhon",
    "Juan",
    "Julián",
    "Mateo",
    "Nicolás",
    "Óscar",
    "Santiago",
    "Sebastián",
    "Steven",
    "Wilson",
    "Bryan",
    "Duván",
    "Éder",
    "Javier",
    "Kevin",
    "Miguel",
    "Róbinson",
    "Jairo",
];

const COL_LAST_NAMES: &[&str] = &[
    "Rodríguez",
    "Gómez",
    "Muñoz",
    "Martínez",
    "García",
    "López",
    "Hernández",
    "Ramírez",
    "Torres",
    "Díaz",
    "Sánchez",
    "Rojas",
    "Moreno",
    "Jiménez",
    "Cárdenas",
    "Vargas",
    "Castaño",
    "Osorio",
    "Quintero",
    "Zapata",
    "Guzmán",
    "Salazar",
    "Arias",
    "Correa",
];

// ---------------------------------------------------------------------------
// Uruguay
// ---------------------------------------------------------------------------

const URU_PREFIXES: &[&str] = &[
    "Club",
    "Atlético",
    "Unión",
    "Sportivo",
    "Náutico",
    "Ferroviario",
    "Racing",
    "Central",
];

const URU_SUFFIXES: &[&str] = &[
    "del Plata",
    "de la Rambla",
    "del Cerro",
    "del Prado",
    "de la Aguada",
    "del Cordón",
    "de Malvín",
    "del Parque",
    "de la Unión",
    "del Este",
    "del Oeste",
    "del Sur",
];

const URU_CITIES: &[&str] = &[
    "Montevideo",
    "Salto",
    "Paysandú",
    "Rivera",
    "Maldonado",
    "Tacuarembó",
    "Melo",
    "Mercedes",
    "Artigas",
    "Durazno",
    "Florida",
    "Colonia del Sacramento",
    "Rocha",
    "San José de Mayo",
    "Treinta y Tres",
    "Canelones",
];

const URU_FIRST_NAMES: &[&str] = &[
    "Agustín",
    "Bruno",
    "Camilo",
    "Diego",
    "Emiliano",
    "Facundo",
    "Gonzalo",
    "Joaquín",
    "Leandro",
    "Martín",
    "Matías",
    "Nicolás",
    "Rodrigo",
    "Santiago",
    "Sebastián",
    "Thiago",
    "Valentín",
    "Enzo",
    "Franco",
    "Germán",
    "Ignacio",
    "Julián",
    "Lucas",
    "Mauro",
];

const URU_LAST_NAMES: &[&str] = &[
    "Rodríguez",
    "Suárez",
    "Silva",
    "Pereira",
    "Cabrera",
    "Olivera",
    "Núñez",
    "Varela",
    "González",
    "Fernández",
    "Martínez",
    "López",
    "Sosa",
    "Techera",
    "Barrios",
    "Acosta",
    "Aguirre",
    "Alonso",
    "Álvarez",
    "Blanco",
    "Correa",
    "Etcheverry",
    "Ibáñez",
    "Machado",
];

// ---------------------------------------------------------------------------
// Paraguay
// ---------------------------------------------------------------------------

const PAR_PREFIXES: &[&str] = &[
    "Club",
    "Deportivo",
    "Sportivo",
    "Unión",
    "Atlético",
    "Real",
    "Ferroviario",
    "Náutico",
];

const PAR_SUFFIXES: &[&str] = &[
    "del Este",
    "del Chaco",
    "del Guairá",
    "de la Cordillera",
    "del Paraná",
    "del Pilcomayo",
    "de los Cerros",
    "del Lago",
    "de la Tierra Roja",
    "del Yvyraty",
    "del Ka'aguy",
    "del Alto Paraná",
];

const PAR_CITIES: &[&str] = &[
    "Asunción",
    "Ciudad del Este",
    "Encarnación",
    "Luque",
    "San Lorenzo",
    "Capiatá",
    "Lambaré",
    "Fernando de la Mora",
    "Limpio",
    "Ñemby",
    "Itauguá",
    "Mariano Roque Alonso",
    "Pedro Juan Caballero",
    "Villa Elisa",
    "Concepción",
    "Villarrica",
];

const PAR_FIRST_NAMES: &[&str] = &[
    "Alejandro",
    "Benjamín",
    "Carlos",
    "Diego",
    "Édgar",
    "Fabián",
    "Gustavo",
    "Hugo",
    "Iván",
    "Jorge",
    "Julio",
    "Lucas",
    "Marcelo",
    "Miguel",
    "Néstor",
    "Óscar",
    "Ramón",
    "Rodrigo",
    "Sergio",
    "Ulises",
    "Blas",
    "Derlis",
    "Hernán",
    "Osvaldo",
];

const PAR_LAST_NAMES: &[&str] = &[
    "González",
    "Benítez",
    "Martínez",
    "López",
    "Giménez",
    "Duarte",
    "Ramírez",
    "Villalba",
    "Cáceres",
    "Ayala",
    "Ortiz",
    "Fernández",
    "Bogado",
    "Ovelar",
    "Rojas",
    "Acosta",
    "Romero",
    "Sosa",
    "Aquino",
    "Vera",
    "Villasanti",
    "Cubas",
    "Alonso",
    "Sanabria",
];

// ---------------------------------------------------------------------------
// Perú
// ---------------------------------------------------------------------------

const PER_PREFIXES: &[&str] = &[
    "Club",
    "Deportivo",
    "Sporting",
    "Unión",
    "Atlético",
    "Real",
    "Asociación",
    "Estudiantil",
    "Cultural",
    "Ferroviario",
];

const PER_SUFFIXES: &[&str] = &[
    "del Callao",
    "de Arequipa",
    "del Cusco",
    "de Trujillo",
    "del Altiplano",
    "de la Selva",
    "del Pacífico",
    "de Lima",
    "de Piura",
    "del Norte",
    "del Sur",
    "de los Andes",
];

const PER_CITIES: &[&str] = &[
    "Lima",
    "Arequipa",
    "Trujillo",
    "Chiclayo",
    "Cusco",
    "Piura",
    "Iquitos",
    "Huancayo",
    "Tacna",
    "Puno",
    "Juliaca",
    "Ayacucho",
    "Cajamarca",
    "Chimbote",
    "Huánuco",
    "Tumbes",
];

const PER_FIRST_NAMES: &[&str] = &[
    "Alonso",
    "Bruno",
    "Carlos",
    "Diego",
    "Eduardo",
    "Fernando",
    "Giancarlo",
    "Hugo",
    "Iván",
    "José",
    "Luis",
    "Marco",
    "Néstor",
    "Óscar",
    "Pedro",
    "Renzo",
    "Sergio",
    "Teodoro",
    "Víctor",
    "Wilmer",
    "Aldair",
    "Cristian",
    "Jefferson",
    "Percy",
];

const PER_LAST_NAMES: &[&str] = &[
    "Quispe",
    "Mamani",
    "Flores",
    "Huamán",
    "Condori",
    "Chávez",
    "Sánchez",
    "Rojas",
    "Vásquez",
    "Ramos",
    "Castillo",
    "Mendoza",
    "Paredes",
    "Cayetano",
    "Gonzales",
    "Rodríguez",
    "Torres",
    "Yupanqui",
    "Apaza",
    "Cusi",
    "Sotomayor",
    "Farfán",
    "Guerrero",
    "Palacios",
];

// ---------------------------------------------------------------------------
// Ecuador
// ---------------------------------------------------------------------------

const ECU_PREFIXES: &[&str] = &[
    "Club",
    "Deportivo",
    "Unión",
    "Atlético",
    "Real",
    "Sporting",
    "Ferroviario",
    "Estudiantil",
];

const ECU_SUFFIXES: &[&str] = &[
    "del Pacífico",
    "de la Sierra",
    "del Amazonas",
    "de Quito",
    "de Guayaquil",
    "de Cuenca",
    "del Chimborazo",
    "de los Andes",
    "del Trópico",
    "de la Costa",
    "del Oro",
    "de Esmeraldas",
];

const ECU_CITIES: &[&str] = &[
    "Quito",
    "Guayaquil",
    "Cuenca",
    "Santo Domingo",
    "Machala",
    "Manta",
    "Ambato",
    "Riobamba",
    "Loja",
    "Esmeraldas",
    "Ibarra",
    "Quevedo",
    "Portoviejo",
    "Tulcán",
    "Lago Agrio",
    "Salinas",
];

const ECU_FIRST_NAMES: &[&str] = &[
    "Andrés",
    "Byron",
    "Carlos",
    "Diego",
    "Edison",
    "Felipe",
    "Gustavo",
    "Hugo",
    "Iván",
    "Jhon",
    "Luis",
    "Marco",
    "Michael",
    "Nicolás",
    "Óscar",
    "Patricio",
    "Renato",
    "Segundo",
    "Xavier",
    "Ángel",
    "Bryan",
    "Darwin",
    "Erick",
    "Jonathan",
];

const ECU_LAST_NAMES: &[&str] = &[
    "Vera",
    "Zambrano",
    "Cedeño",
    "Mendoza",
    "Chávez",
    "Espinoza",
    "Guamán",
    "Paredes",
    "Ortiz",
    "Torres",
    "Castillo",
    "Rojas",
    "Mora",
    "Suárez",
    "Caicedo",
    "Macías",
    "Salazar",
    "Vásquez",
    "Freire",
    "Andrade",
    "Quintero",
    "Valencia",
    "Mina",
    "Preciado",
];

// ---------------------------------------------------------------------------
// Chile
// ---------------------------------------------------------------------------

const CHI_PREFIXES: &[&str] = &[
    "Club",
    "Deportivo",
    "Unión",
    "Atlético",
    "Real",
    "Sporting",
    "Ferroviario",
    "Andino",
    "Portuario",
    "Minero",
];

const CHI_SUFFIXES: &[&str] = &[
    "de Santiago",
    "del Biobío",
    "de Valparaíso",
    "del Maule",
    "de Atacama",
    "de la Araucanía",
    "del Sur",
    "del Norte",
    "de Chiloé",
    "de los Lagos",
    "del Desierto",
    "de la Frontera",
];

const CHI_CITIES: &[&str] = &[
    "Santiago",
    "Valparaíso",
    "Concepción",
    "La Serena",
    "Antofagasta",
    "Temuco",
    "Rancagua",
    "Talca",
    "Arica",
    "Chillán",
    "Iquique",
    "Puerto Montt",
    "Coquimbo",
    "Osorno",
    "Valdivia",
    "Punta Arenas",
];

const CHI_FIRST_NAMES: &[&str] = &[
    "Benjamín",
    "Cristián",
    "Diego",
    "Esteban",
    "Felipe",
    "Gonzalo",
    "Ignacio",
    "Javier",
    "Joaquín",
    "Lautaro",
    "Lucas",
    "Martín",
    "Matías",
    "Nicolás",
    "Pablo",
    "Rodrigo",
    "Sebastián",
    "Tomás",
    "Vicente",
    "Álvaro",
    "Camilo",
    "Facundo",
    "Marcelo",
    "Renato",
];

const CHI_LAST_NAMES: &[&str] = &[
    "González",
    "Muñoz",
    "Rojas",
    "Díaz",
    "Pérez",
    "Contreras",
    "Silva",
    "Martínez",
    "Sepúlveda",
    "Morales",
    "Rodríguez",
    "López",
    "Fuentes",
    "Hernández",
    "Torres",
    "Araya",
    "Flores",
    "Espinoza",
    "Valdés",
    "Castillo",
    "Soto",
    "Vargas",
    "Bravo",
    "Tapia",
];

// ---------------------------------------------------------------------------
// Estados Unidos
// ---------------------------------------------------------------------------

const USA_PREFIXES: &[&str] = &[
    "Inter",
    "Real",
    "Frontier",
    "Union",
    "Pacific",
    "Atlantic",
    "Great Lakes",
    "Heartland",
    "Coastal",
    "Metro",
];

const USA_SUFFIXES: &[&str] = &[
    "Bay",
    "City",
    "United",
    "SC",
    "FC",
    "Rovers",
    "Athletic",
    "Wanderers",
    "Harbor",
    "Valley",
    "Ridge",
    "Park",
];

const USA_CITIES: &[&str] = &[
    "Nueva York",
    "Los Ángeles",
    "Chicago",
    "Houston",
    "Miami",
    "Seattle",
    "Denver",
    "Atlanta",
    "Dallas",
    "Boston",
    "Portland",
    "San Diego",
    "Phoenix",
    "Minneapolis",
    "Filadelfia",
    "Austin",
];

const USA_FIRST_NAMES: &[&str] = &[
    "Austin",
    "Brandon",
    "Cameron",
    "Devin",
    "Ethan",
    "Hunter",
    "Jacob",
    "Jordan",
    "Kyle",
    "Logan",
    "Mason",
    "Nathan",
    "Owen",
    "Preston",
    "Ryan",
    "Tyler",
    "Wyatt",
    "Zach",
    "Cole",
    "Jaden",
    "Connor",
    "Blake",
    "Gavin",
    "Trevor",
];

const USA_LAST_NAMES: &[&str] = &[
    "Johnson",
    "Williams",
    "Miller",
    "Davis",
    "Rodriguez",
    "Martinez",
    "Thompson",
    "Anderson",
    "Taylor",
    "Moore",
    "Jackson",
    "White",
    "Harris",
    "Clark",
    "Lewis",
    "Walker",
    "Hall",
    "Allen",
    "Young",
    "King",
    "Wright",
    "Scott",
    "Green",
    "Baker",
];

// ---------------------------------------------------------------------------
// Bolivia
// ---------------------------------------------------------------------------

const BOL_PREFIXES: &[&str] = &[
    "Club",
    "Deportivo",
    "Atlético",
    "Real",
    "Unión",
    "Nacional",
    "Independiente",
    "Sportivo",
    "Altiplano",
    "Andino",
];

const BOL_SUFFIXES: &[&str] = &[
    "del Illimani",
    "de la Puna",
    "del Titicaca",
    "de los Andes",
    "del Altiplano",
    "de la Selva",
    "del Chaco",
    "de la Quebrada",
    "del Beni",
    "de la Sierra",
];

const BOL_CITIES: &[&str] = &[
    "La Paz",
    "Santa Cruz",
    "Cochabamba",
    "Sucre",
    "Oruro",
    "Potosí",
    "Tarija",
    "El Alto",
    "Trinidad",
    "Montero",
    "Camiri",
    "Cobija",
    "Yacuiba",
    "Quillacollo",
    "Sacaba",
    "Warnes",
];

const BOL_FIRST_NAMES: &[&str] = &[
    "Álvaro",
    "Bruno",
    "César",
    "Diego",
    "Edwin",
    "Fabricio",
    "Gabriel",
    "Hernán",
    "Iván",
    "Javier",
    "Kevin",
    "Luis",
    "Marcelo",
    "Néstor",
    "Omar",
    "Pablo",
    "Ramiro",
    "Sergio",
    "Túpac",
    "Wilson",
    "Yerko",
    "Ronald",
    "Marcos",
    "Jhonny",
];

const BOL_LAST_NAMES: &[&str] = &[
    "Aguilar",
    "Aliaga",
    "Arce",
    "Barrientos",
    "Choque",
    "Céspedes",
    "Flores",
    "Gutiérrez",
    "Huanca",
    "Limpias",
    "Mamani",
    "Montaño",
    "Nogales",
    "Orellana",
    "Paz",
    "Quiroga",
    "Rojas",
    "Salazar",
    "Terceros",
    "Vargas",
    "Vaca",
    "Zeballos",
    "Justiniano",
    "Soria",
];

// ---------------------------------------------------------------------------
// Venezuela
// ---------------------------------------------------------------------------

const VEN_PREFIXES: &[&str] = &[
    "Deportivo",
    "Atlético",
    "Club",
    "Real",
    "Unión",
    "Nacional",
    "Sportivo",
    "Caribe",
    "Llanero",
    "Independiente",
];

const VEN_SUFFIXES: &[&str] = &[
    "del Ávila",
    "del Orinoco",
    "de los Llanos",
    "del Lago",
    "de la Costa",
    "del Sur",
    "del Centro",
    "de la Frontera",
    "del Valle",
    "de la Sabana",
];

const VEN_CITIES: &[&str] = &[
    "Caracas",
    "Maracaibo",
    "Valencia",
    "Barquisimeto",
    "Maracay",
    "Mérida",
    "Ciudad Guayana",
    "San Cristóbal",
    "Puerto La Cruz",
    "Maturín",
    "Coro",
    "Cumaná",
    "Barinas",
    "Cabimas",
    "Los Teques",
    "El Tigre",
];

const VEN_FIRST_NAMES: &[&str] = &[
    "Alejandro",
    "Carlos",
    "Daniel",
    "Eduardo",
    "Félix",
    "Gustavo",
    "Héctor",
    "Iván",
    "Jesús",
    "José",
    "Luis",
    "Miguel",
    "Nelson",
    "Oswaldo",
    "Pedro",
    "Rafael",
    "Ricardo",
    "Samuel",
    "Tomás",
    "Víctor",
    "Yohan",
    "Ángel",
    "Jhon",
    "Wuilker",
];

const VEN_LAST_NAMES: &[&str] = &[
    "Aponte",
    "Benítez",
    "Blanco",
    "Cabrera",
    "Castillo",
    "Chávez",
    "Contreras",
    "Díaz",
    "Escalona",
    "Fernández",
    "García",
    "González",
    "Guerrero",
    "Hernández",
    "Linares",
    "Marcano",
    "Mendoza",
    "Moreno",
    "Navarro",
    "Ochoa",
    "Pérez",
    "Rivas",
    "Rondón",
    "Salazar",
];

// ---------------------------------------------------------------------------
// Suiza
// ---------------------------------------------------------------------------

const SUI_PREFIXES: &[&str] = &[
    "FC",
    "SC",
    "AC",
    "US",
    "Sport",
    "Racing",
    "Union",
    "Nord",
    "Helvetia",
    "Alpen",
];

const SUI_SUFFIXES: &[&str] = &[
    "Alpenblick",
    "Seeburg",
    "Talhof",
    "Bergdorf",
    "Rheinfeld",
    "Gletscher",
    "Seetal",
    "Nordhorn",
    "Südpark",
    "Urwald",
];

const SUI_CITIES: &[&str] = &[
    "Zúrich",
    "Basilea",
    "Ginebra",
    "Berna",
    "Lausana",
    "Lucerna",
    "San Galo",
    "Lugano",
    "Biel",
    "Winterthur",
    "Friburgo",
    "Coira",
    "Sion",
    "Neuchâtel",
    "Schaffhausen",
    "Aarau",
];

const SUI_FIRST_NAMES: &[&str] = &[
    "Andreas",
    "Beat",
    "Christian",
    "Daniel",
    "Elias",
    "Fabian",
    "Gian",
    "Hans",
    "Ivan",
    "Jonas",
    "Lukas",
    "Marco",
    "Nico",
    "Oliver",
    "Pascal",
    "Reto",
    "Samuel",
    "Thomas",
    "Urs",
    "Valentin",
    "Yannick",
    "Simon",
    "Matthias",
    "Noah",
];

const SUI_LAST_NAMES: &[&str] = &[
    "Aebi",
    "Bachmann",
    "Brun",
    "Frei",
    "Gerber",
    "Huber",
    "Keller",
    "Lehmann",
    "Meier",
    "Moser",
    "Müller",
    "Roth",
    "Schmid",
    "Steiner",
    "Vogel",
    "Weber",
    "Widmer",
    "Ziegler",
    "Baumann",
    "Hess",
    "Kaufmann",
    "Lüthi",
    "Suter",
    "Berger",
];

// ---------------------------------------------------------------------------
// Japón
// ---------------------------------------------------------------------------

const JPN_PREFIXES: &[&str] = &[
    "Kaze",
    "Sakura",
    "Asahi",
    "Yamato",
    "Hikari",
    "Fuji",
    "Tsubame",
    "Nami",
    "Hoshi",
    "Kumo",
];

const JPN_SUFFIXES: &[&str] = &[
    "United",
    "Athletic",
    "SC",
    "Rovers",
    "Wings",
    "City",
    "Pride",
    "Spirit",
    "Sky",
    "Zen",
];

const JPN_CITIES: &[&str] = &[
    "Tokio",
    "Osaka",
    "Yokohama",
    "Nagoya",
    "Sapporo",
    "Kobe",
    "Kioto",
    "Fukuoka",
    "Sendai",
    "Hiroshima",
    "Kawasaki",
    "Saitama",
    "Chiba",
    "Niigata",
    "Shizuoka",
    "Kagoshima",
];

const JPN_FIRST_NAMES: &[&str] = &[
    "Haruki",
    "Ren",
    "Sota",
    "Yuto",
    "Kaito",
    "Riku",
    "Daiki",
    "Kenta",
    "Takumi",
    "Sho",
    "Hiroto",
    "Naoki",
    "Yuki",
    "Sora",
    "Ayumu",
    "Koki",
    "Ryota",
    "Tsubasa",
    "Hayato",
    "Yamato",
    "Itsuki",
    "Kazuki",
    "Minato",
    "Ryo",
];

const JPN_LAST_NAMES: &[&str] = &[
    "Sato",
    "Suzuki",
    "Takahashi",
    "Tanaka",
    "Watanabe",
    "Ito",
    "Yamamoto",
    "Nakamura",
    "Kobayashi",
    "Kato",
    "Yoshida",
    "Yamada",
    "Sasaki",
    "Yamaguchi",
    "Matsumoto",
    "Inoue",
    "Kimura",
    "Hayashi",
    "Shimizu",
    "Saito",
    "Mori",
    "Abe",
    "Ikeda",
    "Hashimoto",
];

// ---------------------------------------------------------------------------
// Marruecos
// ---------------------------------------------------------------------------

const MAR_PREFIXES: &[&str] = &[
    "Club",
    "Union",
    "Racing",
    "Étoile",
    "Atlas",
    "Sahara",
    "Amal",
    "Nasma",
    "Medina",
    "Kasbah",
];

const MAR_SUFFIXES: &[&str] = &[
    "du Nord",
    "du Sud",
    "de l'Atlas",
    "de la Médina",
    "du Désert",
    "de la Côte",
    "des Palmiers",
    "de l'Oasis",
    "du Rif",
    "de la Kasbah",
];

const MAR_CITIES: &[&str] = &[
    "Casablanca",
    "Rabat",
    "Marrakech",
    "Fez",
    "Tánger",
    "Agadir",
    "Mequinez",
    "Uxda",
    "Kenitra",
    "Tetuán",
    "Safí",
    "El Jadida",
    "Beni Mellal",
    "Nador",
    "Mohammedia",
    "Laayoune",
];

const MAR_FIRST_NAMES: &[&str] = &[
    "Amine",
    "Ayoub",
    "Bilal",
    "Hamza",
    "Ilyas",
    "Ismail",
    "Karim",
    "Mehdi",
    "Nabil",
    "Omar",
    "Rachid",
    "Saïd",
    "Soufiane",
    "Yassine",
    "Zakaria",
    "Anas",
    "Hicham",
    "Ibrahim",
    "Jawad",
    "Khalid",
    "Oussama",
    "Reda",
    "Tarik",
    "Youssef",
];

const MAR_LAST_NAMES: &[&str] = &[
    "Alaoui",
    "Amrani",
    "Bakali",
    "Benali",
    "Bennani",
    "Berrada",
    "Bouzid",
    "Chakir",
    "Drissi",
    "El Amrani",
    "El Fassi",
    "Haddad",
    "Idrissi",
    "Kabbaj",
    "Lahlou",
    "Mansouri",
    "Naciri",
    "Ouazzani",
    "Rahmouni",
    "Saidi",
    "Tazi",
    "Zeroual",
    "Ziani",
    "Bennis",
];

// ---------------------------------------------------------------------------
// Canadá
// ---------------------------------------------------------------------------

const CAN_PREFIXES: &[&str] = &[
    "Royal",
    "North",
    "Pacific",
    "Prairie",
    "Atlantic",
    "Metro",
    "Highland",
    "Maple",
    "Frontier",
    "Union",
];

const CAN_SUFFIXES: &[&str] = &[
    "United",
    "FC",
    "SC",
    "Rovers",
    "Athletic",
    "Wanderers",
    "City",
    "Bay",
    "Ridge",
    "Valley",
];

const CAN_CITIES: &[&str] = &[
    "Toronto",
    "Montreal",
    "Vancouver",
    "Calgary",
    "Edmonton",
    "Ottawa",
    "Winnipeg",
    "Quebec",
    "Hamilton",
    "Victoria",
    "Halifax",
    "Saskatoon",
    "Regina",
    "London",
    "Kitchener",
    "Gatineau",
];

const CAN_FIRST_NAMES: &[&str] = &[
    "Alexandre",
    "Benjamin",
    "Charles",
    "David",
    "Étienne",
    "Félix",
    "Gabriel",
    "Hugo",
    "Isaac",
    "Jacob",
    "Liam",
    "Mathis",
    "Nathan",
    "Olivier",
    "Pierre",
    "Samuel",
    "Thomas",
    "Vincent",
    "William",
    "Xavier",
    "Zachary",
    "Antoine",
    "Julien",
    "Noah",
];

const CAN_LAST_NAMES: &[&str] = &[
    "Beaulieu",
    "Bouchard",
    "Caron",
    "Dubois",
    "Fortin",
    "Gagnon",
    "Gauthier",
    "Girard",
    "Lavoie",
    "Leblanc",
    "Lévesque",
    "Martin",
    "Morin",
    "Ouellet",
    "Pelletier",
    "Poirier",
    "Roy",
    "Tremblay",
    "Bergeron",
    "Côté",
    "Dupont",
    "Fournier",
    "Hébert",
    "Landry",
];

// ---------------------------------------------------------------------------
// Ligas (nivel 3 = primera, 4 = segunda, 5 = tercera)
// ---------------------------------------------------------------------------

/// Ligas agregadas al mundo de ejemplo.
///
/// La fuerza de los clubes queda por debajo del club más fuerte del ejemplo
/// (Atlético del Sur, 78): las ligas nuevas amplían el mundo sin cambiar quién
/// es el más prestigioso. Dentro de cada país la primera división siempre
/// promedia más que la segunda (y la tercera, en Argentina). Los niveles 3, 4 y
/// 5 son los únicos libres (ver la nota del módulo).
pub(crate) const LEAGUES: &[LeagueSeed] = &[
    // ---- Argentina ----
    LeagueSeed {
        name: "Liga Profesional Argentina",
        short_name: "LPA",
        country: "Argentina",
        level: 3,
        reputation: 84,
        teams: 20,
        strength_top: 71,
        strength_bottom: 59,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: ARG_PREFIXES,
        suffixes: ARG_SUFFIXES,
        cities: ARG_CITIES,
        first_names: ARG_FIRST_NAMES,
        last_names: ARG_LAST_NAMES,
    },
    LeagueSeed {
        name: "Primera Nacional",
        short_name: "PNA",
        country: "Argentina",
        level: 4,
        reputation: 68,
        teams: 18,
        strength_top: 57,
        strength_bottom: 45,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: ARG_PREFIXES,
        suffixes: ARG_SUFFIXES,
        cities: ARG_CITIES,
        first_names: ARG_FIRST_NAMES,
        last_names: ARG_LAST_NAMES,
    },
    LeagueSeed {
        name: "Torneo Federal A",
        short_name: "TFA",
        country: "Argentina",
        level: 5,
        reputation: 52,
        teams: 16,
        strength_top: 48,
        strength_bottom: 38,
        legs: 1,
        profile: THIRD_PROFILE,
        prefixes: ARG_PREFIXES,
        suffixes: ARG_SUFFIXES,
        cities: ARG_CITIES,
        first_names: ARG_FIRST_NAMES,
        last_names: ARG_LAST_NAMES,
    },
    // ---- Brasil ----
    LeagueSeed {
        name: "Brasileirão Série A",
        short_name: "BSA",
        country: "Brasil",
        level: 3,
        reputation: 85,
        teams: 18,
        strength_top: 72,
        strength_bottom: 60,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: BRA_PREFIXES,
        suffixes: BRA_SUFFIXES,
        cities: BRA_CITIES,
        first_names: BRA_FIRST_NAMES,
        last_names: BRA_LAST_NAMES,
    },
    LeagueSeed {
        name: "Brasileirão Série B",
        short_name: "BSB",
        country: "Brasil",
        level: 4,
        reputation: 70,
        teams: 16,
        strength_top: 58,
        strength_bottom: 46,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: BRA_PREFIXES,
        suffixes: BRA_SUFFIXES,
        cities: BRA_CITIES,
        first_names: BRA_FIRST_NAMES,
        last_names: BRA_LAST_NAMES,
    },
    // ---- Inglaterra ----
    LeagueSeed {
        name: "Premier League de Inglaterra",
        short_name: "PLI",
        country: "Inglaterra",
        level: 3,
        reputation: 92,
        teams: 18,
        strength_top: 76,
        strength_bottom: 64,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: ENG_PREFIXES,
        suffixes: ENG_SUFFIXES,
        cities: ENG_CITIES,
        first_names: ENG_FIRST_NAMES,
        last_names: ENG_LAST_NAMES,
    },
    LeagueSeed {
        name: "Championship de Inglaterra",
        short_name: "CHI",
        country: "Inglaterra",
        level: 4,
        reputation: 76,
        teams: 16,
        strength_top: 62,
        strength_bottom: 50,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: ENG_PREFIXES,
        suffixes: ENG_SUFFIXES,
        cities: ENG_CITIES,
        first_names: ENG_FIRST_NAMES,
        last_names: ENG_LAST_NAMES,
    },
    // ---- España ----
    LeagueSeed {
        name: "La Liga de España",
        short_name: "LLE",
        country: "España",
        level: 3,
        reputation: 91,
        teams: 18,
        strength_top: 75,
        strength_bottom: 63,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: ESP_PREFIXES,
        suffixes: ESP_SUFFIXES,
        cities: ESP_CITIES,
        first_names: ESP_FIRST_NAMES,
        last_names: ESP_LAST_NAMES,
    },
    LeagueSeed {
        name: "La Liga 2 de España",
        short_name: "LL2",
        country: "España",
        level: 4,
        reputation: 74,
        teams: 16,
        strength_top: 61,
        strength_bottom: 49,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: ESP_PREFIXES,
        suffixes: ESP_SUFFIXES,
        cities: ESP_CITIES,
        first_names: ESP_FIRST_NAMES,
        last_names: ESP_LAST_NAMES,
    },
    // ---- Italia ----
    LeagueSeed {
        name: "Serie A de Italia",
        short_name: "SAI",
        country: "Italia",
        level: 3,
        reputation: 90,
        teams: 18,
        strength_top: 74,
        strength_bottom: 62,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: ITA_PREFIXES,
        suffixes: ITA_SUFFIXES,
        cities: ITA_CITIES,
        first_names: ITA_FIRST_NAMES,
        last_names: ITA_LAST_NAMES,
    },
    LeagueSeed {
        name: "Serie B de Italia",
        short_name: "SBI",
        country: "Italia",
        level: 4,
        reputation: 72,
        teams: 16,
        strength_top: 60,
        strength_bottom: 48,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: ITA_PREFIXES,
        suffixes: ITA_SUFFIXES,
        cities: ITA_CITIES,
        first_names: ITA_FIRST_NAMES,
        last_names: ITA_LAST_NAMES,
    },
    // ---- Alemania ----
    LeagueSeed {
        name: "Bundesliga de Alemania",
        short_name: "BLA",
        country: "Alemania",
        level: 3,
        reputation: 89,
        teams: 18,
        strength_top: 74,
        strength_bottom: 62,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: ALE_PREFIXES,
        suffixes: ALE_SUFFIXES,
        cities: ALE_CITIES,
        first_names: ALE_FIRST_NAMES,
        last_names: ALE_LAST_NAMES,
    },
    LeagueSeed {
        name: "2. Bundesliga de Alemania",
        short_name: "BL2",
        country: "Alemania",
        level: 4,
        reputation: 71,
        teams: 16,
        strength_top: 60,
        strength_bottom: 48,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: ALE_PREFIXES,
        suffixes: ALE_SUFFIXES,
        cities: ALE_CITIES,
        first_names: ALE_FIRST_NAMES,
        last_names: ALE_LAST_NAMES,
    },
    // ---- Francia ----
    LeagueSeed {
        name: "Ligue 1 de Francia",
        short_name: "LI1",
        country: "Francia",
        level: 3,
        reputation: 88,
        teams: 18,
        strength_top: 73,
        strength_bottom: 61,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: FRA_PREFIXES,
        suffixes: FRA_SUFFIXES,
        cities: FRA_CITIES,
        first_names: FRA_FIRST_NAMES,
        last_names: FRA_LAST_NAMES,
    },
    LeagueSeed {
        name: "Ligue 2 de Francia",
        short_name: "LI2",
        country: "Francia",
        level: 4,
        reputation: 70,
        teams: 16,
        strength_top: 59,
        strength_bottom: 47,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: FRA_PREFIXES,
        suffixes: FRA_SUFFIXES,
        cities: FRA_CITIES,
        first_names: FRA_FIRST_NAMES,
        last_names: FRA_LAST_NAMES,
    },
    // ---- Escocia ----
    LeagueSeed {
        name: "Premiership de Escocia",
        short_name: "ECP",
        country: "Escocia",
        level: 3,
        reputation: 80,
        teams: 18,
        strength_top: 68,
        strength_bottom: 58,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: SCO_PREFIXES,
        suffixes: SCO_SUFFIXES,
        cities: SCO_CITIES,
        first_names: SCO_FIRST_NAMES,
        last_names: SCO_LAST_NAMES,
    },
    LeagueSeed {
        name: "Championship de Escocia",
        short_name: "ECC",
        country: "Escocia",
        level: 4,
        reputation: 62,
        teams: 16,
        strength_top: 55,
        strength_bottom: 45,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: SCO_PREFIXES,
        suffixes: SCO_SUFFIXES,
        cities: SCO_CITIES,
        first_names: SCO_FIRST_NAMES,
        last_names: SCO_LAST_NAMES,
    },
    // ---- Portugal ----
    LeagueSeed {
        name: "Primeira Liga de Portugal",
        short_name: "PTP",
        country: "Portugal",
        level: 3,
        reputation: 82,
        teams: 18,
        strength_top: 72,
        strength_bottom: 62,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: POR_PREFIXES,
        suffixes: POR_SUFFIXES,
        cities: POR_CITIES,
        first_names: POR_FIRST_NAMES,
        last_names: POR_LAST_NAMES,
    },
    LeagueSeed {
        name: "Segunda Liga de Portugal",
        short_name: "PTS",
        country: "Portugal",
        level: 4,
        reputation: 64,
        teams: 16,
        strength_top: 58,
        strength_bottom: 48,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: POR_PREFIXES,
        suffixes: POR_SUFFIXES,
        cities: POR_CITIES,
        first_names: POR_FIRST_NAMES,
        last_names: POR_LAST_NAMES,
    },
    // ---- Países Bajos ----
    LeagueSeed {
        name: "Eredivisie de Países Bajos",
        short_name: "PBN",
        country: "Países Bajos",
        level: 3,
        reputation: 81,
        teams: 18,
        strength_top: 71,
        strength_bottom: 61,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: NED_PREFIXES,
        suffixes: NED_SUFFIXES,
        cities: NED_CITIES,
        first_names: NED_FIRST_NAMES,
        last_names: NED_LAST_NAMES,
    },
    LeagueSeed {
        name: "Eerste Divisie de Países Bajos",
        short_name: "PBE",
        country: "Países Bajos",
        level: 4,
        reputation: 63,
        teams: 16,
        strength_top: 57,
        strength_bottom: 47,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: NED_PREFIXES,
        suffixes: NED_SUFFIXES,
        cities: NED_CITIES,
        first_names: NED_FIRST_NAMES,
        last_names: NED_LAST_NAMES,
    },
    // ---- Bélgica ----
    LeagueSeed {
        name: "Pro League de Bélgica",
        short_name: "BGP",
        country: "Bélgica",
        level: 3,
        reputation: 78,
        teams: 18,
        strength_top: 69,
        strength_bottom: 59,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: BEL_PREFIXES,
        suffixes: BEL_SUFFIXES,
        cities: BEL_CITIES,
        first_names: BEL_FIRST_NAMES,
        last_names: BEL_LAST_NAMES,
    },
    LeagueSeed {
        name: "Challenger League de Bélgica",
        short_name: "BGC",
        country: "Bélgica",
        level: 4,
        reputation: 60,
        teams: 16,
        strength_top: 55,
        strength_bottom: 45,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: BEL_PREFIXES,
        suffixes: BEL_SUFFIXES,
        cities: BEL_CITIES,
        first_names: BEL_FIRST_NAMES,
        last_names: BEL_LAST_NAMES,
    },
    // ---- Turquía ----
    LeagueSeed {
        name: "Süper Lig de Turquía",
        short_name: "TUS",
        country: "Turquía",
        level: 3,
        reputation: 80,
        teams: 18,
        strength_top: 70,
        strength_bottom: 60,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: TUR_PREFIXES,
        suffixes: TUR_SUFFIXES,
        cities: TUR_CITIES,
        first_names: TUR_FIRST_NAMES,
        last_names: TUR_LAST_NAMES,
    },
    LeagueSeed {
        name: "1. Lig de Turquía",
        short_name: "TU1",
        country: "Turquía",
        level: 4,
        reputation: 62,
        teams: 16,
        strength_top: 56,
        strength_bottom: 46,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: TUR_PREFIXES,
        suffixes: TUR_SUFFIXES,
        cities: TUR_CITIES,
        first_names: TUR_FIRST_NAMES,
        last_names: TUR_LAST_NAMES,
    },
    // ---- México ----
    LeagueSeed {
        name: "Liga MX de México",
        short_name: "MXL",
        country: "México",
        level: 3,
        reputation: 79,
        teams: 18,
        strength_top: 69,
        strength_bottom: 59,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: MEX_PREFIXES,
        suffixes: MEX_SUFFIXES,
        cities: MEX_CITIES,
        first_names: MEX_FIRST_NAMES,
        last_names: MEX_LAST_NAMES,
    },
    LeagueSeed {
        name: "Liga de Ascenso de México",
        short_name: "MXA",
        country: "México",
        level: 4,
        reputation: 61,
        teams: 16,
        strength_top: 55,
        strength_bottom: 45,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: MEX_PREFIXES,
        suffixes: MEX_SUFFIXES,
        cities: MEX_CITIES,
        first_names: MEX_FIRST_NAMES,
        last_names: MEX_LAST_NAMES,
    },
    // ---- Colombia ----
    LeagueSeed {
        name: "Primera A de Colombia",
        short_name: "COP",
        country: "Colombia",
        level: 3,
        reputation: 76,
        teams: 18,
        strength_top: 67,
        strength_bottom: 57,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: COL_PREFIXES,
        suffixes: COL_SUFFIXES,
        cities: COL_CITIES,
        first_names: COL_FIRST_NAMES,
        last_names: COL_LAST_NAMES,
    },
    LeagueSeed {
        name: "Primera B de Colombia",
        short_name: "COB",
        country: "Colombia",
        level: 4,
        reputation: 58,
        teams: 16,
        strength_top: 53,
        strength_bottom: 43,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: COL_PREFIXES,
        suffixes: COL_SUFFIXES,
        cities: COL_CITIES,
        first_names: COL_FIRST_NAMES,
        last_names: COL_LAST_NAMES,
    },
    // ---- Uruguay ----
    LeagueSeed {
        name: "Primera División de Uruguay",
        short_name: "UYP",
        country: "Uruguay",
        level: 3,
        reputation: 75,
        teams: 18,
        strength_top: 66,
        strength_bottom: 56,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: URU_PREFIXES,
        suffixes: URU_SUFFIXES,
        cities: URU_CITIES,
        first_names: URU_FIRST_NAMES,
        last_names: URU_LAST_NAMES,
    },
    LeagueSeed {
        name: "Segunda División de Uruguay",
        short_name: "UYS",
        country: "Uruguay",
        level: 4,
        reputation: 57,
        teams: 16,
        strength_top: 52,
        strength_bottom: 42,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: URU_PREFIXES,
        suffixes: URU_SUFFIXES,
        cities: URU_CITIES,
        first_names: URU_FIRST_NAMES,
        last_names: URU_LAST_NAMES,
    },
    // ---- Paraguay ----
    LeagueSeed {
        name: "Primera División de Paraguay",
        short_name: "PAP",
        country: "Paraguay",
        level: 3,
        reputation: 72,
        teams: 18,
        strength_top: 64,
        strength_bottom: 54,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: PAR_PREFIXES,
        suffixes: PAR_SUFFIXES,
        cities: PAR_CITIES,
        first_names: PAR_FIRST_NAMES,
        last_names: PAR_LAST_NAMES,
    },
    LeagueSeed {
        name: "División Intermedia de Paraguay",
        short_name: "PAI",
        country: "Paraguay",
        level: 4,
        reputation: 54,
        teams: 16,
        strength_top: 50,
        strength_bottom: 40,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: PAR_PREFIXES,
        suffixes: PAR_SUFFIXES,
        cities: PAR_CITIES,
        first_names: PAR_FIRST_NAMES,
        last_names: PAR_LAST_NAMES,
    },
    // ---- Perú ----
    LeagueSeed {
        name: "Primera División de Perú",
        short_name: "PEP",
        country: "Perú",
        level: 3,
        reputation: 70,
        teams: 18,
        strength_top: 63,
        strength_bottom: 53,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: PER_PREFIXES,
        suffixes: PER_SUFFIXES,
        cities: PER_CITIES,
        first_names: PER_FIRST_NAMES,
        last_names: PER_LAST_NAMES,
    },
    LeagueSeed {
        name: "Segunda División de Perú",
        short_name: "PES",
        country: "Perú",
        level: 4,
        reputation: 52,
        teams: 16,
        strength_top: 49,
        strength_bottom: 39,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: PER_PREFIXES,
        suffixes: PER_SUFFIXES,
        cities: PER_CITIES,
        first_names: PER_FIRST_NAMES,
        last_names: PER_LAST_NAMES,
    },
    // ---- Ecuador ----
    LeagueSeed {
        name: "Serie A de Ecuador",
        short_name: "ECA",
        country: "Ecuador",
        level: 3,
        reputation: 73,
        teams: 18,
        strength_top: 65,
        strength_bottom: 55,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: ECU_PREFIXES,
        suffixes: ECU_SUFFIXES,
        cities: ECU_CITIES,
        first_names: ECU_FIRST_NAMES,
        last_names: ECU_LAST_NAMES,
    },
    LeagueSeed {
        name: "Serie B de Ecuador",
        short_name: "ECB",
        country: "Ecuador",
        level: 4,
        reputation: 55,
        teams: 16,
        strength_top: 51,
        strength_bottom: 41,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: ECU_PREFIXES,
        suffixes: ECU_SUFFIXES,
        cities: ECU_CITIES,
        first_names: ECU_FIRST_NAMES,
        last_names: ECU_LAST_NAMES,
    },
    // ---- Chile ----
    LeagueSeed {
        name: "Primera División de Chile",
        short_name: "CHP",
        country: "Chile",
        level: 3,
        reputation: 71,
        teams: 18,
        strength_top: 64,
        strength_bottom: 54,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: CHI_PREFIXES,
        suffixes: CHI_SUFFIXES,
        cities: CHI_CITIES,
        first_names: CHI_FIRST_NAMES,
        last_names: CHI_LAST_NAMES,
    },
    LeagueSeed {
        name: "Primera B de Chile",
        short_name: "CHB",
        country: "Chile",
        level: 4,
        reputation: 53,
        teams: 16,
        strength_top: 50,
        strength_bottom: 40,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: CHI_PREFIXES,
        suffixes: CHI_SUFFIXES,
        cities: CHI_CITIES,
        first_names: CHI_FIRST_NAMES,
        last_names: CHI_LAST_NAMES,
    },
    // ---- Estados Unidos ----
    LeagueSeed {
        name: "MLS de Estados Unidos",
        short_name: "USM",
        country: "Estados Unidos",
        level: 3,
        reputation: 74,
        teams: 18,
        strength_top: 66,
        strength_bottom: 56,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: USA_PREFIXES,
        suffixes: USA_SUFFIXES,
        cities: USA_CITIES,
        first_names: USA_FIRST_NAMES,
        last_names: USA_LAST_NAMES,
    },
    LeagueSeed {
        name: "USL Championship de Estados Unidos",
        short_name: "USC",
        country: "Estados Unidos",
        level: 4,
        reputation: 56,
        teams: 16,
        strength_top: 52,
        strength_bottom: 42,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: USA_PREFIXES,
        suffixes: USA_SUFFIXES,
        cities: USA_CITIES,
        first_names: USA_FIRST_NAMES,
        last_names: USA_LAST_NAMES,
    },
    // ---- Bolivia ----
    LeagueSeed {
        name: "Primera División de Bolivia",
        short_name: "PDB",
        country: "Bolivia",
        level: 3,
        reputation: 62,
        teams: 18,
        strength_top: 62,
        strength_bottom: 52,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: BOL_PREFIXES,
        suffixes: BOL_SUFFIXES,
        cities: BOL_CITIES,
        first_names: BOL_FIRST_NAMES,
        last_names: BOL_LAST_NAMES,
    },
    LeagueSeed {
        name: "Segunda División de Bolivia",
        short_name: "SDB",
        country: "Bolivia",
        level: 4,
        reputation: 48,
        teams: 16,
        strength_top: 50,
        strength_bottom: 40,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: BOL_PREFIXES,
        suffixes: BOL_SUFFIXES,
        cities: BOL_CITIES,
        first_names: BOL_FIRST_NAMES,
        last_names: BOL_LAST_NAMES,
    },
    // ---- Venezuela ----
    LeagueSeed {
        name: "Primera División de Venezuela",
        short_name: "PDV",
        country: "Venezuela",
        level: 3,
        reputation: 64,
        teams: 18,
        strength_top: 64,
        strength_bottom: 54,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: VEN_PREFIXES,
        suffixes: VEN_SUFFIXES,
        cities: VEN_CITIES,
        first_names: VEN_FIRST_NAMES,
        last_names: VEN_LAST_NAMES,
    },
    LeagueSeed {
        name: "Segunda División de Venezuela",
        short_name: "SDV",
        country: "Venezuela",
        level: 4,
        reputation: 50,
        teams: 16,
        strength_top: 51,
        strength_bottom: 41,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: VEN_PREFIXES,
        suffixes: VEN_SUFFIXES,
        cities: VEN_CITIES,
        first_names: VEN_FIRST_NAMES,
        last_names: VEN_LAST_NAMES,
    },
    // ---- Suiza ----
    LeagueSeed {
        name: "Super Liga de Suiza",
        short_name: "SLS",
        country: "Suiza",
        level: 3,
        reputation: 70,
        teams: 18,
        strength_top: 68,
        strength_bottom: 58,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: SUI_PREFIXES,
        suffixes: SUI_SUFFIXES,
        cities: SUI_CITIES,
        first_names: SUI_FIRST_NAMES,
        last_names: SUI_LAST_NAMES,
    },
    LeagueSeed {
        name: "Challenge League de Suiza",
        short_name: "CLS",
        country: "Suiza",
        level: 4,
        reputation: 56,
        teams: 16,
        strength_top: 54,
        strength_bottom: 44,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: SUI_PREFIXES,
        suffixes: SUI_SUFFIXES,
        cities: SUI_CITIES,
        first_names: SUI_FIRST_NAMES,
        last_names: SUI_LAST_NAMES,
    },
    // ---- Japón ----
    LeagueSeed {
        name: "Primera División de Japón",
        short_name: "PDJ",
        country: "Japón",
        level: 3,
        reputation: 69,
        teams: 18,
        strength_top: 67,
        strength_bottom: 57,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: JPN_PREFIXES,
        suffixes: JPN_SUFFIXES,
        cities: JPN_CITIES,
        first_names: JPN_FIRST_NAMES,
        last_names: JPN_LAST_NAMES,
    },
    LeagueSeed {
        name: "Segunda División de Japón",
        short_name: "SDJ",
        country: "Japón",
        level: 4,
        reputation: 55,
        teams: 16,
        strength_top: 53,
        strength_bottom: 43,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: JPN_PREFIXES,
        suffixes: JPN_SUFFIXES,
        cities: JPN_CITIES,
        first_names: JPN_FIRST_NAMES,
        last_names: JPN_LAST_NAMES,
    },
    // ---- Marruecos ----
    LeagueSeed {
        name: "Primera División de Marruecos",
        short_name: "PDM",
        country: "Marruecos",
        level: 3,
        reputation: 65,
        teams: 18,
        strength_top: 64,
        strength_bottom: 54,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: MAR_PREFIXES,
        suffixes: MAR_SUFFIXES,
        cities: MAR_CITIES,
        first_names: MAR_FIRST_NAMES,
        last_names: MAR_LAST_NAMES,
    },
    LeagueSeed {
        name: "Segunda División de Marruecos",
        short_name: "SDM",
        country: "Marruecos",
        level: 4,
        reputation: 51,
        teams: 16,
        strength_top: 51,
        strength_bottom: 41,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: MAR_PREFIXES,
        suffixes: MAR_SUFFIXES,
        cities: MAR_CITIES,
        first_names: MAR_FIRST_NAMES,
        last_names: MAR_LAST_NAMES,
    },
    // ---- Canadá ----
    LeagueSeed {
        name: "Primera División de Canadá",
        short_name: "PDC",
        country: "Canadá",
        level: 3,
        reputation: 63,
        teams: 18,
        strength_top: 63,
        strength_bottom: 53,
        legs: 2,
        profile: TOP_PROFILE,
        prefixes: CAN_PREFIXES,
        suffixes: CAN_SUFFIXES,
        cities: CAN_CITIES,
        first_names: CAN_FIRST_NAMES,
        last_names: CAN_LAST_NAMES,
    },
    LeagueSeed {
        name: "Segunda División de Canadá",
        short_name: "SDC",
        country: "Canadá",
        level: 4,
        reputation: 49,
        teams: 16,
        strength_top: 50,
        strength_bottom: 40,
        legs: 1,
        profile: SECOND_PROFILE,
        prefixes: CAN_PREFIXES,
        suffixes: CAN_SUFFIXES,
        cities: CAN_CITIES,
        first_names: CAN_FIRST_NAMES,
        last_names: CAN_LAST_NAMES,
    },
];

// ---------------------------------------------------------------------------
// Copas nacionales
// ---------------------------------------------------------------------------

pub(crate) const CUPS: &[CupSeed] = &[
    CupSeed {
        name: "Copa de Argentina",
        short_name: "CAR",
        country: "Argentina",
        reputation: 78,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Brasil",
        short_name: "CDB",
        country: "Brasil",
        reputation: 80,
        max_teams: 30,
    },
    CupSeed {
        name: "Copa de Inglaterra",
        short_name: "CIN",
        country: "Inglaterra",
        reputation: 88,
        max_teams: 30,
    },
    CupSeed {
        name: "Copa de España",
        short_name: "CES",
        country: "España",
        reputation: 86,
        max_teams: 30,
    },
    CupSeed {
        name: "Copa de Italia",
        short_name: "CIT",
        country: "Italia",
        reputation: 85,
        max_teams: 30,
    },
    CupSeed {
        name: "Copa de Alemania",
        short_name: "CAL",
        country: "Alemania",
        reputation: 84,
        max_teams: 30,
    },
    CupSeed {
        name: "Copa de Francia",
        short_name: "CFR",
        country: "Francia",
        reputation: 83,
        max_teams: 30,
    },
    CupSeed {
        name: "Copa de Escocia",
        short_name: "CEC",
        country: "Escocia",
        reputation: 74,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Portugal",
        short_name: "CPO",
        country: "Portugal",
        reputation: 76,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Países Bajos",
        short_name: "CPB",
        country: "Países Bajos",
        reputation: 75,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Bélgica",
        short_name: "CBE",
        country: "Bélgica",
        reputation: 72,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Turquía",
        short_name: "CTU",
        country: "Turquía",
        reputation: 74,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de México",
        short_name: "CMX",
        country: "México",
        reputation: 73,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Colombia",
        short_name: "CCO",
        country: "Colombia",
        reputation: 70,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Uruguay",
        short_name: "CUR",
        country: "Uruguay",
        reputation: 69,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Paraguay",
        short_name: "CPA",
        country: "Paraguay",
        reputation: 66,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Perú",
        short_name: "CPE",
        country: "Perú",
        reputation: 64,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Ecuador",
        short_name: "CEQ",
        country: "Ecuador",
        reputation: 67,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Chile",
        short_name: "CCH",
        country: "Chile",
        reputation: 65,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Estados Unidos",
        short_name: "CEU",
        country: "Estados Unidos",
        reputation: 68,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Bolivia",
        short_name: "CBV",
        country: "Bolivia",
        reputation: 58,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Venezuela",
        short_name: "CVN",
        country: "Venezuela",
        reputation: 60,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Suiza",
        short_name: "CSU",
        country: "Suiza",
        reputation: 66,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Japón",
        short_name: "CJP",
        country: "Japón",
        reputation: 65,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Marruecos",
        short_name: "CMR",
        country: "Marruecos",
        reputation: 61,
        max_teams: 32,
    },
    CupSeed {
        name: "Copa de Canadá",
        short_name: "CCN",
        country: "Canadá",
        reputation: 59,
        max_teams: 32,
    },
];

// ---------------------------------------------------------------------------
// Generación
// ---------------------------------------------------------------------------

/// Agrega al mundo las ligas nacionales y sus copas. Determinista.
pub(crate) fn spawn_national_leagues(world: &mut World, rng: &mut Rng) {
    // Se arranca con lo que ya existe para no repetir nombres ni siglas de los
    // clubes del ejemplo.
    let mut used_names: BTreeSet<String> =
        world.teams.values().map(|team| team.name.clone()).collect();
    let mut used_shorts: BTreeSet<String> = world
        .teams
        .values()
        .map(|team| team.short_name.clone())
        .collect();

    let mut country_teams: Vec<(&'static str, Vec<TeamId>)> = Vec::new();
    for (league_index, seed) in LEAGUES.iter().enumerate() {
        let ids = spawn_league(
            world,
            rng,
            seed,
            league_index,
            &mut used_names,
            &mut used_shorts,
        );
        add_league_competition(world, seed, &ids);
        match country_teams
            .iter_mut()
            .find(|(country, _)| *country == seed.country)
        {
            Some((_, teams)) => teams.extend(ids),
            None => country_teams.push((seed.country, ids)),
        }
    }

    for cup in CUPS {
        if let Some((_, teams)) = country_teams
            .iter()
            .find(|(country, _)| *country == cup.country)
        {
            spawn_cup(world, cup, teams);
        }
    }
}

/// Crea una liga completa (equipos + planteles) y devuelve sus ids.
fn spawn_league(
    world: &mut World,
    rng: &mut Rng,
    seed: &LeagueSeed,
    league_index: usize,
    used_names: &mut BTreeSet<String>,
    used_shorts: &mut BTreeSet<String>,
) -> Vec<TeamId> {
    let profile = SquadProfile {
        age_min: seed.profile.age_min,
        age_max: seed.profile.age_max,
        attribute_bias: seed.profile.attribute_bias,
        specialty_chance: seed.profile.specialty_chance,
        budget_base: seed.profile.budget_base,
        budget_per_strength: seed.profile.budget_per_strength,
    };
    let mut ids = Vec::with_capacity(seed.teams);
    for index in 0..seed.teams {
        let strength = division_strength(seed, index);
        let name = unique_club_name(used_names, seed, index);
        let short = unique_short_name(&name, used_shorts);
        let city = seed.cities[index % seed.cities.len()];
        let stadium = stadium_name(index + league_index * 7);
        let (primary, secondary) = COLORS[(index + league_index * 3) % COLORS.len()];
        let formation = VARIED_FORMATIONS[(index + league_index) % VARIED_FORMATIONS.len()];

        let club = ClubSeed {
            name: &name,
            short: &short,
            city,
            country: seed.country,
            strength,
            primary,
            secondary,
            stadium: &stadium,
        };
        let team_id = spawn_team(
            world,
            rng,
            &club,
            index,
            formation,
            profile,
            Some((seed.first_names, seed.last_names)),
        );

        // Los jugadores del club son del país de la liga.
        if let Some(team) = world.team(team_id) {
            let squad = team.squad.clone();
            for player in squad {
                if let Some(player) = world.player_mut(player) {
                    player.nationality = seed.country.to_string();
                }
            }
        }
        ids.push(team_id);
    }
    ids
}

/// Crea la competición de la liga con sus reglas y formato.
fn add_league_competition(world: &mut World, seed: &LeagueSeed, teams: &[TeamId]) {
    let id = world.alloc_competition_id();
    let mut competition = Competition::empty(id);
    competition.name = seed.name.into();
    competition.short_name = seed.short_name.into();
    competition.kind = CompetitionKind::League;
    competition.country = seed.country.into();
    competition.teams = teams.to_vec();
    competition.rules = CompetitionRules {
        substitutions: 5,
        bench_size: 9,
        ..CompetitionRules::modern()
    };
    competition.format = CompetitionFormat {
        legs: seed.legs,
        random_draw: false,
        ..Default::default()
    };
    competition.level = seed.level;
    competition.reputation = seed.reputation;
    world.add_competition(competition);
}

/// Crea la copa nacional de `country` con los equipos de sus ligas.
fn spawn_cup(world: &mut World, cup: &CupSeed, country_teams: &[TeamId]) {
    let teams: Vec<TeamId> = country_teams.iter().copied().take(cup.max_teams).collect();
    if teams.len() < 2 {
        return;
    }
    let id = world.alloc_competition_id();
    let mut competition = Competition::empty(id);
    competition.name = cup.name.into();
    competition.short_name = cup.short_name.into();
    competition.kind = CompetitionKind::Cup;
    competition.country = cup.country.into();
    competition.teams = teams;
    competition.rules = CompetitionRules {
        substitutions: 5,
        bench_size: 9,
        ..CompetitionRules::cup()
    };
    competition.format = CompetitionFormat {
        legs: 1,
        third_place_match: false,
        neutral_final: true,
        random_draw: false,
        ..Default::default()
    };
    competition.level = 0;
    competition.reputation = cup.reputation;
    world.add_competition(competition);
}

/// Fuerza de un club según su lugar en la división: interpolada entre el tope y
/// el piso con un pequeño zigzag determinista.
fn division_strength(seed: &LeagueSeed, index: usize) -> u8 {
    let teams = seed.teams.max(1);
    let span = seed.strength_top.saturating_sub(seed.strength_bottom) as u32;
    let base =
        seed.strength_bottom as u32 + span * (teams - 1 - index) as u32 / (teams - 1).max(1) as u32;
    let jitter = ((index * 7 + 1) % 5) as i32 - 2;
    (base as i32 + jitter).clamp(seed.strength_bottom as i32, seed.strength_top as i32) as u8
}

/// Nombre de club único: combina prefijo y sufijo recorriendo todas las
/// combinaciones posibles a partir del índice del equipo.
fn unique_club_name(used: &mut BTreeSet<String>, seed: &LeagueSeed, index: usize) -> String {
    let prefix_count = seed.prefixes.len().max(1);
    let suffix_count = seed.suffixes.len().max(1);
    let total = prefix_count * suffix_count;
    for offset in 0..total {
        let combination = (index * 7 + offset) % total;
        let candidate = format!(
            "{} {}",
            seed.prefixes[combination % prefix_count],
            seed.suffixes[combination / prefix_count]
        );
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    // Reserva: no debería llegar acá con las listas actuales.
    let mut serial = 2;
    loop {
        let candidate = format!(
            "{} {} {serial}",
            seed.prefixes[index % prefix_count],
            seed.suffixes[index % suffix_count]
        );
        if used.insert(candidate.clone()) {
            return candidate;
        }
        serial += 1;
    }
}

/// Sigla de tres letras única para el club.
///
/// Empieza por las iniciales del nombre y, si ya existe, prueba variantes con
/// las letras del propio nombre antes de caer en un número.
fn unique_short_name(name: &str, used: &mut BTreeSet<String>) -> String {
    let letters: Vec<char> = name
        .chars()
        .filter(|letter| letter.is_ascii_alphabetic())
        .map(|letter| letter.to_ascii_uppercase())
        .collect();
    let mut base: Vec<char> = name
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .map(|letter| letter.to_ascii_uppercase())
        .collect();
    for letter in &letters {
        if base.len() >= 3 {
            break;
        }
        if !base.contains(letter) {
            base.push(*letter);
        }
    }
    while base.len() < 3 {
        base.push('X');
    }
    base.truncate(3);

    let candidate: String = base.iter().collect();
    if used.insert(candidate.clone()) {
        return candidate;
    }
    // Variantes: cambia la última o la segunda letra por letras del nombre.
    for letter in &letters {
        let candidate = format!("{}{}{}", base[0], base[1], letter);
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    for letter in &letters {
        let candidate = format!("{}{}{}", base[0], letter, base[2]);
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    // Barrido completo del alfabeto antes de caer en un número: con muchos
    // clubes las combinaciones del propio nombre se agotan.
    for letter in ('A'..='Z').chain('0'..='9') {
        let candidate = format!("{}{}{}", base[0], base[1], letter);
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    for letter in 'A'..='Z' {
        let candidate = format!("{}{}{}", base[0], letter, base[2]);
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    // Último recurso: número (no debería hacer falta con estos pools).
    let first: String = base.iter().take(1).collect();
    for number in 0..100 {
        let candidate = format!("{first}{number:02}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    let candidate = format!("{first}{}", used.len() % 100);
    used.insert(candidate.clone());
    candidate
}

/// Nombre de estadio: combina prefijo y sufijo. El desfasaje por liga y el
/// tamaño del pool hacen que dos divisiones casi no compartan nombres.
fn stadium_name(index: usize) -> String {
    format!(
        "{} {}",
        STADIUM_PREFIXES[index % STADIUM_PREFIXES.len()],
        STADIUM_SUFFIXES[(index * 3) % STADIUM_SUFFIXES.len()]
    )
}
