//! Botones del gamepad configurables, guardados en `saves/controls.json`.
//!
//! El mapa por defecto vive en [`PadLayout`] (uno por perfil, en
//! `crate::controls`); acá se guardan sólo los overrides que elige el usuario
//! desde la pantalla de controles. Sin archivo (o con el archivo roto) valen los
//! defaults de siempre, así que el juego arranca igual que antes.
//!
//! El layout activo se consulta desde [`ControlProfile::pad_layout`]
//! (`crate::controls`) a través de un estático por hilo, igual que las
//! preferencias de equipaciones: cargar el archivo al arrancar y actualizarlo al
//! remapear alcanza para que lo vean el partido, la previa y la pausa.
//!
//! [`ControlProfile::pad_layout`]: crate::controls::ControlProfile::pad_layout

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rb_core::json::{self, Json};

use crate::controls::{ControlProfile, PadButton, PadLayout};

/// Nombre del archivo de configuración de botones dentro de `saves/`.
pub const CONTROLS_FILE: &str = "controls.json";

/// Ruta del archivo de configuración de botones en `dir`.
pub fn controls_path(dir: &Path) -> PathBuf {
    dir.join(CONTROLS_FILE)
}

/// Acción del gamepad que el usuario puede remapear.
///
/// Es el vocabulario de la pantalla de configuración; cada perfil decide a qué
/// botón apunta por defecto ([`PadLayout::PES`], [`PadLayout::CLASSIC`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PadAction {
    Pass,
    Shoot,
    Through,
    Tackle,
    Switch,
    Sprint,
    LeftModifier,
    RightModifier,
}

impl PadAction {
    /// Todas las acciones remapeables, en el orden en que se muestran.
    pub const ALL: [PadAction; 8] = [
        PadAction::Pass,
        PadAction::Shoot,
        PadAction::Through,
        PadAction::Tackle,
        PadAction::Switch,
        PadAction::Sprint,
        PadAction::LeftModifier,
        PadAction::RightModifier,
    ];

    /// Nombre legible para el menú.
    pub fn label(self) -> &'static str {
        match self {
            PadAction::Pass => "Pase",
            PadAction::Shoot => "Tiro",
            PadAction::Through => "Pase al hueco",
            PadAction::Tackle => "Barrida / segundo",
            PadAction::Switch => "Cambio de jugador",
            PadAction::Sprint => "Sprint",
            PadAction::LeftModifier => "Modificador izquierdo (LT)",
            PadAction::RightModifier => "Modificador derecho (RT)",
        }
    }

    /// Clave estable en el JSON (no cambia con las etiquetas).
    pub fn key(self) -> &'static str {
        match self {
            PadAction::Pass => "pass",
            PadAction::Shoot => "shoot",
            PadAction::Through => "through",
            PadAction::Tackle => "tackle",
            PadAction::Switch => "switch",
            PadAction::Sprint => "sprint",
            PadAction::LeftModifier => "left-modifier",
            PadAction::RightModifier => "right-modifier",
        }
    }

    /// Acción a partir de su clave estable.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.key() == key)
    }
}

/// Overrides de botones elegidos por el usuario.
///
/// Sólo guarda las acciones que se cambiaron: el resto sigue el default del
/// perfil. El JSON es `{"pad": {"shoot": "A"}}`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ControlsConfig {
    pad: BTreeMap<PadAction, PadButton>,
}

// Varios métodos sólo los usan los tests del módulo: la configuración activa
// se consulta a través del layout.
#[allow(dead_code)]
impl ControlsConfig {
    pub fn new() -> Self {
        Self::default()
    }

    /// Override guardado de una acción, si lo hay.
    pub fn override_of(&self, action: PadAction) -> Option<PadButton> {
        self.pad.get(&action).copied()
    }

    /// Botón efectivo de una acción en un perfil: el override o su default.
    pub fn button(&self, profile: ControlProfile, action: PadAction) -> PadButton {
        self.override_of(action)
            .unwrap_or_else(|| PadLayout::for_profile(profile).button(action))
    }

    /// Layout completo de un perfil con los overrides aplicados.
    pub fn layout(&self, profile: ControlProfile) -> PadLayout {
        let mut layout = PadLayout::for_profile(profile);
        for (action, button) in &self.pad {
            layout.set(*action, *button);
        }
        layout
    }

    /// Asigna un botón a una acción (queda como override).
    pub fn assign(&mut self, action: PadAction, button: PadButton) {
        self.pad.insert(action, button);
    }

    /// Vuelve una acción a su default.
    pub fn clear(&mut self, action: PadAction) {
        self.pad.remove(&action);
    }

    /// Vuelve todo al mapa por defecto.
    pub fn reset(&mut self) {
        self.pad.clear();
    }

    /// ¿Hay algún botón remapeado?
    pub fn is_customized(&self) -> bool {
        !self.pad.is_empty()
    }

    /// Serializa la configuración. Sólo viajan los overrides.
    pub fn to_json(&self) -> Json {
        let pad = self
            .pad
            .iter()
            .map(|(action, button)| (action.key().into(), Json::Str(button.key().into())))
            .collect();
        Json::Obj(vec![("pad".into(), Json::Obj(pad))])
    }

    /// Lee la configuración. Una acción desconocida o un botón inválido se
    /// descarta: nunca rompe el arranque.
    pub fn from_json(json: &Json) -> Self {
        let mut config = ControlsConfig::new();
        let Some(Json::Obj(entries)) = json.get("pad") else {
            return config;
        };
        for (key, value) in entries {
            let (Some(action), Some(button)) = (
                PadAction::from_key(key),
                value.as_str().and_then(PadButton::from_key),
            ) else {
                continue;
            };
            config.assign(action, button);
        }
        config
    }

    /// Lee el archivo guardado; si falta o está roto, defaults.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| json::parse(&text).ok())
            .map(|json| Self::from_json(&json))
            .unwrap_or_default()
    }

    /// Persiste la configuración (crea el directorio si hace falta).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, self.to_json().to_string_pretty())
    }
}

thread_local! {
    /// Configuración activa del hilo: la consulta el mapeo de botones.
    static ACTIVE: RefCell<ControlsConfig> = RefCell::new(ControlsConfig::new());
}

/// Fila del overlay que restablece el mapa por defecto.
pub const RESET_ROW: usize = PadAction::ALL.len();
/// Fila del overlay que cierra la pantalla.
pub const BACK_ROW: usize = PadAction::ALL.len() + 1;
/// Filas totales del overlay (acciones + restablecer + volver).
pub const ROWS: usize = PadAction::ALL.len() + 2;

/// Estado de la pantalla de remapeo que dibuja la ventana.
#[derive(Debug, Clone, Default)]
pub struct PadMappingOverlay {
    pub cursor: usize,
    /// Acción esperando que se presione un botón.
    pub capture: Option<PadAction>,
    /// Último resultado mostrado ("Tiro: A").
    pub message: Option<String>,
}

impl PadMappingOverlay {
    pub fn new() -> Self {
        Self::default()
    }

    /// ¿Está esperando un botón?
    pub fn is_capturing(&self) -> bool {
        self.capture.is_some()
    }

    /// Mueve el cursor. Mientras captura no navega.
    pub fn move_cursor(&mut self, delta: isize) {
        if self.is_capturing() {
            return;
        }
        self.cursor = (self.cursor as isize + delta).rem_euclid(ROWS as isize) as usize;
    }

    /// Enter sobre la fila actual. Devuelve `true` si hay que cerrar.
    pub fn activate(&mut self, config: &mut ControlsConfig, dir: &Path) -> bool {
        if self.is_capturing() {
            return false;
        }
        match self.cursor {
            RESET_ROW => {
                config.reset();
                self.persist(config, dir);
                self.message = Some("Mapa por defecto restaurado.".into());
                false
            }
            BACK_ROW => true,
            row => {
                self.capture = Some(PadAction::ALL[row]);
                self.message = None;
                false
            }
        }
    }

    /// Asigna el botón presionado a la acción en captura.
    pub fn assign(&mut self, button: PadButton, config: &mut ControlsConfig, dir: &Path) {
        let Some(action) = self.capture.take() else {
            return;
        };
        config.assign(action, button);
        self.persist(config, dir);
        self.message = Some(format!("{}: {}", action.label(), button.label()));
    }

    /// Esc: cancela la captura o pide cerrar. Devuelve `true` si hay que cerrar.
    pub fn cancel(&mut self) -> bool {
        self.capture.take().is_none()
    }

    fn persist(&self, config: &ControlsConfig, dir: &Path) {
        let _ = config.save(&controls_path(dir));
    }
}

/// Copia de la configuración activa.
pub fn active() -> ControlsConfig {
    ACTIVE.with(|config| config.borrow().clone())
}

/// Reemplaza la configuración activa (al arrancar o al remapear).
pub fn set_active(config: ControlsConfig) {
    ACTIVE.with(|active| *active.borrow_mut() = config);
}

/// Layout activo de un perfil.
pub fn active_layout(profile: ControlProfile) -> PadLayout {
    active().layout(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_profile_layouts() {
        let config = ControlsConfig::new();
        assert!(!config.is_customized());
        for profile in [ControlProfile::Pes, ControlProfile::Classic] {
            assert_eq!(config.layout(profile), PadLayout::for_profile(profile));
            for action in PadAction::ALL {
                assert_eq!(
                    config.button(profile, action),
                    PadLayout::for_profile(profile).button(action)
                );
            }
        }
    }

    #[test]
    fn an_override_replaces_only_that_action() {
        let mut config = ControlsConfig::new();
        config.assign(PadAction::Shoot, PadButton::A);
        assert!(config.is_customized());
        assert_eq!(
            config.button(ControlProfile::Pes, PadAction::Shoot),
            PadButton::A
        );
        assert_eq!(
            config.button(ControlProfile::Pes, PadAction::Pass),
            PadLayout::PES.pass
        );
        // El perfil clásico recibe el mismo override.
        assert_eq!(
            config.button(ControlProfile::Classic, PadAction::Shoot),
            PadButton::A
        );
        config.clear(PadAction::Shoot);
        assert!(!config.is_customized());
        assert_eq!(
            config.button(ControlProfile::Pes, PadAction::Shoot),
            PadLayout::PES.shoot
        );
    }

    #[test]
    fn json_round_trips_and_ignores_unknown_entries() {
        let mut config = ControlsConfig::new();
        config.assign(PadAction::Shoot, PadButton::A);
        config.assign(PadAction::Sprint, PadButton::LeftShoulder);
        assert_eq!(ControlsConfig::from_json(&config.to_json()), config);

        let partial = Json::Obj(vec![(
            "pad".into(),
            Json::Obj(vec![
                ("shoot".into(), Json::Str("A".into())),
                ("no-existe".into(), Json::Str("B".into())),
                ("through".into(), Json::Str("no-es-boton".into())),
            ]),
        )]);
        let parsed = ControlsConfig::from_json(&partial);
        assert_eq!(parsed.override_of(PadAction::Shoot), Some(PadButton::A));
        assert_eq!(parsed.override_of(PadAction::Through), None);
        assert_eq!(parsed.override_of(PadAction::Pass), None);
    }

    #[test]
    fn missing_or_broken_file_falls_back_to_defaults() {
        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball_controls_config_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = controls_path(&dir);
        assert_eq!(ControlsConfig::load(&path), ControlsConfig::new());

        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "no es json").unwrap();
        assert_eq!(ControlsConfig::load(&path), ControlsConfig::new());

        let mut config = ControlsConfig::new();
        config.assign(PadAction::Tackle, PadButton::Y);
        config.save(&path).unwrap();
        assert_eq!(ControlsConfig::load(&path), config);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_active_layout_feeds_the_profile() {
        let mut config = ControlsConfig::new();
        config.assign(PadAction::Shoot, PadButton::B);
        set_active(config);
        assert_eq!(ControlProfile::Pes.pad_layout().shoot, PadButton::B);
        // Se restaura para no afectar a otros tests del mismo hilo.
        set_active(ControlsConfig::new());
        assert_eq!(
            ControlProfile::Pes.pad_layout().shoot,
            PadLayout::PES.shoot
        );
    }

    #[test]
    fn the_overlay_assigns_resets_and_cancels() {
        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball_controls_overlay_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut config = ControlsConfig::new();
        let mut overlay = PadMappingOverlay::new();
        // Fila de Tiro -> captura -> asignación del botón A.
        overlay.cursor = PadAction::ALL
            .into_iter()
            .position(|action| action == PadAction::Shoot)
            .unwrap();
        assert!(!overlay.activate(&mut config, &dir));
        assert_eq!(overlay.capture, Some(PadAction::Shoot));
        // Mientras captura, el cursor no se mueve.
        overlay.move_cursor(1);
        assert_eq!(
            overlay.cursor,
            PadAction::ALL
                .into_iter()
                .position(|action| action == PadAction::Shoot)
                .unwrap()
        );
        overlay.assign(PadButton::A, &mut config, &dir);
        assert_eq!(config.override_of(PadAction::Shoot), Some(PadButton::A));
        assert!(overlay.message.as_deref().unwrap().contains("Tiro"));
        // Se guardó en disco y se relee igual.
        assert_eq!(ControlsConfig::load(&controls_path(&dir)), config);
        // Restablecer vuelve a los defaults.
        overlay.cursor = RESET_ROW;
        assert!(!overlay.activate(&mut config, &dir));
        assert_eq!(config, ControlsConfig::new());
        // Esc en modo normal pide cerrar; en captura sólo cancela.
        overlay.cursor = 0;
        overlay.activate(&mut config, &dir);
        assert!(!overlay.cancel());
        assert!(overlay.cancel());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
