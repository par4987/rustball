//! Competiciones de selecciones nacionales: Mundial, torneos continentales y
//! amistosos.
//!
//! Decisiones de diseño (documentadas porque afectan el contenido generado):
//! - Las selecciones se detectan **por nombre exacto** del equipo contra un
//!   catálogo de países (alias en inglés y en español). No se usa
//!   `Team::country` porque los clubes también lo tienen cargado y confundiría
//!   un club con una selección.
//! - Cada país tiene una confederación fija (`UEFA`, `CONMEBOL`, `CONCACAF`,
//!   `CAF`, `AFC`, `OFC`). Los torneos continentales se crean solo si la
//!   confederación junta al menos [`MIN_CONTINENTAL_TEAMS`] selecciones.
//! - El Mundial usa a todas las selecciones. Con 8 o más juega fase de grupos
//!   (2 clasificados por grupo, cantidad de grupos acotada a 8) y si no, copa
//!   directa. Es idempotente: las competiciones se buscan por nombre y se
//!   actualizan, nunca se duplican.
//! - Reglas internacionales: 3 cambios, banco de 12, alargue y penales en las
//!   competiciones eliminatorias (en amistosos no tienen sentido), puntos 3/1/0.
//! - La siembra es determinista (`random_draw = false`) y los equipos se
//!   ordenan por confederación, país y id.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{
    Competition, CompetitionFormat, CompetitionId, CompetitionKind, CompetitionRules, TeamId,
};
use crate::world::World;

/// Torneo mundial de selecciones.
pub const WORLD_CUP_NAME: &str = "Mundial";
/// Contenedor de amistosos internacionales.
pub const FRIENDLY_NAME: &str = "Amistosos Internacionales";
/// Mínimo de selecciones para armar un torneo continental.
pub const MIN_CONTINENTAL_TEAMS: usize = 4;
/// Mínimo de selecciones para armar cualquier competición.
pub const MIN_TEAMS: usize = 2;
/// Máximo de grupos que se generan en un torneo de selecciones.
pub const MAX_GROUPS: usize = 8;

/// Confederación continental de una selección.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Confederation {
    Uefa,
    Conmebol,
    Concacaf,
    Caf,
    Afc,
    Ofc,
}

impl Confederation {
    /// Orden fijo de iteración (determinista).
    pub const ALL: [Confederation; 6] = [
        Confederation::Uefa,
        Confederation::Conmebol,
        Confederation::Concacaf,
        Confederation::Caf,
        Confederation::Afc,
        Confederation::Ofc,
    ];

    /// Sigla oficial de la confederación.
    pub fn code(self) -> &'static str {
        match self {
            Confederation::Uefa => "UEFA",
            Confederation::Conmebol => "CONMEBOL",
            Confederation::Concacaf => "CONCACAF",
            Confederation::Caf => "CAF",
            Confederation::Afc => "AFC",
            Confederation::Ofc => "OFC",
        }
    }

    /// Región en español que se usa como `country` de la competición.
    pub fn region_label(self) -> &'static str {
        match self {
            Confederation::Uefa => "Europa",
            Confederation::Conmebol => "Sudamérica",
            Confederation::Concacaf => "Concacaf",
            Confederation::Caf => "África",
            Confederation::Afc => "Asia",
            Confederation::Ofc => "Oceanía",
        }
    }

    /// Nombre del torneo continental de selecciones.
    pub fn continental_cup_name(self) -> &'static str {
        match self {
            Confederation::Uefa => "Eurocopa",
            Confederation::Conmebol => "Copa América",
            Confederation::Concacaf => "Copa Oro",
            Confederation::Caf => "Copa Africana de Naciones",
            Confederation::Afc => "Copa Asiática",
            Confederation::Ofc => "Copa de Oceanía",
        }
    }
}

/// País reconocido de una selección (nombre canónico en español).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Country {
    pub name: &'static str,
    pub confederation: Confederation,
}

struct CountryEntry {
    country: &'static str,
    confederation: Confederation,
    /// Alias aceptados: nombres en inglés y variantes en español.
    aliases: &'static [&'static str],
}

macro_rules! country {
    ($country:expr, $confederation:ident, [$($alias:expr),* $(,)?]) => {
        CountryEntry {
            country: $country,
            confederation: Confederation::$confederation,
            aliases: &[$($alias),*],
        }
    };
}

/// Catálogo de países. El nombre canónico está en español (igual que
/// `Team::country` en los mundos importados) y los alias cubren los nombres en
/// inglés y variantes habituales.
const COUNTRIES: &[CountryEntry] = &[
    // ---- UEFA ----
    country!("Irlanda", Uefa, ["IRELAND", "REPUBLIC OF IRELAND", "EIRE"]),
    country!("Irlanda del Norte", Uefa, ["NORTHERN IRELAND"]),
    country!("Escocia", Uefa, ["SCOTLAND"]),
    country!("Gales", Uefa, ["WALES"]),
    country!("Inglaterra", Uefa, ["ENGLAND"]),
    country!("Portugal", Uefa, ["PORTUGAL"]),
    country!("España", Uefa, ["SPAIN", "ESPANA"]),
    country!("Francia", Uefa, ["FRANCE"]),
    country!("Bélgica", Uefa, ["BELGIUM"]),
    country!(
        "Países Bajos",
        Uefa,
        ["NETHERLANDS", "HOLLAND", "PAISES BAJOS"]
    ),
    country!("Suiza", Uefa, ["SWITZERLAND"]),
    country!("Italia", Uefa, ["ITALY"]),
    country!(
        "República Checa",
        Uefa,
        ["CZECH REPUBLIC", "CZECHIA", "CHEQUIA"]
    ),
    country!("Alemania", Uefa, ["GERMANY"]),
    country!("Dinamarca", Uefa, ["DENMARK"]),
    country!("Noruega", Uefa, ["NORWAY"]),
    country!("Suecia", Uefa, ["SWEDEN"]),
    country!("Polonia", Uefa, ["POLAND"]),
    country!("Eslovaquia", Uefa, ["SLOVAKIA"]),
    country!("Austria", Uefa, ["AUSTRIA"]),
    country!("Hungría", Uefa, ["HUNGARY"]),
    country!("Eslovenia", Uefa, ["SLOVENIA"]),
    country!("Croacia", Uefa, ["CROATIA"]),
    country!("Rumanía", Uefa, ["ROMANIA"]),
    country!("Bulgaria", Uefa, ["BULGARIA"]),
    country!("Grecia", Uefa, ["GREECE"]),
    country!("Turquía", Uefa, ["TURKEY", "TURKIYE"]),
    country!("Ucrania", Uefa, ["UKRAINE"]),
    country!("Rusia", Uefa, ["RUSSIA"]),
    country!("Serbia", Uefa, ["SERBIA"]),
    country!("Islandia", Uefa, ["ICELAND"]),
    country!("Albania", Uefa, ["ALBANIA"]),
    country!(
        "Bosnia y Herzegovina",
        Uefa,
        ["BOSNIA AND HERZEGOVINA", "BOSNIA"]
    ),
    country!("Israel", Uefa, ["ISRAEL"]),
    country!("Finlandia", Uefa, ["FINLAND"]),
    country!("Estonia", Uefa, ["ESTONIA"]),
    country!("Montenegro", Uefa, ["MONTENEGRO"]),
    country!("Georgia", Uefa, ["GEORGIA"]),
    country!("Armenia", Uefa, ["ARMENIA"]),
    country!("Azerbaiyán", Uefa, ["AZERBAIJAN"]),
    country!("Kazajistán", Uefa, ["KAZAKHSTAN"]),
    country!("Moldavia", Uefa, ["MOLDOVA"]),
    // ---- CONMEBOL ----
    country!("Argentina", Conmebol, ["ARGENTINA"]),
    country!("Brasil", Conmebol, ["BRAZIL", "BRASIL"]),
    country!("Uruguay", Conmebol, ["URUGUAY"]),
    country!("Paraguay", Conmebol, ["PARAGUAY"]),
    country!("Chile", Conmebol, ["CHILE"]),
    country!("Perú", Conmebol, ["PERU"]),
    country!("Bolivia", Conmebol, ["BOLIVIA"]),
    country!("Ecuador", Conmebol, ["ECUADOR"]),
    country!("Colombia", Conmebol, ["COLOMBIA"]),
    country!("Venezuela", Conmebol, ["VENEZUELA"]),
    // ---- CONCACAF ----
    country!(
        "Estados Unidos",
        Concacaf,
        ["UNITED STATES", "USA", "ESTADOS UNIDOS"]
    ),
    country!("México", Concacaf, ["MEXICO"]),
    country!("Canadá", Concacaf, ["CANADA"]),
    country!("Jamaica", Concacaf, ["JAMAICA"]),
    country!("Costa Rica", Concacaf, ["COSTA RICA"]),
    country!("Honduras", Concacaf, ["HONDURAS"]),
    country!("Panamá", Concacaf, ["PANAMA"]),
    country!("Haití", Concacaf, ["HAITI"]),
    country!("Curazao", Concacaf, ["CURACAO"]),
    // ---- CAF ----
    country!("Marruecos", Caf, ["MOROCCO"]),
    country!("Túnez", Caf, ["TUNISIA"]),
    country!("Egipto", Caf, ["EGYPT"]),
    country!("Nigeria", Caf, ["NIGERIA"]),
    country!("Camerún", Caf, ["CAMEROON"]),
    country!("Sudáfrica", Caf, ["SOUTH AFRICA"]),
    country!("Senegal", Caf, ["SENEGAL"]),
    country!("Argelia", Caf, ["ALGERIA"]),
    country!("Burkina Faso", Caf, ["BURKINA FASO"]),
    country!(
        "Costa de Marfil",
        Caf,
        ["CÔTE D'IVOIRE", "IVORY COAST", "COTE DIVOIRE"]
    ),
    country!("Ghana", Caf, ["GHANA"]),
    country!("Guinea", Caf, ["GUINEA"]),
    country!("Malí", Caf, ["MALI"]),
    country!("Zambia", Caf, ["ZAMBIA"]),
    country!("RD Congo", Caf, ["DR CONGO", "CONGO DR"]),
    country!("Cabo Verde", Caf, ["CAPE VERDE"]),
    // ---- AFC ----
    country!("Japón", Afc, ["JAPAN"]),
    country!(
        "Corea del Sur",
        Afc,
        [
            "SOUTH KOREA",
            "KOREA SOUTH",
            "COREA DEL SUR",
            "KOREA REPUBLIC"
        ]
    ),
    country!("China", Afc, ["CHINA", "CHINA PR"]),
    country!("Irán", Afc, ["IRAN"]),
    country!("Arabia Saudita", Afc, ["SAUDI ARABIA"]),
    country!("Australia", Afc, ["AUSTRALIA"]),
    country!("Irak", Afc, ["IRAQ"]),
    country!("Jordania", Afc, ["JORDAN"]),
    country!(
        "Corea del Norte",
        Afc,
        ["NORTH KOREA", "KOREA NORTH", "COREA DEL NORTE"]
    ),
    country!("Kuwait", Afc, ["KUWAIT"]),
    country!("Líbano", Afc, ["LEBANON"]),
    country!("Omán", Afc, ["OMAN"]),
    country!("Catar", Afc, ["QATAR", "CATAR"]),
    country!("Tailandia", Afc, ["THAILAND"]),
    country!(
        "Emiratos Árabes Unidos",
        Afc,
        ["UAE", "UNITED ARAB EMIRATES", "EMIRATOS ARABES UNIDOS"]
    ),
    country!("Uzbekistán", Afc, ["UZBEKISTAN"]),
    country!("Siria", Afc, ["SYRIA"]),
    // ---- OFC ----
    country!("Nueva Zelanda", Ofc, ["NEW ZEALAND"]),
];

/// Pasa un carácter con acento a su letra base ASCII.
fn fold_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ñ' | 'Ñ' => 'n',
        'ç' | 'Ç' => 'c',
        'ý' | 'ÿ' | 'Ý' => 'y',
        _ => c,
    }
}

/// Normaliza un nombre para comparar: mayúsculas, sin acentos, solo letras,
/// dígitos y espacios simples.
pub fn normalize_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut pending_space = false;
    for c in name.chars() {
        let folded = fold_accent(c);
        if folded.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            for upper in folded.to_uppercase() {
                out.push(upper);
            }
        } else {
            pending_space = true;
        }
    }
    out
}

/// País de una selección a partir de su nombre, si se puede inferir.
///
/// La comparación es exacta (normalizada): "ARGENTINA" es selección, pero
/// "ARGENTINA FC" es un club.
pub fn country_of_name(name: &str) -> Option<Country> {
    let key = normalize_name(name);
    if key.is_empty() {
        return None;
    }
    COUNTRIES
        .iter()
        .find(|entry| {
            normalize_name(entry.country) == key
                || entry
                    .aliases
                    .iter()
                    .any(|alias| normalize_name(alias) == key)
        })
        .map(|entry| Country {
            name: entry.country,
            confederation: entry.confederation,
        })
}

/// Confederación de una etiqueta de país o región ("Argentina", "Asia",
/// "Europa", "Concacaf"...). Devuelve `None` para etiquetas desconocidas o
/// genéricas como "Sin país" o "Internacional".
pub fn confederation_of_label(label: &str) -> Option<Confederation> {
    if let Some(country) = country_of_name(label) {
        return Some(country.confederation);
    }
    match normalize_name(label).as_str() {
        "ASIA" => Some(Confederation::Afc),
        "EUROPA" => Some(Confederation::Uefa),
        "AFRICA" => Some(Confederation::Caf),
        "SUDAMERICA" | "AMERICA DEL SUR" => Some(Confederation::Conmebol),
        "CONCACAF" | "NORTEAMERICA" | "CENTROAMERICA" => Some(Confederation::Concacaf),
        "OCEANIA" => Some(Confederation::Ofc),
        _ => None,
    }
}

/// Selección detectada dentro de un mundo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NationalTeam {
    pub team: TeamId,
    pub country: Country,
}

impl NationalTeam {
    pub fn confederation(self) -> Confederation {
        self.country.confederation
    }
}

/// Todas las selecciones del mundo, ordenadas por confederación, país y id.
///
/// Es la base determinista de los torneos internacionales.
pub fn national_teams(world: &World) -> Vec<NationalTeam> {
    let mut teams: Vec<NationalTeam> = world
        .teams
        .values()
        .filter_map(|team| {
            country_of_name(&team.name).map(|country| NationalTeam {
                team: team.id,
                country,
            })
        })
        .collect();
    teams.sort_by_key(|national| {
        (
            national.country.confederation,
            national.country.name,
            national.team,
        )
    });
    teams
}

/// Estado de los torneos internacionales de un mundo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InternationalReport {
    pub world_cup: Option<CompetitionId>,
    pub continental: BTreeMap<Confederation, CompetitionId>,
    pub friendlies: Option<CompetitionId>,
    /// Selecciones usadas (una por país, ordenadas).
    pub teams: Vec<TeamId>,
    pub warnings: Vec<String>,
}

/// Reglas de un partido internacional.
///
/// 5 cambios en 3 ventanas y banco de 12. El alargue y los penales solo tienen
/// sentido en competiciones eliminatorias (no en amistosos) y suman una
/// ventana extra de cambios.
pub fn international_rules(knockout: bool) -> CompetitionRules {
    CompetitionRules {
        substitutions: 5,
        bench_size: 12,
        extra_time: knockout,
        penalties: knockout,
        extra_time_sub_windows: if knockout { 1 } else { 0 },
        // Los torneos internacionales se juegan en cancha neutral sin gol de visitante.
        away_goals: false,
        match_minutes: 90,
        points_win: 3,
        points_draw: 1,
        points_loss: 0,
        ..CompetitionRules::default()
    }
}

/// Formato de un torneo: grupos con 2 clasificados si hay 8 o más equipos,
/// copa directa si no.
fn tournament_format(team_count: usize, third_place_match: bool) -> CompetitionFormat {
    if team_count < 8 {
        return CompetitionFormat {
            legs: 1,
            group_count: 0,
            teams_per_group: 0,
            qualify_per_group: 0,
            knockout_teams: 0,
            third_place_match,
            neutral_final: true,
            random_draw: false,
        };
    }
    let group_count = (team_count / 4).clamp(2, MAX_GROUPS) as u8;
    CompetitionFormat {
        legs: 1,
        group_count,
        teams_per_group: (team_count / group_count as usize) as u8,
        qualify_per_group: 2,
        knockout_teams: group_count * 2,
        third_place_match,
        neutral_final: true,
        random_draw: false,
    }
}

/// Configura una competición de selecciones a partir de sus equipos.
fn configure_tournament(
    competition: &mut Competition,
    short_name: &str,
    country: &str,
    teams: Vec<TeamId>,
    third_place_match: bool,
    reputation: u8,
) {
    let format = tournament_format(teams.len(), third_place_match);
    competition.short_name = short_name.to_string();
    competition.kind = if format.group_count > 0 {
        CompetitionKind::GroupsAndKnockout
    } else {
        CompetitionKind::Cup
    };
    competition.country = country.to_string();
    competition.teams = teams;
    competition.rules = international_rules(true);
    competition.format = format;
    competition.level = 0;
    competition.reputation = reputation;
}

/// Arma (o actualiza) el Mundial, los torneos continentales y los amistosos.
///
/// Es idempotente y determinista: dos mundos iguales producen exactamente el
/// mismo reporte y el mismo JSON.
pub fn build_international(world: &mut World) -> InternationalReport {
    let mut report = InternationalReport::default();

    // Una selección por país: si el mundo tiene duplicados, gana la de menor id
    // (national_teams ya viene ordenado por confederación, país e id).
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    let mut selections: Vec<(Confederation, &'static str, TeamId)> = Vec::new();
    for national in national_teams(world) {
        if !seen.insert(national.country.name) {
            report.warnings.push(format!(
                "hay más de una selección para {}: se usa la de menor id",
                national.country.name
            ));
            continue;
        }
        selections.push((
            national.country.confederation,
            national.country.name,
            national.team,
        ));
    }

    if selections.len() < MIN_TEAMS {
        report.warnings.push(format!(
            "se detectaron {} selecciones: hacen falta al menos {} para armar torneos internacionales",
            selections.len(),
            MIN_TEAMS
        ));
        return report;
    }

    // Aviso agregado de planteles incompletos (no se descartan selecciones).
    let incomplete = selections
        .iter()
        .filter(|(_, _, team)| {
            world
                .team(*team)
                .map(|team| {
                    team.squad
                        .iter()
                        .filter(|id| world.player(**id).is_some())
                        .count()
                        < 11
                })
                .unwrap_or(true)
        })
        .count();
    if incomplete > 0 {
        report.warnings.push(format!(
            "{incomplete} selecciones tienen plantel incompleto (< 11 jugadores)"
        ));
    }

    let all_teams: Vec<TeamId> = selections.iter().map(|(_, _, team)| *team).collect();
    report.teams = all_teams.clone();

    // --- Mundial: todas las selecciones ---
    let world_cup = world.upsert_competition(WORLD_CUP_NAME, |competition| {
        configure_tournament(
            competition,
            "MUN",
            "Internacional",
            all_teams.clone(),
            true,
            95,
        );
    });
    report.world_cup = Some(world_cup);

    // --- Torneos continentales: solo con suficientes selecciones ---
    for confederation in Confederation::ALL {
        let teams: Vec<TeamId> = selections
            .iter()
            .filter(|(conf, _, _)| *conf == confederation)
            .map(|(_, _, team)| *team)
            .collect();
        if teams.len() < MIN_CONTINENTAL_TEAMS {
            report.warnings.push(format!(
                "{}: {} selecciones, no alcanza para {}",
                confederation.code(),
                teams.len(),
                confederation.continental_cup_name()
            ));
            continue;
        }
        let cup_name = confederation.continental_cup_name();
        let region = confederation.region_label();
        let short_name = confederation.code();
        let id = world.upsert_competition(cup_name, |competition| {
            configure_tournament(competition, short_name, region, teams.clone(), false, 85);
        });
        report.continental.insert(confederation, id);
    }

    // --- Amistosos: contenedor para partidos sueltos entre selecciones ---
    let friendlies = world.upsert_competition(FRIENDLY_NAME, |competition| {
        competition.short_name = "AMI".into();
        competition.kind = CompetitionKind::Friendly;
        competition.country = "Internacional".into();
        competition.teams = all_teams.clone();
        // El amistoso tiene sus propias reglas, editables desde el editor.
        competition.rules = CompetitionRules::friendly();
        competition.format = CompetitionFormat {
            legs: 1,
            group_count: 0,
            teams_per_group: 0,
            qualify_per_group: 0,
            knockout_teams: 0,
            third_place_match: false,
            neutral_final: false,
            random_draw: false,
        };
        competition.level = 0;
        competition.reputation = 60;
    });
    report.friendlies = Some(friendlies);

    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_world(names: &[&str]) -> World {
        let mut world = World::empty();
        for name in names {
            world.create_team(*name);
        }
        world
    }

    fn continent_teams(world: &World, confederation: Confederation) -> Vec<TeamId> {
        national_teams(world)
            .into_iter()
            .filter(|national| national.confederation() == confederation)
            .map(|national| national.team)
            .collect()
    }

    #[test]
    fn normalizes_accents_and_punctuation() {
        assert_eq!(normalize_name("Côte d'Ivoire"), "COTE D IVOIRE");
        assert_eq!(
            normalize_name("  Bosnia y  Herzegovina "),
            "BOSNIA Y HERZEGOVINA"
        );
        assert_eq!(normalize_name("Países Bajos"), "PAISES BAJOS");
        assert_eq!(normalize_name(""), "");
        assert_eq!(normalize_name("FC. Barcelona!!"), "FC BARCELONA");
    }

    #[test]
    fn country_catalog_covers_english_names() {
        assert_eq!(
            country_of_name("ARGENTINA"),
            Some(Country {
                name: "Argentina",
                confederation: Confederation::Conmebol
            })
        );
        assert_eq!(
            country_of_name("CÔTE D'IVOIRE").map(|c| c.confederation),
            Some(Confederation::Caf)
        );
        assert_eq!(
            country_of_name("USA").map(|c| c.confederation),
            Some(Confederation::Concacaf)
        );
        assert_eq!(
            country_of_name("SOUTH KOREA").map(|c| c.confederation),
            Some(Confederation::Afc)
        );
        assert_eq!(
            country_of_name("NEW ZEALAND").map(|c| c.confederation),
            Some(Confederation::Ofc)
        );
        assert_eq!(
            country_of_name("Spain").map(|c| c.confederation),
            Some(Confederation::Uefa)
        );
        assert_eq!(
            country_of_name("España").map(|c| c.confederation),
            Some(Confederation::Uefa)
        );
        assert_eq!(
            country_of_name("NORTHERN IRELAND"),
            Some(Country {
                name: "Irlanda del Norte",
                confederation: Confederation::Uefa
            })
        );
        assert_eq!(
            country_of_name("IRELAND"),
            Some(Country {
                name: "Irlanda",
                confederation: Confederation::Uefa
            })
        );
    }

    #[test]
    fn country_catalog_has_no_ambiguous_names() {
        // El mismo alias para dos países haría que la detección dependiera del
        // orden del catálogo. Los alias repetidos dentro del mismo país (por
        // ejemplo "Argentina" y "ARGENTINA") son inofensivos.
        let mut seen: BTreeMap<String, &'static str> = BTreeMap::new();
        for entry in COUNTRIES {
            for name in std::iter::once(entry.country).chain(entry.aliases.iter().copied()) {
                let key = normalize_name(name);
                match seen.get(&key) {
                    Some(existing) => assert_eq!(
                        *existing, entry.country,
                        "nombre repetido entre {existing} y {}: {key}",
                        entry.country
                    ),
                    None => {
                        seen.insert(key, entry.country);
                    }
                }
            }
        }
    }

    #[test]
    fn clubs_are_not_national_teams() {
        for name in [
            "RIVER PLATE",
            "FC BARCELONA",
            "MAN RED",
            "ARGENTINA FC",
            "EUROPEAN CLASSICS",
            "ML DEFAULT EUROPE",
            "THE OLD BOYS",
        ] {
            assert_eq!(country_of_name(name), None, "{name}");
        }
    }

    #[test]
    fn region_labels_map_to_confederations() {
        assert_eq!(confederation_of_label("Asia"), Some(Confederation::Afc));
        assert_eq!(confederation_of_label("Europa"), Some(Confederation::Uefa));
        assert_eq!(
            confederation_of_label("Argentina"),
            Some(Confederation::Conmebol)
        );
        assert_eq!(confederation_of_label("Sin país"), None);
        assert_eq!(confederation_of_label("Internacional"), None);
        assert_eq!(confederation_of_label(""), None);
    }

    #[test]
    fn national_teams_are_sorted_and_classified() {
        let world = test_world(&[
            "JAPAN",
            "ARGENTINA",
            "SPAIN",
            "BRAZIL",
            "MEXICO",
            "NEW ZEALAND",
            "RIVER PLATE",
            "ENGLAND",
        ]);
        let teams = national_teams(&world);
        assert_eq!(teams.len(), 7);
        // Ordenadas por confederación (UEFA, CONMEBOL, CONCACAF, AFC, OFC).
        let codes: Vec<&str> = teams
            .iter()
            .map(|national| national.confederation().code())
            .collect();
        assert_eq!(
            codes,
            vec!["UEFA", "UEFA", "CONMEBOL", "CONMEBOL", "CONCACAF", "AFC", "OFC"]
        );
        // Dos equipos europeos: España antes que Inglaterra por nombre canónico.
        assert_eq!(teams[0].country.name, "España", "orden por nombre canónico");
        assert_eq!(teams[1].country.name, "Inglaterra");
    }

    #[test]
    fn builds_world_cup_continental_cups_and_friendlies() {
        let mut world = test_world(&[
            "ARGENTINA",
            "BRAZIL",
            "URUGUAY",
            "CHILE",
            "SPAIN",
            "FRANCE",
            "ITALY",
            "GERMANY",
            "JAPAN",
            "SOUTH KOREA",
            "IRAN",
            "AUSTRALIA",
            "MEXICO",
            "USA",
            "COSTA RICA",
            "HONDURAS",
            "MOROCCO",
            "SENEGAL",
            "NIGERIA",
            "GHANA",
            "NEW ZEALAND",
        ]);
        let report = build_international(&mut world);

        let world_cup = world.competition(report.world_cup.unwrap()).unwrap();
        assert_eq!(world_cup.name, WORLD_CUP_NAME);
        assert_eq!(world_cup.teams.len(), 21);
        assert_eq!(world_cup.kind, CompetitionKind::GroupsAndKnockout);
        assert_eq!(world_cup.format.group_count, 5); // 21 / 4 = 5
        assert_eq!(world_cup.format.qualify_per_group, 2);
        assert!(world_cup.format.third_place_match);
        assert_eq!(world_cup.rules.substitutions, 5);
        assert_eq!(world_cup.rules.bench_size, 12);
        assert_eq!(world_cup.rules.substitution_windows, 3);
        assert!(world_cup.rules.extra_time && world_cup.rules.penalties);

        // Continentales: todas las confederaciones con 4+ selecciones.
        for confederation in [
            Confederation::Uefa,
            Confederation::Conmebol,
            Confederation::Concacaf,
            Confederation::Caf,
            Confederation::Afc,
        ] {
            let id = *report
                .continental
                .get(&confederation)
                .unwrap_or_else(|| panic!("falta torneo {}", confederation.code()));
            let cup = world.competition(id).unwrap();
            assert_eq!(cup.name, confederation.continental_cup_name());
            assert_eq!(cup.country, confederation.region_label());
            assert_eq!(
                cup.teams.len(),
                continent_teams(&world, confederation).len()
            );
            assert!(cup.rules.extra_time && cup.rules.penalties);
        }
        // Oceanía tiene una sola selección: no hay torneo.
        assert!(!report.continental.contains_key(&Confederation::Ofc));
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("OFC")));

        let friendlies = world.competition(report.friendlies.unwrap()).unwrap();
        assert_eq!(friendlies.kind, CompetitionKind::Friendly);
        assert!(!friendlies.rules.extra_time && !friendlies.rules.penalties);
        assert_eq!(friendlies.teams.len(), 21);

        assert!(world.validate().is_empty(), "{:?}", world.validate());
    }

    #[test]
    fn small_number_of_selections_plays_direct_knockout() {
        let mut world = test_world(&["ARGENTINA", "BRAZIL", "URUGUAY", "CHILE"]);
        let report = build_international(&mut world);
        let world_cup = world.competition(report.world_cup.unwrap()).unwrap();
        assert_eq!(world_cup.kind, CompetitionKind::Cup);
        assert_eq!(world_cup.format.group_count, 0);
        // Copa América sí se arma: 4 selecciones sudamericanas.
        let copa = world
            .competition(*report.continental.get(&Confederation::Conmebol).unwrap())
            .unwrap();
        assert_eq!(copa.teams.len(), 4);
    }

    #[test]
    fn empty_world_only_reports_a_warning() {
        let mut world = World::empty();
        let report = build_international(&mut world);
        assert!(world.competitions.is_empty());
        assert!(report.world_cup.is_none());
        assert!(report.friendlies.is_none());
        assert!(report.continental.is_empty());
        assert!(!report.warnings.is_empty());
    }

    #[test]
    fn build_is_idempotent_and_deterministic() {
        let names = [
            "ARGENTINA",
            "BRAZIL",
            "URUGUAY",
            "CHILE",
            "ECUADOR",
            "PARAGUAY",
            "SPAIN",
            "FRANCE",
            "ITALY",
            "GERMANY",
            "PORTUGAL",
            "ENGLAND",
            "JAPAN",
            "SOUTH KOREA",
            "IRAN",
            "MEXICO",
            "USA",
            "MOROCCO",
            "SENEGAL",
            "NEW ZEALAND",
        ];
        let mut a = test_world(&names);
        let mut b = test_world(&names);

        let first = build_international(&mut a);
        let second = build_international(&mut a);
        let other = build_international(&mut b);

        assert_eq!(first, second, "el reporte no cambia entre corridas");
        assert_eq!(first, other, "dos mundos iguales dan el mismo reporte");
        assert_eq!(a.competitions, b.competitions);
        assert_eq!(
            a.to_json().to_string_pretty(),
            b.to_json().to_string_pretty()
        );
        assert_eq!(
            a.to_json().to_string_pretty(),
            {
                let mut again = a.clone();
                build_international(&mut again);
                again.to_json().to_string_pretty()
            },
            "no se duplican competiciones"
        );
    }

    #[test]
    fn duplicate_selections_are_reported() {
        let mut world = test_world(&["ARGENTINA", "Argentina", "BRAZIL"]);
        let report = build_international(&mut world);
        assert_eq!(report.teams.len(), 2);
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("más de una selección")));
    }

    #[test]
    fn international_rules_are_distinct_from_club_rules() {
        let cup = international_rules(true);
        let friendly = international_rules(false);
        assert_eq!((cup.substitutions, cup.bench_size), (5, 12));
        assert_eq!(cup.substitution_windows, 3);
        assert_eq!(cup.total_substitution_windows(true), 4);
        assert!(cup.extra_time && cup.penalties);
        assert_eq!(friendly.total_substitution_windows(false), 3);
        assert!(!friendly.extra_time && !friendly.penalties);
        assert!(!cup.away_goals);
        assert_eq!(
            (cup.points_win, cup.points_draw, cup.points_loss),
            (3, 1, 0)
        );
    }
}
