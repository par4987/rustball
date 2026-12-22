//! Importa planteles modernos desde los CSV de Transfermarkt del workspace.
//!
//! Formato de origen (uno por club): `data/<liga>/<club>.csv` con
//! `number,name,position,age,nationality,tm_value_eur,overall`. Cada carpeta de
//! liga trae además `teams.csv` (`club,tm_club_url`), que se usa para saber el
//! nombre real del club de cada archivo.
//!
//! Reglas del importador:
//! - No rompe el mundo existente: actualiza planteles de clubes ya presentes y
//!   crea equipos solo si el club no existe.
//! - Los jugadores reemplazados pasan a agentes libres (no se pierden).
//! - Es determinista e idempotente: correrlo dos veces no duplica nada.
//! - Los `overall` reales del CSV se aplican al perfil de atributos generado.
//!
//! Decisiones de implementación:
//! - El nombre del club se resuelve desde `teams.csv` (por slug de la URL de
//!   Transfermarkt o por tokens del nombre) y después contra `team_assign.json`
//!   (`team_name`). Si no hay mapeo se busca el equipo por nombre normalizado y,
//!   si no existe, se crea.
//! - Las carpetas de selecciones nacionales (`teams.csv` con columna
//!   `seleccion`) se omiten: el mundo ya trae selecciones con nombres en
//!   inglés y los CSV modernos vienen en español, importarlas duplicaría
//!   equipos. Un importador de selecciones aparte puede reutilizar el parseo.
//! - Si un club aparece en más de una carpeta (liga doméstica + copa) se importa
//!   una sola vez, prefiriendo la carpeta que coincide con `folder` de
//!   `team_assign`.
//! - El plantel se reemplaza de forma idempotente: un jugador del CSV que ya
//!   está en el plantel (mismo nombre normalizado) conserva su id y se
//!   actualizan sus datos; los que sobran quedan como agentes libres.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rb_core::json::Json;

use crate::import::{generate_player, kit_colors};
use crate::model::{Attributes, Player, PlayerId, Position, TeamId};
use crate::world::World;

/// Resultado de importar los CSV modernos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModernImportReport {
    pub leagues: usize,
    pub clubs_updated: usize,
    pub clubs_created: usize,
    pub players_added: usize,
    pub players_released: usize,
    pub warnings: Vec<String>,
}

/// Una fila de jugador leída de un CSV moderno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModernPlayerRow {
    pub number: Option<u8>,
    pub name: String,
    pub position: Position,
    pub age: u8,
    pub nationality: String,
    pub market_value_eur: u64,
    /// `None` cuando el CSV trae `-` o el campo vacío.
    pub overall: Option<u8>,
}

/// Un CSV de club ya parseado.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClubCsv {
    /// Nombre del archivo sin extensión (slug de Transfermarkt).
    pub file_stem: String,
    /// Nombre real del club según `teams.csv`, si se pudo resolver.
    pub club_name: Option<String>,
    pub players: Vec<ModernPlayerRow>,
}

/// Contenido de una carpeta de liga listo para importar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeagueCsv {
    pub folder: String,
    pub clubs: Vec<ClubCsv>,
    /// La carpeta es de selecciones nacionales (se omite en el import).
    pub national_teams: bool,
}

/// Importa todos los clubes modernos de `data_dir` (carpetas por liga).
///
/// `team_assign` es el JSON que mapea nombre real de club -> nombre del equipo
/// en el mundo, para poder actualizar el equipo correcto.
pub fn import_modern_data(
    world: &mut World,
    data_dir: impl AsRef<Path>,
    team_assign: &Json,
) -> Result<ModernImportReport, String> {
    let (leagues, read_warnings) = read_modern_leagues(data_dir.as_ref())?;
    let mut report = import_modern_leagues(world, &leagues, team_assign)?;
    let mut warnings = read_warnings;
    warnings.append(&mut report.warnings);
    report.warnings = warnings;
    Ok(report)
}

/// Núcleo testeable: importa ligas ya parseadas en memoria.
///
/// Es determinista (recorre todo en orden de claves ordenadas) e idempotente
/// (los jugadores existentes se reutilizan por nombre normalizado).
pub fn import_modern_leagues(
    world: &mut World,
    leagues: &[LeagueCsv],
    team_assign: &Json,
) -> Result<ModernImportReport, String> {
    let assignments = TeamAssignments::from_json(team_assign)?;
    let mut report = ModernImportReport::default();
    let mut planned: BTreeMap<String, PlannedClub> = BTreeMap::new();

    for league in leagues {
        if league.national_teams {
            report.warnings.push(format!(
                "{}: selecciones nacionales omitidas (el mundo ya las tiene)",
                league.folder
            ));
            continue;
        }
        report.leagues += 1;
        for club in &league.clubs {
            if club.players.is_empty() {
                report.warnings.push(format!(
                    "{}/{}: CSV sin jugadores, se omite",
                    league.folder, club.file_stem
                ));
                continue;
            }
            let assignment =
                assignments.find(&club.file_stem, club.club_name.as_deref(), &league.folder);
            let team_name = assignment
                .map(|entry| entry.team_name.clone())
                .or_else(|| club.club_name.clone())
                .unwrap_or_else(|| display_name(&club.file_stem));
            let key = team_key(&team_name);
            if key.is_empty() {
                report.warnings.push(format!(
                    "{}/{}: no se pudo derivar un nombre de equipo",
                    league.folder, club.file_stem
                ));
                continue;
            }

            let candidate = PlannedClub {
                team_name,
                folder: league.folder.clone(),
                file_stem: club.file_stem.clone(),
                players: club.players.clone(),
                assign_folder: assignment.map(|entry| entry.folder.clone()),
            };

            match planned.get(&key) {
                None => {
                    planned.insert(key, candidate);
                }
                Some(existing) => {
                    // Preferir la carpeta que coincide con la de team_assign.
                    let existing_preferred =
                        existing.assign_folder.as_deref() == Some(existing.folder.as_str());
                    let candidate_preferred =
                        candidate.assign_folder.as_deref() == Some(candidate.folder.as_str());
                    if candidate_preferred && !existing_preferred {
                        report.warnings.push(format!(
                            "{}/{}: reemplaza a {}/{} (club repetido en otra liga)",
                            candidate.folder,
                            candidate.file_stem,
                            existing.folder,
                            existing.file_stem
                        ));
                        planned.insert(key, candidate);
                    } else {
                        report.warnings.push(format!(
                            "{}/{}: club repetido, se omite (ya viene de {}/{})",
                            candidate.folder,
                            candidate.file_stem,
                            existing.folder,
                            existing.file_stem
                        ));
                    }
                }
            }
        }
    }

    // Se ejecuta en orden de clave para que los ids de jugador sean estables.
    for plan in planned.values() {
        import_club(world, plan, &mut report);
    }
    Ok(report)
}

// ---------------------------------------------------------------------------
// Planificación y mapeo nombre real -> equipo del mundo
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct PlannedClub {
    team_name: String,
    folder: String,
    file_stem: String,
    players: Vec<ModernPlayerRow>,
    assign_folder: Option<String>,
}

#[derive(Debug, Clone)]
struct TeamAssignment {
    club: String,
    team_name: String,
    folder: String,
}

#[derive(Debug, Clone, Default)]
struct TeamAssignments {
    entries: Vec<TeamAssignment>,
}

impl TeamAssignments {
    fn from_json(json: &Json) -> Result<Self, String> {
        let fields = json
            .as_obj()
            .ok_or("team_assign debe ser un objeto JSON: { club: { team_name, folder, tid } }")?;
        let mut entries = Vec::new();
        for (club, value) in fields {
            let team_name = value
                .get("team_name")
                .and_then(Json::as_str)
                .unwrap_or("")
                .trim();
            if club.trim().is_empty() || team_name.is_empty() {
                continue;
            }
            let folder = value
                .get("folder")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            entries.push(TeamAssignment {
                club: club.clone(),
                team_name: team_name.to_string(),
                folder,
            });
        }
        // Orden estable para desempatar siempre igual.
        entries.sort_by(|a, b| a.club.cmp(&b.club));
        Ok(Self { entries })
    }

    /// Busca la asignación de un club combinando el slug del archivo con el
    /// nombre real (si se conoce) y prefiriendo entradas de la misma carpeta.
    fn find(
        &self,
        file_stem: &str,
        club_name: Option<&str>,
        league: &str,
    ) -> Option<&TeamAssignment> {
        let mut best: Option<(i32, &TeamAssignment)> = None;
        for entry in &self.entries {
            let mut score = name_match_score(file_stem, &entry.club);
            if let Some(club) = club_name {
                score = score.max(name_match_score(club, &entry.club));
            }
            if score <= 0 {
                continue;
            }
            if entry.folder == league {
                score += 500;
            }
            if slugify(&entry.club) == slugify(file_stem) {
                score += 300;
            }
            let better = match best {
                None => true,
                Some((best_score, best_entry)) => {
                    score > best_score
                        || (score == best_score && entry.club < best_entry.club)
                }
            };
            if better {
                best = Some((score, entry));
            }
        }
        best.filter(|(score, _)| *score >= MIN_NAME_SCORE)
            .map(|(_, entry)| entry)
    }
}

/// Puntaje mínimo para aceptar una coincidencia difusa de nombres.
const MIN_NAME_SCORE: i32 = 60;

// ---------------------------------------------------------------------------
// Importación de un club
// ---------------------------------------------------------------------------

fn import_club(world: &mut World, plan: &PlannedClub, report: &mut ModernImportReport) {
    let team_id = match find_team(world, &plan.team_name) {
        Some(id) => {
            report.clubs_updated += 1;
            id
        }
        None => {
            let id = create_modern_team(world, &plan.team_name, &plan.folder);
            report.clubs_created += 1;
            id
        }
    };
    replace_squad(world, team_id, &plan.players, report);
}

fn find_team(world: &World, name: &str) -> Option<TeamId> {
    // Primero nombre exacto; después por clave normalizada (sin sufijos tipo FC).
    if let Some((id, _)) = world.teams.iter().find(|(_, team)| team.name == name) {
        return Some(*id);
    }
    let key = team_key(name);
    world
        .teams
        .iter()
        .find(|(_, team)| team_key(&team.name) == key)
        .map(|(id, _)| *id)
}

fn create_modern_team(world: &mut World, name: &str, folder: &str) -> TeamId {
    let id = world.create_team(name.to_string());
    if let Some(team) = world.team_mut(id) {
        team.short_name = name.chars().take(12).collect();
        team.code = team_code(name);
        team.country = league_country(folder).to_string();
        team.set_stadium_name(format!("Estadio {name}"));
        team.colors = kit_colors(name);
    }
    id
}

fn team_code(name: &str) -> String {
    let initials: String = name
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .collect();
    let code: String = if initials.chars().count() >= 2 {
        initials.chars().take(4).collect()
    } else {
        name.chars().take(3).collect()
    };
    code.to_uppercase()
}

fn league_country(folder: &str) -> &'static str {
    match folder {
        "premier-league" | "championship" => "Inglaterra",
        "la-liga" | "segunda-division" => "España",
        "serie-a" | "serie-b" => "Italia",
        "bundesliga" | "bundesliga-2" => "Alemania",
        "ligue-1" | "ligue-2" => "Francia",
        "eredivisie" => "Países Bajos",
        "ligue-portugal" => "Portugal",
        "argentina" => "Argentina",
        "brasil" => "Brasil",
        "afc-cl" => "Asia",
        "otros-europeos" => "Europa",
        "selecciones" => "Internacional",
        _ => "Internacional",
    }
}

/// Reemplaza el plantel del equipo de forma idempotente.
///
/// Los jugadores del CSV que ya estaban en el plantel (mismo nombre
/// normalizado) se reutilizan conservando su id; el resto del plantel viejo
/// pasa a agente libre.
fn replace_squad(
    world: &mut World,
    team_id: TeamId,
    rows: &[ModernPlayerRow],
    report: &mut ModernImportReport,
) {
    let old_squad: Vec<PlayerId> = world
        .team(team_id)
        .map(|team| team.squad.clone())
        .unwrap_or_default();

    let mut reusable: BTreeMap<String, Vec<PlayerId>> = BTreeMap::new();
    for id in &old_squad {
        if let Some(player) = world.player(*id) {
            reusable
                .entry(normalize_text(&player.name))
                .or_default()
                .push(*id);
        }
    }
    for ids in reusable.values_mut() {
        ids.sort();
    }

    let mut used_numbers: BTreeSet<u8> = BTreeSet::new();
    let mut kept: BTreeSet<PlayerId> = BTreeSet::new();
    let mut market_value: u64 = 0;
    let mut overall_sum: u32 = 0;

    for row in rows {
        let number = pick_number(row.number, &mut used_numbers);
        let mut player = build_player(team_id, row, number);
        market_value = market_value.saturating_add(row.market_value_eur);
        overall_sum += player.overall() as u32;

        let key = normalize_text(&row.name);
        let existing = reusable
            .get_mut(&key)
            .and_then(|ids| if ids.is_empty() { None } else { Some(ids.remove(0)) });
        match existing {
            Some(id) => {
                player.id = id;
                if let Some(slot) = world.player_mut(id) {
                    *slot = player;
                }
                kept.insert(id);
            }
            None => {
                world.add_player(player);
                report.players_added += 1;
            }
        }
    }

    for id in old_squad {
        if kept.contains(&id) || world.player(id).is_none() {
            continue;
        }
        if world.transfer_player(id, None).is_ok() {
            report.players_released += 1;
        }
    }

    // Plantel ordenado por dorsal para una salida estable.
    let mut squad: Vec<PlayerId> = world
        .team(team_id)
        .map(|team| team.squad.clone())
        .unwrap_or_default();
    squad.sort_by_key(|id| {
        (
            world.player(*id).map(|player| player.number).unwrap_or(u8::MAX),
            id.0,
        )
    });

    let count = rows.len() as u32;
    let average = (overall_sum / count.max(1)) as u8;
    let value_millions = (market_value / 1_000_000) as u32;
    if let Some(team) = world.team_mut(team_id) {
        team.squad = squad;
        if count > 0 {
            // Reputación por el promedio del plantel y presupuesto por valor
            // de mercado (en miles de moneda del juego).
            team.reputation = average.clamp(20, 95);
            team.budget = 10_000 + average as u32 * 500 + value_millions.min(2_000) * 25;
        }
    }
}

fn build_player(team_id: TeamId, row: &ModernPlayerRow, number: u8) -> Player {
    let mut player = generate_player(team_id, row.position, number, &row.name);
    player.age = row.age.clamp(15, 50);
    if !row.nationality.trim().is_empty() {
        player.nationality = row.nationality.trim().to_string();
    }
    player.shirt_name = shirt_name(&row.name);
    if let Some(target) = row.overall {
        apply_overall(&mut player.attributes, player.position, target);
    }
    player
}

fn shirt_name(name: &str) -> String {
    name.split_whitespace()
        .last()
        .unwrap_or(name)
        .to_uppercase()
}

fn pick_number(preferred: Option<u8>, used: &mut BTreeSet<u8>) -> u8 {
    if let Some(number) = preferred {
        if (1..=99).contains(&number) && !used.contains(&number) {
            used.insert(number);
            return number;
        }
    }
    let number = (1..=99).find(|n| !used.contains(n)).unwrap_or(99);
    used.insert(number);
    number
}

// ---------------------------------------------------------------------------
// Overall real sobre el perfil de atributos
// ---------------------------------------------------------------------------

/// Pesos de `Attributes::weighted_overall`, ordenados de mayor a menor, como
/// (índice de atributo, porcentaje). Deben sumar 100.
fn weights_for(position: Position) -> &'static [(usize, u8)] {
    const GK: &[(usize, u8)] = &[(12, 40), (13, 30), (10, 10), (5, 10), (1, 10)];
    const DEFENSE: &[(usize, u8)] = &[(8, 30), (9, 15), (10, 15), (0, 15), (4, 10), (11, 10), (7, 5)];
    const MIDFIELD: &[(usize, u8)] = &[(4, 25), (5, 15), (6, 15), (7, 10), (11, 15), (8, 10), (10, 10)];
    const ATTACK: &[(usize, u8)] = &[(2, 25), (3, 20), (6, 20), (0, 15), (1, 10), (10, 5), (5, 5)];
    if position.is_goalkeeper() {
        GK
    } else if position.is_defender() {
        DEFENSE
    } else if position.is_midfielder() {
        MIDFIELD
    } else {
        ATTACK
    }
}

/// Ajusta los atributos para que el overall ponderado de la posición quede lo
/// más cerca posible de `target`.
///
/// Los pesos de cada perfil suman 1, así que un corrimiento uniforme de los
/// atributos ponderados mueve el overall casi punto por punto. Si hay topes en
/// 1/99 se itera, y al final se afina con el atributo de mayor peso.
fn apply_overall(attributes: &mut Attributes, position: Position, target: u8) {
    let target = target.clamp(1, 99) as i32;
    let weights = weights_for(position);
    for _ in 0..16 {
        let current = attributes.weighted_overall(position) as i32;
        let diff = target - current;
        if diff == 0 {
            return;
        }
        for (index, _) in weights {
            let value = attr_mut(attributes, *index);
            *value = (*value as i32 + diff).clamp(1, 99) as u8;
        }
    }
    let key = weights[0].0;
    for _ in 0..400 {
        let current = attributes.weighted_overall(position) as i32;
        if current == target {
            return;
        }
        let value = attr_mut(attributes, key);
        if current < target {
            if *value >= 99 {
                return;
            }
            *value += 1;
        } else {
            if *value <= 1 {
                return;
            }
            *value -= 1;
        }
    }
}

/// Acceso por índice a los 14 atributos (mismo orden que `Attributes`).
fn attr_mut(attributes: &mut Attributes, index: usize) -> &mut u8 {
    match index {
        0 => &mut attributes.pace,
        1 => &mut attributes.acceleration,
        2 => &mut attributes.shooting,
        3 => &mut attributes.finishing,
        4 => &mut attributes.passing,
        5 => &mut attributes.vision,
        6 => &mut attributes.dribbling,
        7 => &mut attributes.ball_control,
        8 => &mut attributes.defending,
        9 => &mut attributes.tackling,
        10 => &mut attributes.physical,
        11 => &mut attributes.stamina,
        12 => &mut attributes.gk_reflexes,
        _ => &mut attributes.gk_handling,
    }
}

// ---------------------------------------------------------------------------
// Parseo de CSV
// ---------------------------------------------------------------------------

/// Divide una línea CSV respetando campos entre comillas y comillas escapadas
/// (`""` dentro de un campo citado). Recorta espacios de cada campo.
fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.trim_end_matches(['\r', '\n']).chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted => {
                if chars.peek() == Some(&'"') {
                    current.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            }
            '"' => quoted = true,
            ',' if !quoted => {
                fields.push(current.trim().to_string());
                current = String::new();
            }
            _ => current.push(c),
        }
    }
    fields.push(current.trim().to_string());
    fields
}

/// Encabezado en minúsculas y sin BOM.
fn csv_columns(line: &str) -> Vec<String> {
    parse_csv_line(line)
        .into_iter()
        .map(|column| {
            column
                .trim()
                .trim_start_matches('\u{feff}')
                .to_lowercase()
        })
        .collect()
}

fn is_club_header(columns: &[String]) -> bool {
    columns.iter().any(|column| column == "name")
        && columns
            .iter()
            .any(|column| column == "position" || column == "overall")
}

fn field(fields: &[String], index: usize) -> &str {
    fields.get(index).map(String::as_str).unwrap_or("")
}

fn parse_u8(text: &str) -> Option<u8> {
    let text = text.trim();
    if text.is_empty() || text == "-" {
        return None;
    }
    if let Ok(value) = text.parse::<u8>() {
        return Some(value);
    }
    text.parse::<f64>()
        .ok()
        .map(|value| value.round().clamp(0.0, 255.0) as u8)
}

fn parse_u64(text: &str) -> u64 {
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().unwrap_or(0)
}

/// Parsea el CSV de un club (header + filas) a filas de jugador.
fn parse_modern_players(text: &str) -> Vec<ModernPlayerRow> {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let Some(header_line) = lines.next() else {
        return Vec::new();
    };
    let columns = csv_columns(header_line);
    let index = |name: &str| columns.iter().position(|column| column == name);

    let number_index = index("number").unwrap_or(0);
    let name_index = index("name").unwrap_or(1);
    let position_index = index("position").unwrap_or(2);
    let age_index = index("age").unwrap_or(3);
    let nationality_index = index("nationality").unwrap_or(4);
    let value_index = index("tm_value_eur").unwrap_or(5);
    let overall_index = index("overall").unwrap_or(6);

    let mut rows = Vec::new();
    for line in lines {
        let fields = parse_csv_line(line);
        let name = field(&fields, name_index).trim();
        if name.is_empty() {
            continue;
        }
        rows.push(ModernPlayerRow {
            number: parse_u8(field(&fields, number_index)),
            name: name.to_string(),
            position: map_position(field(&fields, position_index)),
            age: parse_u8(field(&fields, age_index)).unwrap_or(25).clamp(15, 50),
            nationality: field(&fields, nationality_index).trim().to_string(),
            market_value_eur: parse_u64(field(&fields, value_index)),
            overall: parse_u8(field(&fields, overall_index)),
        });
    }
    rows
}

/// Mapea una posición de Transfermarkt a `Position`.
///
/// Los wing-backs se mapean a laterales (LB/RB) y el sweeper a CB. Cualquier
/// posición desconocida cae en CMF.
fn map_position(raw: &str) -> Position {
    let text = raw.trim().to_lowercase();
    if text.contains("goalkeeper") || text == "gk" {
        return Position::Gk;
    }
    if text.contains("sweeper") {
        return Position::Cb;
    }
    if text.contains("centre-back") || text.contains("center-back") || text.contains("central defender") {
        return Position::Cb;
    }
    if text.contains("left-back") || text.contains("left back") {
        return Position::Lb;
    }
    if text.contains("right-back") || text.contains("right back") {
        return Position::Rb;
    }
    if text.contains("left wing-back") || text.contains("left wing back") {
        return Position::Lb;
    }
    if text.contains("right wing-back") || text.contains("right wing back") {
        return Position::Rb;
    }
    if text.contains("defensive midfield") {
        return Position::Dmf;
    }
    if text.contains("attacking midfield") {
        return Position::Amf;
    }
    if text.contains("left midfield") {
        return Position::Lmf;
    }
    if text.contains("right midfield") {
        return Position::Rmf;
    }
    if text.contains("central midfield") {
        return Position::Cmf;
    }
    if text.contains("left winger") || text.contains("left wing") {
        return Position::Lwf;
    }
    if text.contains("right winger") || text.contains("right wing") {
        return Position::Rwf;
    }
    if text.contains("second striker") {
        return Position::Ss;
    }
    if text.contains("centre-forward")
        || text.contains("center-forward")
        || text.contains("striker")
        || text.contains("forward")
    {
        return Position::Cf;
    }
    if text.contains("defender") {
        return Position::Cb;
    }
    if text.contains("midfielder") {
        return Position::Cmf;
    }
    Position::Cmf
}

// ---------------------------------------------------------------------------
// Nombres: normalización y coincidencia difusa
// ---------------------------------------------------------------------------

/// Palabras que no distinguen clubes (sufijos legales, artículos, etc.).
const TEAM_STOPWORDS: &[&str] = &[
    "fc", "cf", "afc", "sc", "ac", "cd", "ca", "club", "atletico", "atletica", "de", "del", "do",
    "da", "dos", "das", "the", "rcd", "ud", "sd", "us", "cr", "ec", "aa", "cs", "pfc", "ss", "ssc",
    "as", "sv", "vfl", "vfb", "tsg", "rc", "ogc", "sco", "acf", "fsv", "tsv", "cfr", "csm", "ad",
    "ce", "ue", "kf", "fk", "bk", "if", "sk", "nk", "hnk", "spa", "ssd", "asd", "calcio",
    "sociedade", "esportiva", "esporte", "clube", "futebol", "futbol", "football",
];

/// Pasa el texto a minúsculas ASCII plegando acentos y ligaduras comunes.
fn fold_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str(" amp "),
            'ß' => out.push_str("ss"),
            'Á' | 'À' | 'Ä' | 'Â' | 'Ã' | 'Å' | 'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' | 'Ā' | 'ā' => {
                out.push('a')
            }
            'Ç' | 'ç' | 'Ć' | 'ć' | 'Č' | 'č' => out.push('c'),
            'Ð' | 'ð' => out.push('d'),
            'É' | 'È' | 'Ë' | 'Ê' | 'é' | 'è' | 'ë' | 'ê' | 'Ę' | 'ę' | 'Ě' | 'ě' => out.push('e'),
            'Í' | 'Ì' | 'Ï' | 'Î' | 'í' | 'ì' | 'ï' | 'î' | 'İ' | 'ı' => out.push('i'),
            'Ł' | 'ł' => out.push('l'),
            'Ñ' | 'ñ' | 'Ń' | 'ń' => out.push('n'),
            'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' | 'Ø' | 'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'Œ' | 'œ' => out.push_str("oe"),
            'Ś' | 'ś' | 'Ş' | 'ş' | 'Ș' | 'ș' => out.push('s'),
            'Ţ' | 'ţ' | 'Ț' | 'ț' => out.push('t'),
            'Ú' | 'Ù' | 'Ü' | 'Û' | 'ú' | 'ù' | 'ü' | 'û' => out.push('u'),
            'Ý' | 'ý' | 'ÿ' => out.push('y'),
            'Ž' | 'ž' | 'Ź' | 'ź' | 'Ż' | 'ż' => out.push('z'),
            'Ğ' | 'ğ' => out.push('g'),
            other => {
                for lower in other.to_lowercase() {
                    out.push(lower);
                }
            }
        }
    }
    out
}

/// Normaliza un nombre (jugador o club) sin descartar palabras.
fn normalize_text(name: &str) -> String {
    fold_string(name)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Clave de equipo: como `normalize_text` pero sin sufijos legales.
fn team_key(name: &str) -> String {
    name_tokens(name).join(" ")
}

/// Tokens significativos de un nombre de club.
fn name_tokens(name: &str) -> Vec<String> {
    fold_string(name)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty() && !TEAM_STOPWORDS.contains(token))
        .map(str::to_string)
        .collect()
}

/// Slug estable de un nombre (minúsculas, tramos separados por `-`).
fn slugify(text: &str) -> String {
    let folded = fold_string(text);
    let mut out = String::new();
    for c in folded.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// Puntaje 0..~1200 de parecido entre dos nombres de club.
///
/// Premia conjuntos de tokens idénticos y, si no, la contención del nombre más
/// corto dentro del otro, con penalidad por tokens sobrantes.
fn name_match_score(a: &str, b: &str) -> i32 {
    let tokens_a = name_tokens(a);
    let tokens_b = name_tokens(b);
    if tokens_a.is_empty() || tokens_b.is_empty() {
        return 0;
    }
    let set_a: BTreeSet<&str> = tokens_a.iter().map(String::as_str).collect();
    let set_b: BTreeSet<&str> = tokens_b.iter().map(String::as_str).collect();
    let shared = set_a.intersection(&set_b).count() as i32;
    if shared == 0 {
        return 0;
    }
    if set_a == set_b {
        return 1000 + shared * 10;
    }
    let union = set_a.union(&set_b).count() as i32;
    let shortest = set_a.len().min(set_b.len()) as i32;
    (shared * 100 / shortest) - (union - shared) * 15
}

/// "1-fc-union-berlin" -> "1 Fc Union Berlin" (para equipos sin nombre real).
fn display_name(file_stem: &str) -> String {
    file_stem
        .split('-')
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    let mut out = String::new();
                    out.extend(first.to_uppercase());
                    out.push_str(chars.as_str());
                    out
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------
// Lectura del disco
// ---------------------------------------------------------------------------

/// Fila de `teams.csv`: nombre real del club y slug de su URL de Transfermarkt.
#[derive(Debug, Clone)]
struct TeamRow {
    club_name: String,
    url_slug: Option<String>,
}

/// Lee todas las carpetas de liga de `data_dir` (ordenadas por nombre).
fn read_modern_leagues(data_dir: &Path) -> Result<(Vec<LeagueCsv>, Vec<String>), String> {
    let entries = std::fs::read_dir(data_dir)
        .map_err(|error| format!("no se pudo leer {}: {error}", data_dir.display()))?;
    let mut folders: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();

    let mut leagues = Vec::new();
    let mut warnings = Vec::new();
    for folder in folders {
        let (league, mut folder_warnings) = read_league_folder(&folder)?;
        warnings.append(&mut folder_warnings);
        if let Some(league) = league {
            leagues.push(league);
        }
    }
    Ok((leagues, warnings))
}

/// Lee una carpeta de liga: detecta `teams.csv`, los CSV de club y los archivos
/// auxiliares (`liga.csv`, listados de selecciones, etc.) por su encabezado.
fn read_league_folder(folder: &Path) -> Result<(Option<LeagueCsv>, Vec<String>), String> {
    let folder_name = folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string();
    let entries = std::fs::read_dir(folder)
        .map_err(|error| format!("no se pudo leer {}: {error}", folder.display()))?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .map(|extension| extension.eq_ignore_ascii_case("csv"))
                .unwrap_or(false)
        })
        .collect();
    paths.sort();

    let mut team_rows = Vec::new();
    let mut club_files: Vec<(String, String)> = Vec::new();
    let mut national_teams = false;
    let mut warnings = Vec::new();

    for path in paths {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                warnings.push(format!("no se pudo leer {}: {error}", path.display()));
                continue;
            }
        };
        let Some(header_line) = text.lines().find(|line| !line.trim().is_empty()) else {
            continue;
        };
        let columns = csv_columns(header_line);
        if is_club_header(&columns) {
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("")
                .to_string();
            club_files.push((stem, text));
        } else if columns.iter().any(|column| column == "seleccion") {
            national_teams = true;
        } else if columns.iter().any(|column| column == "club") {
            team_rows.extend(parse_team_rows(&text, &columns));
        }
        // liga.csv y listados sin encabezado reconocible se ignoran.
    }

    if club_files.is_empty() {
        return Ok((None, warnings));
    }

    let mut clubs = Vec::new();
    for (file_stem, text) in club_files {
        let players = parse_modern_players(&text);
        let club_name = resolve_team_name(&file_stem, &team_rows);
        clubs.push(ClubCsv {
            file_stem,
            club_name,
            players,
        });
    }
    Ok((
        Some(LeagueCsv {
            folder: folder_name,
            clubs,
            national_teams,
        }),
        warnings,
    ))
}

fn parse_team_rows(text: &str, columns: &[String]) -> Vec<TeamRow> {
    let club_index = columns
        .iter()
        .position(|column| column == "club" || column == "seleccion");
    let url_index = columns
        .iter()
        .position(|column| column == "tm_club_url" || column == "tm_url" || column == "url");
    let Some(club_index) = club_index else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in text.lines().skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        let fields = parse_csv_line(line);
        let club_name = field(&fields, club_index).trim().to_string();
        if club_name.is_empty() {
            continue;
        }
        let url_slug = url_index
            .and_then(|index| fields.get(index))
            .and_then(|url| transfermarkt_slug(url));
        rows.push(TeamRow {
            club_name,
            url_slug,
        });
    }
    rows
}

/// Extrae el slug del club de una URL tipo
/// `https://www.transfermarkt.com/arsenal-fc/startseite/verein/11`.
fn transfermarkt_slug(url: &str) -> Option<String> {
    let mut after_domain = false;
    for segment in url.split('/') {
        if segment.contains("transfermarkt.") {
            after_domain = true;
            continue;
        }
        if after_domain {
            let slug = slugify(segment);
            if !slug.is_empty() {
                return Some(slug);
            }
        }
    }
    None
}

/// Busca el nombre real del club de un archivo dentro de `teams.csv`.
fn resolve_team_name(file_stem: &str, rows: &[TeamRow]) -> Option<String> {
    let mut best: Option<(i32, &TeamRow)> = None;
    for row in rows {
        let mut score = name_match_score(file_stem, &row.club_name);
        if let Some(url) = &row.url_slug {
            score = score.max(name_match_score(file_stem, url));
        }
        if score <= 0 {
            continue;
        }
        let better = match best {
            None => true,
            Some((best_score, best_row)) => {
                score > best_score
                    || (score == best_score && row.club_name < best_row.club_name)
            }
        };
        if better {
            best = Some((score, row));
        }
    }
    best.filter(|(score, _)| *score >= MIN_NAME_SCORE)
        .map(|(_, row)| row.club_name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::json;

    const CLUB_A_CSV: &str = concat!(
        "number,name,position,age,nationality,tm_value_eur,overall\n",
        "10,Diego Maradona,Attacking Midfield,36,Argentina,1000000,88\n",
        "1,Manuel Neuer,Goalkeeper,30,Germany,500000,86\n",
    );

    fn assign_json() -> Json {
        json::parse(
            r#"{
                "Club A": {"team_name": "TEAM A", "folder": "premier-league", "tid": 10},
                "Club B": {"team_name": "TEAM B", "folder": "premier-league", "tid": 20},
                "CA Sarmiento (Junin)": {"team_name": "CA SARMIENTO", "folder": "argentina", "tid": 33}
            }"#,
        )
        .unwrap()
    }

    fn league(folder: &str, clubs: Vec<ClubCsv>) -> LeagueCsv {
        LeagueCsv {
            folder: folder.to_string(),
            clubs,
            national_teams: false,
        }
    }

    fn club(file_stem: &str, club_name: Option<&str>, csv: &str) -> ClubCsv {
        ClubCsv {
            file_stem: file_stem.to_string(),
            club_name: club_name.map(str::to_string),
            players: parse_modern_players(csv),
        }
    }

    #[test]
    fn csv_line_supports_quoted_commas_and_escaped_quotes() {
        let fields = parse_csv_line(
            r#"11,Woo-yeong Jeong,Attacking Midfield,27,"Korea, South",3500000,82"#,
        );
        assert_eq!(fields.len(), 7);
        assert_eq!(fields[1], "Woo-yeong Jeong");
        assert_eq!(fields[4], "Korea, South");
        assert_eq!(
            parse_csv_line(r#"1,"He said ""hi""",x"#),
            vec!["1", "He said \"hi\"", "x"]
        );
        assert_eq!(parse_csv_line("a,b\r"), vec!["a", "b"]);
        assert_eq!(parse_csv_line(""), vec![""]);
    }

    #[test]
    fn parses_club_csv_fields() {
        let rows = parse_modern_players(CLUB_A_CSV);
        assert_eq!(rows.len(), 2);
        let maradona = &rows[0];
        assert_eq!(maradona.number, Some(10));
        assert_eq!(maradona.name, "Diego Maradona");
        assert_eq!(maradona.position, Position::Amf);
        assert_eq!(maradona.age, 36);
        assert_eq!(maradona.nationality, "Argentina");
        assert_eq!(maradona.market_value_eur, 1_000_000);
        assert_eq!(maradona.overall, Some(88));
        assert_eq!(rows[1].position, Position::Gk);
    }

    #[test]
    fn parses_missing_values_as_none() {
        let rows = parse_modern_players(concat!(
            "number,name,position,age,nationality,tm_value_eur,overall\n",
            "-,Sin Datos,Central Midfield,-,Peru,-,-\n",
            ",\"Apellido, Con Coma\",Midfielder,,\"Korea, South\",,\n",
        ));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].number, None);
        assert_eq!(rows[0].age, 25);
        assert_eq!(rows[0].market_value_eur, 0);
        assert_eq!(rows[0].overall, None);
        assert_eq!(rows[1].name, "Apellido, Con Coma");
        assert_eq!(rows[1].nationality, "Korea, South");
    }

    #[test]
    fn maps_transfermarkt_positions() {
        let cases = [
            ("Goalkeeper", Position::Gk),
            ("Centre-Back", Position::Cb),
            ("Sweeper", Position::Cb),
            ("Left-Back", Position::Lb),
            ("Right-Back", Position::Rb),
            ("Left Wing-Back", Position::Lb),
            ("Right Wing-Back", Position::Rb),
            ("Defensive Midfield", Position::Dmf),
            ("Central Midfield", Position::Cmf),
            ("Attacking Midfield", Position::Amf),
            ("Left Midfield", Position::Lmf),
            ("Right Midfield", Position::Rmf),
            ("Left Winger", Position::Lwf),
            ("Right Winger", Position::Rwf),
            ("Second Striker", Position::Ss),
            ("Centre-Forward", Position::Cf),
            ("Striker", Position::Cf),
            ("Midfielder", Position::Cmf),
            ("Defender", Position::Cb),
            ("", Position::Cmf),
            ("Posición rara", Position::Cmf),
        ];
        for (raw, expected) in cases {
            assert_eq!(map_position(raw), expected, "posición {raw:?}");
        }
    }

    #[test]
    fn applies_overall_to_attribute_profile() {
        let cases = [
            (Position::Gk, 85u8),
            (Position::Cb, 72),
            (Position::Cmf, 60),
            (Position::Lwf, 93),
            (Position::Cf, 45),
        ];
        for (position, target) in cases {
            let mut attributes = Attributes::default();
            apply_overall(&mut attributes, position, target);
            assert_eq!(
                attributes.weighted_overall(position),
                target,
                "posición {position:?}"
            );
        }
    }

    #[test]
    fn import_replaces_squad_and_releases_old_players() {
        let mut world = World::empty();
        let team = world.create_team("TEAM A");
        world.add_player(generate_player(team, Position::Cf, 7, "Old Player"));
        world.add_player(generate_player(team, Position::Cmf, 8, "Another Old"));

        let leagues = vec![league(
            "premier-league",
            vec![club("club-a", Some("Club A"), CLUB_A_CSV)],
        )];
        let report = import_modern_leagues(&mut world, &leagues, &assign_json()).unwrap();

        assert_eq!(report.leagues, 1);
        assert_eq!(report.clubs_updated, 1);
        assert_eq!(report.clubs_created, 0);
        assert_eq!(report.players_added, 2);
        assert_eq!(report.players_released, 2);
        assert!(world.validate().is_empty(), "{:?}", world.validate());

        let imported_team = world.team(team).unwrap();
        assert_eq!(imported_team.squad.len(), 2);
        // Promedio (88 + 86) / 2 = 87 y presupuesto con el valor de mercado.
        assert_eq!(imported_team.reputation, 87);
        assert_eq!(imported_team.budget, 10_000 + 87 * 500 + 25);

        let squad = world.players_of(team);
        assert_eq!(
            squad
                .iter()
                .map(|player| (player.name.as_str(), player.number))
                .collect::<Vec<_>>(),
            vec![("Manuel Neuer", 1), ("Diego Maradona", 10)]
        );
        let maradona = squad.iter().find(|p| p.name == "Diego Maradona").unwrap();
        assert_eq!(maradona.age, 36);
        assert_eq!(maradona.nationality, "Argentina");
        assert_eq!(maradona.overall(), 88);

        // Los viejos siguen en el mundo como agentes libres.
        let free_agents: Vec<&Player> = world
            .players
            .values()
            .filter(|player| player.team.is_none())
            .collect();
        assert_eq!(free_agents.len(), 2);
        assert!(free_agents.iter().all(|player| player.id.0 < 100));
    }

    #[test]
    fn import_creates_team_when_missing() {
        let mut world = World::empty();
        let assign = json::parse(
            r#"{"Club C": {"team_name": "TEAM C", "folder": "la-liga", "tid": 99}}"#,
        )
        .unwrap();
        let leagues = vec![league(
            "la-liga",
            vec![club("club-c", Some("Club C"), CLUB_A_CSV)],
        )];
        let report = import_modern_leagues(&mut world, &leagues, &assign).unwrap();

        assert_eq!(report.clubs_created, 1);
        assert_eq!(report.clubs_updated, 0);
        let team = world.teams.values().next().unwrap();
        assert_eq!(team.name, "TEAM C");
        assert_eq!(team.country, "España");
        assert_eq!(team.squad.len(), 2);
    }

    #[test]
    fn second_import_is_idempotent() {
        let mut world = World::empty();
        let team = world.create_team("TEAM A");
        world.add_player(generate_player(team, Position::Cf, 7, "Old Player"));
        let leagues = vec![league(
            "premier-league",
            vec![club("club-a", Some("Club A"), CLUB_A_CSV)],
        )];
        let assign = assign_json();

        let first = import_modern_leagues(&mut world, &leagues, &assign).unwrap();
        assert_eq!(first.players_added, 2);
        let players_after_first = world.players.len();
        let squad_after_first: Vec<(PlayerId, String, u8)> = world
            .players_of(team)
            .iter()
            .map(|player| (player.id, player.name.clone(), player.number))
            .collect();

        let second = import_modern_leagues(&mut world, &leagues, &assign).unwrap();
        assert_eq!(second.players_added, 0);
        assert_eq!(second.players_released, 0);
        assert_eq!(world.players.len(), players_after_first);
        let squad_after_second: Vec<(PlayerId, String, u8)> = world
            .players_of(team)
            .iter()
            .map(|player| (player.id, player.name.clone(), player.number))
            .collect();
        assert_eq!(squad_after_first, squad_after_second);
        assert!(world.validate().is_empty(), "{:?}", world.validate());
    }

    #[test]
    fn import_is_deterministic() {
        let run = || {
            let mut world = World::empty();
            let leagues = vec![
                league(
                    "premier-league",
                    vec![
                        club("club-a", Some("Club A"), CLUB_A_CSV),
                        club("club-b", Some("Club B"), CLUB_A_CSV),
                    ],
                ),
                league("argentina", vec![club("ca-sarmiento", None, CLUB_A_CSV)]),
            ];
            import_modern_leagues(&mut world, &leagues, &assign_json()).unwrap();
            world
        };
        let a = run();
        let b = run();
        assert_eq!(
            a.to_json().to_string_pretty(),
            b.to_json().to_string_pretty()
        );
    }

    #[test]
    fn resolves_club_by_fuzzy_name_when_slug_differs() {
        let mut world = World::empty();
        let team = world.create_team("CA SARMIENTO");
        let leagues = vec![league(
            "argentina",
            vec![club("club-atletico-sarmiento-junin-", None, CLUB_A_CSV)],
        )];
        let report = import_modern_leagues(&mut world, &leagues, &assign_json()).unwrap();

        assert_eq!(report.clubs_created, 0);
        assert_eq!(report.clubs_updated, 1);
        assert_eq!(world.teams.len(), 1);
        assert_eq!(world.team(team).unwrap().squad.len(), 2);
    }

    #[test]
    fn duplicate_club_across_leagues_is_imported_once() {
        let mut world = World::empty();
        let leagues = vec![
            league("afc-cl", vec![club("club-a", Some("Club A"), CLUB_A_CSV)]),
            league(
                "premier-league",
                vec![club("club-a", Some("Club A"), CLUB_A_CSV)],
            ),
        ];
        let report = import_modern_leagues(&mut world, &leagues, &assign_json()).unwrap();

        // El club se importa una sola vez: si se procesara dos veces habría
        // 4 altas (y 2 liberaciones) en lugar de 2 altas.
        assert_eq!(report.clubs_created, 1);
        assert_eq!(report.players_added, 2);
        assert_eq!(report.players_released, 0);
        assert_eq!(world.teams.len(), 1);
        assert!(report.warnings.iter().any(|warning| warning.contains("repetido")));
    }

    #[test]
    fn national_team_folders_are_skipped() {
        let mut world = World::empty();
        let leagues = vec![LeagueCsv {
            folder: "selecciones".to_string(),
            clubs: vec![club("argentina", Some("Argentina"), CLUB_A_CSV)],
            national_teams: true,
        }];
        let report = import_modern_leagues(&mut world, &leagues, &assign_json()).unwrap();

        assert_eq!(report.leagues, 0);
        assert!(world.teams.is_empty());
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("selecciones")));
    }

    #[test]
    fn duplicate_shirt_numbers_are_reassigned() {
        let mut world = World::empty();
        let csv = concat!(
            "number,name,position,age,nationality,tm_value_eur,overall\n",
            "1,Uno Portero,Goalkeeper,25,Argentina,100,70\n",
            "1,Dos Defensor,Centre-Back,26,Argentina,100,70\n",
        );
        let leagues = vec![league(
            "premier-league",
            vec![club("club-a", Some("Club A"), csv)],
        )];
        import_modern_leagues(&mut world, &leagues, &assign_json()).unwrap();

        let team = world.teams.values().next().unwrap();
        let numbers: BTreeSet<u8> = world
            .players_of(team.id)
            .iter()
            .map(|player| player.number)
            .collect();
        assert_eq!(numbers.len(), 2);
        assert!(numbers.contains(&1));
    }

    #[test]
    fn reads_leagues_from_disk() {
        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball-modern-disk-{}-{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let premier = dir.join("premier-league");
        let selecciones = dir.join("selecciones");
        std::fs::create_dir_all(&premier).unwrap();
        std::fs::create_dir_all(&selecciones).unwrap();
        std::fs::write(
            premier.join("teams.csv"),
            "club,tm_club_url\nClub A,https://www.transfermarkt.com/club-a/startseite/verein/1\n",
        )
        .unwrap();
        std::fs::write(premier.join("club-a.csv"), CLUB_A_CSV).unwrap();
        std::fs::write(premier.join("liga.csv"), "Premier League,2026,https://x\n").unwrap();
        std::fs::write(
            selecciones.join("teams.csv"),
            "seleccion,confederacion,tm_url\nArgentina,CONMEBOL,https://www.transfermarkt.com/argentinien/kader/verein/3437\n",
        )
        .unwrap();
        std::fs::write(selecciones.join("argentina.csv"), CLUB_A_CSV).unwrap();

        let mut world = World::empty();
        let report = import_modern_data(&mut world, &dir, &assign_json()).unwrap();

        assert_eq!(report.leagues, 1);
        assert_eq!(report.clubs_created, 1, "{report:?}");
        assert_eq!(world.teams.len(), 1);
        assert_eq!(world.teams.values().next().unwrap().name, "TEAM A");
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("selecciones")));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
