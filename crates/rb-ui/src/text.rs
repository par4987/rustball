//! Utilidades de texto compartidas por la consola y (a futuro) la ventana.
//!
//! La UI no dibuja: produce líneas de texto estructuradas. El renderer decide
//! después cómo pintarlas.

use rb_comp::LeagueTable;
use rb_data::{TeamId, World};

/// Encabezado con subrayado.
pub fn header(title: &str) -> String {
    let line = "═".repeat(title.chars().count().max(3));
    format!("{title}\n{line}")
}

/// Línea separadora.
pub fn divider(width: usize) -> String {
    "─".repeat(width.max(3))
}

/// Recorta o rellena a `width` columnas (cuenta caracteres, no bytes).
pub fn pad_right(text: &str, width: usize) -> String {
    let len = text.chars().count();
    if len >= width {
        text.chars().take(width).collect()
    } else {
        let mut out = String::from(text);
        out.push_str(&" ".repeat(width - len));
        out
    }
}

/// Corta un texto en líneas de hasta `width` caracteres respetando palabras.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate_len = if current.is_empty() {
            word.chars().count()
        } else {
            current.chars().count() + 1 + word.chars().count()
        };
        if candidate_len > width && !current.is_empty() {
            lines.push(current.clone());
            current.clear();
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
        // Una palabra más larga que el ancho se parte.
        while current.chars().count() > width {
            let head: String = current.chars().take(width).collect();
            lines.push(head);
            current = current.chars().skip(width).collect();
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Barra de progreso simple, p. ej. `[████░░░░] 50%`.
pub fn bar(value: u32, max: u32, width: usize) -> String {
    let width = width.max(1);
    let filled = if max == 0 {
        0
    } else {
        ((value.min(max) as usize) * width) / max as usize
    };
    format!(
        "[{}{}] {}%",
        "█".repeat(filled),
        "░".repeat(width - filled),
        if max == 0 {
            0
        } else {
            (value.min(max) * 100) / max
        }
    )
}

/// Ordinal 1-based en español: 1º, 2º, 3º...
pub fn ordinal(n: usize) -> String {
    format!("{n}º")
}

/// Nombre de equipo con fallback si el id no existe.
pub fn team_name(world: &World, team: TeamId) -> String {
    world
        .team(team)
        .map(|t| t.name.clone())
        .unwrap_or_else(|| format!("Equipo {}", team.0))
}

/// Nombre corto de equipo (sigla) para tablas.
pub fn team_short(world: &World, team: TeamId) -> String {
    world
        .team(team)
        .map(|t| {
            if t.short_name.is_empty() {
                t.name.chars().take(3).collect::<String>().to_uppercase()
            } else {
                t.short_name.clone()
            }
        })
        .unwrap_or_else(|| format!("T{}", team.0))
}

/// Tabla de posiciones como líneas de texto.
pub fn table_lines(world: &World, table: &LeagueTable) -> Vec<String> {
    let mut lines = vec![format!(
        "{} {} {} {} {} {} {} {} {} {}",
        pad_right("#", 2),
        pad_right("Equipo", 18),
        pad_right("PJ", 3),
        pad_right("G", 3),
        pad_right("E", 3),
        pad_right("P", 3),
        pad_right("GF", 4),
        pad_right("GC", 4),
        pad_right("DG", 4),
        pad_right("Pts", 3),
    )];
    for (index, entry) in table.sorted().iter().enumerate() {
        lines.push(format!(
            "{} {} {} {} {} {} {} {} {} {}",
            pad_right(&format!("{}.", index + 1), 2),
            pad_right(&team_short(world, entry.team), 18),
            pad_right(&entry.played.to_string(), 3),
            pad_right(&entry.won.to_string(), 3),
            pad_right(&entry.drawn.to_string(), 3),
            pad_right(&entry.lost.to_string(), 3),
            pad_right(&entry.goals_for.to_string(), 4),
            pad_right(&entry.goals_against.to_string(), 4),
            pad_right(&format!("{:+}", entry.goal_diff()), 4),
            pad_right(&entry.points.to_string(), 3),
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{CompetitionRules, TeamId};

    #[test]
    fn wrap_respects_width_and_keeps_words() {
        let lines = wrap("hola mundo de rustball", 10);
        assert!(lines.iter().all(|l| l.chars().count() <= 10));
        assert_eq!(lines.join(" "), "hola mundo de rustball");
    }

    #[test]
    fn wrap_splits_long_words() {
        let lines = wrap("supercalifragilistico", 5);
        assert_eq!(lines, vec!["super", "calif", "ragil", "istic", "o"]);
    }

    #[test]
    fn bar_is_bounded() {
        assert_eq!(bar(0, 100, 10), "[░░░░░░░░░░] 0%");
        assert_eq!(bar(100, 100, 10), "[██████████] 100%");
        assert_eq!(bar(150, 100, 10), "[██████████] 100%");
        assert_eq!(bar(5, 0, 4), "[░░░░] 0%");
    }

    #[test]
    fn pad_and_ordinal() {
        assert_eq!(pad_right("abc", 5), "abc  ");
        assert_eq!(pad_right("abcdef", 4), "abcd");
        assert_eq!(ordinal(3), "3º");
    }

    #[test]
    fn table_lines_have_header_and_rows() {
        let world = World::sample();
        let teams: Vec<TeamId> = world.teams.keys().take(4).copied().collect();
        let mut table = LeagueTable::new(&teams, &CompetitionRules::default());
        table.record(teams[0], teams[1], 2, 0).unwrap();
        let lines = table_lines(&world, &table);
        assert_eq!(lines.len(), 5);
        assert!(lines[0].contains("Equipo"));
        assert!(!lines[1].contains("Pts"));
    }
}
