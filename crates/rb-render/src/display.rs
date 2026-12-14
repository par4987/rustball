//! Opciones de resolución de pantalla y modo de presentación.
//!
//! El menú de pantalla ofrece una lista corta y predecible: las resoluciones
//! típicas de 16:9, las que reporta el monitor y la nativa, sin repetidos y de
//! mayor a menor. La lógica pura vive acá para poder testearla sin abrir una
//! ventana; la enumeración real del monitor la hace [`crate::window`].

/// Resoluciones típicas que el menú ofrece aunque el monitor no las reporte.
pub const TYPICAL_RESOLUTIONS: [(u32, u32); 6] = [
    (1280, 720),
    (1600, 900),
    (1920, 1080),
    (2560, 1440),
    (1366, 768),
    (3840, 2160),
];

/// Mínimo aceptable para no romper el layout del HUD.
pub const MIN_RESOLUTION: (u32, u32) = (640, 360);
/// Máximo aceptable (8K tampoco tendría sentido con este renderer).
pub const MAX_RESOLUTION: (u32, u32) = (7680, 4320);

/// `true` si la resolución es utilizable por el juego.
pub fn is_valid_resolution(width: u32, height: u32) -> bool {
    width >= MIN_RESOLUTION.0 && height >= MIN_RESOLUTION.1 && width <= MAX_RESOLUTION.0 && height <= MAX_RESOLUTION.1
}

/// Parsea una resolución escrita por el usuario.
///
/// Formatos aceptados: `1920x1080`, `1920X1080`, `1920 1080`, `1920×1080`,
/// los alias `720p`, `900p`, `1080p`, `1440p`, `2160p`/`4k` y `native`/`nativa`
/// resuelto contra [`parse_resolution_with`].
pub fn parse_resolution(text: &str) -> Option<(u32, u32)> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return None;
    }
    let alias = match text.as_str() {
        "720p" | "hd" => Some((1280, 720)),
        "900p" | "hd+" => Some((1600, 900)),
        "1080p" | "fullhd" | "full hd" | "fhd" => Some((1920, 1080)),
        "1440p" | "qhd" => Some((2560, 1440)),
        "2160p" | "4k" | "uhd" => Some((3840, 2160)),
        _ => None,
    };
    if let Some(alias) = alias {
        return Some(alias);
    }
    let cleaned = text.replace(['×'], "x").replace(',', " ");
    let parts: Vec<&str> = cleaned
        .split(|c: char| c == 'x' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() != 2 {
        return None;
    }
    let width: u32 = parts[0].parse().ok()?;
    let height: u32 = parts[1].parse().ok()?;
    if is_valid_resolution(width, height) {
        Some((width, height))
    } else {
        None
    }
}

/// Como [`parse_resolution`] pero resuelve `native`/`nativa` a la resolución dada.
pub fn parse_resolution_with(text: &str, native: (u32, u32)) -> Option<(u32, u32)> {
    let normalized = text.trim().to_lowercase();
    if matches!(normalized.as_str(), "native" | "nativa" | "nativo" | "auto") {
        return is_valid_resolution(native.0, native.1).then_some(native);
    }
    parse_resolution(text)
}

/// Lista final del menú de resolución: típicas + monitor + nativa, sin
/// repetidos y ordenada de mayor a menor.
///
/// El orden descendente pone primero las opciones de más calidad y deja la
/// nativa reconocible al tope en la mayoría de los monitores; las inválidas se
/// descartan.
pub fn resolution_options(monitor: &[(u32, u32)], native: (u32, u32)) -> Vec<(u32, u32)> {
    let mut all: Vec<(u32, u32)> = Vec::new();
    let push = |all: &mut Vec<(u32, u32)>, value: (u32, u32)| {
        if is_valid_resolution(value.0, value.1) && !all.contains(&value) {
            all.push(value);
        }
    };
    push(&mut all, native);
    for mode in monitor {
        push(&mut all, *mode);
    }
    for mode in TYPICAL_RESOLUTIONS {
        push(&mut all, mode);
    }
    all.sort_by(|a, b| (b.0 * b.1, b.0).cmp(&(a.0 * a.1, a.0)));
    all
}

/// Etiqueta corta de una resolución para el menú.
pub fn resolution_label(resolution: (u32, u32), native: (u32, u32)) -> String {
    let (width, height) = resolution;
    if resolution == native {
        return format!("{width}x{height} (nativa)");
    }
    let tag = match resolution {
        (1280, 720) => "HD",
        (1600, 900) => "HD+",
        (1920, 1080) => "Full HD",
        (2560, 1440) => "QHD",
        (3840, 2160) => "4K",
        _ => "",
    };
    if tag.is_empty() {
        format!("{width}x{height}")
    } else {
        format!("{width}x{height} ({tag})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_notations() {
        assert_eq!(parse_resolution("1920x1080"), Some((1920, 1080)));
        assert_eq!(parse_resolution("1280X720"), Some((1280, 720)));
        assert_eq!(parse_resolution(" 1600 900 "), Some((1600, 900)));
        assert_eq!(parse_resolution("1920×1080"), Some((1920, 1080)));
    }

    #[test]
    fn parses_aliases() {
        assert_eq!(parse_resolution("720p"), Some((1280, 720)));
        assert_eq!(parse_resolution("1080p"), Some((1920, 1080)));
        assert_eq!(parse_resolution("4k"), Some((3840, 2160)));
    }

    #[test]
    fn resolves_native_alias_against_the_monitor() {
        assert_eq!(
            parse_resolution_with("nativa", (2560, 1440)),
            Some((2560, 1440))
        );
        assert_eq!(parse_resolution_with("native", (1920, 1080)), Some((1920, 1080)));
        assert_eq!(parse_resolution_with("1280x720", (1920, 1080)), Some((1280, 720)));
    }

    #[test]
    fn rejects_invalid_input() {
        assert_eq!(parse_resolution(""), None);
        assert_eq!(parse_resolution("hola"), None);
        assert_eq!(parse_resolution("100x100"), None, "más chica que el mínimo");
        assert_eq!(parse_resolution("1920"), None);
        assert_eq!(parse_resolution("1920x"), None);
    }

    #[test]
    fn options_merge_monitor_typical_and_native_without_duplicates() {
        let native = (1920, 1080);
        let monitor = vec![(1920, 1080), (1280, 720), (800, 600), (1366, 768)];
        let options = resolution_options(&monitor, native);
        assert!(options.contains(&native));
        assert!(options.contains(&(800, 600)), "se respetan modos del monitor");
        let mut unique = options.clone();
        unique.dedup();
        assert_eq!(unique, options, "sin repetidos");
        // Orden descendente por cantidad de píxeles.
        let mut sorted = options.clone();
        sorted.sort_by(|a, b| (b.0 * b.1, b.0).cmp(&(a.0 * a.1, a.0)));
        assert_eq!(options, sorted);
        // Las típicas faltantes del monitor también aparecen.
        for typical in TYPICAL_RESOLUTIONS {
            assert!(options.contains(&typical), "falta {typical:?}");
        }
    }

    #[test]
    fn options_put_the_native_mode_first_when_it_is_the_biggest() {
        let native = (3840, 2160);
        let options = resolution_options(&[(1920, 1080)], native);
        assert_eq!(options[0], native);
    }

    #[test]
    fn labels_mark_native_and_known_modes() {
        let native = (1920, 1080);
        assert_eq!(resolution_label(native, native), "1920x1080 (nativa)");
        assert_eq!(resolution_label((1280, 720), native), "1280x720 (HD)");
        assert_eq!(resolution_label((1600, 900), native), "1600x900 (HD+)");
        assert_eq!(resolution_label((1366, 768), native), "1366x768");
    }

    #[test]
    fn validity_bounds() {
        assert!(is_valid_resolution(1280, 720));
        assert!(!is_valid_resolution(320, 200));
        assert!(!is_valid_resolution(8000, 1080));
    }
}
