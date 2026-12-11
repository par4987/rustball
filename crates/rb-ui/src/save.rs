//! Guardado y carga de partidas en disco (`saves/`).
//!
//! El formato es el JSON legible de [`World`]: un archivo por partida. La UI
//! lista los slots disponibles y el editor puede crear, cargar o borrar.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rb_data::World;

/// Directorio por defecto de partidas, relativo al ejecutable.
pub const DEFAULT_SAVE_DIR: &str = "saves";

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

/// Lista las partidas (`*.json`) ordenadas por nombre.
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
pub fn save_world(world: &World, dir: &Path, name: &str) -> Result<PathBuf, String> {
    ensure_dir(dir)?;
    let file = format!("{}.json", sanitize_name(name));
    let path = dir.join(file);
    world.save(&path)?;
    Ok(path)
}

/// Carga un mundo por nombre lógico.
pub fn load_world(dir: &Path, name: &str) -> Result<World, String> {
    let path = dir.join(format!("{}.json", sanitize_name(name)));
    World::load(&path)
}

/// Borra una partida por nombre lógico.
pub fn delete_save(dir: &Path, name: &str) -> Result<(), String> {
    let path = dir.join(format!("{}.json", sanitize_name(name)));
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
            std::env::temp_dir().join(format!("rustball-ui-test-{tag}-{}-{n}", std::process::id()));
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
    }

    #[test]
    fn load_missing_is_error() {
        let dir = temp_dir("missing-load");
        assert!(load_world(&dir, "nada").is_err());
    }
}
