//! Números en palabras para el relato.
//!
//! Un relator no lee cifras crudas: dice "doce faltas", "sesenta y ocho por
//! ciento", "dos a uno" o "tercero en la tabla". Este módulo hace esa
//! conversión en español, sin dependencias y de forma determinista.
//!
//! Lo usan [`crate::Commentary`] (marcador y minutos) y
//! [`crate::NarrativeEngine`] (posesión, pases, faltas, tarjetas, puntos y
//! puestos). Los identificadores y los números sueltos no se dicen: se
//! escriben.

use crate::stadium::Scoreline;

const UNITS: [&str; 10] = [
    "cero", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve",
];

const TEENS: [&str; 10] = [
    "diez",
    "once",
    "doce",
    "trece",
    "catorce",
    "quince",
    "dieciséis",
    "diecisiete",
    "dieciocho",
    "diecinueve",
];

const TWENTIES: [&str; 10] = [
    "veinte",
    "veintiuno",
    "veintidós",
    "veintitrés",
    "veinticuatro",
    "veinticinco",
    "veintiséis",
    "veintisiete",
    "veintiocho",
    "veintinueve",
];

const TENS: [&str; 10] = [
    "",
    "",
    "",
    "treinta",
    "cuarenta",
    "cincuenta",
    "sesenta",
    "setenta",
    "ochenta",
    "noventa",
];

const HUNDREDS: [&str; 10] = [
    "",
    "ciento",
    "doscientos",
    "trescientos",
    "cuatrocientos",
    "quinientos",
    "seiscientos",
    "setecientos",
    "ochocientos",
    "novecientos",
];

const ORDINAL_UNITS: [&str; 10] = [
    "", "primero", "segundo", "tercero", "cuarto", "quinto", "sexto", "séptimo", "octavo", "noveno",
];

const ORDINAL_TEENS: [&str; 10] = [
    "décimo",
    "undécimo",
    "duodécimo",
    "decimotercero",
    "decimocuarto",
    "decimoquinto",
    "decimosexto",
    "decimoséptimo",
    "decimoctavo",
    "decimonoveno",
];

const ORDINAL_TENS: [&str; 10] = [
    "",
    "",
    "vigésimo",
    "trigésimo",
    "cuadragésimo",
    "quincuagésimo",
    "sexagésimo",
    "septuagésimo",
    "octogésimo",
    "nonagésimo",
];

/// Número cardinal en palabras (`0..=999_999_999`).
///
/// Ejemplos: `0` -> "cero", `21` -> "veintiuno", `68` -> "sesenta y ocho",
/// `101` -> "ciento uno", `21000` -> "veintiún mil".
pub fn number_to_words(n: u32) -> String {
    if n < 1_000 {
        return below_thousand(n);
    }
    if n < 1_000_000 {
        let thousands = n / 1_000;
        let rest = n % 1_000;
        let head = if thousands == 1 {
            "mil".to_string()
        } else {
            format!("{} mil", masculine_apocope(&below_thousand(thousands)))
        };
        return if rest == 0 {
            head
        } else {
            format!("{head} {}", below_thousand(rest))
        };
    }
    let millions = n / 1_000_000;
    let rest = n % 1_000_000;
    let head = if millions == 1 {
        "un millón".to_string()
    } else {
        format!("{} millones", masculine_apocope(&below_thousand(millions)))
    };
    if rest == 0 {
        head
    } else {
        format!("{head} {}", number_to_words(rest))
    }
}

/// Número ordinal en palabras (`0..=99`).
///
/// Fuera de ese rango se devuelve "número <cardinal>" para no volver a meter
/// cifras en el relato. Ejemplos: `1` -> "primero", `3` -> "tercero",
/// `21` -> "vigésimo primero".
pub fn ordinal_to_words(n: u32) -> String {
    match n {
        0 => "cero".to_string(),
        1..=9 => ORDINAL_UNITS[n as usize].to_string(),
        10..=19 => ORDINAL_TEENS[(n - 10) as usize].to_string(),
        20 => ORDINAL_TENS[2].to_string(),
        21..=99 => {
            let tens = n / 10;
            let unit = n % 10;
            if unit == 0 {
                ORDINAL_TENS[tens as usize].to_string()
            } else {
                format!(
                    "{} {}",
                    ORDINAL_TENS[tens as usize], ORDINAL_UNITS[unit as usize]
                )
            }
        }
        _ => format!("número {}", number_to_words(n)),
    }
}

/// Fracción `[0, 1]` como porcentaje en palabras ("sesenta y ocho por ciento").
pub fn percent_to_words(fraction: f32) -> String {
    let percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
    format!("{} por ciento", number_to_words(percent))
}

/// Marcador en palabras ("dos a uno").
pub fn scoreline_to_words(scoreline: Scoreline) -> String {
    format!(
        "{} a {}",
        number_to_words(scoreline.home() as u32),
        number_to_words(scoreline.away() as u32)
    )
}

/// Cantidad con su sustantivo: singular a mano, plural con el número en letras.
///
/// `counted(1, "una falta", "faltas")` -> "una falta" y
/// `counted(12, "una falta", "faltas")` -> "doce faltas". El singular incluye
/// el artículo porque en español depende del género ("un remate", "una
/// tarjeta").
pub fn counted(n: u32, one: &str, many: &str) -> String {
    if n == 1 {
        one.to_string()
    } else {
        format!("{} {}", number_to_words(n), many)
    }
}

fn below_hundred(n: u32) -> String {
    debug_assert!(n < 100);
    match n {
        0..=9 => UNITS[n as usize].to_string(),
        10..=19 => TEENS[(n - 10) as usize].to_string(),
        20..=29 => TWENTIES[(n - 20) as usize].to_string(),
        _ => {
            let tens = (n / 10) as usize;
            let unit = n % 10;
            if unit == 0 {
                TENS[tens].to_string()
            } else {
                format!("{} y {}", TENS[tens], UNITS[unit as usize])
            }
        }
    }
}

fn below_thousand(n: u32) -> String {
    debug_assert!(n < 1_000);
    let hundreds = n / 100;
    let rest = n % 100;
    if hundreds == 0 {
        return below_hundred(rest);
    }
    if hundreds == 1 {
        return if rest == 0 {
            "cien".to_string()
        } else {
            format!("ciento {}", below_hundred(rest))
        };
    }
    if rest == 0 {
        HUNDREDS[hundreds as usize].to_string()
    } else {
        format!("{} {}", HUNDREDS[hundreds as usize], below_hundred(rest))
    }
}

/// Apócope delante de un sustantivo masculino ("veintiuno mil" -> "veintiún mil").
fn masculine_apocope(words: &str) -> String {
    if let Some(prefix) = words.strip_suffix("veintiuno") {
        return format!("{prefix}veintiún");
    }
    match words.strip_suffix("uno") {
        Some(prefix) => format!("{prefix}un"),
        None => words.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cardinals_are_spelled_correctly() {
        assert_eq!(number_to_words(0), "cero");
        assert_eq!(number_to_words(1), "uno");
        assert_eq!(number_to_words(7), "siete");
        assert_eq!(number_to_words(10), "diez");
        assert_eq!(number_to_words(15), "quince");
        assert_eq!(number_to_words(20), "veinte");
        assert_eq!(number_to_words(21), "veintiuno");
        assert_eq!(number_to_words(22), "veintidós");
        assert_eq!(number_to_words(26), "veintiséis");
        assert_eq!(number_to_words(30), "treinta");
        assert_eq!(number_to_words(31), "treinta y uno");
        assert_eq!(number_to_words(68), "sesenta y ocho");
        assert_eq!(number_to_words(99), "noventa y nueve");
        assert_eq!(number_to_words(100), "cien");
        assert_eq!(number_to_words(101), "ciento uno");
        assert_eq!(number_to_words(110), "ciento diez");
        assert_eq!(number_to_words(121), "ciento veintiuno");
        assert_eq!(number_to_words(200), "doscientos");
        assert_eq!(number_to_words(500), "quinientos");
        assert_eq!(number_to_words(700), "setecientos");
        assert_eq!(number_to_words(900), "novecientos");
        assert_eq!(number_to_words(999), "novecientos noventa y nueve");
        assert_eq!(number_to_words(1_000), "mil");
        assert_eq!(number_to_words(1_001), "mil uno");
        assert_eq!(number_to_words(1_500), "mil quinientos");
        assert_eq!(number_to_words(21_000), "veintiún mil");
        assert_eq!(number_to_words(100_000), "cien mil");
        assert_eq!(number_to_words(1_000_000), "un millón");
        assert_eq!(number_to_words(2_000_001), "dos millones uno");
    }

    #[test]
    fn ordinals_cover_table_positions() {
        assert_eq!(ordinal_to_words(1), "primero");
        assert_eq!(ordinal_to_words(2), "segundo");
        assert_eq!(ordinal_to_words(3), "tercero");
        assert_eq!(ordinal_to_words(10), "décimo");
        assert_eq!(ordinal_to_words(11), "undécimo");
        assert_eq!(ordinal_to_words(20), "vigésimo");
        assert_eq!(ordinal_to_words(21), "vigésimo primero");
        assert_eq!(ordinal_to_words(32), "trigésimo segundo");
        // Fuera de rango no se cuelan cifras.
        assert_eq!(ordinal_to_words(123), "número ciento veintitrés");
    }

    #[test]
    fn percentages_scores_and_counts_read_naturally() {
        assert_eq!(percent_to_words(0.68), "sesenta y ocho por ciento");
        assert_eq!(percent_to_words(0.0), "cero por ciento");
        assert_eq!(percent_to_words(1.0), "cien por ciento");
        assert_eq!(percent_to_words(-1.0), "cero por ciento");
        assert_eq!(percent_to_words(9.0), "cien por ciento");
        assert_eq!(scoreline_to_words(Scoreline::new(2, 1)), "dos a uno");
        assert_eq!(scoreline_to_words(Scoreline::DRAW), "cero a cero");
        assert_eq!(counted(1, "una falta", "faltas"), "una falta");
        assert_eq!(counted(12, "una falta", "faltas"), "doce faltas");
        assert_eq!(counted(0, "un remate", "remates"), "cero remates");
    }

    #[test]
    fn nothing_is_spelled_with_digits() {
        for n in 0..=250 {
            assert!(
                !number_to_words(n).chars().any(|c| c.is_ascii_digit()),
                "{n}"
            );
            assert!(
                !ordinal_to_words(n).chars().any(|c| c.is_ascii_digit()),
                "{n}"
            );
        }
    }

    #[test]
    fn spelling_is_deterministic() {
        for n in [0, 1, 21, 100, 101, 999, 1_000, 21_000, 1_000_000] {
            assert_eq!(number_to_words(n), number_to_words(n));
        }
        assert_eq!(ordinal_to_words(21), ordinal_to_words(21));
        assert_eq!(percent_to_words(0.5), percent_to_words(0.5));
    }
}
