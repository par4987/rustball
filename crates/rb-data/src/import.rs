//! Importación de datos externos al modelo del juego.
//!
//! Formatos soportados:
//! - Archivos de plantel (`squads/*.json`): `{ team, slug, players: [{num, name, pos}] }`.
//! - Directorio completo de planteles.
//!
//! La generación de atributos es determinista a partir del nombre: importar dos
//! veces el mismo archivo produce exactamente el mismo jugador.

use std::path::Path;

use rb_core::json::{self, Json};

use crate::model::*;
use crate::world::World;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SquadPlayerSeed {
    pub number: Option<u8>,
    pub name: String,
    /// Grupo de posición tal como viene en el archivo: GK, DF, MF, FW.
    pub position_group: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SquadSeed {
    pub team: String,
    pub slug: String,
    pub players: Vec<SquadPlayerSeed>,
}

impl SquadSeed {
    pub fn from_json(j: &Json) -> Result<Self, String> {
        let team = j
            .get("team")
            .and_then(Json::as_str)
            .ok_or("falta 'team'")?
            .to_string();
        let slug = j
            .get("slug")
            .and_then(Json::as_str)
            .unwrap_or(&slugify(&team))
            .to_string();
        let players = j
            .get("players")
            .and_then(Json::as_arr)
            .ok_or("falta 'players'")?
            .iter()
            .map(|p| {
                Ok(SquadPlayerSeed {
                    number: p
                        .get("num")
                        .and_then(Json::as_f64)
                        .map(|n| n.clamp(0.0, 99.0) as u8)
                        .filter(|n| *n > 0),
                    name: p
                        .get("name")
                        .and_then(Json::as_str)
                        .ok_or("jugador sin nombre")?
                        .to_string(),
                    position_group: p
                        .get("pos")
                        .and_then(Json::as_str)
                        .unwrap_or("MF")
                        .to_uppercase(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self {
            team,
            slug,
            players,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub teams: usize,
    pub players: usize,
    pub errors: Vec<String>,
}

/// Importa un plantel al mundo. Devuelve el id del equipo creado.
pub fn import_squad(world: &mut World, seed: &SquadSeed) -> Result<TeamId, String> {
    if seed.team.trim().is_empty() {
        return Err("el plantel no tiene nombre de equipo".into());
    }
    let team_id = world.create_team(seed.team.clone());
    let mut counts = [0u8; 4]; // GK, DF, MF, FW
    let mut used_numbers = std::collections::BTreeSet::new();

    for seed_player in &seed.players {
        let group = normalize_group(&seed_player.position_group);
        let index = counts[group_index(&group)];
        counts[group_index(&group)] += 1;
        let position = position_for(&group, index);
        let number = seed_player
            .number
            .filter(|n| (1..=99).contains(n) && !used_numbers.contains(n))
            .unwrap_or_else(|| next_free_number(&mut used_numbers));
        used_numbers.insert(number);
        let player = generate_player(team_id, position, number, &seed_player.name);
        world.add_player(player);
    }

    if let Some(team) = world.team_mut(team_id) {
        team.short_name = seed.team.chars().take(10).collect();
        team.code = seed
            .slug
            .chars()
            .take(3)
            .collect::<String>()
            .to_uppercase();
        team.country = "Argentina".into();
        team.set_stadium_name(format!("Estadio {}", seed.team));
        team.colors = kit_colors(&seed.team);
    }
    Ok(team_id)
}

/// Colores de camiseta deterministas a partir del nombre del club.
pub fn kit_colors(name: &str) -> TeamColors {
    const PALETTE: &[(&str, &str)] = &[
        ("#E30613", "#FFFFFF"),
        ("#0055A4", "#FFD700"),
        ("#001F5C", "#FFFFFF"),
        ("#0B6E4F", "#FFFFFF"),
        ("#7A1FA2", "#FFFFFF"),
        ("#C8102E", "#000000"),
        ("#00A3E0", "#003057"),
        ("#FF6B00", "#1A1A1A"),
        ("#FFD100", "#00573F"),
        ("#1E1E1E", "#F2C300"),
        ("#8B0000", "#F5F5F5"),
        ("#2E8B57", "#FFD700"),
    ];
    let hash = hash_str(name);
    let (primary, secondary) = PALETTE[(hash as usize) % PALETTE.len()];
    TeamColors {
        primary: primary.into(),
        secondary: secondary.into(),
        goalkeeper: if hash.is_multiple_of(2) { "#00AA00" } else { "#FF8800" }.into(),
        text: "#FFFFFF".into(),
    }
}

/// Importa todos los `*.json` de un directorio de planteles.
pub fn import_squad_dir(world: &mut World, dir: impl AsRef<Path>) -> ImportReport {
    let mut report = ImportReport::default();
    let entries = match std::fs::read_dir(dir.as_ref()) {
        Ok(e) => e,
        Err(e) => {
            report.errors.push(format!("no se pudo leer {}: {e}", dir.as_ref().display()));
            return report;
        }
    };
    let mut paths: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
        .collect();
    paths.sort();

    for path in paths {
        match json::parse_file(&path) {
            Ok(j) => match SquadSeed::from_json(&j) {
                Ok(seed) => match import_squad(world, &seed) {
                    Ok(_) => {
                        report.teams += 1;
                        report.players += seed.players.len();
                    }
                    Err(e) => report.errors.push(format!("{}: {e}", path.display())),
                },
                Err(e) => report.errors.push(format!("{}: {e}", path.display())),
            },
            Err(e) => report.errors.push(format!("{}: {e}", path.display())),
        }
    }
    report
}

fn normalize_group(group: &str) -> String {
    let g = group.trim().to_uppercase();
    match g.as_str() {
        "GK" | "G" | "POR" | "GOALKEEPER" => "GK".into(),
        "DF" | "D" | "DEF" | "DEFENDER" => "DF".into(),
        "MF" | "M" | "MID" | "MIDFIELDER" => "MF".into(),
        "FW" | "F" | "ATT" | "FORWARD" | "STRIKER" => "FW".into(),
        _ => "MF".into(),
    }
}

fn group_index(group: &str) -> usize {
    match group {
        "GK" => 0,
        "DF" => 1,
        "MF" => 2,
        _ => 3,
    }
}

fn position_for(group: &str, index: u8) -> Position {
    match (group, index % 6) {
        ("GK", _) => Position::Gk,
        ("DF", 0) => Position::Cb,
        ("DF", 1) => Position::Lb,
        ("DF", 2) => Position::Rb,
        ("DF", _) => Position::Cb,
        ("MF", 0) => Position::Dmf,
        ("MF", 1) => Position::Cmf,
        ("MF", 2) => Position::Amf,
        ("MF", _) => Position::Cmf,
        ("FW", 0) => Position::Cf,
        ("FW", 1) => Position::Lwf,
        ("FW", 2) => Position::Rwf,
        ("FW", _) => Position::Cf,
        _ => Position::Cmf,
    }
}

fn next_free_number(used: &mut std::collections::BTreeSet<u8>) -> u8 {
    (1..=99).find(|n| !used.contains(n)).unwrap_or(99)
}

/// Hash FNV-1a estable y multiplataforma.
pub fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// Genera un jugador determinista a partir de nombre + posición + dorsal.
pub fn generate_player(team: TeamId, position: Position, number: u8, name: &str) -> Player {
    let h = hash_str(&format!("{position:?}:{name}"));
    let base = 52 + (h % 26) as u8; // 52..77
    let jitter = |k: u64| ((h >> k) % 9) as i32 - 4;

    let clamp_attr = |v: i32| v.clamp(25, 99) as u8;
    let b = base as i32;
    let mut attrs = Attributes::default();

    let off = |pos: Position| match pos.line() {
        PositionLine::Goalkeeper => 0,
        PositionLine::Defense => 2,
        PositionLine::Midfield => 4,
        PositionLine::Attack => 6,
    };

    attrs.pace = clamp_attr(b - 4 + off(position) + jitter(1));
    attrs.acceleration = clamp_attr(b - 3 + jitter(4));
    attrs.shooting = clamp_attr(if position.is_forward() { b + 8 } else { b - 6 } + jitter(7));
    attrs.finishing = clamp_attr(if position.is_forward() { b + 9 } else { b - 8 } + jitter(10));
    attrs.passing = clamp_attr(if position.is_midfielder() { b + 7 } else { b } + jitter(13));
    attrs.vision = clamp_attr(if position.is_midfielder() { b + 6 } else { b - 2 } + jitter(16));
    attrs.dribbling = clamp_attr(if position.is_forward() { b + 7 } else { b } + jitter(19));
    attrs.ball_control = clamp_attr(b + jitter(22));
    attrs.defending = clamp_attr(if position.is_defender() { b + 9 } else { b - 8 } + jitter(25));
    attrs.tackling = clamp_attr(if position.is_defender() { b + 8 } else { b - 7 } + jitter(28));
    attrs.physical = clamp_attr(b + 2 + jitter(31));
    attrs.stamina = clamp_attr(b + 1 + jitter(34));
    attrs.gk_reflexes = clamp_attr(if position.is_goalkeeper() { b + 12 } else { b - 30 } + jitter(37));
    attrs.gk_handling = clamp_attr(if position.is_goalkeeper() { b + 10 } else { b - 30 } + jitter(40));

    Player {
        id: PlayerId(0),
        name: title_case(name),
        shirt_name: name.to_uppercase(),
        number,
        position,
        secondary_positions: match position.line() {
            PositionLine::Defense => vec![Position::Dmf],
            PositionLine::Midfield => vec![Position::Amf],
            PositionLine::Attack => vec![Position::Ss],
            PositionLine::Goalkeeper => vec![],
        },
        age: 18 + ((h >> 44) % 18) as u8,
        nationality: "Argentina".into(),
        foot: match (h >> 8) % 10 {
            0 => Foot::Left,
            1 => Foot::Both,
            _ => Foot::Right,
        },
        height_cm: 168 + ((h >> 12) % 22) as u16,
        weight_kg: 62 + ((h >> 20) % 20) as u8,
        attributes: attrs,
        team: Some(team),
        condition: 100,
        form: 0,
    }
}

fn title_case(name: &str) -> String {
    // Los dumps vienen en mayúsculas ("M. RODRÍGUEZ"); pasarlos a "M. Rodríguez".
    name.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    let mut s = String::new();
                    s.extend(first.to_uppercase());
                    s.push_str(&chars.as_str().to_lowercase());
                    s
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if (c == ' ' || c == '-' || c == '_') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUILMES: &str = r#"{
        "team": "Quilmes Atlético Club",
        "slug": "quilmes",
        "players": [
            {"num": null, "name": "CANADELL", "pos": "GK"},
            {"num": 1, "name": "MARINELLI", "pos": "GK"},
            {"num": 15, "name": "BINDELLA", "pos": "DF"},
            {"num": null, "name": "COLAZO", "pos": "DF"},
            {"num": null, "name": "LUNA", "pos": "DF"},
            {"num": 8, "name": "MARTÍNEZ", "pos": "MF"},
            {"num": null, "name": "VEGA", "pos": "MF"},
            {"num": 18, "name": "BATISTA", "pos": "FW"},
            {"num": null, "name": "LAVEZZI", "pos": "FW"}
        ]
    }"#;

    #[test]
    fn imports_a_squad_file() {
        let json = json::parse(QUILMES).unwrap();
        let seed = SquadSeed::from_json(&json).unwrap();
        assert_eq!(seed.team, "Quilmes Atlético Club");
        assert_eq!(seed.players.len(), 9);

        let mut world = World::empty();
        let team_id = import_squad(&mut world, &seed).unwrap();
        let team = world.team(team_id).unwrap();
        assert_eq!(team.squad.len(), 9);
        assert!(world.validate().is_empty(), "{:?}", world.validate());

        let players = world.players_of(team_id);
        assert!(players.iter().any(|p| p.position == Position::Gk));
        assert!(players.iter().any(|p| p.position == Position::Cb));
        // Los dorsales son únicos.
        let numbers: std::collections::BTreeSet<u8> = players.iter().map(|p| p.number).collect();
        assert_eq!(numbers.len(), players.len());
        // El 1 y el 8 vienen del archivo.
        assert!(players.iter().any(|p| p.number == 1));
        assert!(players.iter().any(|p| p.number == 8));
        // Datos de club completados por el importador.
        assert_eq!(world.team(team_id).unwrap().country, "Argentina");
        assert!(world.team(team_id).unwrap().stadium.contains("Quilmes"));
    }

    #[test]
    fn kit_colors_are_deterministic_and_contrasting() {
        let a = kit_colors("Quilmes Atlético Club");
        let b = kit_colors("Quilmes Atlético Club");
        let c = kit_colors("Deportivo Ribera");
        assert_eq!(a, b);
        assert_ne!(a.primary, c.primary);
        assert!(a.primary.starts_with('#'));
    }

    #[test]
    fn import_is_deterministic() {
        let json = json::parse(QUILMES).unwrap();
        let seed = SquadSeed::from_json(&json).unwrap();
        let mut a = World::empty();
        let mut b = World::empty();
        import_squad(&mut a, &seed).unwrap();
        import_squad(&mut b, &seed).unwrap();
        let pa: Vec<_> = a.players.values().cloned().collect();
        let pb: Vec<_> = b.players.values().cloned().collect();
        assert_eq!(pa, pb);
    }

    #[test]
    fn title_case_handles_accents_and_initials() {
        assert_eq!(title_case("M. RODRÍGUEZ"), "M. Rodríguez");
        assert_eq!(title_case("GÓMEZ"), "Gómez");
    }

    #[test]
    fn hash_is_stable() {
        assert_eq!(hash_str("Quilmes"), hash_str("Quilmes"));
        assert_ne!(hash_str("Quilmes"), hash_str("Ribera"));
    }
}
