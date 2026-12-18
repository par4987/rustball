//! Asistencia del jugador humano, persistida junto a [`DisplayConfig`] en
//! `saves/display.json`.
//!
//! El motor ([`rb_sim::AssistConfig`]) define los niveles y el procesamiento de
//! los sticks; acá se guarda la elección del jugador en la misma sección que la
//! app ya usa para pantalla, relato, equipaciones y entrenador, y se expone el
//! menú de pantalla (F10) para cambiarla sin salir del partido.

use rb_core::json::Json;
use rb_core::math::Vec2;
use rb_sim::{AssistAction, AssistConfig, AssistLevel};

/// Asistencia por tipo de acción + calibración de los sticks.
///
/// Es la forma persistible de [`rb_sim::AssistConfig`]: mismos campos y mismos
/// valores por defecto (`Semi`, sin zona muerta extra y sensibilidad 1), con
/// lectura/escritura a JSON.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssistSettings {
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

impl Default for AssistSettings {
    fn default() -> Self {
        Self::from_config(AssistConfig::default())
    }
}

impl AssistSettings {
    /// Copia una configuración del motor.
    pub fn from_config(config: AssistConfig) -> Self {
        Self {
            pass: config.pass,
            through_pass: config.through_pass,
            shot: config.shot,
            switch_player: config.switch_player,
            stick_deadzone: config.stick_deadzone,
            stick_sensitivity: config.stick_sensitivity,
        }
    }

    /// Configuración del motor que corresponde a estos ajustes.
    pub fn to_config(self) -> AssistConfig {
        AssistConfig {
            pass: self.pass,
            through_pass: self.through_pass,
            shot: self.shot,
            switch_player: self.switch_player,
            stick_deadzone: self.stick_deadzone,
            stick_sensitivity: self.stick_sensitivity,
        }
    }

    /// Nivel configurado para una acción.
    pub fn level(self, action: AssistAction) -> AssistLevel {
        self.to_config().level(action)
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

    /// Aplica zona muerta y sensibilidad a un stick (ver
    /// [`AssistConfig::apply_stick`]).
    pub fn apply_stick(self, x: f32, y: f32) -> Vec2 {
        self.to_config().apply_stick(x, y)
    }

    /// [`AssistSettings::apply_stick`] sobre una tupla.
    pub fn apply_stick_axes(self, stick: (f32, f32)) -> (f32, f32) {
        self.to_config().apply_stick_axes(stick)
    }

    /// Serializa la sección `assist` del archivo de pantalla.
    pub fn to_json(self) -> Json {
        Json::Obj(vec![
            ("pass".into(), Json::Str(self.pass.key().into())),
            (
                "through".into(),
                Json::Str(self.through_pass.key().into()),
            ),
            ("shot".into(), Json::Str(self.shot.key().into())),
            ("switch".into(), Json::Str(self.switch_player.key().into())),
            ("stick_deadzone".into(), Json::Num(self.stick_deadzone as f64)),
            (
                "stick_sensitivity".into(),
                Json::Num(self.stick_sensitivity as f64),
            ),
        ])
    }

    /// Lee la sección `assist`. Un campo faltante o inválido cae en su valor
    /// por defecto (una config vieja no descarta la asistencia entera).
    pub fn from_json(json: &Json) -> Option<Self> {
        if json.get("pass").is_none()
            && json.get("through").is_none()
            && json.get("shot").is_none()
            && json.get("switch").is_none()
        {
            // Sin ningún nivel no es una sección de asistencia: se descarta.
            return None;
        }
        let defaults = AssistSettings::default();
        let level = |key: &str, fallback: AssistLevel| {
            json.get(key)
                .and_then(Json::as_str)
                .and_then(AssistLevel::from_key)
                .unwrap_or(fallback)
        };
        let number = |key: &str, fallback: f32| {
            json.get(key)
                .and_then(Json::as_f64)
                .map(|value| value as f32)
                .filter(|value| value.is_finite())
                .unwrap_or(fallback)
        };
        Some(Self {
            pass: level("pass", defaults.pass),
            through_pass: level("through", defaults.through_pass),
            shot: level("shot", defaults.shot),
            switch_player: level("switch", defaults.switch_player),
            stick_deadzone: number("stick_deadzone", defaults.stick_deadzone)
                .clamp(0.0, 0.99),
            stick_sensitivity: number("stick_sensitivity", defaults.stick_sensitivity)
                .clamp(0.0, 4.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_engine() {
        let settings = AssistSettings::default();
        assert_eq!(settings.to_config(), AssistConfig::default());
        for action in AssistAction::ALL {
            assert_eq!(settings.level(action), AssistLevel::Semi);
        }
        assert_eq!(settings.stick_deadzone, 0.0);
        assert_eq!(settings.stick_sensitivity, 1.0);
    }

    #[test]
    fn json_roundtrip() {
        let settings = AssistSettings {
            pass: AssistLevel::Manual,
            through_pass: AssistLevel::Automatico,
            shot: AssistLevel::Manual,
            switch_player: AssistLevel::Semi,
            stick_deadzone: 0.2,
            stick_sensitivity: 1.4,
        };
        assert_eq!(AssistSettings::from_json(&settings.to_json()), Some(settings));
        // Una sección parcial conserva lo que hay y completa el resto.
        let partial = Json::Obj(vec![("pass".into(), Json::Str("manual".into()))]);
        let parsed = AssistSettings::from_json(&partial).unwrap();
        assert_eq!(parsed.pass, AssistLevel::Manual);
        assert_eq!(parsed.through_pass, AssistLevel::Semi);
        assert_eq!(parsed.stick_deadzone, 0.0);
        // Un texto inválido cae al default, no rompe la carga.
        let broken = Json::Obj(vec![
            ("pass".into(), Json::Str("otro".into())),
            ("stick_deadzone".into(), Json::Num(9.0)),
        ]);
        let parsed = AssistSettings::from_json(&broken).unwrap();
        assert_eq!(parsed.pass, AssistLevel::Semi);
        assert_eq!(parsed.stick_deadzone, 0.99);
        // Una sección sin niveles no es asistencia.
        assert_eq!(AssistSettings::from_json(&Json::obj()), None);
    }

    #[test]
    fn stick_mapping_delegates_to_the_engine_config() {
        let settings = AssistSettings {
            stick_deadzone: 0.25,
            stick_sensitivity: 1.5,
            ..AssistSettings::default()
        };
        assert_eq!(
            settings.apply_stick_axes((0.5, 0.0)),
            settings.to_config().apply_stick_axes((0.5, 0.0))
        );
        // El temblor del centro se filtra.
        assert_eq!(settings.apply_stick(0.1, 0.1), Vec2::ZERO);
    }

    #[test]
    fn cycling_changes_one_action_at_a_time() {
        let mut settings = AssistSettings::default();
        settings.cycle_level(AssistAction::Shot);
        assert_eq!(settings.shot, AssistLevel::Automatico);
        assert_eq!(settings.pass, AssistLevel::Semi);
        assert_eq!(settings.through_pass, AssistLevel::Semi);
        assert_eq!(settings.switch_player, AssistLevel::Semi);
        settings.cycle_level(AssistAction::Shot);
        settings.cycle_level(AssistAction::Shot);
        assert_eq!(settings.shot, AssistLevel::Semi);
    }
}
