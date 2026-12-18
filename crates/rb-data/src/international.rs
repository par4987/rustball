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
//! - Si una confederación tiene más selecciones que cupos (`InternationalConfig`),
//!   se arma "Eliminatorias [Confederación]" como liga. La fase final de cada
//!   torneo se recorta a los clasificados en `rb-comp::Season`.
//! - Reglas internacionales: 3 cambios, banco de 12, alargue y penales en las
//!   competiciones eliminatorias (en amistosos no tienen sentido), puntos 3/1/0.
//! - La siembra es determinista (`random_draw = false`) y los equipos se
//!   ordenan por confederación, país y id.

use std::collections::{BTreeMap, BTreeSet};

use crate::jsonable::{as_array, as_object, field, field_or, Json, Jsonable};
use crate::model::{
    Competition, CompetitionFormat, CompetitionId, CompetitionKind, CompetitionRules, PlayerId,
    TeamId,
};
use crate::world::World;

/// Torneo mundial de selecciones.
pub const WORLD_CUP_NAME: &str = "Mundial";
/// Contenedor de amistosos internacionales.
pub const FRIENDLY_NAME: &str = "Amistosos Internacionales";
/// Prefijo de nombre de las eliminatorias ("Eliminatorias Mundial", ...).
///
/// Las eliminatorias se generan cuando una confederación tiene más selecciones
/// que cupos: ver [`build_international`].
pub const QUALIFIERS_PREFIX: &str = "Eliminatorias";
/// Mínimo de selecciones para armar un torneo continental.
pub const MIN_CONTINENTAL_TEAMS: usize = 4;
/// Mínimo de selecciones para armar cualquier competición.
pub const MIN_TEAMS: usize = 2;
/// Con esta cantidad de selecciones o menos no se arman eliminatorias: juegan
/// todas (ver [`build_international`]).
pub const MAX_TEAMS_WITHOUT_QUALIFIERS: usize = 8;
/// Máximo de grupos que se generan en un torneo de selecciones.
pub const MAX_GROUPS: usize = 8;
/// Tope de jugadores en una convocatoria de selección: 11 titulares + 12 de
/// banco, coherente con [`international_rules`].
pub const MAX_CALLUP: usize = 23;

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

    /// Nombre de la competición de eliminatorias de la confederación.
    pub fn qualifiers_name(self) -> String {
        format!("{QUALIFIERS_PREFIX} {}", self.code())
    }
}

impl Jsonable for Confederation {
    fn to_json(&self) -> Json {
        Json::Str(self.code().to_string())
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        let code = j
            .as_str()
            .ok_or_else(|| "se esperaba string para Confederation".to_string())?;
        Self::ALL
            .iter()
            .copied()
            .find(|confederation| confederation.code().eq_ignore_ascii_case(code))
            .ok_or_else(|| format!("confederación desconocida '{code}'"))
    }
}

/// Papel de una competición dentro del ciclo internacional de `N` temporadas.
///
/// El ciclo por defecto (`cycle_seasons = 4`) es el de la propuesta:
/// - Mundial: `season % 4 == 2`
/// - Continentales: `season % 4 == 0`
/// - Eliminatorias: `season % 4 == 1` y `season % 4 == 3`
///
/// Con otro largo de ciclo se reparte igual: continental en el desfase 0,
/// Mundial en la mitad del ciclo y eliminatorias en el resto. Con ciclo 1 o 2
/// los torneos se juegan todos los años (no hay años libres para eliminatorias).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InternationalSlot {
    /// Torneo continental de selecciones (Eurocopa, Copa América, ...).
    Continental,
    /// Eliminatorias (al Mundial o continentales).
    Qualifiers,
    /// Mundial de selecciones.
    WorldCup,
    /// Amistosos: fuera del calendario automático de la temporada.
    Friendlies,
}

crate::impl_json_enum!(InternationalSlot {
    Continental,
    Qualifiers,
    WorldCup,
    Friendlies
});

impl InternationalSlot {
    /// Todas las variantes en orden fijo.
    pub const ALL: [InternationalSlot; 4] = [
        InternationalSlot::Continental,
        InternationalSlot::Qualifiers,
        InternationalSlot::WorldCup,
        InternationalSlot::Friendlies,
    ];

    /// Identificador estable para mostrar o guardar.
    pub fn name(self) -> &'static str {
        match self {
            InternationalSlot::Continental => "Continental",
            InternationalSlot::Qualifiers => "Qualifiers",
            InternationalSlot::WorldCup => "WorldCup",
            InternationalSlot::Friendlies => "Friendlies",
        }
    }

    /// Papel de una competición según su nombre, si es internacional.
    ///
    /// Mismo criterio que [`is_international_competition`]: se reconoce por
    /// nombre, así que una competición internacional renombrada deja de
    /// detectarse (el calendario guardado en [`InternationalState`] la conserva).
    pub fn of_competition(competition: &Competition) -> Option<Self> {
        let name = competition.name.as_str();
        if name == WORLD_CUP_NAME {
            return Some(InternationalSlot::WorldCup);
        }
        if Confederation::ALL
            .iter()
            .any(|confederation| confederation.continental_cup_name() == name)
        {
            return Some(InternationalSlot::Continental);
        }
        if name == FRIENDLY_NAME {
            return Some(InternationalSlot::Friendlies);
        }
        if name.starts_with(QUALIFIERS_PREFIX) {
            return Some(InternationalSlot::Qualifiers);
        }
        None
    }

    /// ¿Esta competición se juega en `season` con un ciclo de `cycle_seasons`?
    ///
    /// Usa `rem_euclid` para que los años negativos también caigan en el ciclo.
    pub fn active(self, season: i32, cycle_seasons: u8) -> bool {
        if self == InternationalSlot::Friendlies {
            return true;
        }
        let cycle = cycle_seasons.max(1) as i32;
        if cycle == 1 {
            return true;
        }
        let offset = season.rem_euclid(cycle) as u8;
        let half = (cycle / 2) as u8;
        match self {
            InternationalSlot::Continental => offset == 0,
            InternationalSlot::WorldCup => offset == half,
            InternationalSlot::Qualifiers => offset != 0 && offset != half,
            InternationalSlot::Friendlies => true,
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

/// ¿El equipo es una selección nacional?
///
/// Se detecta por nombre contra el catálogo [`COUNTRIES`], igual que
/// [`national_teams`]: un club también tiene `Team::country`, así que ese campo
/// no sirve para distinguirlos.
pub fn is_national_team(world: &World, team: TeamId) -> bool {
    national_country(world, team).is_some()
}

/// País de una selección, si el equipo existe y su nombre es el de un país.
pub fn national_country(world: &World, team: TeamId) -> Option<Country> {
    world.team(team).and_then(|team| country_of_name(&team.name))
}

/// Estado de los torneos internacionales de un mundo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InternationalReport {
    pub world_cup: Option<CompetitionId>,
    pub continental: BTreeMap<Confederation, CompetitionId>,
    /// Eliminatorias por confederación, si hubo más selecciones que cupos.
    pub qualifiers: BTreeMap<Confederation, CompetitionId>,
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

    // Calendario del ciclo: se conserva lo asignado a competiciones que siguen
    // existiendo y se completa por nombre. Es idempotente y no reordena nada.
    let existing: BTreeSet<CompetitionId> = world.competitions.keys().copied().collect();
    world
        .international
        .calendar
        .retain(|competition, _| existing.contains(competition));
    for (id, competition) in &world.competitions {
        if let Some(slot) = InternationalSlot::of_competition(competition) {
            world.international.calendar.entry(*id).or_insert(slot);
        }
    }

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

    // Selecciones agrupadas por confederación (orden ya determinista).
    let mut by_confederation: BTreeMap<Confederation, Vec<TeamId>> = BTreeMap::new();
    for (confederation, _, team) in &selections {
        by_confederation
            .entry(*confederation)
            .or_default()
            .push(*team);
    }

    // --- Mundial: todas las selecciones inscriptas ---
    //
    // La fase final recorta los participantes a los clasificados en la temporada
    // (ver `rb-comp::Season`): acá se registra el universo de selecciones.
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
    world
        .international
        .calendar
        .insert(world_cup, InternationalSlot::WorldCup);
    report.world_cup = Some(world_cup);

    // --- Torneos continentales: solo con suficientes selecciones ---
    for confederation in Confederation::ALL {
        let teams = by_confederation
            .get(&confederation)
            .cloned()
            .unwrap_or_default();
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
        world
            .international
            .calendar
            .insert(id, InternationalSlot::Continental);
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
    world
        .international
        .calendar
        .insert(friendlies, InternationalSlot::Friendlies);
    report.friendlies = Some(friendlies);

    // --- Eliminatorias: sólo si sobran selecciones ---
    //
    // Una eliminatoria por confederación cuando hay más selecciones que cupos
    // (del Mundial o del continental) y el mundo tiene más de
    // [`MAX_TEAMS_WITHOUT_QUALIFIERS`] selecciones. La temporada decide a qué
    // fase final clasifica cada año (ver `rb-comp::Season`).
    let mut wanted: BTreeSet<CompetitionId> = BTreeSet::new();
    if selections.len() > MAX_TEAMS_WITHOUT_QUALIFIERS {
        for confederation in Confederation::ALL {
            let teams = by_confederation
                .get(&confederation)
                .cloned()
                .unwrap_or_default();
            if teams.len() < MIN_TEAMS {
                continue;
            }
            let world_cup_needs = world
                .international
                .config
                .world_cup_slots_for(confederation)
                .is_some_and(|slots| teams.len() > slots as usize);
            let has_continental = teams.len() >= MIN_CONTINENTAL_TEAMS;
            let continental_needs = has_continental
                && world
                    .international
                    .config
                    .continental_slots_for(confederation)
                    .is_some_and(|slots| teams.len() > slots as usize);
            if !world_cup_needs && !continental_needs {
                continue;
            }
            let name = confederation.qualifiers_name();
            let id = world.upsert_competition(&name, |competition| {
                competition.short_name = confederation.code().to_string();
                competition.kind = CompetitionKind::League;
                competition.country = confederation.region_label().to_string();
                competition.teams = teams.clone();
                competition.rules = international_rules(false);
                competition.format = CompetitionFormat {
                    legs: 1,
                    random_draw: false,
                    neutral_final: false,
                    ..CompetitionFormat::default()
                };
                competition.level = 0;
                competition.reputation = 75;
            });
            world
                .international
                .calendar
                .insert(id, InternationalSlot::Qualifiers);
            report.qualifiers.insert(confederation, id);
            wanted.insert(id);
        }
    }

    // Limpia eliminatorias que dejaron de corresponder (por ejemplo, si se
    // quitaron selecciones o se subieron los cupos). Se borran también sus
    // ediciones para no dejar referencias colgadas.
    let stale: Vec<CompetitionId> = world
        .competitions
        .values()
        .filter(|competition| {
            competition.name.starts_with(QUALIFIERS_PREFIX) && !wanted.contains(&competition.id)
        })
        .map(|competition| competition.id)
        .collect();
    for id in stale {
        world.international.calendar.remove(&id);
        world.international.editions.remove(&id);
        world.remove_competition(id);
    }

    report
}

// ---------------------------------------------------------------------------
// Estado internacional persistente (Fase 0: fundaciones)
// ---------------------------------------------------------------------------

/// Configuración del ciclo internacional.
///
/// Los valores son deterministas y editables a mano en el JSON: la interfaz
/// para tocarlos desde el juego llega en una fase posterior.
///
/// Los cupos son opcionales: `world_cup_slots = 0` (o un cupo de confederación
/// en `0`) significa "sin límite" y no genera eliminatorias. Si hay más
/// selecciones que cupos, [`build_international`] arma una competición de
/// eliminatorias por confederación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternationalConfig {
    /// Temporadas que dura un ciclo (Mundial y continentales cada 4).
    pub cycle_seasons: u8,
    /// Cupos totales del Mundial. `0` = sin límite (juegan todas).
    pub world_cup_slots: u16,
    /// Cupos del Mundial por confederación. La suma se recorta contra
    /// [`Self::world_cup_slots`] en el orden fijo de [`Confederation::ALL`]
    /// (ver [`Self::world_cup_allocation`]).
    pub confederation_slots: BTreeMap<Confederation, u16>,
    /// Cupos de cada torneo continental por confederación. `0` o ausente =
    /// sin límite.
    pub continental_slots: BTreeMap<Confederation, u16>,
    /// Tamaño objetivo de convocatoria (`1..=`[`MAX_CALLUP`]).
    pub callup_size: u8,
}

/// Cupos por defecto al Mundial: reparten los 32 cupos entre las
/// confederaciones (deterministas, editables en el JSON).
fn default_confederation_slots() -> BTreeMap<Confederation, u16> {
    [
        (Confederation::Uefa, 14),
        (Confederation::Conmebol, 4),
        (Confederation::Concacaf, 4),
        (Confederation::Caf, 5),
        (Confederation::Afc, 4),
        (Confederation::Ofc, 1),
    ]
    .into_iter()
    .collect()
}

/// Cupos por defecto de los torneos continentales (amplios: casi siempre
/// entran todas para mundos chicos).
fn default_continental_slots() -> BTreeMap<Confederation, u16> {
    [
        (Confederation::Uefa, 16),
        (Confederation::Conmebol, 10),
        (Confederation::Concacaf, 8),
        (Confederation::Caf, 12),
        (Confederation::Afc, 8),
        (Confederation::Ofc, 4),
    ]
    .into_iter()
    .collect()
}

impl Default for InternationalConfig {
    fn default() -> Self {
        Self {
            cycle_seasons: 4,
            world_cup_slots: 32,
            confederation_slots: default_confederation_slots(),
            continental_slots: default_continental_slots(),
            callup_size: MAX_CALLUP as u8,
        }
    }
}

impl InternationalConfig {
    /// Cupos efectivos del Mundial por confederación.
    ///
    /// Vacío = sin límite (cuando [`Self::world_cup_slots`] es `0`). Si la suma
    /// de los cupos configurados supera el total, se recorta en el orden fijo
    /// de [`Confederation::ALL`]: primeras confederaciones primero.
    pub fn world_cup_allocation(&self) -> BTreeMap<Confederation, u16> {
        let mut allocation = BTreeMap::new();
        if self.world_cup_slots == 0 {
            return allocation;
        }
        let mut remaining = self.world_cup_slots;
        for confederation in Confederation::ALL {
            let wanted = self
                .confederation_slots
                .get(&confederation)
                .copied()
                .unwrap_or(0);
            let granted = wanted.min(remaining);
            remaining -= granted;
            allocation.insert(confederation, granted);
        }
        allocation
    }

    /// Cupos del Mundial de una confederación; `None` = sin límite.
    pub fn world_cup_slots_for(&self, confederation: Confederation) -> Option<u16> {
        if self.world_cup_slots == 0 {
            return None;
        }
        self.world_cup_allocation()
            .get(&confederation)
            .copied()
    }

    /// Cupos del continental de una confederación; `None` = sin límite.
    pub fn continental_slots_for(&self, confederation: Confederation) -> Option<u16> {
        match self
            .continental_slots
            .get(&confederation)
            .copied()
            .unwrap_or(0)
        {
            0 => None,
            slots => Some(slots),
        }
    }
}

impl Jsonable for InternationalConfig {
    fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("cycle_seasons".into(), self.cycle_seasons.to_json()),
            ("world_cup_slots".into(), self.world_cup_slots.to_json()),
            (
                "confederation_slots".into(),
                slots_to_json(&self.confederation_slots),
            ),
            (
                "continental_slots".into(),
                slots_to_json(&self.continental_slots),
            ),
            ("callup_size".into(), self.callup_size.to_json()),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        let defaults = Self::default();
        Ok(Self {
            cycle_seasons: field_or(j, "cycle_seasons", defaults.cycle_seasons)?,
            world_cup_slots: field_or(j, "world_cup_slots", defaults.world_cup_slots)?,
            confederation_slots: slots_field(
                j,
                "confederation_slots",
                &defaults.confederation_slots,
            )?,
            continental_slots: slots_field(j, "continental_slots", &defaults.continental_slots)?,
            callup_size: field_or(j, "callup_size", defaults.callup_size)?,
        })
    }
}

/// Serializa cupos por confederación como objeto JSON (`{"UEFA": 14, ...}`).
fn slots_to_json(slots: &BTreeMap<Confederation, u16>) -> Json {
    Json::Obj(
        slots
            .iter()
            .map(|(confederation, count)| (confederation.code().to_string(), count.to_json()))
            .collect(),
    )
}

fn slots_from_json(j: &Json) -> Result<BTreeMap<Confederation, u16>, String> {
    if j.is_null() {
        return Ok(BTreeMap::new());
    }
    let mut slots = BTreeMap::new();
    for (name, value) in as_object(j)? {
        let confederation = Confederation::from_json(&Json::Str(name.clone()))?;
        let count = u16::from_json(value)?;
        if slots.insert(confederation, count).is_some() {
            return Err(format!("cupos duplicados para {}", confederation.code()));
        }
    }
    Ok(slots)
}

/// Lee un mapa de cupos opcional: si falta en el JSON usa el default.
fn slots_field(
    j: &Json,
    key: &str,
    fallback: &BTreeMap<Confederation, u16>,
) -> Result<BTreeMap<Confederation, u16>, String> {
    match j.get(key) {
        Some(value) => slots_from_json(value),
        None => Ok(fallback.clone()),
    }
}

/// Convocatoria de una selección nacional.
///
/// Es una relación aparte: convocar **no** cambia [`crate::model::Player::team`],
/// el plantel del club ni el mercado. Un convocado sigue perteneciendo a su
/// club (o siendo agente libre).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NationalSquad {
    /// Convocados, ordenados por id (determinista).
    pub players: Vec<PlayerId>,
    /// Capitán, si está definido. Siempre debe estar entre los convocados.
    pub captain: Option<PlayerId>,
    /// Temporada de la última actualización.
    pub updated_season: i32,
    /// El usuario confirmó la lista. Es una marca de interfaz: los partidos
    /// usan la convocatoria aunque no esté confirmada.
    pub confirmed: bool,
}

impl NationalSquad {
    pub fn len(&self) -> usize {
        self.players.len()
    }

    pub fn is_empty(&self) -> bool {
        self.players.is_empty()
    }

    pub fn contains(&self, player: PlayerId) -> bool {
        self.players.contains(&player)
    }

    /// ¿La convocatoria se puede usar en un partido?
    ///
    /// Válida = no vacía, dentro del tope, sin duplicados, con todos los
    /// jugadores existentes y con el capitán (si hay) convocado. No se exige
    /// `confirmed` ni un mínimo de jugadores: un equipo corto se completa con
    /// juveniles sintéticos, igual que un club con plantel incompleto.
    pub fn is_ready(&self, world: &World) -> bool {
        !self.players.is_empty()
            && self.players.len() <= MAX_CALLUP
            && self
                .captain
                .map_or(true, |captain| self.players.contains(&captain))
            && self.players.iter().enumerate().all(|(index, player)| {
                world.player(*player).is_some() && !self.players[..index].contains(player)
            })
    }
}

crate::impl_json_struct!(NationalSquad {
    players,
    captain,
    updated_season,
    confirmed,
});

/// Edición de un torneo internacional (una entrada por competición).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InternationalEdition {
    /// Temporada en la que se juega.
    pub season: i32,
    /// Selecciones participantes, ordenadas por id.
    pub teams: Vec<TeamId>,
    /// Campeón, si la edición terminó.
    pub champion: Option<TeamId>,
}

crate::impl_json_struct!(InternationalEdition { season, teams, champion });

/// Estado internacional persistente del mundo.
///
/// Es un campo **opcional** del JSON de [`World`]: un guardado viejo sin
/// `"international"` carga con el estado vacío por defecto (ver
/// [`crate::world::World::from_json`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InternationalState {
    pub config: InternationalConfig,
    /// Calendario del ciclo: qué competición ocupa cada casillero.
    ///
    /// Lo rearma [`build_international`] de forma idempotente. Si está vacío
    /// (guardado viejo) [`World::international_slot`] infiere el casillero por
    /// nombre.
    pub calendar: BTreeMap<CompetitionId, InternationalSlot>,
    pub squads: BTreeMap<TeamId, NationalSquad>,
    pub editions: BTreeMap<CompetitionId, InternationalEdition>,
}

impl InternationalState {
    /// Convocatoria de una selección, si existe.
    pub fn squad(&self, selection: TeamId) -> Option<&NationalSquad> {
        self.squads.get(&selection)
    }

    /// Casillero del ciclo de una competición, si el calendario lo conoce.
    pub fn slot(&self, competition: CompetitionId) -> Option<InternationalSlot> {
        self.calendar.get(&competition).copied()
    }

    /// ¿La competición se juega en `season`?
    ///
    /// `true` para competiciones que no son internacionales o que no figuran en
    /// el calendario: sólo el Mundial, los continentales y las eliminatorias
    /// descansan fuera de su año. La versión con fallback por nombre es
    /// [`World::international_active`].
    pub fn active(&self, competition: CompetitionId, season: i32) -> bool {
        match self.calendar.get(&competition) {
            Some(slot) => slot.active(season, self.config.cycle_seasons),
            None => true,
        }
    }

    /// Convocatoria editable de una selección, si existe.
    pub fn squad_mut(&mut self, selection: TeamId) -> Option<&mut NationalSquad> {
        self.squads.get_mut(&selection)
    }

    /// Edición de una competición, si existe.
    pub fn edition(&self, competition: CompetitionId) -> Option<&InternationalEdition> {
        self.editions.get(&competition)
    }

    /// Saca a un jugador de todas las convocatorias y capitanías.
    ///
    /// Se llama al borrar el jugador del mundo para no dejar referencias
    /// colgadas.
    pub fn remove_player(&mut self, player: PlayerId) {
        for squad in self.squads.values_mut() {
            squad.players.retain(|id| *id != player);
            if squad.captain == Some(player) {
                squad.captain = None;
            }
        }
    }

    /// Saca las referencias a un equipo eliminado (convocatoria y ediciones).
    pub fn remove_team(&mut self, team: TeamId) {
        self.squads.remove(&team);
        for edition in self.editions.values_mut() {
            edition.teams.retain(|id| *id != team);
            if edition.champion == Some(team) {
                edition.champion = None;
            }
        }
    }

    /// Problemas de coherencia del estado internacional (vacío = todo bien).
    ///
    /// [`World::validate`] lo agrega a sus propios chequeos.
    pub fn validate(&self, world: &World) -> Vec<String> {
        let mut problems = Vec::new();

        if self.config.cycle_seasons == 0 {
            problems
                .push("configuración internacional: el ciclo debe durar al menos 1".into());
        }
        if self.config.callup_size == 0 || self.config.callup_size as usize > MAX_CALLUP {
            problems.push(format!(
                "configuración internacional: convocatoria de {} (rango 1..={MAX_CALLUP})",
                self.config.callup_size
            ));
        }

        // Un país no puede tener dos selecciones: la detección por nombre sería
        // ambigua en torneos y convocatorias.
        let mut countries: BTreeMap<&'static str, TeamId> = BTreeMap::new();
        for (id, team) in &world.teams {
            let Some(country) = country_of_name(&team.name) else {
                continue;
            };
            if let Some(previous) = countries.insert(country.name, *id) {
                problems.push(format!(
                    "selecciones duplicadas para {}: {previous} y {id}",
                    country.name
                ));
            }
        }

        // El calendario del ciclo sólo puede apuntar a competiciones existentes.
        for competition in self.calendar.keys() {
            if !world.competitions.contains_key(competition) {
                problems.push(format!(
                    "calendario internacional: competición {competition} inexistente"
                ));
            }
        }

        // Las competiciones internacionales solo admiten selecciones.
        for (id, competition) in &world.competitions {
            if !is_international_competition(competition) {
                continue;
            }
            for team in &competition.teams {
                if !is_national_team(world, *team) {
                    problems.push(format!(
                        "competición internacional {id}: {team} no es una selección"
                    ));
                }
            }
        }

        // Ediciones: competición existente, participantes válidos y campeón
        // entre los participantes.
        for (competition, edition) in &self.editions {
            if !world.competitions.contains_key(competition) {
                problems.push(format!(
                    "edición internacional {competition}: competición inexistente"
                ));
            }
            let mut seen = BTreeSet::new();
            for team in &edition.teams {
                if !is_national_team(world, *team) {
                    problems.push(format!(
                        "edición internacional {competition}: {team} no es una selección"
                    ));
                }
                if !seen.insert(*team) {
                    problems.push(format!(
                        "edición internacional {competition}: {team} duplicado"
                    ));
                }
            }
            if let Some(champion) = edition.champion {
                if !edition.teams.contains(&champion) {
                    problems.push(format!(
                        "edición internacional {competition}: campeón {champion} no participó"
                    ));
                }
            }
        }

        // Convocatorias: selección real, tope, sin duplicados, jugadores
        // elegibles y como máximo una selección por jugador.
        let mut called_by: BTreeMap<PlayerId, TeamId> = BTreeMap::new();
        for (selection, squad) in &self.squads {
            if !is_national_team(world, *selection) {
                problems.push(format!(
                    "convocatoria de {selection}: no es una selección nacional"
                ));
                continue;
            }
            if squad.players.len() > MAX_CALLUP {
                problems.push(format!(
                    "convocatoria de {selection}: {} jugadores (máximo {MAX_CALLUP})",
                    squad.players.len()
                ));
            }
            if squad.players.len() > self.config.callup_size as usize {
                problems.push(format!(
                    "convocatoria de {selection}: {} jugadores (configurado {})",
                    squad.players.len(),
                    self.config.callup_size
                ));
            }
            let mut seen = BTreeSet::new();
            for player in &squad.players {
                if !seen.insert(*player) {
                    problems.push(format!(
                        "convocatoria de {selection}: jugador {player} duplicado"
                    ));
                    continue;
                }
                if world.player(*player).is_none() {
                    problems.push(format!(
                        "convocatoria de {selection}: jugador {player} inexistente"
                    ));
                } else if !player_eligible(world, *selection, *player) {
                    problems.push(format!(
                        "convocatoria de {selection}: jugador {player} no elegible"
                    ));
                }
                if let Some(other) = called_by.insert(*player, *selection) {
                    problems.push(format!(
                        "jugador {player} convocado por {other} y {selection}"
                    ));
                }
            }
            if let Some(captain) = squad.captain {
                if !squad.players.contains(&captain) {
                    problems.push(format!(
                        "convocatoria de {selection}: capitán {captain} no está convocado"
                    ));
                }
            }
        }

        problems
    }
}

impl Jsonable for InternationalState {
    fn to_json(&self) -> Json {
        // Mapas como arrays de entradas con id: mismo estilo que equipos y
        // jugadores, y el orden lo fija el BTreeMap.
        let squads = Json::Arr(
            self.squads
                .iter()
                .map(|(selection, squad)| {
                    let mut fields = vec![("team".to_string(), selection.to_json())];
                    if let Json::Obj(inner) = squad.to_json() {
                        fields.extend(inner);
                    }
                    Json::Obj(fields)
                })
                .collect(),
        );
        let editions = Json::Arr(
            self.editions
                .iter()
                .map(|(competition, edition)| {
                    let mut fields = vec![("competition".to_string(), competition.to_json())];
                    if let Json::Obj(inner) = edition.to_json() {
                        fields.extend(inner);
                    }
                    Json::Obj(fields)
                })
                .collect(),
        );
        let calendar = Json::Arr(
            self.calendar
                .iter()
                .map(|(competition, slot)| {
                    Json::Obj(vec![
                        ("competition".to_string(), competition.to_json()),
                        ("slot".to_string(), slot.to_json()),
                    ])
                })
                .collect(),
        );
        Json::Obj(vec![
            ("config".into(), self.config.to_json()),
            ("calendar".into(), calendar),
            ("squads".into(), squads),
            ("editions".into(), editions),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        let config = match j.get("config") {
            Some(value) => InternationalConfig::from_json(value)?,
            None => InternationalConfig::default(),
        };
        let mut calendar = BTreeMap::new();
        if let Some(value) = j.get("calendar") {
            for item in as_array(value)? {
                let competition = CompetitionId::from_json(field(item, "competition")?)?;
                let slot = InternationalSlot::from_json(field(item, "slot")?)?;
                if calendar.insert(competition, slot).is_some() {
                    return Err(format!("calendario duplicado para {competition}"));
                }
            }
        }
        let mut squads = BTreeMap::new();
        if let Some(value) = j.get("squads") {
            for item in as_array(value)? {
                let selection = TeamId::from_json(field(item, "team")?)?;
                let squad = NationalSquad::from_json(item)?;
                if squads.insert(selection, squad).is_some() {
                    return Err(format!("convocatoria duplicada para {selection}"));
                }
            }
        }
        let mut editions = BTreeMap::new();
        if let Some(value) = j.get("editions") {
            for item in as_array(value)? {
                let competition = CompetitionId::from_json(field(item, "competition")?)?;
                let edition = InternationalEdition::from_json(item)?;
                if editions.insert(competition, edition).is_some() {
                    return Err(format!("edición duplicada para {competition}"));
                }
            }
        }
        Ok(Self {
            config,
            calendar,
            squads,
            editions,
        })
    }
}

/// ¿`player` puede ser convocado por `selection`?
///
/// La selección tiene que ser nacional y el jugador existir. La nacionalidad se
/// compara normalizada contra el catálogo de países (mismo criterio que
/// [`country_of_name`]). **No se exige club**: un agente libre es elegible.
pub fn player_eligible(world: &World, selection: TeamId, player: PlayerId) -> bool {
    let Some(country) = national_country(world, selection) else {
        return false;
    };
    let Some(player) = world.player(player) else {
        return false;
    };
    country_of_name(&player.nationality) == Some(country)
}

/// ¿La competición es uno de los torneos internacionales de selecciones que
/// arma [`build_international`]?
///
/// Se reconoce por nombre (Mundial, continentales y amistosos). Limitación
/// conocida: una competición internacional renombrada deja de detectarse.
pub fn is_international_competition(competition: &Competition) -> bool {
    InternationalSlot::of_competition(competition).is_some()
}

impl World {
    /// Asegura el estado internacional: crea o actualiza el Mundial, los
    /// torneos continentales y los amistosos.
    ///
    /// Es idempotente (ver [`build_international`]) y es el punto de entrada
    /// previsto para carga de mundo, importación y arranque de modos (la
    /// integración en esos flujos llega en la Fase 1).
    pub fn ensure_international(&mut self) -> InternationalReport {
        build_international(self)
    }

    /// Casillero del ciclo de una competición internacional.
    ///
    /// Usa el calendario guardado y, si no está (guardado viejo o competición
    /// agregada a mano), lo infiere por nombre.
    pub fn international_slot(&self, competition: CompetitionId) -> Option<InternationalSlot> {
        if let Some(slot) = self.international.slot(competition) {
            return Some(slot);
        }
        self.competition(competition)
            .and_then(InternationalSlot::of_competition)
    }

    /// ¿La competición se juega en `season`? `true` para las de clubes.
    pub fn international_active(&self, competition: CompetitionId, season: i32) -> bool {
        match self.international_slot(competition) {
            Some(slot) => slot.active(season, self.international.config.cycle_seasons),
            None => true,
        }
    }

    /// Convocatoria de una selección, si existe.
    pub fn national_squad(&self, selection: TeamId) -> Option<&NationalSquad> {
        self.international.squad(selection)
    }

    /// Convoca a `player` en `selection`.
    ///
    /// Valida que la selección sea nacional, que el jugador exista y sea
    /// elegible, que no esté repetido y que haya lugar (tope [`MAX_CALLUP`]).
    /// No toca `Player.team` ni el plantel del club.
    pub fn call_up(&mut self, selection: TeamId, player: PlayerId) -> Result<(), String> {
        if !is_national_team(self, selection) {
            return Err(format!("{selection} no es una selección nacional"));
        }
        let Some(data) = self.player(player) else {
            return Err(format!("jugador {player} inexistente"));
        };
        if !player_eligible(self, selection, player) {
            return Err(format!(
                "jugador {player} no elegible para {selection}: nacionalidad '{}'",
                data.nationality
            ));
        }
        let season = self.meta.season;
        let squad = self.international.squads.entry(selection).or_default();
        if squad.players.contains(&player) {
            return Err(format!("jugador {player} ya está convocado por {selection}"));
        }
        if squad.players.len() >= MAX_CALLUP {
            return Err(format!(
                "la convocatoria de {selection} ya tiene {MAX_CALLUP} jugadores"
            ));
        }
        squad.players.push(player);
        squad.players.sort();
        squad.updated_season = season;
        squad.confirmed = false;
        Ok(())
    }

    /// Quita a `player` de la convocatoria de `selection`.
    ///
    /// Si era el capitán, la capitanía queda vacía.
    pub fn remove_callup(&mut self, selection: TeamId, player: PlayerId) -> Result<(), String> {
        let season = self.meta.season;
        let squad = self
            .international
            .squads
            .get_mut(&selection)
            .ok_or_else(|| format!("{selection} no tiene convocatoria"))?;
        let index = squad
            .players
            .iter()
            .position(|id| *id == player)
            .ok_or_else(|| format!("jugador {player} no está convocado por {selection}"))?;
        squad.players.remove(index);
        if squad.captain == Some(player) {
            squad.captain = None;
        }
        squad.updated_season = season;
        squad.confirmed = false;
        Ok(())
    }

    /// Completa la convocatoria con los mejores jugadores elegibles hasta el
    /// tope configurado.
    ///
    /// Conserva los convocados actuales que sigan siendo elegibles y agrega el
    /// resto por overall descendente con desempate por id: es determinista e
    /// idempotente. Devuelve cuántos jugadores agregó. El balance por puesto se
    /// resuelve en la pantalla de convocatoria (Fase 2).
    pub fn auto_callup(&mut self, selection: TeamId) -> Result<usize, String> {
        if !is_national_team(self, selection) {
            return Err(format!("{selection} no es una selección nacional"));
        }
        let limit = (self.international.config.callup_size as usize).clamp(1, MAX_CALLUP);
        let mut chosen: Vec<PlayerId> = self
            .international
            .squads
            .get(&selection)
            .map(|squad| squad.players.clone())
            .unwrap_or_default();
        chosen.retain(|id| player_eligible(self, selection, *id));
        chosen.sort();
        chosen.dedup();
        chosen.truncate(limit);

        let mut candidates: Vec<(u8, PlayerId)> = self
            .players
            .values()
            .filter(|player| player_eligible(self, selection, player.id))
            .filter(|player| !chosen.contains(&player.id))
            .map(|player| (player.overall(), player.id))
            .collect();
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

        let before = chosen.len();
        for (_, id) in candidates {
            if chosen.len() >= limit {
                break;
            }
            chosen.push(id);
        }
        let added = chosen.len() - before;
        chosen.sort();

        let season = self.meta.season;
        let squad = self.international.squads.entry(selection).or_default();
        squad.players = chosen;
        if squad
            .captain
            .is_some_and(|captain| !squad.players.contains(&captain))
        {
            squad.captain = None;
        }
        squad.updated_season = season;
        squad.confirmed = false;
        Ok(added)
    }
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

    // ---------------------------------------------------------------------
    // Estado internacional: convocatorias y compatibilidad de guardados
    // ---------------------------------------------------------------------

    use crate::import::generate_player;
    use crate::model::Position;

    /// Agrega al mundo un jugador de `team` con nacionalidad explícita.
    fn spawn_player(world: &mut World, team: TeamId, nationality: &str, number: u8) -> PlayerId {
        let mut player = generate_player(
            team,
            Position::Cmf,
            number,
            &format!("{nationality} {number}"),
        );
        player.nationality = nationality.to_string();
        world.add_player(player)
    }

    #[test]
    fn helpers_detect_national_teams_by_name() {
        let mut world = World::empty();
        let selection = world.create_team("Argentina");
        let club = world.create_team("RIVER PLATE");
        assert!(is_national_team(&world, selection));
        assert_eq!(
            national_country(&world, selection).map(|country| country.name),
            Some("Argentina")
        );
        assert!(!is_national_team(&world, club));
        assert_eq!(national_country(&world, club), None);
        assert_eq!(national_country(&world, TeamId(999)), None);
        assert!(!is_national_team(&world, TeamId(999)));
    }

    #[test]
    fn match_squad_uses_callup_for_selection_and_club_squad_for_clubs() {
        let mut world = World::empty();
        let selection = world.create_team("Argentina");
        let club = world.create_team("Club Atlético");
        // Jugador "legacy": hoy pertenece a la propia selección.
        let legacy = spawn_player(&mut world, selection, "Argentina", 1);
        let club_player = spawn_player(&mut world, club, "Argentina", 2);

        // Sin convocatoria la selección conserva el comportamiento viejo.
        assert_eq!(world.match_squad(selection), vec![legacy]);
        assert_eq!(world.match_squad(club), vec![club_player]);

        world.call_up(selection, club_player).unwrap();
        // Con convocatoria válida manda la lista, no el plantel del club.
        assert_eq!(world.match_squad(selection), vec![club_player]);
        assert_eq!(
            world.match_squad(club),
            vec![club_player],
            "el club no cambia"
        );

        // Convocar no cambia la pertenencia del jugador.
        assert_eq!(world.player(club_player).unwrap().team, Some(club));
        assert!(world.team(club).unwrap().squad.contains(&club_player));

        world.remove_callup(selection, club_player).unwrap();
        assert_eq!(
            world.match_squad(selection),
            vec![legacy],
            "vuelve al plantel"
        );
    }

    #[test]
    fn call_up_rejects_ineligible_duplicates_and_excess() {
        let mut world = World::empty();
        let selection = world.create_team("Argentina");
        let club = world.create_team("Club");
        let first = spawn_player(&mut world, club, "Argentina", 1);

        assert!(world.call_up(club, first).is_err(), "un club no convoca");
        world.call_up(selection, first).unwrap();
        assert!(world
            .call_up(selection, first)
            .unwrap_err()
            .contains("ya está convocado"));

        let brazilian = spawn_player(&mut world, club, "Brasil", 2);
        assert!(world
            .call_up(selection, brazilian)
            .unwrap_err()
            .contains("no elegible"));

        for number in 3..=24 {
            let id = spawn_player(&mut world, club, "Argentina", number);
            world.call_up(selection, id).unwrap();
        }
        assert_eq!(world.national_squad(selection).unwrap().len(), MAX_CALLUP);
        let extra = spawn_player(&mut world, club, "Argentina", 25);
        assert!(world.call_up(selection, extra).unwrap_err().contains("23"));
    }

    #[test]
    fn auto_callup_is_deterministic_and_respects_the_limit() {
        let mut world = World::empty();
        let selection = world.create_team("Argentina");
        let club = world.create_team("Club");
        for number in 1..=30 {
            spawn_player(&mut world, club, "Argentina", number);
        }
        let brazilian = spawn_player(&mut world, club, "Brasil", 40);
        world.international.config.callup_size = 18;

        assert_eq!(world.auto_callup(selection).unwrap(), 18);
        assert_eq!(world.national_squad(selection).unwrap().len(), 18);
        assert_eq!(world.auto_callup(selection).unwrap(), 0, "idempotente");

        let squad = world.national_squad(selection).unwrap().clone();
        assert!(!squad.contains(brazilian), "no convoca inelegibles");
        let unique: BTreeSet<PlayerId> = squad.players.iter().copied().collect();
        assert_eq!(unique.len(), squad.players.len(), "sin duplicados");
        assert!(
            squad.players.windows(2).all(|pair| pair[0] < pair[1]),
            "ordenados por id"
        );
        assert!(squad
            .players
            .iter()
            .all(|id| player_eligible(&world, selection, *id)));
    }

    #[test]
    fn world_roundtrip_keeps_international_state() {
        let mut world = World::sample();
        let selection = national_teams(&world)
            .into_iter()
            .find(|national| national.country.name == "Argentina")
            .expect("el mundo de ejemplo tiene Argentina")
            .team;
        let club = world
            .teams
            .values()
            .map(|team| team.id)
            .find(|id| !is_national_team(&world, *id))
            .unwrap();
        let player = world.players_of(club)[0].id;
        world.call_up(selection, player).unwrap();
        world
            .international
            .squads
            .get_mut(&selection)
            .unwrap()
            .captain = Some(player);
        let competition = *world.competitions.keys().next().unwrap();
        world.international.editions.insert(
            competition,
            InternationalEdition {
                season: world.meta.season + 1,
                teams: vec![selection],
                champion: Some(selection),
            },
        );

        let text = world.to_json().to_string_pretty();
        let back = World::from_json(&rb_core::json::parse(&text).unwrap()).unwrap();
        assert_eq!(back.international, world.international);
        assert_eq!(back.match_squad(selection), world.match_squad(selection));
        assert_eq!(back.player(player).unwrap().team, Some(club));
        assert!(back.validate().is_empty(), "{:?}", back.validate());
    }

    #[test]
    fn old_world_json_without_international_loads_and_saves() {
        let world = World::sample();
        let mut json = world.to_json();
        if let Json::Obj(fields) = &mut json {
            fields.retain(|(key, _)| key != "international");
        }
        assert!(json.get("international").is_none());

        let back = World::from_json(&json).unwrap();
        assert_eq!(back.international, InternationalState::default());
        assert_eq!(back.teams.len(), world.teams.len());
        assert_eq!(back.players.len(), world.players.len());

        // Al volver a guardar el campo aparece y el archivo sigue cargando.
        let saved = back.to_json();
        assert!(saved.get("international").is_some());
        let text = saved.to_string_pretty();
        let again = World::from_json(&rb_core::json::parse(&text).unwrap()).unwrap();
        assert_eq!(again.international, back.international);
        assert!(again.validate().is_empty(), "{:?}", again.validate());
    }

    #[test]
    fn ensure_international_is_idempotent() {
        let mut world = World::empty();
        for name in [
            "ARGENTINA", "BRAZIL", "URUGUAY", "CHILE", "SPAIN", "FRANCE", "ITALY", "GERMANY",
        ] {
            world.create_team(name);
        }
        let first = world.ensure_international();
        let snapshot = world.to_json().to_string_pretty();
        let second = world.ensure_international();
        assert_eq!(first, second);
        assert_eq!(snapshot, world.to_json().to_string_pretty());
        assert!(world.competition_by_name(WORLD_CUP_NAME).is_some());
        assert!(world.competition_by_name(FRIENDLY_NAME).is_some());
    }

    #[test]
    fn selections_are_not_transfer_destinations() {
        let mut world = World::empty();
        let selection = world.create_team("Argentina");
        let club = world.create_team("Club");
        let other = world.create_team("Otro Club");
        let player = spawn_player(&mut world, club, "Argentina", 1);

        let error = world.transfer_player(player, Some(selection)).unwrap_err();
        assert!(error.contains("selección"), "{error}");
        assert_eq!(world.player(player).unwrap().team, Some(club));
        assert!(world.team(club).unwrap().squad.contains(&player));
        assert!(!world.team(selection).unwrap().squad.contains(&player));

        world.transfer_player(player, Some(other)).unwrap();
        assert_eq!(world.player(player).unwrap().team, Some(other));
        // Quedar libre sigue permitido: la elegibilidad no depende del club.
        world.transfer_player(player, None).unwrap();
        assert_eq!(world.player(player).unwrap().team, None);
        // Un destino inexistente no deja el plantel de origen a medias.
        world.transfer_player(player, Some(other)).unwrap();
        assert!(world.transfer_player(player, Some(TeamId(999))).is_err());
        assert_eq!(world.player(player).unwrap().team, Some(other));
        assert!(world.team(other).unwrap().squad.contains(&player));
    }

    #[test]
    fn validate_reports_incoherent_international_state() {
        let mut world = World::empty();
        let first = world.create_team("Argentina");
        let _second = world.create_team("ARGENTINA"); // duplicada
        let club = world.create_team("Club");
        let argentine = spawn_player(&mut world, club, "Argentina", 1);
        let brazilian = spawn_player(&mut world, club, "Brasil", 2);

        world.international.squads.insert(
            first,
            NationalSquad {
                players: vec![brazilian, argentine],
                captain: Some(PlayerId(999)),
                ..Default::default()
            },
        );
        world
            .international
            .squads
            .insert(club, NationalSquad::default());
        world.international.editions.insert(
            CompetitionId(999),
            InternationalEdition {
                champion: Some(first),
                ..Default::default()
            },
        );

        let problems = world.validate();
        let has = |needle: &str| problems.iter().any(|problem| problem.contains(needle));
        assert!(has("selecciones duplicadas"), "{problems:?}");
        assert!(has("no es una selección nacional"), "{problems:?}");
        assert!(has("no elegible"), "{problems:?}");
        assert!(has("capitán"), "{problems:?}");
        assert!(has("competición inexistente"), "{problems:?}");
        assert!(has("campeón"), "{problems:?}");
    }

    // ---------------------------------------------------------------------
    // Ciclo internacional de 4 años (Fase 1)
    // ---------------------------------------------------------------------

    #[test]
    fn four_year_cycle_activates_one_slot_per_season() {
        let cycle = InternationalConfig::default().cycle_seasons;
        assert_eq!(cycle, 4, "el ciclo por defecto es de 4 temporadas");
        for season in 2020_i32..2032 {
            let offset = season.rem_euclid(4);
            let world_cup = InternationalSlot::WorldCup.active(season, cycle);
            let continental = InternationalSlot::Continental.active(season, cycle);
            let qualifiers = InternationalSlot::Qualifiers.active(season, cycle);
            assert_eq!(world_cup, offset == 2, "Mundial en {season}");
            assert_eq!(continental, offset == 0, "continental en {season}");
            assert_eq!(qualifiers, matches!(offset, 1 | 3), "eliminatorias en {season}");
            assert_eq!(
                [world_cup, continental, qualifiers]
                    .iter()
                    .filter(|active| **active)
                    .count(),
                1,
                "en {season} juega exactamente un tipo de torneo"
            );
        }
        // Los años negativos también caen en el ciclo (-2 % 4 == 2).
        assert!(InternationalSlot::WorldCup.active(-2, 4));
        assert!(InternationalSlot::Continental.active(-4, 4));
        assert!(InternationalSlot::Qualifiers.active(-1, 4));
        // Los amistosos no dependen del ciclo.
        assert!(InternationalSlot::Friendlies.active(2026, 4));
    }

    #[test]
    fn cycle_seasons_is_configurable() {
        // Ciclo de 2: continental en el desfase 0 y Mundial en el 1.
        assert!(InternationalSlot::Continental.active(2026, 2));
        assert!(InternationalSlot::WorldCup.active(2027, 2));
        assert!(!InternationalSlot::WorldCup.active(2026, 2));
        // Con ciclo de 2 no quedan años libres para eliminatorias.
        assert!(!InternationalSlot::Qualifiers.active(2026, 2));
        assert!(!InternationalSlot::Qualifiers.active(2027, 2));
        // Ciclo de 1: todo se juega siempre.
        assert!(InternationalSlot::Qualifiers.active(2026, 1));
        assert!(InternationalSlot::WorldCup.active(2026, 1));
        assert!(InternationalSlot::Continental.active(2026, 1));
    }

    #[test]
    fn calendar_active_uses_ids_and_falls_back_to_names() {
        let mut world = test_world(&[
            "ARGENTINA", "BRAZIL", "URUGUAY", "CHILE", "SPAIN", "FRANCE", "ITALY", "GERMANY",
        ]);
        world.ensure_international();
        let world_cup = world.competition_by_name(WORLD_CUP_NAME).unwrap();
        let copa = world.competition_by_name("Copa América").unwrap();
        let euro = world.competition_by_name("Eurocopa").unwrap();

        // La firma pedida: InternationalState::active(comp_id, season).
        assert!(world.international.active(world_cup, 2026));
        assert!(!world.international.active(world_cup, 2027));
        assert!(world.international.active(copa, 2028));
        // Continentales del mismo año comparten casillero.
        assert_eq!(
            world.international.slot(copa),
            world.international.slot(euro)
        );
        assert_eq!(
            world.international.slot(world_cup),
            Some(InternationalSlot::WorldCup)
        );

        // Un guardado viejo sin calendario igual respeta el ciclo por nombre.
        let mut old = world.clone();
        old.international.calendar.clear();
        assert!(
            old.international.active(world_cup, 2027),
            "sin calendario la competición no descansa"
        );
        assert!(!old.international_active(world_cup, 2027));
        assert!(old.international_active(copa, 2028));

        // Las eliminatorias se reconocen por el prefijo del nombre.
        let mut qualifiers = Competition::empty(CompetitionId(999));
        qualifiers.name = format!("{QUALIFIERS_PREFIX} Mundial");
        assert_eq!(
            InternationalSlot::of_competition(&qualifiers),
            Some(InternationalSlot::Qualifiers)
        );
        assert!(InternationalSlot::Qualifiers.active(2027, 4));
        assert!(!InternationalSlot::Qualifiers.active(2026, 4));
    }

    #[test]
    fn eight_selections_fill_the_world_cup_without_qualifiers() {
        let mut world = test_world(&[
            "ARGENTINA", "BRAZIL", "URUGUAY", "CHILE", "SPAIN", "FRANCE", "ITALY", "GERMANY",
        ]);
        let report = world.ensure_international();
        let world_cup = world.competition(report.world_cup.unwrap()).unwrap();
        assert_eq!(world_cup.teams.len(), 8, "con 8 selecciones juegan todas");
        assert_eq!(world_cup.format.group_count, 2);
        assert_eq!(world_cup.format.qualify_per_group, 2);
        assert!(
            world
                .competitions
                .values()
                .all(|competition| !competition.name.starts_with(QUALIFIERS_PREFIX)),
            "con 8 selecciones no se crean eliminatorias"
        );
        // El calendario del ciclo queda armado e idempotente.
        let calendar = world.international.calendar.clone();
        assert_eq!(calendar.get(&world_cup.id), Some(&InternationalSlot::WorldCup));
        world.ensure_international();
        assert_eq!(world.international.calendar, calendar);
    }

    // ---------------------------------------------------------------------
    // Eliminatorias y cupos (Fase 3)
    // ---------------------------------------------------------------------

    /// Mundo con 10 sudamericanas (más que sus 4 cupos) y 8 europeas (menos
    /// que sus 14 cupos): sólo CONMEBOL necesita eliminatorias.
    fn many_selections_world() -> World {
        test_world(&[
            "ARGENTINA",
            "BRAZIL",
            "URUGUAY",
            "CHILE",
            "PERU",
            "BOLIVIA",
            "ECUADOR",
            "COLOMBIA",
            "VENEZUELA",
            "PARAGUAY",
            "SPAIN",
            "FRANCE",
            "ITALY",
            "GERMANY",
            "PORTUGAL",
            "ENGLAND",
            "NETHERLANDS",
            "BELGIUM",
        ])
    }

    #[test]
    fn international_config_defaults_are_deterministic_and_roundtrip() {
        let config = InternationalConfig::default();
        assert_eq!(config.world_cup_slots, 32);
        let allocation = config.world_cup_allocation();
        assert_eq!(
            allocation.values().map(|slots| *slots as u32).sum::<u32>(),
            config.world_cup_slots as u32,
            "los cupos por confederación reparten el total"
        );
        assert!(allocation.values().all(|slots| *slots > 0));

        // Roundtrip JSON del config completo.
        let text = config.to_json().to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        assert_eq!(InternationalConfig::from_json(&parsed).unwrap(), config);

        // Un guardado viejo (sin los mapas nuevos) carga con los defaults.
        let mut old = config.to_json();
        if let Json::Obj(fields) = &mut old {
            fields.retain(|(key, _)| key != "confederation_slots" && key != "continental_slots");
        }
        assert_eq!(InternationalConfig::from_json(&old).unwrap(), config);
    }

    #[test]
    fn world_cup_allocation_respects_the_total_slots() {
        let config = InternationalConfig {
            world_cup_slots: 10,
            ..InternationalConfig::default()
        };
        let allocation = config.world_cup_allocation();
        assert_eq!(allocation.values().map(|slots| *slots as u32).sum::<u32>(), 10);
        // Se reparte en el orden fijo: UEFA primero (14 pedidos, 10 dados).
        assert_eq!(allocation[&Confederation::Uefa], 10);
        assert_eq!(allocation[&Confederation::Conmebol], 0);

        // 0 = sin límite.
        let config = InternationalConfig {
            world_cup_slots: 0,
            ..config
        };
        assert!(config.world_cup_allocation().is_empty());
        assert_eq!(config.world_cup_slots_for(Confederation::Uefa), None);
    }

    #[test]
    fn qualifiers_are_built_when_a_confederation_exceeds_its_slots() {
        let mut world = many_selections_world();
        let report = world.ensure_international();

        let qualifiers = *report
            .qualifiers
            .get(&Confederation::Conmebol)
            .expect("CONMEBOL tiene 10 selecciones y 4 cupos");
        let competition = world.competition(qualifiers).unwrap();
        assert_eq!(competition.name, "Eliminatorias CONMEBOL");
        assert_eq!(competition.kind, CompetitionKind::League);
        assert_eq!(competition.country, Confederation::Conmebol.region_label());
        assert_eq!(competition.teams.len(), 10);
        assert_eq!(
            world.international.slot(qualifiers),
            Some(InternationalSlot::Qualifiers)
        );

        // UEFA: 8 selecciones entran en 14 cupos.
        assert!(!report.qualifiers.contains_key(&Confederation::Uefa));

        // El Mundial sigue inscribiendo a todas: la temporada recorta la fase final.
        let world_cup = world.competition(report.world_cup.unwrap()).unwrap();
        assert_eq!(world_cup.teams.len(), 18);
        assert!(world.validate().is_empty(), "{:?}", world.validate());
    }

    #[test]
    fn nine_selections_with_room_slots_have_no_qualifiers() {
        let mut world = test_world(&[
            "SPAIN", "FRANCE", "ITALY", "GERMANY", "PORTUGAL", "ENGLAND", "NETHERLANDS",
            "BELGIUM", "CROATIA",
        ]);
        let report = world.ensure_international();
        assert!(
            report.qualifiers.is_empty(),
            "9 europeas entran en los 14 cupos de UEFA"
        );
    }

    #[test]
    fn eight_selections_never_have_qualifiers_even_with_small_slots() {
        let mut world = test_world(&[
            "ARGENTINA", "BRAZIL", "URUGUAY", "CHILE", "PERU", "BOLIVIA", "ECUADOR", "COLOMBIA",
        ]);
        world.international.config.world_cup_slots = 4;
        world
            .international
            .config
            .confederation_slots
            .insert(Confederation::Conmebol, 2);
        world
            .international
            .config
            .continental_slots
            .insert(Confederation::Conmebol, 2);
        let report = world.ensure_international();
        assert!(
            report.qualifiers.is_empty(),
            "con 8 selecciones o menos no hay eliminatorias"
        );
    }

    #[test]
    fn zero_world_cup_slots_means_no_limit() {
        let mut world = many_selections_world();
        world.international.config.world_cup_slots = 0;
        let report = world.ensure_international();
        assert!(!report.qualifiers.contains_key(&Confederation::Conmebol));
    }

    #[test]
    fn stale_qualifiers_are_removed_when_slots_grow() {
        let mut world = many_selections_world();
        world.ensure_international();
        assert!(world.competition_by_name("Eliminatorias CONMEBOL").is_some());

        // Con 10 cupos para CONMEBOL ya entran todas.
        world
            .international
            .config
            .confederation_slots
            .insert(Confederation::Conmebol, 10);
        let report = world.ensure_international();
        assert!(report.qualifiers.is_empty());
        assert!(world.competition_by_name("Eliminatorias CONMEBOL").is_none());
        assert!(world
            .international
            .calendar
            .values()
            .all(|slot| *slot != InternationalSlot::Qualifiers));
    }
}
