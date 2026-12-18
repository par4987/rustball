//! Asistencia del jugador humano: cuánto ayuda el motor a elegir el destino
//! de cada acción y cómo se procesan los sticks analógicos.
//!
//! Cada tipo de acción (pase, pase filtrado, tiro y cambio de jugador) tiene su
//! nivel:
//!
//! - [`AssistLevel::Manual`]: sin asistencia; manda sólo la dirección del stick.
//! - [`AssistLevel::Semi`]: la dirección sesga fuertemente la elección, pero el
//!   motor todavía puede elegir libremente (el comportamiento clásico).
//! - [`AssistLevel::Automatico`]: el motor elige la mejor opción disponible e
//!   ignora la dirección del stick.
//!
//! El mismo tipo viaja a la app para persistirse en `saves/display.json` y para
//! calibrar los sticks ([`AssistConfig::apply_stick`]): zona muerta radial y
//! sensibilidad. Los valores por defecto (`Semi`, sin zona muerta extra y
//! sensibilidad 1) reproducen exactamente el comportamiento anterior.

use rb_core::math::Vec2;

/// Nivel de asistencia de una acción.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AssistLevel {
    /// Sin asistencia: sólo manda la dirección del stick.
    Manual,
    /// La dirección sesga fuertemente al receptor pero permite libre.
    #[default]
    Semi,
    /// El mejor disponible, sin mirar el stick.
    Automatico,
}

impl AssistLevel {
    /// Todos los niveles, en el orden de la rotación del menú.
    pub const ALL: [AssistLevel; 3] = [
        AssistLevel::Manual,
        AssistLevel::Semi,
        AssistLevel::Automatico,
    ];

    /// Etiqueta corta para el menú y el HUD.
    pub fn label(self) -> &'static str {
        match self {
            AssistLevel::Manual => "Manual",
            AssistLevel::Semi => "Semi",
            AssistLevel::Automatico => "Automático",
        }
    }

    /// Clave estable para persistir en JSON.
    pub fn key(self) -> &'static str {
        match self {
            AssistLevel::Manual => "manual",
            AssistLevel::Semi => "semi",
            AssistLevel::Automatico => "automatico",
        }
    }

    /// Lee una clave de [`AssistLevel::key`]; `None` si no es válida.
    pub fn from_key(key: &str) -> Option<AssistLevel> {
        match key {
            "manual" => Some(AssistLevel::Manual),
            "semi" => Some(AssistLevel::Semi),
            "automatico" => Some(AssistLevel::Automatico),
            _ => None,
        }
    }

    /// Nivel siguiente en la rotación (Manual → Semi → Automático → Manual).
    pub fn next(self) -> AssistLevel {
        match self {
            AssistLevel::Manual => AssistLevel::Semi,
            AssistLevel::Semi => AssistLevel::Automatico,
            AssistLevel::Automatico => AssistLevel::Manual,
        }
    }
}

/// Acción humana con asistencia configurable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistAction {
    /// Pase raso/contextual.
    Pass,
    /// Pase filtrado (al espacio).
    ThroughPass,
    /// Remate.
    Shot,
    /// Cambio de jugador.
    SwitchPlayer,
}

impl AssistAction {
    /// Todas las acciones, en el orden del menú.
    pub const ALL: [AssistAction; 4] = [
        AssistAction::Pass,
        AssistAction::ThroughPass,
        AssistAction::Shot,
        AssistAction::SwitchPlayer,
    ];

    /// Etiqueta para el menú.
    pub fn label(self) -> &'static str {
        match self {
            AssistAction::Pass => "Asistencia de pase",
            AssistAction::ThroughPass => "Asistencia de pase filtrado",
            AssistAction::Shot => "Asistencia de tiro",
            AssistAction::SwitchPlayer => "Asistencia de cambio",
        }
    }

    /// Clave estable para persistir en JSON.
    pub fn key(self) -> &'static str {
        match self {
            AssistAction::Pass => "pass",
            AssistAction::ThroughPass => "through",
            AssistAction::Shot => "shot",
            AssistAction::SwitchPlayer => "switch",
        }
    }
}

/// Zona muerta radial por defecto de los sticks.
///
/// Cero: el mando ya viene con la zona muerta de XInput aplicada por
/// `rb-render`, así que el motor no agrega otra capa salvo que el jugador la
/// configure. Así el valor por defecto no cambia el comportamiento clásico.
pub const DEFAULT_STICK_DEADZONE: f32 = 0.0;

/// Sensibilidad por defecto de los sticks: identidad.
pub const DEFAULT_STICK_SENSITIVITY: f32 = 1.0;

/// Asistencia por tipo de acción + calibración de los sticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssistConfig {
    /// Nivel del pase raso/contextual.
    pub pass: AssistLevel,
    /// Nivel del pase filtrado.
    pub through_pass: AssistLevel,
    /// Nivel del remate.
    pub shot: AssistLevel,
    /// Nivel del cambio de jugador.
    pub switch_player: AssistLevel,
    /// Zona muerta radial de los sticks (0..1).
    pub stick_deadzone: f32,
    /// Ganancia del stick después de la zona muerta.
    pub stick_sensitivity: f32,
}

impl Default for AssistConfig {
    fn default() -> Self {
        Self {
            pass: AssistLevel::Semi,
            through_pass: AssistLevel::Semi,
            shot: AssistLevel::Semi,
            switch_player: AssistLevel::Semi,
            stick_deadzone: DEFAULT_STICK_DEADZONE,
            stick_sensitivity: DEFAULT_STICK_SENSITIVITY,
        }
    }
}

impl AssistConfig {
    /// Configuración sin ninguna asistencia (los cuatro niveles en Manual).
    pub fn manual() -> Self {
        Self {
            pass: AssistLevel::Manual,
            through_pass: AssistLevel::Manual,
            shot: AssistLevel::Manual,
            switch_player: AssistLevel::Manual,
            ..Self::default()
        }
    }

    /// Configuración con asistencia total (los cuatro niveles automáticos).
    pub fn automatic() -> Self {
        Self {
            pass: AssistLevel::Automatico,
            through_pass: AssistLevel::Automatico,
            shot: AssistLevel::Automatico,
            switch_player: AssistLevel::Automatico,
            ..Self::default()
        }
    }

    /// Nivel configurado para una acción.
    pub fn level(self, action: AssistAction) -> AssistLevel {
        match action {
            AssistAction::Pass => self.pass,
            AssistAction::ThroughPass => self.through_pass,
            AssistAction::Shot => self.shot,
            AssistAction::SwitchPlayer => self.switch_player,
        }
    }

    /// Fija el nivel de una acción.
    pub fn set_level(&mut self, action: AssistAction, level: AssistLevel) {
        match action {
            AssistAction::Pass => self.pass = level,
            AssistAction::ThroughPass => self.through_pass = level,
            AssistAction::Shot => self.shot = level,
            AssistAction::SwitchPlayer => self.switch_player = level,
        }
    }

    /// Rota el nivel de una acción al siguiente.
    pub fn cycle_level(&mut self, action: AssistAction) {
        self.set_level(action, self.level(action).next());
    }

    /// Aplica zona muerta radial y sensibilidad a un stick en -1..=1.
    ///
    /// La zona muerta recorta el temblor del centro y reescala el resto a
    /// 0..1 (así el stick sigue llegando al máximo); la sensibilidad es una
    /// ganancia sobre esa magnitud, saturada en 1. Un valor no finito o dentro
    /// de la zona muerta devuelve cero.
    pub fn apply_stick(self, x: f32, y: f32) -> Vec2 {
        let magnitude = (x * x + y * y).sqrt();
        if !magnitude.is_finite() || magnitude <= f32::EPSILON {
            return Vec2::ZERO;
        }
        let deadzone = if self.stick_deadzone.is_finite() {
            self.stick_deadzone.clamp(0.0, 0.99)
        } else {
            DEFAULT_STICK_DEADZONE
        };
        if magnitude <= deadzone {
            return Vec2::ZERO;
        }
        let sensitivity = if self.stick_sensitivity.is_finite() {
            self.stick_sensitivity.clamp(0.0, 4.0)
        } else {
            DEFAULT_STICK_SENSITIVITY
        };
        let scaled = ((magnitude - deadzone) / (1.0 - deadzone)).min(1.0);
        let strength = (scaled * sensitivity).clamp(0.0, 1.0);
        Vec2::new(x / magnitude, y / magnitude) * strength
    }

    /// [`AssistConfig::apply_stick`] sobre una tupla `(x, y)`.
    pub fn apply_stick_axes(self, stick: (f32, f32)) -> (f32, f32) {
        let mapped = self.apply_stick(stick.0, stick.1);
        (mapped.x, mapped.y)
    }
}

/// Tipo de pase del que se muestra la vista previa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassPreviewKind {
    /// Pase raso/contextual.
    Ground,
    /// Pase filtrado.
    Through,
}

impl PassPreviewKind {
    /// Etiqueta corta.
    pub fn label(self) -> &'static str {
        match self {
            PassPreviewKind::Ground => "pase",
            PassPreviewKind::Through => "filtrado",
        }
    }
}

/// Receptor que el motor elegiría para el pase del jugador controlado.
///
/// Es lo que la app dibuja como anillo/marcador sobre el compañero: el
/// `number` es el dorsal, para rotularlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PassPreview {
    /// Equipo del receptor (siempre el del jugador controlado).
    pub team: usize,
    /// Índice interno del receptor en el equipo.
    pub player: usize,
    /// Dorsal del receptor.
    pub number: u8,
    /// Tipo de pase de la vista previa.
    pub kind: PassPreviewKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_semi_and_neutral_on_the_sticks() {
        let config = AssistConfig::default();
        for action in AssistAction::ALL {
            assert_eq!(config.level(action), AssistLevel::Semi);
        }
        assert_eq!(config.stick_deadzone, 0.0);
        assert_eq!(config.stick_sensitivity, 1.0);
        // Sin zona muerta ni ganancia, el stick pasa tal cual.
        assert_eq!(config.apply_stick(0.5, 0.0), Vec2::new(0.5, 0.0));
        assert_eq!(config.apply_stick(0.0, -1.0), Vec2::new(0.0, -1.0));
    }

    #[test]
    fn deadzone_filters_tremor_and_rescales_the_rest() {
        let config = AssistConfig {
            stick_deadzone: 0.25,
            ..AssistConfig::default()
        };
        // Temblor del centro: se descarta.
        assert_eq!(config.apply_stick(0.1, -0.1), Vec2::ZERO);
        assert_eq!(config.apply_stick(0.25, 0.0), Vec2::ZERO);
        // Afuera de la zona, la magnitud se reescala a 0..1.
        let (x, y) = config.apply_stick_axes((0.5, 0.0));
        assert!((x - 1.0 / 3.0).abs() < 1e-5, "x = {x}");
        assert_eq!(y, 0.0);
        assert_eq!(config.apply_stick(1.0, 0.0), Vec2::new(1.0, 0.0));
    }

    #[test]
    fn sensitivity_scales_but_saturates() {
        let soft = AssistConfig {
            stick_sensitivity: 0.5,
            ..AssistConfig::default()
        };
        assert!((soft.apply_stick(0.6, 0.0).x - 0.3).abs() < 1e-5);
        let hard = AssistConfig {
            stick_sensitivity: 2.0,
            ..AssistConfig::default()
        };
        // Con ganancia 2 el stick llega al máximo antes y no se pasa.
        assert_eq!(hard.apply_stick(0.5, 0.0), Vec2::new(1.0, 0.0));
    }

    #[test]
    fn direction_is_preserved_and_bad_values_are_safe() {
        let config = AssistConfig {
            stick_deadzone: 0.2,
            stick_sensitivity: 1.5,
            ..AssistConfig::default()
        };
        let mapped = config.apply_stick(0.6, 0.8);
        let expected = Vec2::new(0.6, 0.8).normalized_or(Vec2::X);
        assert!((mapped.normalized_or(Vec2::Y) - expected).length() < 1e-5);
        assert_eq!(config.apply_stick(f32::NAN, 0.0), Vec2::ZERO);
        assert_eq!(config.apply_stick(0.0, f32::INFINITY), Vec2::ZERO);
    }

    #[test]
    fn levels_cycle_and_persist_by_key() {
        let mut config = AssistConfig::default();
        assert_eq!(config.pass, AssistLevel::Semi);
        config.cycle_level(AssistAction::Pass);
        assert_eq!(config.pass, AssistLevel::Automatico);
        config.cycle_level(AssistAction::Pass);
        assert_eq!(config.pass, AssistLevel::Manual);
        for level in AssistLevel::ALL {
            assert_eq!(AssistLevel::from_key(level.key()), Some(level));
            assert_eq!(level.next().next().next(), level);
        }
        assert_eq!(AssistLevel::from_key("otro"), None);
    }

    #[test]
    fn manual_and_automatic_presets_only_change_the_levels() {
        let manual = AssistConfig::manual();
        let automatic = AssistConfig::automatic();
        for action in AssistAction::ALL {
            assert_eq!(manual.level(action), AssistLevel::Manual);
            assert_eq!(automatic.level(action), AssistLevel::Automatico);
        }
        assert_eq!(manual.stick_deadzone, DEFAULT_STICK_DEADZONE);
        assert_eq!(automatic.stick_sensitivity, DEFAULT_STICK_SENSITIVITY);
    }
}
