//! Modificadores de partido: interruptores de reglas y preset de balón.
//!
//! Un partido normal usa [`MatchModifiers::default()`]: todas las reglas
//! activas, duración a tiempo completo y el balón físico estándar. Los
//! modificadores permiten armar variantes (entrenamiento sin laterales, partidos
//! sin offside, "primero a N goles", gol de oro, pelotas más livianas o
//! resbalosas) sin duplicar el motor: cada interruptor se consulta en el punto
//! donde el motor aplica esa regla.
//!
//! ```
//! use rb_sim::{BallPreset, MatchModifiers, WinCondition};
//!
//! let modifiers = MatchModifiers::default()
//!     .with_win_condition(WinCondition::FirstTo(3))
//!     .with_ball_preset(BallPreset::Heavy);
//! assert!(!modifiers.offside_disabled());
//! ```

use rb_data::PhysicsSettings;

/// Condición de finalización del partido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WinCondition {
    /// Se juegan los minutos reglamentarios (con alargue y penales según las
    /// reglas de la competición). Es el comportamiento clásico.
    #[default]
    FullTime,
    /// El partido termina apenas un equipo llega a `n` goles.
    FirstTo(u8),
    /// En el alargue, el primer gol define el partido. Si el resultado sigue
    /// igualado al final del alargue se aplican las reglas de la competición
    /// (penales si están habilitados).
    GoldenGoal,
}

impl WinCondition {
    /// Etiqueta corta para la HUD.
    pub fn label(self) -> String {
        match self {
            WinCondition::FullTime => "Tiempo completo".to_string(),
            WinCondition::FirstTo(n) => format!("Primero a {}", n.max(1)),
            WinCondition::GoldenGoal => "Gol de oro".to_string(),
        }
    }

    /// ¿El marcador ya decide el partido en esta fase?
    ///
    /// `scores` es el marcador de los dos equipos y `half` la mitad en curso
    /// (1..4). Para `FirstTo` alcanza con llegar al objetivo; para el gol de oro
    /// hace falta estar en el alargue (mitad 3 o 4) con el marcador desnivelado.
    pub fn decides(self, scores: [u8; 2], half: u8) -> bool {
        match self {
            WinCondition::FullTime => false,
            WinCondition::FirstTo(n) => {
                let n = n.max(1);
                scores[0] >= n || scores[1] >= n
            }
            WinCondition::GoldenGoal => half >= 3 && scores[0] != scores[1],
        }
    }
}

/// Preset de balón: ajusta la física del esférico sobre los
/// [`PhysicsSettings`] del mundo sin tocar la física de los jugadores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BallPreset {
    /// Balón estándar: no cambia nada.
    Normal,
    /// Resbaloso: menos rozamiento con el pasto, se escapa más en los pases.
    Slippery,
    /// Liviana: menos arrastre en el aire y algo menos de gravedad.
    Light,
    /// Pesada: más rozamiento, más arrastre y algo más de gravedad.
    Heavy,
}

impl BallPreset {
    /// Todos los presets, en el orden en que se muestran en los menús.
    pub const ALL: [BallPreset; 4] = [
        BallPreset::Normal,
        BallPreset::Slippery,
        BallPreset::Light,
        BallPreset::Heavy,
    ];

    /// Nombre canónico en español (el que se usa para elegir por nombre).
    pub fn name(self) -> &'static str {
        match self {
            BallPreset::Normal => "normal",
            BallPreset::Slippery => "resbaloso",
            BallPreset::Light => "liviana",
            BallPreset::Heavy => "pesada",
        }
    }

    /// Etiqueta para la HUD.
    pub fn label(self) -> &'static str {
        match self {
            BallPreset::Normal => "Normal",
            BallPreset::Slippery => "Resbaloso",
            BallPreset::Light => "Liviana",
            BallPreset::Heavy => "Pesada",
        }
    }

    /// Preset por nombre o alias. Acepta los nombres en español y los alias en
    /// inglés (`normal`, `slippery`, `light`, `heavy`), sin distinguir mayúsculas
    /// ni espacios alrededor.
    pub fn from_name(name: &str) -> Option<Self> {
        let key = name.trim().to_ascii_lowercase();
        match key.as_str() {
            "normal" | "standard" | "estandar" | "estándar" => Some(BallPreset::Normal),
            "resbaloso" | "slippery" | "wet" | "mojado" => Some(BallPreset::Slippery),
            "liviana" | "liviano" | "light" => Some(BallPreset::Light),
            "pesada" | "pesado" | "heavy" => Some(BallPreset::Heavy),
            _ => None,
        }
    }

    /// Aplica el preset sobre una copia de la física recibida.
    pub fn apply(self, physics: PhysicsSettings) -> PhysicsSettings {
        let mut p = physics;
        match self {
            BallPreset::Normal => {}
            BallPreset::Slippery => {
                p.ball_friction = (p.ball_friction * 0.60).clamp(0.01, 3.0);
                p.ball_air_drag = (p.ball_air_drag * 0.90).clamp(0.0, 3.0);
            }
            BallPreset::Light => {
                p.ball_friction = (p.ball_friction * 0.90).clamp(0.01, 3.0);
                p.ball_air_drag = (p.ball_air_drag * 0.55).clamp(0.0, 3.0);
                p.gravity = (p.gravity * 0.92).clamp(0.0, 30.0);
            }
            BallPreset::Heavy => {
                p.ball_friction = (p.ball_friction * 1.40).clamp(0.01, 3.0);
                p.ball_air_drag = (p.ball_air_drag * 1.15).clamp(0.0, 3.0);
                p.gravity = (p.gravity * 1.05).clamp(0.0, 30.0);
            }
        }
        p
    }
}

/// Modificadores de reglas y de balón de un partido.
///
/// Por defecto todas las reglas están activas y el balón es el estándar: un
/// motor construido con los valores por defecto se comporta igual que antes de
/// existir este tipo. Se consultan desde el motor:
///
/// - `offside_enabled`: apaga la Ley 11 (no se cobran offsides ni trampa).
/// - `fouls_enabled`: apaga el cobro de faltas (y por lo tanto tarjetas por falta).
/// - `cards_enabled`: apaga tarjetas y expulsiones.
/// - `throw_ins_enabled`: si está apagado, la salida por la banda se repone con
///   un "kick-in" a pie (tiro libre en la línea) en vez de un lateral con las manos.
/// - `win_condition`: cuándo termina el partido (ver [`WinCondition`]).
/// - `ball_preset`: física del balón opcional (ver [`BallPreset`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchModifiers {
    /// Ley 11 activa (offside y trampa del defensor).
    pub offside_enabled: bool,
    /// Se cobran faltas por contacto.
    pub fouls_enabled: bool,
    /// Se muestran tarjetas amarillas y rojas.
    pub cards_enabled: bool,
    /// Los laterales se ejecutan con las manos (Ley 15).
    pub throw_ins_enabled: bool,
    /// Condición de finalización del partido.
    pub win_condition: WinCondition,
    /// Preset de balón opcional aplicado sobre la física del mundo.
    pub ball_preset: Option<BallPreset>,
}

impl Default for MatchModifiers {
    fn default() -> Self {
        Self {
            offside_enabled: true,
            fouls_enabled: true,
            cards_enabled: true,
            throw_ins_enabled: true,
            win_condition: WinCondition::FullTime,
            ball_preset: None,
        }
    }
}

impl MatchModifiers {
    /// Reglas estándar: igual que [`MatchModifiers::default`].
    pub fn standard() -> Self {
        Self::default()
    }

    /// ¿El offside está apagado? (azúcar para leer el interruptor).
    pub fn offside_disabled(&self) -> bool {
        !self.offside_enabled
    }

    /// ¿Se juega sin laterales? (la salida por la banda se repone a pie).
    pub fn kick_ins_only(&self) -> bool {
        !self.throw_ins_enabled
    }

    /// Agrega un preset de balón.
    pub fn with_ball_preset(mut self, preset: BallPreset) -> Self {
        self.ball_preset = Some(preset);
        self
    }

    /// Cambia la condición de finalización.
    pub fn with_win_condition(mut self, condition: WinCondition) -> Self {
        self.win_condition = condition;
        self
    }

    /// Apaga (o vuelve a prender) el offside.
    pub fn with_offside(mut self, enabled: bool) -> Self {
        self.offside_enabled = enabled;
        self
    }

    /// Apaga (o vuelve a prender) las faltas.
    pub fn with_fouls(mut self, enabled: bool) -> Self {
        self.fouls_enabled = enabled;
        self
    }

    /// Apaga (o vuelve a prender) las tarjetas.
    pub fn with_cards(mut self, enabled: bool) -> Self {
        self.cards_enabled = enabled;
        self
    }

    /// Apaga (o vuelve a prender) los laterales con las manos.
    pub fn with_throw_ins(mut self, enabled: bool) -> Self {
        self.throw_ins_enabled = enabled;
        self
    }

    /// Física del balón con el preset aplicado (o la recibida si no hay preset).
    pub fn apply_ball_preset(&self, physics: PhysicsSettings) -> PhysicsSettings {
        match self.ball_preset {
            Some(preset) => preset.apply(physics),
            None => physics,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keeps_every_rule_on() {
        let m = MatchModifiers::default();
        assert!(m.offside_enabled);
        assert!(m.fouls_enabled);
        assert!(m.cards_enabled);
        assert!(m.throw_ins_enabled);
        assert_eq!(m.win_condition, WinCondition::FullTime);
        assert_eq!(m.ball_preset, None);
        assert_eq!(m, MatchModifiers::standard());
    }

    #[test]
    fn ball_presets_are_named_and_applied() {
        for preset in BallPreset::ALL {
            assert_eq!(BallPreset::from_name(preset.name()), Some(preset));
        }
        assert_eq!(
            BallPreset::from_name("  RESBALOSO "),
            Some(BallPreset::Slippery)
        );
        assert_eq!(BallPreset::from_name("heavy"), Some(BallPreset::Heavy));
        assert_eq!(BallPreset::from_name("pelota"), None);

        let base = PhysicsSettings::default();
        assert_eq!(BallPreset::Normal.apply(base), base);
        let heavy = BallPreset::Heavy.apply(base);
        assert!(heavy.ball_friction > base.ball_friction);
        assert!(heavy.ball_air_drag > base.ball_air_drag);
        let light = BallPreset::Light.apply(base);
        assert!(light.ball_air_drag < base.ball_air_drag);
        let slippery = BallPreset::Slippery.apply(base);
        assert!(slippery.ball_friction < base.ball_friction);
        // La física de los jugadores no se toca con el preset del balón.
        assert_eq!(heavy.player_max_speed, base.player_max_speed);
    }

    #[test]
    fn win_conditions_decide_when_expected() {
        assert!(!WinCondition::FullTime.decides([9, 0], 2));
        assert!(WinCondition::FirstTo(2).decides([2, 1], 1));
        assert!(WinCondition::FirstTo(2).decides([0, 2], 1));
        assert!(!WinCondition::FirstTo(2).decides([1, 1], 1));
        // El primero a 0 se comporta como primero a 1 (no termina al inicio).
        assert!(!WinCondition::FirstTo(0).decides([0, 0], 1));
        assert!(WinCondition::FirstTo(0).decides([1, 0], 1));
        // El gol de oro sólo decide en el alargue.
        assert!(!WinCondition::GoldenGoal.decides([1, 0], 2));
        assert!(WinCondition::GoldenGoal.decides([1, 0], 3));
        assert!(WinCondition::GoldenGoal.decides([1, 2], 4));
        assert!(!WinCondition::GoldenGoal.decides([1, 1], 3));
    }

    #[test]
    fn builders_chain() {
        let m = MatchModifiers::default()
            .with_offside(false)
            .with_fouls(false)
            .with_cards(false)
            .with_throw_ins(false)
            .with_win_condition(WinCondition::FirstTo(5))
            .with_ball_preset(BallPreset::Light);
        assert!(m.offside_disabled());
        assert!(m.kick_ins_only());
        assert_eq!(m.win_condition, WinCondition::FirstTo(5));
        assert_eq!(m.ball_preset, Some(BallPreset::Light));
        assert_eq!(
            m.apply_ball_preset(PhysicsSettings::default()),
            BallPreset::Light.apply(PhysicsSettings::default())
        );
    }
}
