//! Eventos deterministas de carrera: la capa de gestión que hace que una
//! temporada no sea solo jugar partidos.
//!
//! Cinco piezas, todas puras y reproducibles (misma entrada, mismo resultado,
//! sin azar escondido):
//!
//! - [`TrainingFocus`]: el plan semanal (ataque, defensa, físico, juveniles o
//!   recuperación) con su [`TrainingEffect`] sobre desarrollo y condición.
//! - [`TeamTalkTone`] / [`TalkVenue`]: charla de vestuario o conferencia de
//!   prensa, con efectos deterministas en forma, moral y confianza de la
//!   dirigencia según el último resultado ([`MatchMood`]).
//! - [`CoachingStaff`]: atributos del cuerpo técnico (liderazgo, organización,
//!   adaptabilidad) y familiaridad con el club, que crece con los partidos y
//!   cae al cambiar de equipo.
//! - [`board_confidence_label`] / [`board_confidence_for_result`]: la confianza
//!   de la dirigencia como número (0..100) que refleja la marcha del proyecto.
//! - [`generate_national_offers`]: ofertas para dirigir selecciones nacionales
//!   según reputación y logros, reutilizando las selecciones de `rb-data`.
//!
//! El estado persistente vive en [`crate::career::Career`]; este módulo sólo
//! define el modelo, las reglas y su serialización.

use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_data::international::national_teams;
use rb_data::{PlayerId, TeamId, World};

use crate::editor::AttributeKind;

// ---------------------------------------------------------------------------
// Enfoque de entrenamiento semanal
// ---------------------------------------------------------------------------

/// Plan semanal de entrenamiento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrainingFocus {
    Attack,
    Defense,
    Physical,
    Youth,
    Recovery,
}

/// Los cinco enfoques, en orden estable para menús.
pub const TRAINING_FOCUSES: [TrainingFocus; 5] = [
    TrainingFocus::Attack,
    TrainingFocus::Defense,
    TrainingFocus::Physical,
    TrainingFocus::Youth,
    TrainingFocus::Recovery,
];

impl TrainingFocus {
    pub fn label(self) -> &'static str {
        match self {
            TrainingFocus::Attack => "Ataque",
            TrainingFocus::Defense => "Defensa",
            TrainingFocus::Physical => "Físico",
            TrainingFocus::Youth => "Juveniles",
            TrainingFocus::Recovery => "Recuperación",
        }
    }

    /// Clave estable de guardado (no se traduce nunca).
    pub fn key(self) -> &'static str {
        match self {
            TrainingFocus::Attack => "attack",
            TrainingFocus::Defense => "defense",
            TrainingFocus::Physical => "physical",
            TrainingFocus::Youth => "youth",
            TrainingFocus::Recovery => "recovery",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        TRAINING_FOCUSES
            .iter()
            .copied()
            .find(|focus| focus.key() == key)
    }

    /// Enfoque siguiente en el ciclo de menú.
    pub fn next(self) -> Self {
        let index = TRAINING_FOCUSES
            .iter()
            .position(|focus| *focus == self)
            .unwrap_or(0);
        TRAINING_FOCUSES[(index + 1) % TRAINING_FOCUSES.len()]
    }

    pub fn description(self) -> &'static str {
        match self {
            TrainingFocus::Attack => "Remate, definición y juego ofensivo: crece el ataque.",
            TrainingFocus::Defense => "Marcaje y anticipación: crece la defensa y la moral.",
            TrainingFocus::Physical => "Ritmo y resistencia: sube la condición física.",
            TrainingFocus::Youth => "Trabajo con juveniles: más desarrollo en los pibes.",
            TrainingFocus::Recovery => {
                "Recuperación: sube la condición y baja el riesgo de lesión."
            }
        }
    }

    /// Atributos que progresa el enfoque, en orden de prioridad.
    pub fn attributes(self) -> &'static [AttributeKind] {
        match self {
            TrainingFocus::Attack => &[
                AttributeKind::Shooting,
                AttributeKind::Finishing,
                AttributeKind::Dribbling,
                AttributeKind::Passing,
                AttributeKind::Vision,
            ],
            TrainingFocus::Defense => &[
                AttributeKind::Defending,
                AttributeKind::Tackling,
                AttributeKind::Physical,
                AttributeKind::Passing,
            ],
            TrainingFocus::Physical => &[
                AttributeKind::Physical,
                AttributeKind::Stamina,
                AttributeKind::Pace,
                AttributeKind::Acceleration,
            ],
            TrainingFocus::Youth => &[
                AttributeKind::BallControl,
                AttributeKind::Passing,
                AttributeKind::Vision,
                AttributeKind::Dribbling,
            ],
            TrainingFocus::Recovery => &[AttributeKind::Stamina, AttributeKind::Physical],
        }
    }

    /// Efecto de una semana de trabajo con este enfoque.
    pub fn effect(self) -> TrainingEffect {
        match self {
            TrainingFocus::Attack => TrainingEffect {
                development: 3,
                condition: -1,
                morale: 0,
                youth: 0,
                injury_relief: 0,
            },
            TrainingFocus::Defense => TrainingEffect {
                development: 3,
                condition: 0,
                morale: 1,
                youth: 0,
                injury_relief: 0,
            },
            TrainingFocus::Physical => TrainingEffect {
                development: 2,
                condition: 1,
                morale: 0,
                youth: 0,
                injury_relief: 10,
            },
            TrainingFocus::Youth => TrainingEffect {
                development: 1,
                condition: -1,
                morale: 1,
                youth: 3,
                injury_relief: 0,
            },
            TrainingFocus::Recovery => TrainingEffect {
                development: 0,
                condition: 3,
                morale: 1,
                youth: 0,
                injury_relief: 50,
            },
        }
    }

    /// Línea corta para la pantalla de la semana.
    pub fn line(self) -> String {
        let effect = self.effect();
        format!(
            "{}: {} · desarrollo {:+} · condición {:+} · morales {:+} · lesiones -{}%",
            self.label(),
            self.description(),
            effect.development + effect.youth,
            effect.condition,
            effect.morale,
            effect.injury_relief
        )
    }
}

/// Efecto semanal de un [`TrainingFocus`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrainingEffect {
    /// Puntos de atributo repartidos entre los jugadores en desarrollo.
    pub development: i8,
    /// Cambio de condición física (0..100 por jugador).
    pub condition: i8,
    /// Cambio de moral y forma del plantel.
    pub morale: i8,
    /// Cupos extra de desarrollo que sólo toman juveniles (hasta 23 años).
    pub youth: i8,
    /// Porcentaje de alivio del riesgo de lesión (0..100).
    pub injury_relief: u8,
}

// ---------------------------------------------------------------------------
// Charla de equipo y conferencia de prensa
// ---------------------------------------------------------------------------

/// Tono de la charla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TeamTalkTone {
    Calm,
    Motivate,
    Demand,
    Praise,
    Deflect,
}

/// Los cinco tonos, en orden estable para menús.
pub const TEAM_TALK_TONES: [TeamTalkTone; 5] = [
    TeamTalkTone::Calm,
    TeamTalkTone::Motivate,
    TeamTalkTone::Demand,
    TeamTalkTone::Praise,
    TeamTalkTone::Deflect,
];

impl TeamTalkTone {
    pub fn label(self) -> &'static str {
        match self {
            TeamTalkTone::Calm => "Calmar",
            TeamTalkTone::Motivate => "Motivar",
            TeamTalkTone::Demand => "Exigir",
            TeamTalkTone::Praise => "Elogiar",
            TeamTalkTone::Deflect => "Desviar",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            TeamTalkTone::Calm => "calm",
            TeamTalkTone::Motivate => "motivate",
            TeamTalkTone::Demand => "demand",
            TeamTalkTone::Praise => "praise",
            TeamTalkTone::Deflect => "deflect",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        TEAM_TALK_TONES
            .iter()
            .copied()
            .find(|tone| tone.key() == key)
    }

    pub fn hint(self) -> &'static str {
        match self {
            TeamTalkTone::Calm => "Bajar revoluciones: poca forma, buena moral.",
            TeamTalkTone::Motivate => "Subir la forma y la moral del plantel.",
            TeamTalkTone::Demand => "Exigir más: sube la confianza de la dirigencia, cuesta moral.",
            TeamTalkTone::Praise => "Elogiar: mucha moral, la dirigencia desconfía.",
            TeamTalkTone::Deflect => "Bancar a los jugadores ante la prensa: suma dirigencia.",
        }
    }
}

/// Dónde se da la charla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TalkVenue {
    LockerRoom,
    PressRoom,
}

impl TalkVenue {
    pub const ALL: [TalkVenue; 2] = [TalkVenue::LockerRoom, TalkVenue::PressRoom];

    pub fn label(self) -> &'static str {
        match self {
            TalkVenue::LockerRoom => "Charla de equipo",
            TalkVenue::PressRoom => "Conferencia de prensa",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            TalkVenue::LockerRoom => "locker_room",
            TalkVenue::PressRoom => "press_room",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|venue| venue.key() == key)
    }
}

/// Último resultado del equipo propio, que contextualiza la charla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchMood {
    Win,
    Draw,
    Loss,
}

impl MatchMood {
    pub fn label(self) -> &'static str {
        match self {
            MatchMood::Win => "victoria",
            MatchMood::Draw => "empate",
            MatchMood::Loss => "derrota",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            MatchMood::Win => "win",
            MatchMood::Draw => "draw",
            MatchMood::Loss => "loss",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "win" => Some(MatchMood::Win),
            "draw" => Some(MatchMood::Draw),
            "loss" => Some(MatchMood::Loss),
            _ => None,
        }
    }

    /// Estado de ánimo a partir de los goles a favor y en contra.
    pub fn from_goals(for_goals: u8, against: u8) -> Self {
        match for_goals.cmp(&against) {
            std::cmp::Ordering::Greater => MatchMood::Win,
            std::cmp::Ordering::Equal => MatchMood::Draw,
            std::cmp::Ordering::Less => MatchMood::Loss,
        }
    }

    pub fn default_for_empty() -> Self {
        MatchMood::Draw
    }
}

/// Efecto determinista de una charla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TalkEffect {
    /// Cambio de forma aplicado a cada jugador (-5..5 por jugador).
    pub form: i8,
    /// Cambio de moral del plantel (-10..10).
    pub morale: i8,
    /// Cambio de confianza de la dirigencia (0..100).
    pub board: i8,
}

/// Efecto de una charla: depende sólo del tono, el resultado y el lugar.
///
/// Tabla documentada (sin azar):
/// - Base: calmar +1 forma / +1 moral; motivar +2/+2; exigir +1 forma / -1
///   moral / +1 dirigencia; elogiar +2 moral / -1 dirigencia; desviar -1 forma
///   / +2 dirigencia.
/// - Victoria: +1 moral (y exigir suma otra vez dirigencia).
/// - Derrota: -1 forma; motivar cuesta moral extra, exigir cuesta más moral
///   pero suma dirigencia, elogiar sube moral y baja dirigencia, desviar suma
///   dirigencia y calmar sube moral.
/// - Prensa: la forma se reduce a la mitad, la dirigencia se mueve un punto
///   más en su dirección y la moral rinde un punto menos (calienta menos el
///   vestuario).
pub fn talk_effect(tone: TeamTalkTone, mood: MatchMood, venue: TalkVenue) -> TalkEffect {
    let mut effect = match tone {
        TeamTalkTone::Calm => TalkEffect {
            form: 1,
            morale: 1,
            board: 0,
        },
        TeamTalkTone::Motivate => TalkEffect {
            form: 2,
            morale: 2,
            board: 0,
        },
        TeamTalkTone::Demand => TalkEffect {
            form: 1,
            morale: -1,
            board: 1,
        },
        TeamTalkTone::Praise => TalkEffect {
            form: 0,
            morale: 2,
            board: -1,
        },
        TeamTalkTone::Deflect => TalkEffect {
            form: -1,
            morale: 0,
            board: 2,
        },
    };
    match mood {
        MatchMood::Win => {
            effect.morale += 1;
            if tone == TeamTalkTone::Demand {
                effect.board += 1;
            }
        }
        MatchMood::Draw => {}
        MatchMood::Loss => {
            effect.form -= 1;
            match tone {
                TeamTalkTone::Calm => effect.morale += 1,
                TeamTalkTone::Motivate => effect.morale -= 1,
                TeamTalkTone::Demand => {
                    effect.morale -= 1;
                    effect.board += 1;
                }
                TeamTalkTone::Praise => {
                    effect.morale += 1;
                    effect.board -= 1;
                }
                TeamTalkTone::Deflect => effect.board += 1,
            }
        }
    }
    if venue == TalkVenue::PressRoom {
        effect.form /= 2;
        effect.board += if effect.board >= 0 { 1 } else { -1 };
        effect.morale = effect.morale.saturating_sub(1);
    }
    effect
}

/// Texto de la charla (determinista, sin azar).
pub fn talk_text(
    tone: TeamTalkTone,
    mood: MatchMood,
    venue: TalkVenue,
    effect: TalkEffect,
    morale_after: i16,
) -> String {
    let opening = match venue {
        TalkVenue::LockerRoom => "En el vestuario",
        TalkVenue::PressRoom => "Ante la prensa",
    };
    let tone_line = match tone {
        TeamTalkTone::Calm => "pediste calma y paciencia",
        TeamTalkTone::Motivate => "arengaste al grupo",
        TeamTalkTone::Demand => "exigiste más compromiso",
        TeamTalkTone::Praise => "elogiaste el esfuerzo",
        TeamTalkTone::Deflect => "bancaste a los jugadores",
    };
    format!(
        "{opening}: {tone_line} tras la {}. Forma {:+} · moral {:+} · dirigencia {:+} · moral del plantel {morale_after}.",
        mood.label(),
        effect.form,
        effect.morale,
        effect.board
    )
}

/// Resultado de una charla ya dada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TalkOutcome {
    pub tone: TeamTalkTone,
    pub venue: TalkVenue,
    pub mood: MatchMood,
    pub effect: TalkEffect,
    pub text: String,
}

impl TalkOutcome {
    pub fn to_json(&self) -> Json {
        obj(vec![
            ("tone", text(self.tone.key())),
            ("venue", text(self.venue.key())),
            ("mood", text(self.mood.key())),
            ("form", num(self.effect.form as f64)),
            ("morale", num(self.effect.morale as f64)),
            ("board", num(self.effect.board as f64)),
            ("text", text(self.text.clone())),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            tone: TeamTalkTone::from_key(&read_text(j, "tone")?)
                .ok_or("tono de charla desconocido")?,
            venue: TalkVenue::from_key(&read_text(j, "venue")?)
                .ok_or("lugar de charla desconocido")?,
            mood: MatchMood::from_key(&read_text(j, "mood")?).unwrap_or(MatchMood::Draw),
            effect: TalkEffect {
                form: read_i8_opt(j, "form").unwrap_or(0),
                morale: read_i8_opt(j, "morale").unwrap_or(0),
                board: read_i8_opt(j, "board").unwrap_or(0),
            },
            text: read_text_opt(j, "text").unwrap_or_default(),
        })
    }
}

// ---------------------------------------------------------------------------
// Cuerpo técnico
// ---------------------------------------------------------------------------

/// Atributos del cuerpo técnico (0..99).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaffAttributes {
    /// Maneja el vestuario: suma moral en las charlas.
    pub leadership: u8,
    /// Planifica el trabajo: suma desarrollo y sostiene a la dirigencia.
    pub organization: u8,
    /// Se adapta a clubes nuevos: conserva más familiaridad al cambiar.
    pub adaptability: u8,
}

impl Default for StaffAttributes {
    fn default() -> Self {
        Self {
            leadership: 50,
            organization: 50,
            adaptability: 50,
        }
    }
}

impl StaffAttributes {
    pub fn average(&self) -> u8 {
        ((self.leadership as u16 + self.organization as u16 + self.adaptability as u16) / 3) as u8
    }

    pub fn label(&self) -> String {
        format!(
            "liderazgo {} · organización {} · adaptabilidad {}",
            self.leadership, self.organization, self.adaptability
        )
    }

    fn to_json(&self) -> Json {
        obj(vec![
            ("leadership", num(self.leadership as f64)),
            ("organization", num(self.organization as f64)),
            ("adaptability", num(self.adaptability as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        let defaults = Self::default();
        Ok(Self {
            leadership: read_u8_opt(j, "leadership").unwrap_or(defaults.leadership),
            organization: read_u8_opt(j, "organization").unwrap_or(defaults.organization),
            adaptability: read_u8_opt(j, "adaptability").unwrap_or(defaults.adaptability),
        })
    }
}

/// Cuerpo técnico de la carrera y su familiaridad con el club.
///
/// La familiaridad (0..100) sale de la organización del cuerpo técnico y de
/// los partidos dirigidos en el club actual: crece cuatro puntos por partido y
/// cae al cambiar de equipo (se conserva una fracción de la experiencia, mayor
/// cuanto más adaptable es el cuerpo técnico).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoachingStaff {
    pub attributes: StaffAttributes,
    /// Club en el que está trabajando.
    pub club: Option<TeamId>,
    /// Partidos dirigidos en el club actual.
    pub matches: u32,
}

impl Default for CoachingStaff {
    fn default() -> Self {
        Self {
            attributes: StaffAttributes::default(),
            club: None,
            matches: 0,
        }
    }
}

impl CoachingStaff {
    pub fn new(attributes: StaffAttributes, club: TeamId) -> Self {
        Self {
            attributes,
            club: Some(club),
            matches: 0,
        }
    }

    /// Cuerpo técnico determinista para una carrera nueva.
    pub fn sample(seed: u64, club: TeamId) -> Self {
        let mut rng = Rng::from_parts(seed ^ 0xC0AC_2017, club.0 as u64);
        let attributes = StaffAttributes {
            leadership: rng.range_u32(40, 85) as u8,
            organization: rng.range_u32(40, 85) as u8,
            adaptability: rng.range_u32(40, 85) as u8,
        };
        Self::new(attributes, club)
    }

    /// Familiaridad con el club actual (0..100).
    pub fn familiarity(&self) -> u8 {
        let base = self.attributes.organization as u32 / 2;
        (base + self.matches.saturating_mul(4)).min(100) as u8
    }

    pub fn familiarity_label(&self) -> &'static str {
        match self.familiarity() {
            0..=24 => "recién llegado",
            25..=49 => "adaptándose",
            50..=74 => "conocido",
            75..=89 => "afianzado",
            _ => "de la casa",
        }
    }

    /// Suma un partido dirigido. Devuelve la familiaridad nueva.
    pub fn on_match(&mut self) -> u8 {
        self.matches = self.matches.saturating_add(1);
        self.familiarity()
    }

    /// Cambia de club: pierde familiaridad. Devuelve cuánto cayó.
    pub fn change_club(&mut self, club: TeamId) -> u8 {
        let before = self.familiarity();
        self.club = Some(club);
        let kept_percent = 20 + self.attributes.adaptability as u32 / 4;
        self.matches = self.matches.saturating_mul(kept_percent) / 100;
        before.saturating_sub(self.familiarity())
    }

    /// Cupos extra de desarrollo semanal según liderazgo y organización.
    pub fn development_bonus(&self) -> u8 {
        ((self.attributes.leadership as u16 + self.attributes.organization as u16) / 80) as u8
    }

    /// Aporte a la moral de las charlas.
    pub fn talk_bonus(&self) -> i8 {
        if self.attributes.leadership >= 70 {
            1
        } else if self.attributes.leadership <= 35 {
            -1
        } else {
            0
        }
    }

    /// Aporte a la confianza de la dirigencia en el cierre de temporada.
    pub fn board_bonus(&self) -> i8 {
        if self.attributes.organization >= 70 {
            2
        } else if self.attributes.organization <= 35 {
            -2
        } else {
            0
        }
    }

    pub fn summary(&self) -> String {
        format!(
            "Cuerpo técnico: {} · familiaridad {}% ({}, {} partidos en el club)",
            self.attributes.label(),
            self.familiarity(),
            self.familiarity_label(),
            self.matches
        )
    }

    pub fn to_json(&self) -> Json {
        obj(vec![
            ("attributes", self.attributes.to_json()),
            (
                "club",
                self.club
                    .map(|club| num(club.0 as f64))
                    .unwrap_or(Json::Null),
            ),
            ("matches", num(self.matches as f64)),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            attributes: match j.get("attributes") {
                None | Some(Json::Null) => StaffAttributes::default(),
                Some(value) => StaffAttributes::from_json(value)?,
            },
            club: match j.get("club") {
                None | Some(Json::Null) => None,
                Some(value) => value.as_f64().map(|id| TeamId(id as u32)),
            },
            matches: j
                .get("matches")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0) as u32,
        })
    }
}

// ---------------------------------------------------------------------------
// Confianza de la dirigencia
// ---------------------------------------------------------------------------

/// Mínimo y máximo de la confianza de la dirigencia.
pub const BOARD_CONFIDENCE_MIN: i16 = 0;
pub const BOARD_CONFIDENCE_MAX: i16 = 100;
/// Confianza inicial de un proyecto nuevo.
pub const BOARD_CONFIDENCE_START: i16 = 50;

/// Etiqueta cualitativa de la confianza de la dirigencia.
pub fn board_confidence_label(value: i16) -> &'static str {
    match value {
        v if v >= 80 => "muy alta",
        v if v >= 60 => "alta",
        v if v >= 40 => "estable",
        v if v >= 20 => "baja",
        _ => "crítica",
    }
}

/// Cambio de confianza por un partido del equipo propio.
///
/// Victoria +3 (una más si fue por dos goles o más), empate 0 (un empate sin
/// goles -1 porque no suma), derrota -3 (una menos si fue por dos o más).
pub fn board_confidence_for_result(for_goals: u8, against: u8) -> i16 {
    let difference = for_goals as i16 - against as i16;
    match difference {
        d if d > 0 => 3 + if d >= 2 { 1 } else { 0 },
        0 if for_goals == 0 => -1,
        0 => 0,
        d => -3 + if d <= -2 { -1 } else { 0 },
    }
}

/// Cambio de confianza al cerrar la temporada según la evaluación.
pub fn board_confidence_for_review(
    objectives_met: usize,
    objectives_total: usize,
    promoted: bool,
    relegated: bool,
    cup_won: bool,
) -> i16 {
    let missed = objectives_total.saturating_sub(objectives_met);
    let mut delta = objectives_met as i16 * 8 - missed as i16 * 8;
    if promoted {
        delta += 8;
    }
    if relegated {
        delta -= 20;
    }
    if cup_won {
        delta += 10;
    }
    delta
}

/// Aplica un cambio a la confianza respetando los límites.
pub fn adjust_board_confidence(current: i16, delta: i16) -> i16 {
    (current + delta).clamp(BOARD_CONFIDENCE_MIN, BOARD_CONFIDENCE_MAX)
}

// ---------------------------------------------------------------------------
// Ofertas de selecciones nacionales
// ---------------------------------------------------------------------------

/// Reputación mínima del técnico para que lo llamen de una selección.
pub const NATIONAL_OFFER_MIN_REPUTATION: u8 = 55;
/// Ofertas de selección que se muestran como máximo.
pub const NATIONAL_OFFER_LIMIT: usize = 3;

/// Oferta para dirigir una selección nacional.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NationalOffer {
    pub team: TeamId,
    pub country: String,
    pub confederation: String,
    pub prestige: u8,
    pub wage: u32,
    pub years: u8,
    pub reason: String,
}

impl NationalOffer {
    pub fn label(&self) -> String {
        format!(
            "Selección de {} ({}) · prestigio {} · sueldo {} · {} años",
            self.country, self.confederation, self.prestige, self.wage, self.years
        )
    }

    pub fn to_json(&self) -> Json {
        obj(vec![
            ("team", num(self.team.0 as f64)),
            ("country", text(self.country.clone())),
            ("confederation", text(self.confederation.clone())),
            ("prestige", num(self.prestige as f64)),
            ("wage", num(self.wage as f64)),
            ("years", num(self.years as f64)),
            ("reason", text(self.reason.clone())),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            team: TeamId(read_u32(j, "team")?),
            country: read_text(j, "country")?,
            confederation: read_text_opt(j, "confederation").unwrap_or_default(),
            prestige: read_u8_opt(j, "prestige").unwrap_or(0),
            wage: read_u32_opt(j, "wage").unwrap_or(0),
            years: read_u8_opt(j, "years").unwrap_or(2),
            reason: read_text_opt(j, "reason").unwrap_or_default(),
        })
    }
}

/// Ofertas de selección según reputación y logros.
///
/// Reglas deterministas:
/// - Hace falta reputación de al menos [`NATIONAL_OFFER_MIN_REPUTATION`] y
///   algún logro: un título o dos temporadas dirigidas.
/// - Una selección llama si su prestigio no supera el "nivel" del técnico
///   (reputación + 3 por título + 1 por temporada) por más de 12 puntos.
/// - Se ordenan por prestigio (mayor primero) y por id para desempatar, y se
///   recortan a [`NATIONAL_OFFER_LIMIT`].
pub fn generate_national_offers(
    world: &World,
    reputation: u8,
    titles: usize,
    seasons: usize,
    seed: u64,
) -> Vec<NationalOffer> {
    if reputation < NATIONAL_OFFER_MIN_REPUTATION || (titles == 0 && seasons < 2) {
        return Vec::new();
    }
    let standing = reputation as i32 + titles as i32 * 3 + seasons as i32;
    let mut offers: Vec<NationalOffer> = Vec::new();
    for national in national_teams(world) {
        let Some(team) = world.team(national.team) else {
            continue;
        };
        let prestige = team.reputation;
        if prestige as i32 > standing + 12 {
            continue;
        }
        let mut rng = Rng::from_parts(seed ^ 0x5E1E_C7E0, national.team.0 as u64);
        let wage = 300 + prestige as u32 * 4 + titles as u32 * 50;
        let years = rng.range_u32(2, 4) as u8;
        offers.push(NationalOffer {
            team: national.team,
            country: national.country.name.to_string(),
            confederation: national.country.confederation.code().to_string(),
            prestige,
            wage,
            years,
            reason: format!(
                "reputación {reputation} · {titles} título(s) · {seasons} temporada(s)"
            ),
        });
    }
    offers.sort_by_key(|offer| (std::cmp::Reverse(offer.prestige), offer.team.0));
    offers.truncate(NATIONAL_OFFER_LIMIT);
    offers
}

/// Jugadores de un plantel que todavía pueden desarrollarse (hasta 25 años).
pub fn developable(player: &rb_data::Player) -> bool {
    player.age <= 25
}

/// Ids del plantel que todavía pueden desarrollarse, en orden estable.
pub fn developable_players(world: &World, squad: &[PlayerId]) -> Vec<PlayerId> {
    let mut players: Vec<PlayerId> = squad
        .iter()
        .copied()
        .filter(|player| world.player(*player).map(developable).unwrap_or(false))
        .collect();
    players.sort();
    players
}

// ---------------------------------------------------------------------------
// JSON helpers del módulo
// ---------------------------------------------------------------------------

fn num(value: f64) -> Json {
    Json::Num(value)
}

fn text(value: impl Into<String>) -> Json {
    Json::Str(value.into())
}

fn obj(fields: Vec<(&str, Json)>) -> Json {
    Json::Obj(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

fn read_text(j: &Json, key: &str) -> Result<String, String> {
    j.get(key)
        .and_then(|value| value.as_str())
        .map(|value| value.to_string())
        .ok_or_else(|| format!("falta el texto '{key}'"))
}

fn read_text_opt(j: &Json, key: &str) -> Option<String> {
    j.get(key)
        .and_then(|value| value.as_str())
        .map(|value| value.to_string())
}

fn read_u32(j: &Json, key: &str) -> Result<u32, String> {
    j.get(key)
        .and_then(|value| value.as_f64())
        .map(|value| value as u32)
        .ok_or_else(|| format!("falta el número '{key}'"))
}

fn read_u32_opt(j: &Json, key: &str) -> Option<u32> {
    j.get(key)
        .and_then(|value| value.as_f64())
        .map(|value| value as u32)
}

fn read_u8_opt(j: &Json, key: &str) -> Option<u8> {
    read_u32_opt(j, key).map(|value| value.min(u8::MAX as u32) as u8)
}

fn read_i8_opt(j: &Json, key: &str) -> Option<i8> {
    j.get(key)
        .and_then(|value| value.as_f64())
        .map(|value| value.clamp(i8::MIN as f64, i8::MAX as f64) as i8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{Player, Position, World};

    fn sample_world() -> World {
        World::sample()
    }

    #[test]
    fn training_focuses_have_metadata_and_distinct_effects() {
        for focus in TRAINING_FOCUSES {
            assert!(!focus.label().is_empty());
            assert!(!focus.description().is_empty());
            assert!(!focus.attributes().is_empty());
            assert_eq!(TrainingFocus::from_key(focus.key()), Some(focus));
            assert!(!focus.line().is_empty());
        }
        // El ciclo vuelve al primero.
        let mut focus = TrainingFocus::Attack;
        for _ in 0..TRAINING_FOCUSES.len() {
            focus = focus.next();
        }
        assert_eq!(focus, TrainingFocus::Attack);
        // Atacar desarrolla ataque y recuperar sube la condición.
        assert!(TrainingFocus::Attack
            .attributes()
            .contains(&AttributeKind::Shooting));
        assert!(
            TrainingFocus::Recovery.effect().condition > TrainingFocus::Attack.effect().condition
        );
        assert!(TrainingFocus::Recovery.effect().injury_relief > 0);
        assert!(TrainingFocus::Youth.effect().youth > 0);
        assert_eq!(TrainingFocus::from_key("nope"), None);
    }

    #[test]
    fn talk_effects_are_deterministic_and_react_to_the_result() {
        for tone in TEAM_TALK_TONES {
            for venue in TalkVenue::ALL {
                assert_eq!(
                    talk_effect(tone, MatchMood::Win, venue),
                    talk_effect(tone, MatchMood::Win, venue),
                    "misma entrada, mismo efecto"
                );
            }
            // Ganar rinde más moral que perder.
            assert!(
                talk_effect(tone, MatchMood::Win, TalkVenue::LockerRoom).morale
                    >= talk_effect(tone, MatchMood::Loss, TalkVenue::LockerRoom).morale
            );
        }
        // Exigir suma dirigencia; elogiar la resta.
        assert!(
            talk_effect(TeamTalkTone::Demand, MatchMood::Draw, TalkVenue::LockerRoom).board > 0
        );
        assert!(
            talk_effect(TeamTalkTone::Praise, MatchMood::Draw, TalkVenue::LockerRoom).board < 0
        );
        // La prensa mueve más a la dirigencia y menos la forma.
        let locker = talk_effect(
            TeamTalkTone::Deflect,
            MatchMood::Loss,
            TalkVenue::LockerRoom,
        );
        let press = talk_effect(TeamTalkTone::Deflect, MatchMood::Loss, TalkVenue::PressRoom);
        assert!(press.board > locker.board);
        assert!(press.form.abs() <= locker.form.abs());
        // Mood desde el marcador.
        assert_eq!(MatchMood::from_goals(2, 0), MatchMood::Win);
        assert_eq!(MatchMood::from_goals(1, 1), MatchMood::Draw);
        assert_eq!(MatchMood::from_goals(0, 3), MatchMood::Loss);
    }

    #[test]
    fn talk_outcome_json_roundtrip() {
        let outcome = TalkOutcome {
            tone: TeamTalkTone::Demand,
            venue: TalkVenue::PressRoom,
            mood: MatchMood::Loss,
            effect: talk_effect(TeamTalkTone::Demand, MatchMood::Loss, TalkVenue::PressRoom),
            text: talk_text(
                TeamTalkTone::Demand,
                MatchMood::Loss,
                TalkVenue::PressRoom,
                talk_effect(TeamTalkTone::Demand, MatchMood::Loss, TalkVenue::PressRoom),
                -2,
            ),
        };
        let parsed = TalkOutcome::from_json(&outcome.to_json()).unwrap();
        assert_eq!(parsed, outcome);
    }

    #[test]
    fn staff_familiarity_grows_with_matches_and_drops_on_club_change() {
        let world = sample_world();
        let ids: Vec<TeamId> = world.teams.keys().copied().take(2).collect();
        let mut staff = CoachingStaff::new(
            StaffAttributes {
                leadership: 80,
                organization: 80,
                adaptability: 50,
            },
            ids[0],
        );
        let start = staff.familiarity();
        for _ in 0..10 {
            staff.on_match();
        }
        let after = staff.familiarity();
        assert!(after > start, "{start} -> {after}");
        assert_eq!(staff.matches, 10);

        let dropped = staff.change_club(ids[1]);
        assert!(dropped > 0);
        assert_eq!(staff.club, Some(ids[1]));
        assert!(staff.familiarity() < after);
        // La adaptabilidad conserva más experiencia al cambiar.
        let mut adaptable = staff;
        adaptable.attributes.adaptability = 95;
        adaptable.matches = 40;
        let mut rigid = staff;
        rigid.attributes.adaptability = 10;
        rigid.matches = 40;
        adaptable.change_club(ids[0]);
        rigid.change_club(ids[0]);
        assert!(adaptable.familiarity() > rigid.familiarity());
        assert!(!staff.summary().is_empty());
    }

    #[test]
    fn staff_json_roundtrip_and_defaults() {
        let staff = CoachingStaff::sample(7, TeamId(3));
        let parsed = CoachingStaff::from_json(&staff.to_json()).unwrap();
        assert_eq!(parsed, staff);
        // Guardado viejo sin cuerpo técnico: defaults.
        let legacy = obj(vec![]);
        let parsed = CoachingStaff::from_json(&legacy).unwrap();
        assert_eq!(parsed, CoachingStaff::default());
        assert_eq!(
            parsed.familiarity(),
            StaffAttributes::default().organization / 2
        );
    }

    #[test]
    fn board_confidence_moves_with_results_and_has_labels() {
        assert!(board_confidence_for_result(3, 0) > 0);
        assert!(board_confidence_for_result(0, 3) < 0);
        assert_eq!(board_confidence_for_result(1, 1), 0);
        assert!(board_confidence_for_result(0, 0) < 0);
        assert!(board_confidence_for_result(5, 0) >= board_confidence_for_result(1, 0));
        assert_eq!(board_confidence_label(90), "muy alta");
        assert_eq!(board_confidence_label(50), "estable");
        assert_eq!(board_confidence_label(5), "crítica");
        assert_eq!(adjust_board_confidence(95, 20), BOARD_CONFIDENCE_MAX);
        assert_eq!(adjust_board_confidence(5, -20), BOARD_CONFIDENCE_MIN);
        // Cumplir objetivos y salir campeón sube; descender hunde.
        assert!(board_confidence_for_review(2, 2, false, false, false) > 0);
        assert!(board_confidence_for_review(0, 2, false, true, false) < 0);
    }

    #[test]
    fn national_offers_require_reputation_and_achievements() {
        let world = sample_world();
        // Sin reputación no hay llamados.
        assert!(generate_national_offers(&world, 20, 5, 5, 1).is_empty());
        // Con reputación pero sin logros tampoco.
        assert!(generate_national_offers(&world, 90, 0, 0, 1).is_empty());
        // Con reputación y un título aparecen ofertas.
        let offers = generate_national_offers(&world, 90, 1, 1, 1);
        assert!(!offers.is_empty());
        assert!(offers.len() <= NATIONAL_OFFER_LIMIT);
        // Ordenadas por prestigio y deterministas.
        assert!(offers
            .windows(2)
            .all(|pair| pair[0].prestige >= pair[1].prestige));
        assert_eq!(offers, generate_national_offers(&world, 90, 1, 1, 1));
        for offer in &offers {
            assert!(!offer.country.is_empty());
            assert!(!offer.confederation.is_empty());
            assert!(offer.wage > 0);
            assert!(offer.years >= 2);
            assert!(!offer.reason.is_empty());
            assert!(!offer.label().is_empty());
            let parsed = NationalOffer::from_json(&offer.to_json()).unwrap();
            assert_eq!(parsed, *offer);
        }
        // El mismo mundo sin selecciones no ofrece nada.
        let mut empty = World::empty();
        empty.create_team("Club de Barrio");
        assert!(generate_national_offers(&empty, 99, 9, 9, 1).is_empty());
    }

    fn test_player(id: u32, age: u8, team: TeamId) -> Player {
        Player {
            id: PlayerId(id),
            name: format!("Jugador {id}"),
            shirt_name: format!("J{id}"),
            number: id as u8,
            position: Position::Cmf,
            secondary_positions: Vec::new(),
            age,
            nationality: "Argentina".into(),
            foot: rb_data::Foot::Right,
            height_cm: 180,
            weight_kg: 75,
            attributes: rb_data::Attributes::default(),
            team: Some(team),
            condition: 100,
            form: 0,
        }
    }

    #[test]
    fn developable_players_filter_by_age_and_are_stable() {
        let mut world = World::empty();
        let team = world.create_team("Cantera FC");
        world.add_player(test_player(1, 20, team));
        world.add_player(test_player(2, 31, team));
        let ids = developable_players(&world, &[PlayerId(2), PlayerId(1)]);
        assert_eq!(ids, vec![PlayerId(1)]);
    }
}
