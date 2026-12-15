//! Capa semántica del estadio: marcador, eventos del partido y cantos.
//!
//! Traduce conceptos del fútbol (gol, remate, atajada, córner...) a reacciones
//! de tribuna y sonidos del catálogo. Igual que el resto de rb-audio no depende
//! de rb-sim: el mapeo desde los eventos del motor lo hace quien llama.
//!
//! - [`Scoreline`]: el marcador y la tensión que genera en la tribuna local.
//! - [`StadiumEvent`]: un evento del partido con sus sonidos y su reacción.
//! - [`Chant`] y [`StandVoice`]: los cantos de tribuna y su variación por
//!   equipo (la variación por momento la aporta [`crate::CrowdMood`]).

use std::fmt;

use crate::{CrowdReaction, Sound};

/// Lado de la cancha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Equipo local (la tribuna que alienta por defecto).
    Home,
    /// Equipo visitante.
    Away,
}

impl Side {
    /// Cantidad de lados.
    pub const COUNT: usize = 2;

    /// Todos los lados.
    pub const ALL: [Side; Side::COUNT] = [Side::Home, Side::Away];

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            Side::Home => "Local",
            Side::Away => "Visitante",
        }
    }

    /// El otro lado de la cancha.
    pub fn other(self) -> Side {
        match self {
            Side::Home => Side::Away,
            Side::Away => Side::Home,
        }
    }

    /// Índice estable del lado (0 local, 1 visitante).
    pub fn index(self) -> usize {
        match self {
            Side::Home => 0,
            Side::Away => 1,
        }
    }
}

/// Marcador del partido.
///
/// La tribuna que alienta es la local, así que el marcador define la tensión:
/// máxima cuando el local va perdiendo, media cuando va empatando y baja
/// cuando gana cómodo. Es la base de la mezcla dinámica que reacciona al
/// resultado (`AudioEngine::set_scoreline`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Scoreline {
    home: u8,
    away: u8,
}

impl Scoreline {
    /// Partido sin goles.
    pub const DRAW: Scoreline = Scoreline { home: 0, away: 0 };

    /// Marcador con los goles de cada lado.
    pub fn new(home: u8, away: u8) -> Self {
        Self { home, away }
    }

    /// Goles del local.
    pub fn home(self) -> u8 {
        self.home
    }

    /// Goles del visitante.
    pub fn away(self) -> u8 {
        self.away
    }

    /// Diferencia desde el punto de vista del local (puede ser negativa).
    pub fn diff(self) -> i32 {
        self.home as i32 - self.away as i32
    }

    /// Quién va ganando, si alguien va ganando.
    pub fn leading(self) -> Option<Side> {
        match self.diff() {
            diff if diff > 0 => Some(Side::Home),
            diff if diff < 0 => Some(Side::Away),
            _ => None,
        }
    }

    /// Tensión de la tribuna local en [0, 1].
    ///
    /// 1 es máxima tensión (el local pierde), ~0,45 el empate expectante y
    /// cerca de 0 la tranquilidad de un resultado cómodo a favor.
    pub fn tension(self) -> f32 {
        let diff = self.diff();
        if diff < 0 {
            // Perdiendo: la tensión crece con la diferencia, con un techo.
            0.80 + 0.05 * (diff.unsigned_abs().min(3) as f32 - 1.0)
        } else if diff == 0 {
            // Empate: expectación.
            0.45
        } else {
            // Ganando: se afloja a medida que la diferencia es más cómoda.
            (0.22 - 0.06 * (diff as f32 - 1.0)).max(0.05)
        }
    }

    /// Sesgo de intensidad de tribuna que aporta el marcador.
    ///
    /// Es `(tension - 0.45) * 0.4`: positivo y más grande cuanto más pierde el
    /// local (tribuna más agitada) y negativo cuando gana cómodo (tribuna más
    /// tranquila y con más canto). El empate no sesga.
    pub fn crowd_bias(self) -> f32 {
        (self.tension() - 0.45) * 0.4
    }
}

impl fmt::Display for Scoreline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.home, self.away)
    }
}

/// Evento del partido que dispara una reacción de la tribuna.
///
/// Cada evento trae los sonidos que lo acompañan (`sounds`) y la reacción
/// semántica de tribuna (`reaction`) con la intensidad que fija en el ambiente
/// (`intensity`). La API completa es `AudioEngine::play_event`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StadiumEvent {
    /// Gol del local (`home: true`) o del visitante.
    Goal { home: bool },
    /// Remate: `on_target` distingue el que va al arco del que se va afuera.
    Shot { on_target: bool },
    /// Atajada del arquero.
    Save,
    /// Falta del árbitro.
    Foul,
    /// Córner.
    Corner,
    /// Penal.
    Penalty,
    /// Tarjeta amarilla (`red: false`) o roja.
    Card { red: bool },
    /// Tiempo añadido.
    AddedTime,
    /// Final del partido.
    FullTime,
}

impl StadiumEvent {
    /// Cantidad de eventos del catálogo (con sus variantes).
    pub const COUNT: usize = 12;

    /// Todos los eventos del catálogo.
    pub const ALL: [StadiumEvent; StadiumEvent::COUNT] = [
        StadiumEvent::Goal { home: true },
        StadiumEvent::Goal { home: false },
        StadiumEvent::Shot { on_target: true },
        StadiumEvent::Shot { on_target: false },
        StadiumEvent::Save,
        StadiumEvent::Foul,
        StadiumEvent::Corner,
        StadiumEvent::Penalty,
        StadiumEvent::Card { red: false },
        StadiumEvent::Card { red: true },
        StadiumEvent::AddedTime,
        StadiumEvent::FullTime,
    ];

    /// Sonidos que se disparan con el evento (siempre al menos uno).
    pub fn sounds(self) -> &'static [Sound] {
        match self {
            // El gol estalla con la ovación de la tribuna y la bocina.
            StadiumEvent::Goal { .. } => &[Sound::Goal, Sound::GoalHorn],
            // El remate genera expectación: la tribuna contiene el aliento.
            StadiumEvent::Shot { .. } => &[Sound::Shot],
            // La atajada arranca un "oh" colectivo además del guante.
            StadiumEvent::Save => &[Sound::Save, Sound::CrowdOh],
            // La falta trae silbato y protesta (silbidos y abucheo).
            StadiumEvent::Foul => &[Sound::Foul],
            // El córner alborota la tribuna con palmas.
            StadiumEvent::Corner => &[Sound::Corner],
            // El penal: silbato insistente y latido de tensión.
            StadiumEvent::Penalty => &[Sound::PenaltyWhistle, Sound::PenaltyTension],
            // La tarjeta se protesta; la roja, más.
            StadiumEvent::Card { red: false } => &[Sound::Card],
            StadiumEvent::Card { red: true } => &[Sound::RedCard],
            // El tablero anuncia el añadido entre murmullos.
            StadiumEvent::AddedTime => &[Sound::AddedTime],
            // Final: silbato largo y aplausos.
            StadiumEvent::FullTime => &[Sound::FinalWhistle, Sound::Applause],
        }
    }

    /// Reacción semántica de tribuna (la capa de humor de [`CrowdReaction`]).
    pub fn reaction(self) -> CrowdReaction {
        match self {
            StadiumEvent::Goal { home: true } => CrowdReaction::Ovation,
            StadiumEvent::Goal { home: false } => CrowdReaction::Boo,
            StadiumEvent::Shot { on_target: true } => CrowdReaction::Murmur,
            StadiumEvent::Shot { on_target: false } => CrowdReaction::Murmur,
            StadiumEvent::Save => CrowdReaction::Murmur,
            StadiumEvent::Foul => CrowdReaction::Boo,
            StadiumEvent::Corner => CrowdReaction::Murmur,
            StadiumEvent::Penalty => CrowdReaction::Murmur,
            StadiumEvent::Card { red: false } => CrowdReaction::Boo,
            StadiumEvent::Card { red: true } => CrowdReaction::Boo,
            StadiumEvent::AddedTime => CrowdReaction::Murmur,
            StadiumEvent::FullTime => CrowdReaction::Ovation,
        }
    }

    /// Intensidad de tribuna que deja el evento, en [0, 1].
    pub fn intensity(self) -> f32 {
        match self {
            // Pico de emoción, a favor o en contra (en contra, algo menos).
            StadiumEvent::Goal { home: true } => 1.0,
            StadiumEvent::Goal { home: false } => 0.65,
            // Expectación: sube con el remate al arco.
            StadiumEvent::Shot { on_target: true } => 0.5,
            StadiumEvent::Shot { on_target: false } => 0.4,
            // El "oh" de la atajada deja la tribuna agitada.
            StadiumEvent::Save => 0.45,
            // Protesta.
            StadiumEvent::Foul => 0.55,
            // Córner: alboroto contenido.
            StadiumEvent::Corner => 0.4,
            // Penal: la tribuna contiene el aliento (tensión, no volumen).
            StadiumEvent::Penalty => 0.2,
            StadiumEvent::Card { red: false } => 0.5,
            StadiumEvent::Card { red: true } => 0.6,
            // Anuncio del añadido: murmullo.
            StadiumEvent::AddedTime => 0.35,
            // Final: aplausos y ovación.
            StadiumEvent::FullTime => 1.0,
        }
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            StadiumEvent::Goal { home: true } => "Gol local",
            StadiumEvent::Goal { home: false } => "Gol visitante",
            StadiumEvent::Shot { on_target: true } => "Remate al arco",
            StadiumEvent::Shot { on_target: false } => "Remate afuera",
            StadiumEvent::Save => "Atajada",
            StadiumEvent::Foul => "Falta",
            StadiumEvent::Corner => "Córner",
            StadiumEvent::Penalty => "Penal",
            StadiumEvent::Card { red: false } => "Tarjeta amarilla",
            StadiumEvent::Card { red: true } => "Tarjeta roja",
            StadiumEvent::AddedTime => "Tiempo añadido",
            StadiumEvent::FullTime => "Final del partido",
        }
    }
}

/// Patrón de canto de tribuna.
///
/// La síntesis está en [`crate::render_chant_loop`]: cada patrón es un loop
/// periódico con varias frases, que se renueva ronda a ronda para no caer en
/// un bucle monótono.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chant {
    /// Canto de cancha ("olé, olé").
    Song,
    /// Aplausos rítmicos.
    Clap,
    /// Silbidos colectivos.
    Whistle,
}

impl Chant {
    /// Cantidad de patrones de canto.
    pub const COUNT: usize = 3;

    /// Todos los patrones de canto.
    pub const ALL: [Chant; Chant::COUNT] = [Chant::Song, Chant::Clap, Chant::Whistle];

    /// Índice estable del patrón (para rotar el repertorio).
    pub fn index(self) -> usize {
        match self {
            Chant::Song => 0,
            Chant::Clap => 1,
            Chant::Whistle => 2,
        }
    }

    /// Patrón siguiente: la rotación que evita el bucle monótono.
    pub fn next(self) -> Chant {
        Chant::ALL[(self.index() + 1) % Chant::COUNT]
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            Chant::Song => "Canto",
            Chant::Clap => "Aplausos",
            Chant::Whistle => "Silbidos",
        }
    }
}

/// "Voz" de la tribuna: cambia tonalidad y timbre según el equipo.
///
/// Es la variación por equipo de los cantos: el local canta más agudo y el
/// visitante más grave (o al revés según el estadio), y los patrones rítmicos
/// se desplazan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StandVoice {
    /// Tribuna del equipo local.
    #[default]
    Home,
    /// Tribuna del equipo visitante.
    Away,
}

impl StandVoice {
    /// Cantidad de voces.
    pub const COUNT: usize = 2;

    /// Todas las voces.
    pub const ALL: [StandVoice; StandVoice::COUNT] = [StandVoice::Home, StandVoice::Away];

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            StandVoice::Home => "Tribuna local",
            StandVoice::Away => "Tribuna visitante",
        }
    }

    /// Desplazamiento de fase (en beats) para variar los patrones rítmicos.
    pub fn beat_offset(self) -> f32 {
        match self {
            StandVoice::Home => 0.0,
            StandVoice::Away => 0.5,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_roundtrip() {
        for side in Side::ALL {
            assert_eq!(side.other().other(), side);
            assert_ne!(side.other(), side);
            assert_eq!(side.index(), if side == Side::Home { 0 } else { 1 });
        }
    }

    #[test]
    fn scoreline_diff_and_leading() {
        let score = Scoreline::new(2, 1);
        assert_eq!(score.diff(), 1);
        assert_eq!(score.leading(), Some(Side::Home));
        let score = Scoreline::new(0, 3);
        assert_eq!(score.diff(), -3);
        assert_eq!(score.leading(), Some(Side::Away));
        assert_eq!(Scoreline::DRAW.leading(), None);
        assert_eq!(Scoreline::new(1, 1).leading(), None);
        assert_eq!(Scoreline::DRAW.to_string(), "0-0");
        assert_eq!(Scoreline::new(2, 1).to_string(), "2-1");
    }

    #[test]
    fn scoreline_tension_is_highest_when_home_loses() {
        let losing = Scoreline::new(0, 2).tension();
        let draw = Scoreline::DRAW.tension();
        let winning = Scoreline::new(2, 0).tension();
        assert!(losing > draw, "perdiendo {losing} vs empatando {draw}");
        assert!(draw > winning, "empatando {draw} vs ganando {winning}");
        assert!((0.0..=1.0).contains(&losing));
        assert!((0.0..=1.0).contains(&winning));
        // Más diferencia perdiendo = más tensión; más diferencia ganando = menos.
        assert!(Scoreline::new(0, 3).tension() > Scoreline::new(0, 1).tension());
        assert!(Scoreline::new(3, 0).tension() < Scoreline::new(1, 0).tension());
    }

    #[test]
    fn scoreline_bias_follows_tension() {
        assert!(Scoreline::new(0, 2).crowd_bias() > 0.0);
        assert_eq!(Scoreline::DRAW.crowd_bias(), 0.0);
        assert!(Scoreline::new(2, 0).crowd_bias() < 0.0);
    }

    #[test]
    fn every_stadium_event_is_complete() {
        for event in StadiumEvent::ALL {
            assert!(
                !event.sounds().is_empty(),
                "{event:?} no tiene sonidos asociados"
            );
            for sound in event.sounds() {
                assert!(
                    Sound::ALL.contains(sound),
                    "{event:?} usa {sound:?}, que no está en el catálogo"
                );
            }
            assert!(
                (0.0..=1.0).contains(&event.intensity()),
                "{event:?} con intensidad fuera de rango"
            );
            assert!(!event.label().is_empty());
            assert_eq!(
                event.reaction().mood(),
                crate::CrowdMood::from_intensity(event.reaction().intensity())
            );
        }
    }

    #[test]
    fn goal_reactions_depend_on_side() {
        assert_eq!(
            StadiumEvent::Goal { home: true }.reaction(),
            CrowdReaction::Ovation
        );
        assert_eq!(
            StadiumEvent::Goal { home: false }.reaction(),
            CrowdReaction::Boo
        );
        assert!(
            StadiumEvent::Goal { home: true }.intensity()
                > StadiumEvent::Goal { home: false }.intensity()
        );
    }

    #[test]
    fn events_catalog_has_distinct_labels() {
        let mut labels: Vec<&str> = StadiumEvent::ALL.iter().map(|e| e.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), StadiumEvent::COUNT);
    }

    #[test]
    fn chant_and_voice_catalogs_are_complete() {
        assert_eq!(Chant::ALL.len(), Chant::COUNT);
        assert_eq!(StandVoice::ALL.len(), StandVoice::COUNT);
        for chant in Chant::ALL {
            assert!(!chant.label().is_empty());
            assert_eq!(Chant::ALL[chant.index()], chant);
        }
        // La rotación de cantos recorre el catálogo y vuelve al principio.
        let mut chant = Chant::Song;
        let mut seen = Vec::new();
        for _ in 0..Chant::COUNT {
            seen.push(chant);
            chant = chant.next();
        }
        assert_eq!(chant, Chant::Song);
        seen.sort_by_key(|c| c.index());
        seen.dedup();
        assert_eq!(seen.len(), Chant::COUNT);
        assert_ne!(
            StandVoice::Home.beat_offset(),
            StandVoice::Away.beat_offset(),
            "las dos tribunas no pueden compartir el mismo desplazamiento"
        );
        for voice in StandVoice::ALL {
            assert!(!voice.label().is_empty());
        }
    }
}
