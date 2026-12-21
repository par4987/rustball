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
/// Fuera de ese rango se devuelve `"número <cardinal>"` para no volver a meter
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
    percent_number_to_words(percent_from_fraction(fraction, 100))
}

/// Porcentaje máximo que se dice de una estadística en vivo.
///
/// Las estadísticas del partido (posesión, precisión de pases) son
/// estimaciones redondeadas: afirmar "cien por ciento" suena a error del
/// relator, así que se acota a noventa y nueve.
pub const SPOKEN_PERCENT_MAX: u32 = 99;

/// Porcentaje entero de una fracción, redondeado y acotado a `[0, max]`.
///
/// `max` se acota a su vez a 100. Una fracción no finita (NaN o infinito) cae
/// a cero: el relato nunca inventa un porcentaje.
pub fn percent_from_fraction(fraction: f32, max: u32) -> u32 {
    if !fraction.is_finite() {
        return 0;
    }
    let percent = (fraction.clamp(0.0, 1.0) * 100.0).round();
    (percent as u32).min(max.min(100))
}

/// Porcentaje entero de una fracción con el mismo redondeo que el resumen del
/// partido (`{:.0}` sobre `fracción * 100`), acotado a `[0, 100]`.
///
/// El resumen muestra la precisión de pases con `format!("{:.0}%", ...)`, que
/// redondea al entero par más cercano. El relato tiene que decir exactamente
/// el mismo número, así que comparte este redondeo en vez del de
/// [`percent_from_fraction`] (que redondea medio hacia arriba).
pub fn percent_rounded(fraction: f32) -> u32 {
    if !fraction.is_finite() {
        return 0;
    }
    // f32 -> f64 es exacto: el valor binario no cambia y `round_ties_even`
    // reproduce el redondeo decimal de `{:.0}`.
    let percent = (fraction.clamp(0.0, 1.0) * 100.0) as f64;
    percent.round_ties_even().clamp(0.0, 100.0) as u32
}

/// Porcentaje ya calculado, en palabras ("sesenta y ocho por ciento").
pub fn percent_number_to_words(percent: u32) -> String {
    format!("{} por ciento", number_to_words(percent.min(100)))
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
        assert_eq!(percent_to_words(f32::NAN), "cero por ciento");
        assert_eq!(scoreline_to_words(Scoreline::new(2, 1)), "dos a uno");
        assert_eq!(scoreline_to_words(Scoreline::DRAW), "cero a cero");
        assert_eq!(counted(1, "una falta", "faltas"), "una falta");
        assert_eq!(counted(12, "una falta", "faltas"), "doce faltas");
        assert_eq!(counted(0, "un remate", "remates"), "cero remates");
    }

    #[test]
    fn live_statistics_never_say_one_hundred_percent() {
        // Una fracción exacta (o mayor) se acota: el relato no afirma certezas
        // absolutas sobre una estadística redondeada.
        assert_eq!(percent_from_fraction(1.0, SPOKEN_PERCENT_MAX), 99);
        assert_eq!(percent_from_fraction(9.0, SPOKEN_PERCENT_MAX), 99);
        assert_eq!(percent_from_fraction(0.995, SPOKEN_PERCENT_MAX), 99);
        assert_eq!(percent_from_fraction(0.0, SPOKEN_PERCENT_MAX), 0);
        assert_eq!(percent_from_fraction(-3.0, SPOKEN_PERCENT_MAX), 0);
        assert_eq!(percent_from_fraction(f32::NAN, SPOKEN_PERCENT_MAX), 0);
        assert_eq!(percent_from_fraction(f32::INFINITY, SPOKEN_PERCENT_MAX), 0);
        // El tope pedido nunca supera 100.
        assert_eq!(percent_from_fraction(0.5, 500), 50);
        assert_eq!(percent_number_to_words(99), "noventa y nueve por ciento");
        assert_eq!(percent_number_to_words(120), "cien por ciento");
        for fraction in [0.0, 0.01, 0.5, 0.68, 0.88, 0.99, 1.0] {
            assert!(percent_from_fraction(fraction, SPOKEN_PERCENT_MAX) <= 99);
        }
    }

    #[test]
    fn rounded_percent_matches_the_summary_format() {
        // El resumen muestra la precisión con `{:.0}`: el relato redondea
        // igual para no contradecirlo con el mismo dato.
        for attempted in 1..=100u32 {
            for completed in 0..=attempted {
                let fraction = completed as f32 / attempted as f32;
                let expected: u32 = format!("{:.0}", fraction * 100.0).parse().unwrap();
                assert_eq!(
                    percent_rounded(fraction),
                    expected,
                    "{completed}/{attempted}"
                );
            }
        }
        assert_eq!(percent_rounded(f32::NAN), 0);
        assert_eq!(percent_rounded(-1.0), 0);
        assert_eq!(percent_rounded(2.0), 100);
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
