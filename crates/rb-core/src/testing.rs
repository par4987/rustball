//! Utilidades para tests y ejemplos.
//!
//! No es parte del juego en sí: centraliza dónde escriben los tests para que la
//! suite no dependa de que el `%TEMP%` del sistema sea escribible (en algunos
//! entornos Windows da "Acceso denegado").

use std::path::PathBuf;

/// Raíz de los archivos temporales de tests y ejemplos.
///
/// - Si Cargo la provee (`CARGO_TARGET_TMPDIR`, en tests de integración y
///   ejemplos), se usa esa.
/// - Si no (tests unitarios), `target/tmp` dentro del workspace, calculado
///   desde la ubicación de `rb-core` en tiempo de compilación.
///
/// Crea el directorio si no existe.
pub fn tmp_root() -> PathBuf {
    let base = std::env::var_os("CARGO_TARGET_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp"));
    let _ = std::fs::create_dir_all(&base);
    base
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmp_root_is_created_and_writable() {
        let dir = tmp_root();
        assert!(dir.is_dir(), "{} debería existir", dir.display());
        let probe = dir.join("rb-core-probe.tmp");
        std::fs::write(&probe, b"ok").expect("se puede escribir en tmp_root");
        assert_eq!(std::fs::read(&probe).unwrap(), b"ok");
        let _ = std::fs::remove_file(&probe);
        // La raíz es la que presta Cargo o `target/tmp` del workspace, no el
        // directorio temporal del sistema.
        let system_tmp = std::env::temp_dir();
        assert_ne!(dir, system_tmp);
    }
}
