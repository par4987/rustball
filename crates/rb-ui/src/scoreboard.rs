//! Nombres cortos y únicos para el marcador del HUD.
//!
//! El marcador tiene poco ancho por equipo (unos ocho caracteres a cualquier
//! resolución), así que recortar el nombre completo dejaba a dos equipos con
//! el mismo prefijo mostrados igual: "Deportivo del Puerto" y "Deportivo
//! Ribera" se veían los dos como "DEPORTIV". Acá se eligen abreviaturas cortas
//! **distintas entre sí**, probando primero lo más legible (el nombre entero si
//! entra, la última palabra, las dos últimas, las iniciales...).

use std::collections::BTreeMap;

/// Largo máximo por defecto del nombre en el marcador (caracteres).
///
/// El HUD reserva unos 26 `unit` por nombre y la fuente mide 3 `unit` por
/// carácter: entran ocho.
pub const SCOREBOARD_NAME_MAX: usize = 8;

/// Normaliza un nombre para mostrarlo en el marcador: mayúsculas, sin acentos
/// y con un solo espacio entre palabras.
fn normalize(name: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for ch in name.chars() {
        let mapped = match ch {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'Á' | 'À' | 'Ä' | 'Â' | 'Ã' => 'A',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'E',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'I',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' => 'O',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'U',
            'ñ' | 'Ñ' => 'N',
            'ç' | 'Ç' => 'C',
            other => other,
        };
        let mapped = mapped.to_ascii_uppercase();
        if mapped == ' ' || mapped == '-' || mapped == '_' || mapped == '.' {
            pending_space = !out.is_empty();
            continue;
        }
        if mapped.is_ascii_alphanumeric() {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(mapped);
        }
    }
    out
}

/// Recorta a `max` caracteres (sin partir palabras si se puede).
fn fit(name: &str, max: usize) -> String {
    let max = max.max(1);
    if name.chars().count() <= max {
        return name.to_string();
    }
    // Intenta cortar en el último espacio antes del límite.
    let head: String = name.chars().take(max).collect();
    if let Some(index) = head.rfind(' ') {
        if index >= max / 2 {
            return head[..index].trim_end().to_string();
        }
    }
    head.trim_end().to_string()
}

/// Palabras de un nombre normalizado.
fn words(name: &str) -> Vec<&str> {
    name.split_whitespace().collect()
}

/// Candidatos de abreviatura, de más a menos legible.
///
/// Cada etapa produce un nombre; [`unique_short_names`] baja de etapa recién
/// cuando la anterior deja dos equipos iguales.
fn candidates(name: &str) -> Vec<String> {
    let words = words(name);
    let mut out: Vec<String> = Vec::new();
    out.push(name.to_string());
    if let Some(last) = words.last() {
        out.push((*last).to_string());
    }
    if words.len() >= 2 {
        out.push(format!(
            "{} {}",
            words[words.len() - 2],
            words[words.len() - 1]
        ));
    }
    if let Some(last) = words.last() {
        let initials: String = words[..words.len() - 1]
            .iter()
            .filter_map(|word| word.chars().next())
            .collect();
        if !initials.is_empty() {
            out.push(format!("{initials} {last}"));
        }
        out.push(format!("{initials}{}", last.chars().take(1).collect::<String>()));
    }
    let initials: String = words.iter().filter_map(|word| word.chars().next()).collect();
    out.push(initials);
    out.retain(|candidate| !candidate.trim().is_empty());
    out
}

/// Abreviaturas cortas únicas para una lista de nombres.
///
/// Devuelve un nombre por entrada, en el mismo orden, con un largo de hasta
/// `max_chars` y sin repetidos (si dos equipos no se pueden distinguir de otra
/// forma, se numeran "DEPORTI1"/"DEPORTI2" como último recurso).
pub fn unique_short_names(names: &[&str], max_chars: usize) -> Vec<String> {
    let max = max_chars.max(2);
    let normalized: Vec<String> = names.iter().map(|name| normalize(name)).collect();
    let stages: usize = normalized
        .iter()
        .map(|name| candidates(name).len())
        .max()
        .unwrap_or(1);
    let mut chosen: Vec<Option<String>> = vec![None; names.len()];

    for stage in 0..stages {
        // Candidato de cada entrada en esta etapa (las ya elegidas se quedan).
        let current: Vec<String> = (0..names.len())
            .map(|index| {
                chosen[index].clone().unwrap_or_else(|| {
                    candidates(&normalized[index])
                        .get(stage)
                        .map(|candidate| fit(candidate, max))
                        .unwrap_or_else(|| fit(&normalized[index], max))
                })
            })
            .collect();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for label in &current {
            *counts.entry(label.as_str()).or_default() += 1;
        }
        for index in 0..names.len() {
            if chosen[index].is_none()
                && current[index].chars().count() >= 3
                // La primera etapa es el nombre entero: si no entra en el
                // marcador se prefiere una abreviatura más corta y legible.
                && (stage > 0 || normalized[index].chars().count() <= max)
                && counts.get(current[index].as_str()).copied() == Some(1)
            {
                chosen[index] = Some(current[index].clone());
            }
        }
    }

    // Último recurso: numerar los que quedaron sin nombre propio.
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    for label in chosen.iter().flatten() {
        *used.entry(label.clone()).or_default() += 1;
    }
    for index in 0..names.len() {
        if chosen[index].is_some() {
            continue;
        }
        let base = if normalized[index].is_empty() {
            "EQUIPO".to_string()
        } else {
            fit(&normalized[index], max)
        };
        let mut suffix = 1;
        let label = loop {
            let tail = suffix.to_string();
            let head = fit(&base, max.saturating_sub(tail.chars().count()));
            let candidate = format!("{head}{tail}");
            if !used.contains_key(&candidate) {
                break candidate;
            }
            suffix += 1;
        };
        *used.entry(label.clone()).or_default() += 1;
        chosen[index] = Some(label);
    }

    chosen
        .into_iter()
        .map(|label| label.unwrap_or_else(|| "EQUIPO".to_string()))
        .collect()
}

/// Nombres del marcador para un partido: local y visitante ya abreviados.
pub fn match_names(home: &str, away: &str, max_chars: usize) -> (String, String) {
    let labels = unique_short_names(&[home, away], max_chars);
    (labels[0].clone(), labels[1].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_that_fit_are_kept() {
        let labels = unique_short_names(&["Boca", "River"], SCOREBOARD_NAME_MAX);
        assert_eq!(labels, vec!["BOCA", "RIVER"]);
    }

    #[test]
    fn identical_prefixes_are_distinguished_by_their_last_word() {
        let labels = unique_short_names(
            &["Deportivo del Puerto", "Deportivo Ribera"],
            SCOREBOARD_NAME_MAX,
        );
        assert_ne!(labels[0], labels[1], "no pueden verse igual: {labels:?}");
        assert_eq!(labels, vec!["PUERTO", "RIBERA"]);
        assert!(labels.iter().all(|label| label.chars().count() <= 8));
    }

    #[test]
    fn accents_are_folded_and_case_is_ignored() {
        assert_eq!(normalize("Atlético Ñandú"), "ATLETICO NANDU");
        assert_eq!(normalize("  Peñarol   "), "PENAROL");
        let labels = unique_short_names(&["Atlético Ñandú", "Peñarol"], 8);
        // No entra el nombre completo: se usa la última palabra, ya sin acento.
        assert_eq!(labels, vec!["NANDU", "PENAROL"]);
    }

    #[test]
    fn every_label_is_unique_even_with_impossible_names() {
        let names = ["Deportivo Ribera", "Deportivo Ribera B", "Deportivo Ribera C"];
        let labels = unique_short_names(&names, 8);
        let mut sorted = labels.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), labels.len(), "{labels:?}");
        assert!(labels.iter().all(|label| label.chars().count() <= 8));
    }

    #[test]
    fn max_width_is_respected_for_long_names() {
        let labels = unique_short_names(&["Club Atlético Independiente"], 8);
        assert!(labels[0].chars().count() <= 8, "{}", labels[0]);
        // Corta en el espacio y no deja espacio colgando.
        assert!(!labels[0].ends_with(' '));
    }

    #[test]
    fn empty_names_get_a_placeholder() {
        let labels = unique_short_names(&["", ""], 8);
        assert_eq!(labels.len(), 2);
        assert_ne!(labels[0], labels[1]);
        assert!(labels.iter().all(|label| !label.is_empty()));
    }

    #[test]
    fn match_names_returns_home_and_away_in_order() {
        let (home, away) = match_names("Deportivo del Puerto", "Deportivo Ribera", 8);
        assert_eq!(home, "PUERTO");
        assert_eq!(away, "RIBERA");
    }
}
