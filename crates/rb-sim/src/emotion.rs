//! Emoción y moral de equipo por eventos.
//!
//! Inspirado en el módulo `teamEmotion.o` de PES: cada equipo acumula una
//! **moral** acotada a `-1..=1` que sube con lo bueno (gol propio, atajada,
//! palo, penal convertido) y baja con lo malo (gol en contra, tarjetas, penal
//! errado, falta cometida). La moral:
//!
//! - **decae hacia 0** con el correr del partido ([`TeamEmotion::decay`]);
//! - **se resetea a medias** en el entretiempo ([`TeamEmotion::partial_reset`]);
//! - **la mueve la charla técnica** además del `momentum` (ver
//!   `MatchEngine::apply_team_talk`).
//!
//! # Eventos y magnitudes
//!
//! | Evento | Magnitud |
//! |---|---|
//! | [`EmotionEvent::GoalFor`] | `+0.20` |
//! | [`EmotionEvent::GoalAgainst`] | `-0.20` |
//! | [`EmotionEvent::KeeperSave`] | `+0.05` |
//! | [`EmotionEvent::Woodwork`] | `+0.03` |
//! | [`EmotionEvent::YellowCard`] | `-0.05` |
//! | [`EmotionEvent::RedCard`] | `-0.15` |
//! | [`EmotionEvent::FoulReceived`] | `+0.02` |
//! | [`EmotionEvent::FoulCommitted`] | `-0.02` |
//! | [`EmotionEvent::PenaltyScored`] | `+0.15` |
//! | [`EmotionEvent::PenaltyMissed`] | `-0.10` |
//! | [`EmotionEvent::KeySave`] | `+0.08` |
//! | [`EmotionEvent::RivalSentOff`] | `+0.10` |
//!
//! # Efecto en el juego
//!
//! La moral no reemplaza al `momentum`: se suman sin duplicar la misma fuente.
//! El gol ya empuja el `momentum` del motor, así que esos dos eventos no
//! vuelven a alimentarlo ([`EmotionEvent::momentum_feed`] devuelve 0); el resto
//! deja una fracción chica de su magnitud en el `momentum`. Sobre la decisión,
//! la moral aporta un factor multiplicativo leve y acotado a `0.97..=1.03`
//! ([`EMOTION_EFFECT_LIMIT`]) en:
//!
//! - [`EmotionAspect::Aggression`]: éxito del quite.
//! - [`EmotionAspect::PassPrecision`]: error de pase (a más moral, menos error).
//! - [`EmotionAspect::Sprint`]: velocidad de carrera.
//! - [`EmotionAspect::Anticipation`]: lectura de la trayectoria del balón.
//!
//! # Ejemplo
//!
//! ```
//! use rb_sim::{EmotionAspect, EmotionEvent, TeamEmotion};
//!
//! let mut emotion = TeamEmotion::new();
//! assert_eq!(emotion.morale(), 0.0);
//! emotion.apply(EmotionEvent::GoalFor);
//! assert!((emotion.morale() - 0.20).abs() < 1e-6);
//! assert!(emotion.factor(EmotionAspect::Sprint) > 1.0);
//! // El entretiempo borra la mitad de la moral.
//! emotion.partial_reset();
//! assert!((emotion.morale() - 0.10).abs() < 1e-6);
//! // Y el tiempo la apaga del todo.
//! emotion.decay(10.0);
//! assert_eq!(emotion.morale(), 0.0);
//! ```

/// Tope del efecto de la moral en una decisión: el factor queda en
/// `1 - LIMIT ..= 1 + LIMIT`.
pub const EMOTION_EFFECT_LIMIT: f32 = 0.03;
/// Puntos de moral que se pierden por minuto de juego (decaimiento lineal
/// hacia 0).
pub const EMOTION_DECAY_PER_MINUTE: f32 = 0.02;
/// Fracción de la moral que sobrevive al entretiempo (el resto se resetea).
pub const EMOTION_HALFTIME_KEEP: f32 = 0.5;
/// Fracción de la magnitud de un evento que se vuelca al `momentum` cuando el
/// evento no lo mueve ya por otra vía.
pub const EMOTION_MOMENTUM_FEED: f32 = 0.25;
/// Cuánto de un ajuste de charla técnica (`delta` de `momentum`) pasa a la
/// moral del equipo.
pub const TEAM_TALK_EMOTION_WEIGHT: f32 = 0.5;

/// Evento del partido que mueve la moral de un equipo.
///
/// Los eventos se aplican al equipo que los sufre/gana: un gol propio suma al
/// que convierte y `GoalAgainst` resta al que lo recibe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EmotionEvent {
    /// Gol a favor.
    GoalFor,
    /// Gol en contra.
    GoalAgainst,
    /// Atajada del arquero.
    KeeperSave,
    /// Palo o travesaño.
    Woodwork,
    /// Tarjeta amarilla.
    YellowCard,
    /// Tarjeta roja (incluida la doble amarilla).
    RedCard,
    /// Falta recibida.
    FoulReceived,
    /// Falta cometida.
    FoulCommitted,
    /// Penal convertido.
    PenaltyScored,
    /// Penal errado.
    PenaltyMissed,
    /// Atajada clave (penal o tramo final).
    KeySave,
    /// Expulsión de un rival.
    RivalSentOff,
}

impl EmotionEvent {
    /// Todos los eventos, en el orden del modelo (documentado y estable).
    pub const ALL: [EmotionEvent; 12] = [
        EmotionEvent::GoalFor,
        EmotionEvent::GoalAgainst,
        EmotionEvent::KeeperSave,
        EmotionEvent::Woodwork,
        EmotionEvent::YellowCard,
        EmotionEvent::RedCard,
        EmotionEvent::FoulReceived,
        EmotionEvent::FoulCommitted,
        EmotionEvent::PenaltyScored,
        EmotionEvent::PenaltyMissed,
        EmotionEvent::KeySave,
        EmotionEvent::RivalSentOff,
    ];

    /// Impacto del evento en la moral, antes del clamp.
    pub fn magnitude(self) -> f32 {
        match self {
            EmotionEvent::GoalFor => 0.20,
            EmotionEvent::GoalAgainst => -0.20,
            EmotionEvent::KeeperSave => 0.05,
            EmotionEvent::Woodwork => 0.03,
            EmotionEvent::YellowCard => -0.05,
            EmotionEvent::RedCard => -0.15,
            EmotionEvent::FoulReceived => 0.02,
            EmotionEvent::FoulCommitted => -0.02,
            EmotionEvent::PenaltyScored => 0.15,
            EmotionEvent::PenaltyMissed => -0.10,
            EmotionEvent::KeySave => 0.08,
            EmotionEvent::RivalSentOff => 0.10,
        }
    }

    /// Nombre corto en español (HUD).
    pub fn label(self) -> &'static str {
        match self {
            EmotionEvent::GoalFor => "gol a favor",
            EmotionEvent::GoalAgainst => "gol en contra",
            EmotionEvent::KeeperSave => "atajada del arquero",
            EmotionEvent::Woodwork => "palo",
            EmotionEvent::YellowCard => "amarilla",
            EmotionEvent::RedCard => "roja",
            EmotionEvent::FoulReceived => "falta recibida",
            EmotionEvent::FoulCommitted => "falta cometida",
            EmotionEvent::PenaltyScored => "penal convertido",
            EmotionEvent::PenaltyMissed => "penal errado",
            EmotionEvent::KeySave => "atajada clave",
            EmotionEvent::RivalSentOff => "expulsión rival",
        }
    }

    /// ¿Sube o baja la moral? `true` para los eventos positivos.
    pub fn is_positive(self) -> bool {
        self.magnitude() >= 0.0
    }

    /// Aporte al `momentum` del motor (además de la moral).
    ///
    /// El gol ya mueve el `momentum` en el motor, así que no se repite acá: el
    /// resto de los eventos deja una fracción chica de su magnitud para que
    /// confianza y moral sean dos señales distintas y no la misma contada dos
    /// veces.
    pub fn momentum_feed(self) -> f32 {
        match self {
            EmotionEvent::GoalFor | EmotionEvent::GoalAgainst => 0.0,
            _ => self.magnitude() * EMOTION_MOMENTUM_FEED,
        }
    }
}

/// Aspecto de la decisión que la moral modula.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EmotionAspect {
    /// Agresividad: entrar a robar, pelear cada balón.
    Aggression,
    /// Precisión de pase: a más moral, menos error.
    PassPrecision,
    /// Sprint: velocidad de carrera.
    Sprint,
    /// Anticipación: leer la trayectoria del balón antes.
    Anticipation,
}

impl EmotionAspect {
    /// Todos los aspectos modulados.
    pub const ALL: [EmotionAspect; 4] = [
        EmotionAspect::Aggression,
        EmotionAspect::PassPrecision,
        EmotionAspect::Sprint,
        EmotionAspect::Anticipation,
    ];

    /// Peso del aspecto dentro del efecto leve (0..1): con peso 1 el factor
    /// llega al tope [`EMOTION_EFFECT_LIMIT`].
    pub fn weight(self) -> f32 {
        match self {
            EmotionAspect::Aggression => 1.0,
            EmotionAspect::PassPrecision => 0.8,
            EmotionAspect::Sprint => 0.6,
            EmotionAspect::Anticipation => 0.75,
        }
    }

    /// Nombre corto en español.
    pub fn label(self) -> &'static str {
        match self {
            EmotionAspect::Aggression => "agresividad",
            EmotionAspect::PassPrecision => "precisión de pase",
            EmotionAspect::Sprint => "sprint",
            EmotionAspect::Anticipation => "anticipación",
        }
    }
}

/// Moral acumulada de un equipo y su último movimiento.
///
/// El estado es puro y copiable: el motor guarda uno por equipo y lo actualiza
/// con los eventos del partido.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TeamEmotion {
    morale: f32,
    last_delta: f32,
    events_applied: u32,
}

impl Default for TeamEmotion {
    fn default() -> Self {
        Self::new()
    }
}

impl TeamEmotion {
    /// Equipo anímicamente neutro.
    pub fn new() -> Self {
        Self {
            morale: 0.0,
            last_delta: 0.0,
            events_applied: 0,
        }
    }

    /// Moral actual, en `-1..=1`.
    pub fn morale(&self) -> f32 {
        self.morale
    }

    /// Cambio efectivo del último evento (puede ser menor que la magnitud si
    /// pegó en el tope).
    pub fn last_delta(&self) -> f32 {
        self.last_delta
    }

    /// Eventos aplicados desde el inicio.
    pub fn events_applied(&self) -> u32 {
        self.events_applied
    }

    /// Aplica un evento y devuelve el cambio efectivo de la moral.
    pub fn apply(&mut self, event: EmotionEvent) -> f32 {
        self.add(event.magnitude());
        self.events_applied = self.events_applied.saturating_add(1);
        self.last_delta
    }

    /// Suma un ajuste arbitrario (charla técnica, corrección manual).
    pub fn add(&mut self, delta: f32) -> f32 {
        if !delta.is_finite() {
            return 0.0;
        }
        let before = self.morale;
        self.morale = (self.morale + delta).clamp(-1.0, 1.0);
        let applied = self.morale - before;
        self.last_delta = applied;
        applied
    }

    /// Decaimiento hacia 0 por minutos de juego: lineal y sin cruzar el cero.
    pub fn decay(&mut self, minutes: f32) {
        if !minutes.is_finite() || minutes <= 0.0 {
            return;
        }
        let step = EMOTION_DECAY_PER_MINUTE * minutes;
        if self.morale > 0.0 {
            self.morale = (self.morale - step).max(0.0);
        } else if self.morale < 0.0 {
            self.morale = (self.morale + step).min(0.0);
        }
    }

    /// Entretiempo: se conserva una parte de la moral
    /// ([`EMOTION_HALFTIME_KEEP`]) y el resto vuelve a 0.
    pub fn partial_reset(&mut self) {
        self.morale *= EMOTION_HALFTIME_KEEP;
        self.last_delta = 0.0;
    }

    /// Factor multiplicativo (`0.97..=1.03`) que la moral aporta al aspecto.
    pub fn factor(&self, aspect: EmotionAspect) -> f32 {
        1.0 + self.morale * EMOTION_EFFECT_LIMIT * aspect.weight()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_moves_morale_in_its_direction() {
        for event in EmotionEvent::ALL {
            let mut emotion = TeamEmotion::new();
            let delta = emotion.apply(event);
            assert_eq!(
                delta,
                event.magnitude(),
                "{:?}: el cambio debe ser la magnitud",
                event
            );
            if event.is_positive() {
                assert!(emotion.morale() > 0.0, "{:?} debe subir la moral", event);
            } else {
                assert!(emotion.morale() < 0.0, "{:?} debe bajar la moral", event);
            }
            assert_eq!(emotion.events_applied(), 1);
            assert_eq!(emotion.last_delta(), delta);
        }
    }

    #[test]
    fn magnitudes_match_the_model() {
        let expected = [
            (EmotionEvent::GoalFor, 0.20),
            (EmotionEvent::GoalAgainst, -0.20),
            (EmotionEvent::KeeperSave, 0.05),
            (EmotionEvent::Woodwork, 0.03),
            (EmotionEvent::YellowCard, -0.05),
            (EmotionEvent::RedCard, -0.15),
            (EmotionEvent::FoulReceived, 0.02),
            (EmotionEvent::FoulCommitted, -0.02),
            (EmotionEvent::PenaltyScored, 0.15),
            (EmotionEvent::PenaltyMissed, -0.10),
            (EmotionEvent::KeySave, 0.08),
            (EmotionEvent::RivalSentOff, 0.10),
        ];
        assert_eq!(expected.len(), EmotionEvent::ALL.len());
        for (event, magnitude) in expected {
            assert!((event.magnitude() - magnitude).abs() < 1e-6, "{event:?}");
        }
    }

    #[test]
    fn morale_is_clamped_at_both_extremes() {
        let mut emotion = TeamEmotion::new();
        for _ in 0..50 {
            emotion.apply(EmotionEvent::GoalFor);
        }
        assert_eq!(emotion.morale(), 1.0);
        assert_eq!(emotion.apply(EmotionEvent::GoalFor), 0.0, "ya está al tope");

        let mut emotion = TeamEmotion::new();
        for _ in 0..50 {
            emotion.apply(EmotionEvent::RedCard);
        }
        assert_eq!(emotion.morale(), -1.0);
        assert_eq!(emotion.apply(EmotionEvent::RedCard), 0.0);
    }

    #[test]
    fn decay_pulls_back_to_zero_without_crossing_it() {
        let mut emotion = TeamEmotion::new();
        emotion.apply(EmotionEvent::GoalFor);
        emotion.apply(EmotionEvent::GoalFor);
        let start = emotion.morale();
        emotion.decay(5.0);
        let expected = start - EMOTION_DECAY_PER_MINUTE * 5.0;
        assert!((emotion.morale() - expected).abs() < 1e-6);
        // Suficiente tiempo: llega a 0 y no se pasa.
        emotion.decay(500.0);
        assert_eq!(emotion.morale(), 0.0);
        // Lo mismo del lado negativo.
        let mut emotion = TeamEmotion::new();
        emotion.apply(EmotionEvent::RedCard);
        emotion.decay(500.0);
        assert_eq!(emotion.morale(), 0.0);
        // Tiempo nulo o inválido no cambia nada.
        let mut emotion = TeamEmotion::new();
        emotion.apply(EmotionEvent::YellowCard);
        let before = emotion.morale();
        emotion.decay(0.0);
        emotion.decay(-3.0);
        emotion.decay(f32::NAN);
        assert_eq!(emotion.morale(), before);
    }

    #[test]
    fn factors_stay_within_the_bounded_band() {
        for morale in [-1.0, -0.5, -0.1, 0.0, 0.1, 0.5, 1.0] {
            let mut emotion = TeamEmotion::new();
            emotion.add(morale);
            for aspect in EmotionAspect::ALL {
                let factor = emotion.factor(aspect);
                let limit = 1.0 + EMOTION_EFFECT_LIMIT;
                assert!(
                    (1.0 - EMOTION_EFFECT_LIMIT..=limit).contains(&factor),
                    "{aspect:?} con moral {morale}: {factor}"
                );
                if morale > 0.0 {
                    assert!(factor > 1.0, "{aspect:?} mejora con moral alta");
                } else if morale < 0.0 {
                    assert!(factor < 1.0, "{aspect:?} empeora con moral baja");
                } else {
                    assert_eq!(factor, 1.0, "{aspect:?} neutro sin moral");
                }
            }
        }
    }

    #[test]
    fn goals_do_not_feed_momentum_twice() {
        assert_eq!(EmotionEvent::GoalFor.momentum_feed(), 0.0);
        assert_eq!(EmotionEvent::GoalAgainst.momentum_feed(), 0.0);
        // Los demás eventos sí aportan, en la misma dirección de la moral.
        for event in EmotionEvent::ALL {
            if matches!(event, EmotionEvent::GoalFor | EmotionEvent::GoalAgainst) {
                continue;
            }
            let feed = event.momentum_feed();
            assert!(feed.abs() < event.magnitude().abs(), "{event:?}");
            assert_eq!(feed.signum(), event.magnitude().signum(), "{event:?}");
        }
    }

    #[test]
    fn halftime_keeps_half_of_the_morale() {
        let mut emotion = TeamEmotion::new();
        emotion.apply(EmotionEvent::PenaltyScored);
        let before = emotion.morale();
        emotion.partial_reset();
        assert!((emotion.morale() - before * EMOTION_HALFTIME_KEEP).abs() < 1e-6);
        assert_eq!(emotion.last_delta(), 0.0);
    }
}
