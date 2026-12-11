//! Valores editables del editor y parseo común de entradas de texto.
//!
//! La UI describe cada campo con un [`ValueKind`]; el frontend (consola o
//! ventana) solo tiene que mostrar la pista y devolver el texto crudo. Toda la
//! validación vive acá para que la lógica sea testeable sin teclado.

/// Tipo de valor que pide un campo del editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueKind {
    Text,
    Integer { min: i64, max: i64 },
    Bool,
    Choice(Vec<String>),
}

impl ValueKind {
    /// Pista corta para mostrar al lado del campo.
    pub fn hint(&self) -> String {
        match self {
            ValueKind::Text => "texto libre".into(),
            ValueKind::Integer { min, max } => format!("número entre {min} y {max}"),
            ValueKind::Bool => "s = sí / n = no".into(),
            ValueKind::Choice(options) => options
                .iter()
                .enumerate()
                .map(|(i, o)| format!("{}) {o}", i + 1))
                .collect::<Vec<_>>()
                .join("  "),
        }
    }
}

/// Acepta s/sí/si/y/yes/true/1 y n/no/false/0.
pub fn parse_bool(raw: &str) -> Result<bool, String> {
    match raw.trim().to_lowercase().as_str() {
        "s" | "si" | "sí" | "y" | "yes" | "true" | "1" => Ok(true),
        "n" | "no" | "false" | "0" => Ok(false),
        other => Err(format!("valor inválido «{other}»: usá s o n")),
    }
}

/// Entero dentro de un rango inclusivo.
pub fn parse_integer(raw: &str, min: i64, max: i64, label: &str) -> Result<i64, String> {
    let text = raw.trim();
    let value: i64 = text
        .parse()
        .map_err(|_| format!("«{text}» no es un número para {label}"))?;
    if value < min || value > max {
        return Err(format!("{label}: {value} fuera de rango ({min}..{max})"));
    }
    Ok(value)
}

/// Elige una opción por número (1-based), nombre exacto o prefijo único.
pub fn parse_choice(raw: &str, options: &[String]) -> Result<usize, String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("opción vacía".into());
    }
    if let Ok(index) = text.parse::<usize>() {
        if (1..=options.len()).contains(&index) {
            return Ok(index - 1);
        }
        return Err(format!(
            "opción {index} fuera de rango (1..{})",
            options.len()
        ));
    }
    let lower = text.to_lowercase();
    if let Some(pos) = options.iter().position(|o| o.to_lowercase() == lower) {
        return Ok(pos);
    }
    let matches: Vec<usize> = options
        .iter()
        .enumerate()
        .filter(|(_, o)| o.to_lowercase().starts_with(&lower))
        .map(|(i, _)| i)
        .collect();
    match matches.as_slice() {
        [only] => Ok(*only),
        [] => Err(format!(
            "«{text}» no es una opción válida: {}",
            options.join(", ")
        )),
        _ => Err(format!("«{text}» es ambiguo: {}", options.join(", "))),
    }
}

/// Texto obligatorio (se recorta).
pub fn require_text(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        Err("el texto no puede estar vacío".into())
    } else {
        Ok(value.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bool_accepts_common_forms() {
        for raw in ["s", "SI", "sí", "y", "true", "1"] {
            assert!(parse_bool(raw).unwrap(), "{raw}");
        }
        for raw in ["n", "NO", "false", "0"] {
            assert!(!parse_bool(raw).unwrap(), "{raw}");
        }
        assert!(parse_bool("tal vez").is_err());
    }

    #[test]
    fn integer_range_is_enforced() {
        assert_eq!(parse_integer("7", 1, 12, "cambios").unwrap(), 7);
        assert!(parse_integer("13", 1, 12, "cambios").is_err());
        assert!(parse_integer("x", 1, 12, "cambios").is_err());
    }

    #[test]
    fn choice_by_index_name_and_prefix() {
        let options = vec!["Liga".to_string(), "Copa".to_string(), "Grupos".to_string()];
        assert_eq!(parse_choice("2", &options).unwrap(), 1);
        assert_eq!(parse_choice("copa", &options).unwrap(), 1);
        assert_eq!(parse_choice("gru", &options).unwrap(), 2);
        assert!(parse_choice("9", &options).is_err());
        assert!(parse_choice("zzz", &options).is_err());
    }

    #[test]
    fn hint_lists_choices() {
        let kind = ValueKind::Choice(vec!["A".into(), "B".into()]);
        assert_eq!(kind.hint(), "1) A  2) B");
    }
}
