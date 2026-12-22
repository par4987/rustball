//! Guardado y carga de partidas en disco (`saves/`).
//!
//! El formato es el JSON legible de [`World`]: un archivo por partida. La UI
//! lista los slots disponibles y el editor puede crear, cargar o borrar.
//!
//! En `saves/` conviven las partidas con archivos de estado de la app: perfil
//! local, pantalla, controles, audio, draft, escalera, torneo local, planes de
//! partido, jugadas, autoguardado y competiciones en curso. Esos nombres están
//! reservados: [`list_world_saves`] los ignora y [`save_world`], [`load_world`]
//! y [`delete_save`] los rechazan sin tocar el archivo. Además, una partida del
//! mundo se reconoce por su contenido: el JSON empieza por el objeto con la
//! clave `"meta"`.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rb_data::World;

/// Directorio por defecto de partidas, relativo al ejecutable.
pub const DEFAULT_SAVE_DIR: &str = "saves";

/// Nombres (sin extensión) de archivos de estado de la app que viven en
/// `saves/` y que una partida del mundo nunca puede usar.
///
/// Usar uno de estos nombres al guardar, cargar o borrar una partida devuelve
/// un error y deja el archivo de estado intacto.
pub const RESERVED_SAVE_NAMES: &[&str] = &[
    "profile",   // profile::PROFILE_FILE -> saves/profile.json
    "display",   // rb-app display::DISPLAY_FILE -> saves/display.json
    "controls",  // rb-app controls_config::CONTROLS_FILE -> saves/controls.json
    "audio",     // rb-app audio_settings::AUDIO_FILE -> saves/audio.cfg
    "draft",     // modes::DRAFT_FILE -> saves/draft.json
    "ladder",    // modes::LADDER_FILE -> saves/ladder.json
    "local",     // modes::LOCAL_FILE -> saves/local.json
    "autosave",  // rb-app cli -> saves/autosave.json
    "gameplans", // gameplan::GAMEPLAN_FILE -> saves/gameplans.txt
    "playbooks", // playbook::PLAYBOOK_FILE -> saves/playbooks.txt
];

/// Prefijos reservados de los guardados de competición: el archivo es
/// `competition_<id>.json` (en `saves/seasons/` o directamente en `saves/`).
/// [`sanitize_name`] convierte `_` en `-`, así que también se reserva la forma
/// con guion que resultaría de escribir ese nombre en el diálogo de guardado.
pub const RESERVED_SAVE_PREFIXES: &[&str] = &["competition_", "competition-"];

/// Cuántos bytes se leen del principio de un archivo para reconocer la firma
/// de un [`World`] sin parsear el JSON completo.
const WORLD_SIGNATURE_BYTES: usize = 1024;

/// Un archivo de partida encontrado en disco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveSlot {
    /// Nombre lógico (sin extensión).
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl SaveSlot {
    pub fn display(&self) -> String {
        format!("{} ({} KB)", self.name, (self.size / 1024).max(1))
    }
}

/// Directorio de partidas por defecto.
pub fn saves_dir() -> PathBuf {
    PathBuf::from(DEFAULT_SAVE_DIR)
}

/// Asegura que exista el directorio de partidas.
pub fn ensure_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("no se pudo crear {}: {e}", dir.display()))
}

/// Lista todos los `*.json` del directorio ordenados por nombre.
///
/// Es el listado genérico: no filtra por nombre ni por contenido, así que
/// incluye archivos de estado y JSON arbitrarios. Para las partidas del mundo
/// que se muestran en la UI usá [`list_world_saves`]. Se mantiene para las
/// subcarpetas de carreras (`saves/careers/`) y leyendas (`saves/legends/`),
/// que no tienen estado de la app.
pub fn list_saves(dir: &Path) -> Vec<SaveSlot> {
    let mut slots = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return slots,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("partida")
            .to_string();
        let metadata = entry.metadata().ok();
        slots.push(SaveSlot {
            name,
            path,
            size: metadata.as_ref().map(|m| m.len()).unwrap_or(0),
            modified: metadata.and_then(|m| m.modified().ok()),
        });
    }
    slots.sort_by(|a, b| a.name.cmp(&b.name));
    slots
}

/// Lista sólo las partidas del mundo en `dir`, ordenadas por nombre.
///
/// Descarta los archivos de estado de la app ([`RESERVED_SAVE_NAMES`] y el
/// prefijo de competiciones) y cualquier `*.json` cuyo contenido no tenga la
/// firma de [`World`], incluidos los corruptos. Sólo lee los primeros bytes de
/// cada archivo, así que no parsea los guardados completos.
pub fn list_world_saves(dir: &Path) -> Vec<SaveSlot> {
    list_saves(dir)
        .into_iter()
        .filter(|slot| !is_reserved_save_name(&slot.name) && has_world_signature(&slot.path))
        .collect()
}

/// Firma de un archivo escrito por [`World::save`]: un objeto JSON cuya primera
/// clave es `"meta"` con un `WorldMeta` completo y bien formado, seguido de
/// `"settings"`. Sólo se leen y parsean los primeros bytes del archivo; el
/// resto del guardado (equipos, jugadores, competiciones) ni se toca.
fn has_world_signature(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut head = [0u8; WORLD_SIGNATURE_BYTES];
    let Ok(read) = file.read(&mut head) else {
        return false;
    };
    if read == 0 {
        return false;
    }
    let raw = String::from_utf8_lossy(&head[..read]);
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw.as_ref());
    let Some(rest) = text.trim_start().strip_prefix('{') else {
        return false;
    };
    let Some(rest) = expect_json_key(rest, "meta") else {
        return false;
    };
    let Some(meta_body) = rest.trim_start().strip_prefix('{') else {
        return false;
    };
    let Some(meta_body) = take_object_body(meta_body) else {
        return false;
    };
    let Ok(meta_json) = rb_core::json::parse(&format!("{{\"meta\": {{{meta_body}}}}}")) else {
        return false;
    };
    let Some(fields) = meta_json.get("meta").and_then(rb_core::json::Json::as_obj) else {
        return false;
    };
    let has_field = |key: &str| fields.iter().any(|(name, _)| name == key);
    if !["name", "version", "season", "created"]
        .iter()
        .all(|key| has_field(key))
    {
        return false;
    }
    // Después del objeto `meta` viene la clave `"settings"` del World.
    let after_meta = rest.trim_start()[1 + meta_body.len() + 1..].trim_start();
    let Some(after_meta) = after_meta.strip_prefix(',') else {
        return false;
    };
    expect_json_key(after_meta, "settings").is_some()
}

/// Si `text` empieza (ignorando espacios) por `"<key>"` seguido de `:`,
/// devuelve lo que viene después de los dos puntos.
fn expect_json_key<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let text = text.trim_start().strip_prefix('"')?;
    let text = text.strip_prefix(key)?;
    let text = text.strip_prefix('"')?;
    text.trim_start().strip_prefix(':')
}

/// Dado el texto que sigue a la `{` de apertura de un objeto JSON, devuelve el
/// cuerpo hasta su `}` de cierre (sin incluirla), respetando cadenas y escapes.
/// `None` si el objeto no se cierra dentro de `text`.
fn take_object_body(text: &str) -> Option<&str> {
    let mut depth = 1usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in text.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[..index]);
                }
            }
            _ => {}
        }
    }
    None
}

/// ¿`name` es un nombre reservado por el estado de la app?
///
/// Acepta el nombre ya saneado (como lo deja [`sanitize_name`]) y también el
/// texto libre que escribe el usuario: normaliza igual que [`sanitize_name`],
/// ignora mayúsculas, espacios alrededor y una extensión `.json`.
pub fn is_reserved_save_name(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    let stem = lower.strip_suffix(".json").unwrap_or(&lower);
    let normalized = sanitize_name(stem);
    RESERVED_SAVE_NAMES.contains(&normalized.as_str())
        || normalized == "competition"
        || RESERVED_SAVE_PREFIXES
            .iter()
            .any(|prefix| normalized.starts_with(prefix))
}

/// Corta si `name` (ya saneado) está reservado por el estado de la app.
fn ensure_available_name(name: &str) -> Result<(), String> {
    if is_reserved_save_name(name) {
        Err(format!(
            "el nombre '{name}' está reservado por la configuración del juego"
        ))
    } else {
        Ok(())
    }
}

/// Convierte un nombre libre en un nombre de archivo seguro.
pub fn sanitize_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "partida".into()
    } else {
        out
    }
}

/// Guarda un mundo en `dir/<name>.json`.
///
/// Rechaza los nombres reservados por el estado de la app sin crear ni
/// modificar ningún archivo.
pub fn save_world(world: &World, dir: &Path, name: &str) -> Result<PathBuf, String> {
    let clean = sanitize_name(name);
    ensure_available_name(&clean)?;
    ensure_dir(dir)?;
    let file = format!("{clean}.json");
    let path = dir.join(file);
    world.save(&path)?;
    Ok(path)
}

/// Carga un mundo por nombre lógico.
///
/// Rechaza los nombres reservados por el estado de la app.
pub fn load_world(dir: &Path, name: &str) -> Result<World, String> {
    let clean = sanitize_name(name);
    ensure_available_name(&clean)?;
    let path = dir.join(format!("{clean}.json"));
    World::load(&path)
}

/// Borra una partida por nombre lógico.
///
/// Rechaza los nombres reservados por el estado de la app: nunca borra el
/// perfil local, la configuración ni los guardados de los modos.
pub fn delete_save(dir: &Path, name: &str) -> Result<(), String> {
    let clean = sanitize_name(name);
    ensure_available_name(&clean)?;
    let path = dir.join(format!("{clean}.json"));
    fs::remove_file(&path).map_err(|e| format!("no se pudo borrar {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            rb_core::testing::tmp_root().join(format!("rustball-ui-test-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn sanitize_is_safe() {
        assert_eq!(sanitize_name("Mi Partida 1"), "mi-partida-1");
        assert_eq!(sanitize_name("../../etc/passwd"), "etc-passwd");
        assert_eq!(sanitize_name("  "), "partida");
        assert!(!sanitize_name("a/b\\c").contains('/'));
    }

    #[test]
    fn save_list_load_delete_roundtrip() {
        let dir = temp_dir("saves");
        let world = World::sample();
        let path = save_world(&world, &dir, "Partida de prueba").unwrap();
        assert!(path.exists());

        let slots = list_saves(&dir);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].name, "partida-de-prueba");

        let loaded = load_world(&dir, "Partida de prueba").unwrap();
        assert_eq!(loaded.teams.len(), world.teams.len());
        assert_eq!(loaded.players.len(), world.players.len());

        delete_save(&dir, "Partida de prueba").unwrap();
        assert!(list_saves(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_missing_dir_is_empty() {
        let dir = temp_dir("missing");
        assert!(list_saves(&dir).is_empty());
        assert!(list_world_saves(&dir).is_empty());
    }

    #[test]
    fn load_missing_is_error() {
        let dir = temp_dir("missing-load");
        assert!(load_world(&dir, "nada").is_err());
    }

    #[test]
    fn reserved_names_cover_app_state_files() {
        use crate::{gameplan, modes, playbook, profile};

        for file in [
            profile::PROFILE_FILE,
            modes::DRAFT_FILE,
            modes::LADDER_FILE,
            modes::LOCAL_FILE,
            gameplan::GAMEPLAN_FILE,
            playbook::PLAYBOOK_FILE,
        ] {
            let stem = file.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(file);
            assert!(is_reserved_save_name(stem), "{file} debe estar reservado");
            assert!(
                RESERVED_SAVE_NAMES.contains(&stem),
                "{file} debe figurar en RESERVED_SAVE_NAMES"
            );
        }
        // Archivos de rb-app (display.json, controls.json, audio.cfg) y el
        // autoguardado del editor: rb-ui no puede importar sus constantes.
        for name in ["display", "controls", "audio", "autosave"] {
            assert!(is_reserved_save_name(name), "{name} debe estar reservado");
            assert!(
                RESERVED_SAVE_NAMES.contains(&name),
                "{name} debe figurar en RESERVED_SAVE_NAMES"
            );
        }
    }

    #[test]
    fn reserved_name_detection_normalizes_input() {
        for name in [
            "profile",
            "Profile",
            "  profile  ",
            "profile.json",
            "display",
            "controls",
            "audio",
            "draft",
            "ladder",
            "local",
            "autosave",
            "gameplans",
            "playbooks",
            "competition",
            "competition_1",
            "competition-1",
            "Competition_7",
        ] {
            assert!(is_reserved_save_name(name), "«{name}» debe estar reservado");
        }
        for name in [
            "mi-partida",
            "partida-de-prueba",
            "integracion",
            "carrera-1",
        ] {
            assert!(!is_reserved_save_name(name), "«{name}» no está reservado");
        }
    }

    #[test]
    fn list_world_saves_ignores_app_state_files() {
        let dir = temp_dir("world-list");
        fs::create_dir_all(&dir).unwrap();
        let state_files = [
            (
                "profile.json",
                r#"{"version":1,"stats":{"matches_played":3}}"#,
            ),
            (
                "display.json",
                r#"{"width":1280,"height":720,"fullscreen":false}"#,
            ),
            (
                "controls.json",
                r#"{"bindings":[{"name":"Pase","key":"A"}]}"#,
            ),
            ("draft.json", r#"{"budget":100,"phase":"setup"}"#),
            ("ladder.json", r#"{"division":3,"points":12}"#),
            ("local.json", r#"{"teams":[1,2,3,4]}"#),
            ("competition_1.json", r#"{"competition":1,"season":2026}"#),
            ("audio.cfg", "master=80\nmusic=60\n"),
            ("gameplans.txt", "# planes de partido\n"),
            ("playbooks.txt", "# jugadas\n"),
        ];
        for (file, content) in state_files {
            fs::write(dir.join(file), content).unwrap();
        }
        let world = World::sample();
        save_world(&world, &dir, "Mi partida").unwrap();

        let worlds = list_world_saves(&dir);
        assert_eq!(worlds.len(), 1, "sólo la partida real: {worlds:?}");
        assert_eq!(worlds[0].name, "mi-partida");

        // El listado genérico sigue devolviendo todos los .json (lo usan las
        // subcarpetas de carreras y leyendas, sin estado de la app).
        let all = list_saves(&dir);
        assert_eq!(all.len(), 8, "{all:?}");
        for expected in [
            "profile",
            "display",
            "controls",
            "draft",
            "ladder",
            "local",
            "competition_1",
            "mi-partida",
        ] {
            assert!(
                all.iter().any(|slot| slot.name == expected),
                "{expected} debería estar en list_saves"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_world_saves_ignores_reserved_names_even_with_world_content() {
        let dir = temp_dir("world-reserved");
        fs::create_dir_all(&dir).unwrap();
        let world = World::sample();
        // Aunque el contenido sea un World válido, el nombre reservado manda:
        // nunca se listan como partidas los archivos de estado de la app.
        for file in [
            "profile.json",
            "display.json",
            "competition_1.json",
            "autosave.json",
        ] {
            world.save(dir.join(file)).unwrap();
        }
        assert!(list_world_saves(&dir).is_empty());
        assert_eq!(list_saves(&dir).len(), 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_world_saves_ignores_non_world_and_corrupt_json() {
        let dir = temp_dir("world-signature");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("cualquiera.json"), r#"{"version":1}"#).unwrap();
        fs::write(dir.join("corrupto.json"), "{ esto no es json").unwrap();
        fs::write(dir.join("truncado.json"), r#"{"meta": {"name": "x", "#).unwrap();
        fs::write(dir.join("vacio.json"), "").unwrap();
        fs::write(dir.join("lista.json"), "[1,2,3]").unwrap();
        fs::write(dir.join("meta-no-objeto.json"), r#"{"meta":"Rustball"}"#).unwrap();
        fs::write(
            dir.join("meta-incompleta.json"),
            r#"{"meta":{"name":"x"},"settings":{}}"#,
        )
        .unwrap();
        let world = World::sample();
        save_world(&world, &dir, "Partida real").unwrap();

        let worlds = list_world_saves(&dir);
        assert_eq!(worlds.len(), 1, "sólo el World real: {worlds:?}");
        assert_eq!(worlds[0].name, "partida-real");
        assert_eq!(list_saves(&dir).len(), 8);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn world_signature_accepts_compact_and_bom_json() {
        let dir = temp_dir("world-format");
        fs::create_dir_all(&dir).unwrap();
        let world = World::sample();
        fs::write(
            dir.join("compacta.json"),
            world.to_json().to_string_compact(),
        )
        .unwrap();
        fs::write(
            dir.join("con-bom.json"),
            format!("\u{feff}{}", world.to_json().to_string_pretty()),
        )
        .unwrap();

        let names: Vec<String> = list_world_saves(&dir)
            .into_iter()
            .map(|slot| slot.name)
            .collect();
        assert_eq!(names, vec!["compacta".to_string(), "con-bom".to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_world_rejects_reserved_names_and_keeps_files() {
        let dir = temp_dir("reserved-save");
        fs::create_dir_all(&dir).unwrap();
        let profile = r#"{"version":1,"stats":{"matches_played":7}}"#;
        fs::write(dir.join("profile.json"), profile).unwrap();
        let world = World::sample();

        for name in [
            "profile",
            "Profile",
            "display",
            "controls",
            "draft",
            "ladder",
            "local",
            "audio",
            "autosave",
            "gameplans",
            "playbooks",
            "competition_1",
            "competition 1",
            "../../profile",
        ] {
            let result = save_world(&world, &dir, name);
            assert!(result.is_err(), "«{name}» debe rechazarse");
            let error = result.unwrap_err();
            assert!(error.contains("reservado"), "{error}");
            assert!(error.contains("configuración del juego"), "{error}");
        }

        let error = save_world(&world, &dir, "profile").unwrap_err();
        assert_eq!(
            error,
            "el nombre 'profile' está reservado por la configuración del juego"
        );
        assert_eq!(
            fs::read_to_string(dir.join("profile.json")).unwrap(),
            profile
        );
        assert_eq!(list_saves(&dir).len(), 1, "no se creó ningún archivo nuevo");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_and_delete_reject_reserved_names_and_keep_files() {
        let dir = temp_dir("reserved-load-delete");
        fs::create_dir_all(&dir).unwrap();
        let profile = r#"{"version":1}"#;
        fs::write(dir.join("profile.json"), profile).unwrap();

        let error = load_world(&dir, "profile").unwrap_err();
        assert_eq!(
            error,
            "el nombre 'profile' está reservado por la configuración del juego"
        );
        assert!(dir.join("profile.json").exists());
        assert_eq!(
            fs::read_to_string(dir.join("profile.json")).unwrap(),
            profile
        );

        let error = delete_save(&dir, "profile").unwrap_err();
        assert_eq!(
            error,
            "el nombre 'profile' está reservado por la configuración del juego"
        );
        assert!(dir.join("profile.json").exists());
        assert_eq!(
            fs::read_to_string(dir.join("profile.json")).unwrap(),
            profile
        );
        assert!(load_world(&dir, "nada").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn world_roundtrip_through_world_listing() {
        let dir = temp_dir("world-roundtrip");
        let world = World::sample();
        let path = save_world(&world, &dir, "Mi Partida 1").unwrap();
        assert!(path.exists());

        let slots = list_world_saves(&dir);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].name, "mi-partida-1");

        let loaded = load_world(&dir, "Mi Partida 1").unwrap();
        assert_eq!(loaded.teams.len(), world.teams.len());
        assert_eq!(loaded.players.len(), world.players.len());

        delete_save(&dir, "Mi Partida 1").unwrap();
        assert!(list_world_saves(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
